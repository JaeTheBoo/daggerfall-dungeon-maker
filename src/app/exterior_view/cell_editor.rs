//! Editing a project's outdoor cell in the settlement view.
//!
//! The cell is drawn as Daggerfall's are (its buildings with their entrances
//! and insides, people, ground and trees, in a climate and season), and its
//! data as the game stores it ([`RmbData`]) is changed through
//! [`crate::outdoor_cell`]. Three tools work on it:
//!
//! * **Select**: clicking a building, model or flat selects it (Shift adds to
//!   the selection), dragging moves what is selected over the ground, Q and E
//!   (or R) turn it a quarter round, Delete removes it and Ctrl+D copies it.
//!   A building moves and turns as one. The asset palette along the bottom
//!   arms a model, flat or prefab to place with a click; a building dragged
//!   from **Settlements > Interiors** in the project panel is added where it
//!   is dropped, with its inside. **Make a building** makes selected loose
//!   models and flats a building, and double-clicking a building (or **Edit
//!   inside…**) edits its inside in a window of its own ([`inside_editor`]).
//! * **Ground**: clicking or dragging paints ground tiles with the tile
//!   chosen in the properties (turned or flipped as chosen there);
//!   right-clicking a tile takes its look.
//! * **Trees**: clicking or dragging plants the tree chosen (or takes trees
//!   away); right-clicking a tile takes its tree.
//! * **Land**: holding the left button raises, lowers, smooths or flattens
//!   the land under the cell with a brush, as a settlement's land is shaped
//!   (see [`crate::land`]); the cell's land goes with it into the settlements
//!   that use it.
//!
//! Every change is one undo step (Ctrl+Z, Ctrl+Y); the land has undo steps of its own. Changes to buildings,
//! models and trees draw the town map again. The application copies the
//! cell into the project every frame (see [`ExteriorView::edited_cell`]).
//!
//! One of Daggerfall's own outdoor cells opens in the same editor, read-only,
//! as Daggerfall's dungeon cells do in the room editor: the tools are there,
//! but trying to change the cell changes nothing and tells the application
//! (see [`ExteriorView::take_blocked_edit`]), which offers to copy it.

use std::collections::HashMap;

use eframe::egui;
use glam::Vec3;

use super::{
    land_tools, ExteriorDetails, ExteriorOpen, ExteriorSubject, ExteriorView, LandEdit, NOTE_COLOR,
    SEASON_HOVER,
};
use crate::app::kept_texture::KeptTexture;
use crate::app::project_panel::{DragPayload, OpenedItem};
use crate::app::room_editor::asset_palette::{AssetPalette, PlaceableAsset};
use crate::app::room_editor::CustomModelRequest;
use crate::app::viewport_tools::{aspect_ratio, EditorResources, ViewportProjection};
use crate::arena2::{
    building_type_name, Arena2Library, Climate, GroundTile, RmbData, RmbLayoutParts, RmbPart, TextureKey,
};
use crate::land::{LandArea, LandShape};
use crate::outdoor_cell::{tile_at, FIRST_BLEND_RECORD, MAX_BUILDINGS, MAX_RECORDS, MAX_TREE_RECORD};
use crate::picking::{intersect_horizontal_plane, pick_object, PickOptions};
use crate::project::ProjectOutdoorCell;
use crate::scene::{SceneObject, SceneObjectKind};

mod inside_editor;
pub use inside_editor::OwnInside;

/// Most undo steps kept.
const MAX_UNDO: usize = 200;
/// How far a copy is put from what it copies, in world units (east).
const COPY_OFFSET: Vec3 = Vec3::new(2.0, 0.0, 0.0);
/// The ground record the blend brush paints: the land around shows there.
const BLEND_RECORD: u8 = 63;
/// Snap steps offered for moving, in world units, with their labels.
const SNAP_STEPS: [(f32, &str); 4] =
    [(0.0, "Off"), (0.4, "0.4 m (16 units)"), (1.6, "1.6 m (64 units)"), (6.4, "6.4 m (a ground tile)")];
/// Side of a tile in the ground and tree pickers, in points.
const PICKER_TILE: f32 = 40.0;
/// Building types a building can be given, in the game's order.
const BUILDING_TYPES: std::ops::RangeInclusive<u8> = 0..=24;

/// What the pointer does in the view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CellTool {
    Select,
    Ground,
    Trees,
    /// Shaping the land under the cell.
    Land,
}

/// What a change to one of Daggerfall's own cells says in its properties.
const READ_ONLY_NOTE: &str = "This cell is Daggerfall's own: make a copy to change it";

/// An outdoor cell shown in the view (the project's, or Daggerfall's
/// read-only), with what editing it needs.
pub(super) struct CellEdit {
    /// The cell as it is now. For one of Daggerfall's, a stand-in holding its data.
    pub(super) cell: ProjectOutdoorCell,
    /// The block the cell is drawn as: a project cell's `DDM` name, or Daggerfall's own.
    block_name: String,
    /// Set for one of Daggerfall's own cells, which is shown but not changed.
    read_only: bool,
    /// A read-only cell's data as read, to put back anything that changed it.
    pristine: Option<RmbData>,
    /// What each model and flat of the view's scene comes from.
    pub(super) parts: RmbLayoutParts,
    /// The scene's first model and first flat (the ground comes before them, the land after).
    first_model: usize,
    pub(super) first_flat: usize,
    /// The selected parts.
    selected: Vec<RmbPart>,
    undo: Vec<RmbData>,
    redo: Vec<RmbData>,
    /// What is being dragged over the ground, if anything.
    drag: Option<PartDrag>,
    /// The cell before the ground or tree stroke under way began.
    stroke: Option<RmbData>,
    tool: CellTool,
    ground_brush: GroundTile,
    /// The tree planted, or `None` to take trees away.
    tree_brush: Option<i32>,
    /// How far moves snap, in world units (0 for no snapping).
    snap: f32,
    palette: AssetPalette,
    name_draft: String,
    /// A name typed in the properties, for the application to give the cell in the project.
    renamed: Option<String>,
    /// Images of ground tiles and trees for the pickers, by texture.
    picker_images: HashMap<TextureKey, Option<KeptTexture>>,
    /// The cell before the property being dragged in the properties panel changed.
    property_edit: Option<RmbData>,
    /// A building dragged from the project panel would be dropped here.
    drop_point: Option<Vec3>,
    /// What the last change did, or why it could not be done.
    status: String,
    /// The inside of one of its buildings, edited in a window of its own.
    inside: Option<Box<inside_editor::InsideEdit>>,
    /// Shaping the land under it (not for one of Daggerfall's own).
    pub(super) land: Option<LandEdit>,
}

/// Parts being dragged over the ground.
struct PartDrag {
    /// The cell when the drag began.
    before: RmbData,
    parts: Vec<RmbPart>,
    /// The point of the ground the drag began at.
    start: Vec3,
    /// How far they have been moved.
    offset: Vec3,
}

impl CellEdit {
    /// Editing `cell`, drawn as the block `block_name`; `read_only` for one of Daggerfall's own.
    fn new(cell: ProjectOutdoorCell, block_name: String, read_only: bool) -> Self {
        let mut palette = AssetPalette::default();
        palette.show_exterior_models();
        let land =
            (!read_only).then(|| LandEdit::new(LandArea::cell(), LandShape::default(), cell.land.clone()));
        Self {
            land,
            name_draft: cell.name.clone(),
            renamed: None,
            pristine: read_only.then(|| cell.data.clone()),
            cell,
            block_name,
            read_only,
            parts: RmbLayoutParts::default(),
            first_model: 0,
            first_flat: 0,
            selected: Vec::new(),
            undo: Vec::new(),
            redo: Vec::new(),
            drag: None,
            stroke: None,
            tool: CellTool::Select,
            ground_brush: GroundTile {
                record: crate::outdoor_cell::PLAIN_GROUND_RECORD,
                ..GroundTile::default()
            },
            tree_brush: Some(1),
            snap: 0.0,
            palette,
            picker_images: HashMap::new(),
            property_edit: None,
            drop_point: None,
            status: String::new(),
            inside: None,
        }
    }

    /// Records `before` as the state an undo goes back to.
    fn push_undo(&mut self, before: RmbData) {
        self.undo.push(before);
        if self.undo.len() > MAX_UNDO {
            self.undo.remove(0);
        }
        self.redo.clear();
    }
}

impl ExteriorView {
    /// Loads the project outdoor cell `cell`, editable, drawn in the default climate.
    pub fn project_cell(cell: &ProjectOutdoorCell, library: &mut Arena2Library) -> Self {
        let block_name = cell.block_name();
        // The cell is drawn from its data, which the game data reader may not know yet.
        let (mut view, _) = Self::load(
            ExteriorSubject::ProjectCell(cell.id),
            cell.name.clone(),
            &[String::new()],
            1,
            Climate::DEFAULT,
            None,
            library,
        );
        if let Some(square) = view.blocks.first_mut() {
            square.name = block_name.clone();
            square.found_name = block_name.clone();
        }
        view.cell_edit = Some(Box::new(CellEdit::new(cell.clone(), block_name, false)));
        view.refresh_cell(library, true);
        view.frame(library);
        view
    }

    /// Shows the outdoor cell drawn (one of Daggerfall's own, loaded on its
    /// own) in the cell editor, read-only, if its data can be read.
    pub(super) fn edit_read_only(&mut self, library: &mut Arena2Library) {
        let Some(block_name) = self.blocks.first().map(|cell| cell.found_name.clone()) else { return };
        let Ok(data) = library.rmb_data(&block_name) else { return };
        let cell = ProjectOutdoorCell {
            id: 0,
            name: block_name.clone(),
            based_on: Some(block_name.clone()),
            data,
            land: crate::land::LandShape::default(),
        };
        self.cell_edit = Some(Box::new(CellEdit::new(cell, block_name, true)));
        self.refresh_cell(library, true);
    }

    /// The project outdoor cell shown, as edited so far (`None` for one of Daggerfall's).
    pub fn edited_cell(&self) -> Option<&ProjectOutdoorCell> {
        self.cell_edit.as_ref().filter(|edit| !edit.read_only).map(|edit| &edit.cell)
    }

    /// Returns `true` once after the user tried to change something of
    /// Daggerfall's shown read-only: one of its outdoor cells, or its
    /// settlement's squares.
    pub fn take_blocked_edit(&mut self) -> bool {
        std::mem::take(&mut self.edit_blocked)
    }

    /// Whether the cell shown may be changed. For one of Daggerfall's own
    /// this records the attempt (see [`Self::take_blocked_edit`]) and says so.
    fn can_edit_cell(&mut self) -> bool {
        let Some(edit) = self.cell_edit.as_mut() else { return false };
        if edit.read_only {
            edit.status = READ_ONLY_NOTE.to_string();
            self.edit_blocked = true;
        }
        !edit.read_only
    }

    /// Puts back one of Daggerfall's own cells if anything changed it,
    /// recording the attempt. Every change is refused where it starts; this
    /// catches any that is not.
    pub(super) fn keep_read_only_cell(&mut self, library: &mut Arena2Library) {
        let Some(edit) = self.cell_edit.as_mut() else { return };
        let Some(pristine) = edit.pristine.as_ref() else { return };
        if edit.cell.data == *pristine {
            return;
        }
        edit.cell.data = pristine.clone();
        edit.undo.clear();
        edit.redo.clear();
        edit.drag = None;
        edit.stroke = None;
        edit.property_edit = None;
        edit.status = READ_ONLY_NOTE.to_string();
        self.edit_blocked = true;
        self.refresh_cell(library, true);
    }

    /// Shows `message` in the cell's properties, as the last change's outcome.
    pub fn set_cell_status(&mut self, message: impl Into<String>) {
        if let Some(edit) = self.cell_edit.as_mut() {
            edit.status = message.into();
        }
    }

    /// A name the user typed for the cell in its properties, once.
    pub fn take_cell_rename(&mut self) -> Option<String> {
        self.cell_edit.as_mut()?.renamed.take()
    }

    /// Shows the cell as called `name` (it may have been renamed in the project panel).
    pub fn set_cell_name(&mut self, name: &str) {
        let Some(edit) = self.cell_edit.as_mut() else { return };
        if edit.cell.name != name {
            edit.cell.name = name.to_string();
            edit.name_draft = name.to_string();
        }
        if self.title != name {
            self.title = name.to_string();
        }
    }

    /// What the user asked to do with one of their imported models in the asset palette, once.
    pub fn take_custom_model_request(&mut self) -> Option<CustomModelRequest> {
        match self.take_inside_custom_model_request() {
            Some(request) => Some(request),
            None => self.cell_edit.as_mut()?.palette.take_model_request(),
        }
    }

    /// Stops placing the imported model `model_id`, which was deleted.
    pub fn forget_custom_model(&mut self, model_id: u32) {
        if let Some(edit) = self.cell_edit.as_mut() {
            edit.palette.forget_model(model_id);
        }
        self.forget_inside_custom_model(model_id);
    }

    /// Draws the asset palette along the bottom of `context`, for a project
    /// outdoor cell with the Select tool. Call it before [`Self::show`].
    pub fn show_cell_palette(&mut self, context: &egui::Context, resources: &mut EditorResources<'_>) {
        let palette_id = self.panel_id("outdoor_cell_editor");
        let Some(edit) = self.cell_edit.as_mut() else { return };
        if edit.tool == CellTool::Select {
            edit.palette.show(context, palette_id, resources);
        }
    }

    /// Builds the view again from the edited cell's data. A `structural`
    /// change (parts added, taken away or reordered) also forgets what was
    /// worked out of the old parts.
    fn refresh_cell(&mut self, library: &mut Arena2Library, structural: bool) {
        let Some(mut edit) = self.cell_edit.take() else { return };
        let name = edit.block_name.clone();
        let (block, parts) = edit.cell.data.layout_with_parts(&name);
        // A cell on its own: its buildings keep their own data, and its people are not named.
        self.building_data = vec![block.buildings.iter().map(|building| (building.data, None)).collect()];
        if structural {
            self.inside_door_cache.retain(|(block_name, _), _| *block_name != name);
        }
        if let Some(square) = self.blocks.first_mut() {
            square.block = Some(block);
        }
        self.people = super::outdoor_people(&self.blocks, None, None, &library.references());
        self.town_map = None;
        self.rebuild_scene(library);
        let (models, flats) =
            self.blocks[0].block.as_ref().map_or((0, 0), |block| (block.models.len(), block.flats.len()));
        // The land, if drawn, comes after the flats.
        edit.first_flat = self.land_object.unwrap_or(self.scene.objects.len()) - flats;
        edit.first_model = edit.first_flat - models;
        edit.parts = parts;
        let data = &edit.cell.data;
        edit.selected.retain(|part| data.has_part(*part));
        self.cell_edit = Some(edit);
        // The scene was made while the cell was taken out: its land goes on now, after the flats.
        self.add_land(library);
        self.selected_object =
            self.selected_parts().last().and_then(|part| self.objects_of_parts(&[*part]).first().copied());
        self.last_pointer_position = None;
        self.refresh_inside(library);
    }

    /// The parts selected.
    pub(super) fn selected_parts(&self) -> Vec<RmbPart> {
        self.cell_edit.as_ref().map(|edit| edit.selected.clone()).unwrap_or_default()
    }

    /// The part scene object `object` belongs to, if it is part of the edited cell.
    fn part_of_object(&self, object: usize) -> Option<RmbPart> {
        let edit = self.cell_edit.as_ref()?;
        if object >= edit.first_flat {
            edit.parts.flats.get(object - edit.first_flat).copied()
        } else if object >= edit.first_model {
            edit.parts.models.get(object - edit.first_model).copied()
        } else {
            None
        }
    }

    /// The scene objects of `parts`.
    pub(super) fn objects_of_parts(&self, parts: &[RmbPart]) -> Vec<usize> {
        let Some(edit) = self.cell_edit.as_ref() else { return Vec::new() };
        let models =
            edit.parts.models.iter().enumerate().map(|(index, part)| (edit.first_model + index, part));
        let flats = edit.parts.flats.iter().enumerate().map(|(index, part)| (edit.first_flat + index, part));
        models.chain(flats).filter(|(_, part)| parts.contains(part)).map(|(object, _)| object).collect()
    }

    /// Changes the cell with `change`, as one undo step, and shows it so.
    /// `change` returns the parts to select afterwards (or `None` to keep the
    /// selection), or why it cannot be done. With `redraw_map`, the town map
    /// is drawn again.
    fn change_cell(
        &mut self,
        library: &mut Arena2Library,
        redraw_map: bool,
        change: impl FnOnce(&mut RmbData) -> Result<Option<Vec<RmbPart>>, String>,
    ) {
        if !self.can_edit_cell() {
            return;
        }
        let Some(edit) = self.cell_edit.as_mut() else { return };
        let before = edit.cell.data.clone();
        match change(&mut edit.cell.data) {
            Ok(selection) => {
                if let Some(selection) = selection {
                    edit.selected = selection;
                }
                if edit.cell.data == before {
                    return;
                }
                if redraw_map {
                    edit.cell.data.automap = edit.cell.data.town_map(library);
                }
                edit.push_undo(before);
                edit.status.clear();
                self.refresh_cell(library, true);
            }
            Err(message) => {
                edit.cell.data = before;
                edit.status = message;
            }
        }
    }

    fn undo_cell(&mut self, library: &mut Arena2Library) {
        let Some(edit) = self.cell_edit.as_mut() else { return };
        let Some(previous) = edit.undo.pop() else {
            edit.status = "Nothing to undo".to_string();
            return;
        };
        edit.redo.push(std::mem::replace(&mut edit.cell.data, previous));
        edit.status = "Undo".to_string();
        self.refresh_cell(library, true);
    }

    fn redo_cell(&mut self, library: &mut Arena2Library) {
        let Some(edit) = self.cell_edit.as_mut() else { return };
        let Some(next) = edit.redo.pop() else {
            edit.status = "Nothing to redo".to_string();
            return;
        };
        edit.undo.push(std::mem::replace(&mut edit.cell.data, next));
        edit.status = "Redo".to_string();
        self.refresh_cell(library, true);
    }

    /// Where the parts turn round: one building's middle, one model's own
    /// point, or the middle of several parts.
    fn turn_pivot(&self, parts: &[RmbPart], library: &mut Arena2Library) -> Vec3 {
        let Some(edit) = self.cell_edit.as_ref() else { return Vec3::ZERO };
        let data = &edit.cell.data;
        if let [RmbPart::Building(_)] = parts {
            // The middle of its outside models.
            let objects = self.objects_of_parts(parts);
            let (mut minimum, mut maximum) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
            for object in objects.iter().filter_map(|&object| self.scene.objects.get(object)) {
                let SceneObjectKind::Model { model_id, .. } = object.kind else { continue };
                let Some(mesh) = library.model(model_id) else { continue };
                for corner in crate::scene::box_corners(mesh.bounds_min, mesh.bounds_max) {
                    let corner = object.model_matrix().transform_point3(corner);
                    minimum = minimum.min(corner);
                    maximum = maximum.max(corner);
                }
            }
            if minimum.x <= maximum.x {
                let middle = (minimum + maximum) / 2.0;
                return Vec3::new(middle.x, 0.0, middle.z);
            }
        }
        let points: Vec<Vec3> = parts.iter().filter_map(|&part| data.part_position(part)).collect();
        match points.len() {
            0 => Vec3::ZERO,
            count => points.iter().sum::<Vec3>() / count as f32,
        }
    }

    /// Turns the selected parts by `degrees` round the vertical.
    fn turn_selection(&mut self, degrees: f32, library: &mut Arena2Library) {
        let parts = self.selected_parts();
        if parts.is_empty() {
            return;
        }
        let pivot = self.turn_pivot(&parts, library);
        self.change_cell(library, true, |data| {
            for &part in &parts {
                data.turn_part(part, degrees, pivot);
            }
            Ok(None)
        });
    }

    /// Takes the selected parts out of the cell.
    fn delete_selection(&mut self, library: &mut Arena2Library) {
        let parts = self.selected_parts();
        if parts.is_empty() || !self.can_edit_cell() {
            return;
        }
        let buildings: Vec<usize> = parts
            .iter()
            .filter_map(|part| match part {
                RmbPart::Building(index) => Some(*index),
                _ => None,
            })
            .collect();
        self.forget_inside_buildings(&buildings);
        self.change_cell(library, true, |data| {
            data.remove_parts(&parts);
            Ok(Some(Vec::new()))
        });
        if let Some(edit) = self.cell_edit.as_mut() {
            edit.status = format!("Deleted {}", describe_count(parts.len()));
        }
        self.selected_object = None;
    }

    /// Copies the selected parts, a little to the east, and selects the copies.
    fn duplicate_selection(&mut self, library: &mut Arena2Library) {
        let parts = self.selected_parts();
        if parts.is_empty() {
            return;
        }
        self.change_cell(library, true, |data| {
            let copies = parts
                .iter()
                .filter(|part| !matches!(part, RmbPart::Tree(_)))
                .map(|&part| data.duplicate_part(part, COPY_OFFSET))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(Some(copies))
        });
    }

    /// Handles the keys of a project outdoor cell: undo and redo, turning,
    /// deleting and copying the selection, and Escape.
    pub(super) fn handle_cell_shortcuts(&mut self, context: &egui::Context, library: &mut Arena2Library) {
        use egui::{Key, KeyboardShortcut, Modifiers};
        if self.cell_edit.is_none() {
            return;
        }
        let shortcut = |modifiers, key| {
            context.input_mut(|input| input.consume_shortcut(&KeyboardShortcut::new(modifiers, key)))
        };
        // The Land tool undoes the land (see `shape_land`).
        let shaping =
            self.cell_edit.as_ref().is_some_and(|edit| edit.tool == CellTool::Land && edit.land.is_some());
        if !shaping {
            if shortcut(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z) || shortcut(Modifiers::COMMAND, Key::Y)
            {
                self.redo_cell(library);
            }
            if shortcut(Modifiers::COMMAND, Key::Z) {
                self.undo_cell(library);
            }
        }
        if shortcut(Modifiers::COMMAND, Key::D) {
            self.duplicate_selection(library);
        }
        if context.wants_keyboard_input() {
            return;
        }
        if shortcut(Modifiers::NONE, Key::Delete) {
            self.delete_selection(library);
        }
        if shortcut(Modifiers::NONE, Key::Escape) {
            if let Some(edit) = self.cell_edit.as_mut() {
                match edit.palette.armed.is_some() {
                    true => edit.palette.armed = None,
                    false => edit.selected.clear(),
                }
            }
            self.selected_object = None;
        }
        // R (Shift+R the other way), and Q and E, turn the selection or what is
        // being placed by a quarter turn. Q and E are left to the camera while
        // the right mouse button is held (flying).
        let flying = context.input(|input| input.pointer.secondary_down());
        let mut turns = vec![(Modifiers::SHIFT, Key::R, -90.0), (Modifiers::NONE, Key::R, 90.0)];
        if !flying {
            turns.extend([(Modifiers::NONE, Key::Q, -90.0), (Modifiers::NONE, Key::E, 90.0)]);
        }
        for (modifiers, key, degrees) in turns {
            if shortcut(modifiers, key) {
                let placing = self.cell_edit.as_ref().is_some_and(|edit| edit.palette.armed.is_some());
                match placing {
                    true => {
                        if let Some(edit) = self.cell_edit.as_mut() {
                            edit.palette.rotate_armed(degrees);
                        }
                    }
                    false => self.turn_selection(degrees, library),
                }
            }
        }
    }

    /// The point of the ground under `pointer`, in the cell's coordinates:
    /// on its land, or else at height 0.
    fn ground_point(&self, projection: &ViewportProjection, pointer: egui::Pos2) -> Option<Vec3> {
        let ray = self.camera.ray_through(projection.screen_to_ndc(pointer), aspect_ratio(projection.rect));
        if let Some(point) = self.land_grid().and_then(|land| land.ray_hit(&ray)) {
            return Some(point);
        }
        let distance = intersect_horizontal_plane(&ray, 0.0)?;
        Some(ray.point_at(distance))
    }

    /// Turns the land brush on while the Land tool is chosen.
    pub(super) fn sync_cell_land_tool(&mut self) {
        let Some(edit) = self.cell_edit.as_mut() else { return };
        let on = edit.tool == CellTool::Land;
        if let Some(land) = edit.land.as_mut() {
            land.shaping = on;
        }
    }

    /// The point of whatever is under `pointer` (or else of the ground), to place things on.
    fn surface_point(
        &self,
        projection: &ViewportProjection,
        pointer: egui::Pos2,
        library: &mut Arena2Library,
    ) -> Option<Vec3> {
        let ray = self.camera.ray_through(projection.screen_to_ndc(pointer), aspect_ratio(projection.rect));
        let options = PickOptions {
            ignore_back_faces: self.view_options.settlements.cull_back_faces,
            include_models: true,
            include_flats: false,
            include_lights: false,
            camera_right: self.camera.right(),
        };
        match pick_object(&self.scene, library, &ray, &options) {
            Some(hit) => Some(ray.point_at(hit.distance)),
            None => self.ground_point(projection, pointer),
        }
    }

    /// Handles the pointer in the view for a project outdoor cell: selecting,
    /// dragging and placing parts, painting ground and trees, and buildings
    /// dropped from the project panel. Returns the ghosts of what would be
    /// placed with a click, and whether the click was used.
    pub(super) fn edit_cell_in_view(
        &mut self,
        ui: &egui::Ui,
        response: &egui::Response,
        projection: &ViewportProjection,
        resources: &mut EditorResources<'_>,
    ) -> (Vec<SceneObject>, bool) {
        let Some(edit) = self.cell_edit.as_ref() else { return (Vec::new(), false) };
        let tool = edit.tool;
        let armed = edit.palette.armed;
        let pointer = response.hover_pos().or_else(|| response.interact_pointer_pos());
        let library = &mut *resources.library;

        // A building dragged from the project panel's Interiors.
        let dragged_building = egui::DragAndDrop::payload::<DragPayload>(ui.ctx())
            .and_then(|payload| match payload.as_ref() {
                DragPayload::Daggerfall(OpenedItem::DaggerfallInterior(key)) => Some(key.clone()),
                _ => None,
            })
            .filter(|_| response.contains_pointer());
        let drop_point =
            dragged_building.as_ref().and(pointer).and_then(|pointer| self.ground_point(projection, pointer));
        if let Some(edit) = self.cell_edit.as_mut() {
            edit.drop_point = drop_point;
        }
        if let (Some(key), Some(point)) = (dragged_building, drop_point) {
            if ui.input(|input| input.pointer.any_released()) {
                egui::DragAndDrop::clear_payload(ui.ctx());
                let building = library
                    .rmb_data(&key.block)
                    .ok()
                    .and_then(|data| data.buildings.get(key.record).cloned())
                    .ok_or_else(|| format!("Could not read building {} of {}", key.record + 1, key.block));
                match building {
                    Ok(building) => {
                        let yaw = building.yaw_degrees();
                        self.change_cell(library, true, |data| {
                            let part = data.add_building_at(building, point, yaw)?;
                            Ok(Some(vec![part]))
                        });
                    }
                    Err(message) => {
                        if let Some(edit) = self.cell_edit.as_mut() {
                            edit.status = message;
                        }
                    }
                }
                return (Vec::new(), true);
            }
        }

        match tool {
            // The land is shaped in `shape_land`; one of Daggerfall's cells is only looked at.
            CellTool::Land => {
                let pressed =
                    response.is_pointer_button_down_on() && ui.input(|input| input.pointer.primary_pressed());
                if pressed && !self.is_editable_cell() {
                    self.can_edit_cell();
                }
                (Vec::new(), response.clicked())
            }
            CellTool::Ground | CellTool::Trees => {
                let tile = pointer
                    .and_then(|pointer| self.ground_point(projection, pointer))
                    .and_then(|point| tile_at(point.x, point.z));
                self.paint(ui, response, tile, tool, library);
                (Vec::new(), response.clicked() || response.secondary_clicked())
            }
            CellTool::Select => {
                // Placing from the asset palette.
                if let Some(armed) = armed {
                    let Some(point) =
                        pointer.and_then(|pointer| self.surface_point(projection, pointer, library))
                    else {
                        return (Vec::new(), false);
                    };
                    let objects =
                        armed.asset.create_objects(library, resources.prefabs, point, armed.yaw_degrees);
                    if response.clicked_by(egui::PointerButton::Primary) {
                        self.place(&objects, armed.asset, library);
                        return (Vec::new(), true);
                    }
                    return (objects, response.clicked());
                }
                self.drag_parts(ui, response, projection, library);
                (Vec::new(), false)
            }
        }
    }

    /// Adds `objects` (made from `asset` by the asset palette) to the cell, as one undo step.
    fn place(&mut self, objects: &[SceneObject], asset: PlaceableAsset, library: &mut Arena2Library) {
        if !self.can_edit_cell() {
            return;
        }
        let mut sizes = Vec::new();
        for object in objects {
            if let SceneObjectKind::Flat { texture, .. } = object.kind {
                sizes.push(library.billboard_world_size(texture).map_or(0.0, |size| size.y));
            }
        }
        let mut sizes = sizes.into_iter();
        let mut lights = 0;
        self.change_cell(library, true, |data| {
            let mut placed = Vec::new();
            for object in objects {
                match &object.kind {
                    SceneObjectKind::Model { model_id, .. } => {
                        placed.push(data.add_model(
                            *model_id,
                            object.position,
                            object.rotation_degrees,
                            object.scale,
                        )?);
                    }
                    SceneObjectKind::Flat { texture, data: flat } => {
                        // Flats stand on their point; the editor keeps their middle.
                        let height = sizes.next().unwrap_or(0.0) * object.billboard_scale().y;
                        let base = object.position - Vec3::new(0.0, height / 2.0, 0.0);
                        let faction = flat.faction_or_mobile_id;
                        placed.push(data.add_flat(*texture, base, faction, flat.flags as u8)?);
                    }
                    SceneObjectKind::Light { .. } => lights += 1,
                }
            }
            Ok(Some(placed))
        });
        if let Some(edit) = self.cell_edit.as_mut() {
            if lights > 0 {
                edit.status =
                    "Outdoor cells have no lights of their own: place a lamp (a flat of archive 210, \
                               which Daggerfall Unity lights at night) instead"
                        .to_string();
            } else if edit.status.is_empty() {
                edit.status = format!("Placed {}", asset.name());
            }
        }
        self.selected_object = None;
    }

    /// Selecting and dragging parts with the Select tool.
    fn drag_parts(
        &mut self,
        ui: &egui::Ui,
        response: &egui::Response,
        projection: &ViewportProjection,
        library: &mut Arena2Library,
    ) {
        let shift = ui.input(|input| input.modifiers.shift);
        let pointer = response.interact_pointer_pos().or_else(|| response.hover_pos());
        let ground = pointer.and_then(|pointer| self.ground_point(projection, pointer));
        let hovered_part = self.hovered_object.and_then(|object| self.part_of_object(object));

        if response.drag_started_by(egui::PointerButton::Primary) {
            if let (Some(part), Some(start)) = (hovered_part, ground) {
                if !self.can_edit_cell() {
                    return;
                }
                let Some(edit) = self.cell_edit.as_mut() else { return };
                if !edit.selected.contains(&part) {
                    match shift {
                        true => edit.selected.push(part),
                        false => edit.selected = vec![part],
                    }
                }
                edit.drag = Some(PartDrag {
                    before: edit.cell.data.clone(),
                    parts: edit.selected.clone(),
                    start,
                    offset: Vec3::ZERO,
                });
            }
        }
        if response.dragged_by(egui::PointerButton::Primary) {
            let Some(edit) = self.cell_edit.as_mut() else { return };
            let snap = edit.snap;
            if let (Some(drag), Some(ground)) = (edit.drag.as_mut(), ground) {
                let mut offset = ground - drag.start;
                offset.y = 0.0;
                if snap > 0.0 {
                    offset = (offset / snap).round() * snap;
                }
                if offset != drag.offset {
                    drag.offset = offset;
                    let mut data = drag.before.clone();
                    let moved: Vec<RmbPart> =
                        drag.parts.iter().map(|&part| data.move_part(part, offset)).collect();
                    edit.cell.data = data;
                    edit.selected = moved;
                    self.refresh_cell(library, false);
                }
            }
        }
        if response.drag_stopped() {
            let Some(edit) = self.cell_edit.as_mut() else { return };
            if let Some(drag) = edit.drag.take() {
                if drag.offset != Vec3::ZERO && edit.cell.data != drag.before {
                    edit.cell.data.automap = edit.cell.data.town_map(library);
                    edit.push_undo(drag.before);
                    edit.status = format!("Moved {}", describe_count(drag.parts.len()));
                    self.refresh_cell(library, true);
                }
            }
        }
        if response.clicked_by(egui::PointerButton::Primary) {
            let Some(edit) = self.cell_edit.as_mut() else { return };
            match (hovered_part, shift) {
                (Some(part), true) => match edit.selected.iter().position(|selected| *selected == part) {
                    Some(index) => {
                        edit.selected.remove(index);
                    }
                    None => edit.selected.push(part),
                },
                (Some(part), false) => edit.selected = vec![part],
                (None, false) => edit.selected.clear(),
                (None, true) => {}
            }
            let last = edit.selected.last().copied();
            self.selected_object = last.and_then(|part| self.objects_of_parts(&[part]).first().copied());
        }
    }

    /// Painting ground tiles or trees on `tile` with the pointer.
    fn paint(
        &mut self,
        ui: &egui::Ui,
        response: &egui::Response,
        tile: Option<usize>,
        tool: CellTool,
        library: &mut Arena2Library,
    ) {
        let Some(edit) = self.cell_edit.as_mut() else { return };
        // Right-clicking a tile takes its look (or its tree).
        if response.secondary_clicked() {
            if let Some(tile) = tile {
                match tool {
                    CellTool::Ground => {
                        if let Some(&ground) = edit.cell.data.ground.get(tile) {
                            edit.ground_brush = ground;
                        }
                    }
                    _ => {
                        let record = edit.cell.data.scenery.get(tile).copied().unwrap_or(-1);
                        edit.tree_brush = (record >= 1).then_some(record);
                    }
                }
            }
            return;
        }
        let painting = ui.input(|input| input.pointer.primary_down()) && response.contains_pointer();
        if painting && edit.stroke.is_none() && response.is_pointer_button_down_on() {
            if edit.read_only {
                // Refused once a press: the stroke never starts.
                if ui.input(|input| input.pointer.primary_pressed()) {
                    self.can_edit_cell();
                }
                return;
            }
            edit.stroke = Some(edit.cell.data.clone());
        }
        let mut changed = false;
        if let (Some(tile), true) = (tile, painting && edit.stroke.is_some()) {
            match tool {
                CellTool::Ground => {
                    if edit.cell.data.ground.get(tile) != Some(&edit.ground_brush) {
                        edit.cell.data.paint_ground(tile, edit.ground_brush);
                        changed = true;
                    }
                }
                _ => {
                    let wanted = edit.tree_brush.map_or(-1, |record| record.clamp(1, MAX_TREE_RECORD));
                    if edit.cell.data.scenery.get(tile) != Some(&wanted) {
                        edit.cell.data.set_tree(tile, edit.tree_brush);
                        changed = true;
                    }
                }
            }
        }
        let released = !ui.input(|input| input.pointer.primary_down());
        let finished = match released {
            true => edit.stroke.take(),
            false => None,
        };
        if let Some(before) = finished {
            if before != edit.cell.data {
                if tool == CellTool::Trees {
                    edit.cell.data.automap = edit.cell.data.town_map(library);
                }
                edit.push_undo(before);
                edit.status = match tool {
                    CellTool::Ground => "Painted the ground".to_string(),
                    _ => "Changed the trees".to_string(),
                };
                changed = true;
            }
        }
        if changed {
            self.refresh_cell(library, false);
        }
    }

    /// Draws the properties of a project outdoor cell: its name, the tools,
    /// what it holds and where it is used.
    pub(super) fn show_project_cell_properties(
        &mut self,
        ui: &mut egui::Ui,
        details: &ExteriorDetails<'_>,
        library: &mut Arena2Library,
        action: &mut Option<ExteriorOpen>,
    ) {
        let _ = action;
        let Some(edit) = self.cell_edit.as_mut() else { return };
        ui.strong("Your outdoor cell");
        egui::Grid::new("project_cell_grid").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
            ui.label("Name");
            let field = ui.add(egui::TextEdit::singleline(&mut edit.name_draft).desired_width(160.0));
            if field.lost_focus() && !edit.name_draft.trim().is_empty() {
                edit.cell.name = edit.name_draft.trim().to_string();
                edit.renamed = Some(edit.cell.name.clone());
            }
            ui.end_row();
            ui.label("Block name").on_hover_text(
                "What settlements and the game know it by: the name of the block file an export writes",
            );
            ui.label(edit.cell.block_name());
            ui.end_row();
            ui.label("Source");
            ui.label(match &edit.cell.based_on {
                Some(source) => format!("Copy of {source}"),
                None => "Made in the editor".to_string(),
            });
            ui.end_row();
            let data = &edit.cell.data;
            ui.label("Holds").on_hover_text(
                "The game counts a cell's loose models and loose flats in a byte, and has room for 32 buildings",
            );
            ui.label(format!(
                "{} of {MAX_BUILDINGS} buildings, {} of {MAX_RECORDS} loose models, {} of {MAX_RECORDS} loose flats, {} trees",
                data.buildings.len(),
                data.models.len(),
                data.flats.len(),
                data.scenery.iter().filter(|&&record| record >= 1).count()
            ));
            ui.end_row();
        });
        self.show_cell_tools(ui, library);

        ui.add_space(6.0);
        egui::Grid::new("project_cell_view_grid").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
            ui.label("Climate").on_hover_text(
                "The climate decides the ground, the trees and the buildings' textures, as the game draws \
                 them where the cell is used. Choose one to see the cell in it.",
            );
            self.show_climate_choice(ui, library);
            ui.end_row();
            ui.label("Season").on_hover_text(SEASON_HOVER);
            self.show_season_choice(ui, library);
            ui.end_row();
        });
        let buildings: Vec<u8> = self.buildings.iter().map(|building| building.data.building_type).collect();
        ui.add_space(6.0);
        super::show_buildings(ui, "project_cell_buildings", &buildings);
        self.show_town_map(ui);
        ui.add_space(6.0);
        ui.strong(format!("Used in ({})", details.project_cell_users.len()))
            .on_hover_text("Your settlements built with this cell");
        if details.project_cell_users.is_empty() {
            ui.label(
                egui::RichText::new(
                    "No settlement uses it yet: drag it from the project panel onto a square of one",
                )
                .weak(),
            );
        }
        for name in details.project_cell_users {
            ui.label(*name);
        }
    }

    /// Draws the cell editor's tools, with what the chosen one paints or
    /// plants, and the outcome of the last change. One of Daggerfall's own
    /// cells shows them too: using them offers to copy it.
    pub(super) fn show_cell_tools(&mut self, ui: &mut egui::Ui, library: &mut Arena2Library) {
        let Some(edit) = self.cell_edit.as_mut() else { return };
        if !edit.status.is_empty() {
            ui.colored_label(NOTE_COLOR, &edit.status);
        }

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            for (tool, label, hover) in [
                (CellTool::Select, "Select and place", "Select, move, turn and delete buildings, models and flats; place new ones from the asset palette"),
                (CellTool::Ground, "Ground", "Paint the ground's tiles"),
                (CellTool::Trees, "Trees", "Plant trees, rocks and bushes, one to a ground tile, or take them away"),
                (CellTool::Land, "Land", "Raise and lower the land under the cell with a brush; it goes with the cell into your settlements"),
            ] {
                if ui.selectable_label(edit.tool == tool, label).on_hover_text(hover).clicked() {
                    edit.tool = tool;
                    edit.palette.armed = None;
                }
            }
        });
        let climate = self.climate;
        let season = self.season;
        let mut land_button = None;
        match edit.tool {
            CellTool::Land => {
                ui.label(
                    egui::RichText::new(
                        "Hold the left button on the land to shape it with the brush (Shift swaps raising and \
                         lowering); [ and ] change its size, Ctrl+Z undoes.",
                    )
                    .weak(),
                );
                match edit.land.as_mut() {
                    Some(land) => land_button = land_tools(ui, land, false),
                    None => {
                        ui.colored_label(
                            NOTE_COLOR,
                            "This cell is Daggerfall's own: make a copy to shape its land",
                        );
                    }
                }
            }
            CellTool::Select => {
                ui.label(
                    egui::RichText::new(
                        "Click to select (Shift adds), drag to move, Q and E turn, Delete removes, Ctrl+D copies, \
                         Ctrl+Z undoes. Pick a model or flat in the asset palette below and click to place it. \
                         Drag a building from Settlements > Interiors in the project panel onto the cell to add it.",
                    )
                    .weak(),
                );
                ui.horizontal(|ui| {
                    ui.label("Snap moves to");
                    let label = SNAP_STEPS
                        .iter()
                        .find(|(step, _)| *step == edit.snap)
                        .map_or("Off", |(_, label)| label);
                    egui::ComboBox::from_id_salt("project_cell_snap").selected_text(label).show_ui(
                        ui,
                        |ui| {
                            for (step, label) in SNAP_STEPS {
                                ui.selectable_value(&mut edit.snap, step, label);
                            }
                        },
                    );
                });
            }
            CellTool::Ground => {
                ui.label(
                    egui::RichText::new(
                        "Click or drag on the ground to paint it; right-click a tile to take its look.",
                    )
                    .weak(),
                );
                let archive = climate.ground_archive_in(season);
                let records = library.texture_record_count(archive).min(usize::from(FIRST_BLEND_RECORD));
                ui.horizontal(|ui| {
                    ui.checkbox(&mut edit.ground_brush.rotated, "Turned")
                        .on_hover_text("Turned a quarter round anticlockwise");
                    ui.checkbox(&mut edit.ground_brush.flipped, "Flipped").on_hover_text("Turned half round");
                    let blend = edit.ground_brush.record >= FIRST_BLEND_RECORD;
                    if ui
                        .selectable_label(blend, "Land around")
                        .on_hover_text(
                            "Leaves the tile to the land around the settlement, as Daggerfall does round walled \
                             cities: the world's own ground shows there in the game",
                        )
                        .clicked()
                    {
                        edit.ground_brush.record = BLEND_RECORD;
                    }
                });
                let brush = edit.ground_brush.record;
                let chosen = picker(
                    ui,
                    "ground",
                    archive,
                    0..records as i32,
                    Some(i32::from(brush)),
                    &mut edit.picker_images,
                    library,
                );
                if let Some(record) = chosen {
                    edit.ground_brush.record = record as u8;
                }
            }
            CellTool::Trees => {
                ui.label(
                    egui::RichText::new(
                        "Click or drag on the ground to plant the tree chosen, one to a tile; right-click a tile to \
                         take its tree. The trees are the climate's, as the game draws them.",
                    )
                    .weak(),
                );
                if ui.selectable_label(edit.tree_brush.is_none(), "No tree (take trees away)").clicked() {
                    edit.tree_brush = None;
                }
                let archive = climate.nature_archive_in(season);
                let records = (library.texture_record_count(archive) as i32).min(MAX_TREE_RECORD + 1);
                let chosen = picker(
                    ui,
                    "trees",
                    archive,
                    1..records,
                    edit.tree_brush,
                    &mut edit.picker_images,
                    library,
                );
                if let Some(record) = chosen {
                    edit.tree_brush = Some(record);
                }
            }
        }
        if let Some(button) = land_button {
            self.press_land_button(button);
        }
    }

    /// Draws what can be changed of the selected parts, above their details.
    pub(super) fn show_selected_parts(&mut self, ui: &mut egui::Ui, library: &mut Arena2Library) {
        let parts = self.selected_parts();
        if parts.is_empty() {
            return;
        }
        let Some(edit) = self.cell_edit.as_ref() else { return };
        let data = edit.cell.data.clone();
        ui.strong(match parts.as_slice() {
            [RmbPart::Building(index)] => format!(
                "Building {} ({})",
                index + 1,
                data.buildings
                    .get(*index)
                    .map_or_else(String::new, |building| building_type_name(building.data.building_type))
            ),
            [RmbPart::Model(_)] => "Loose model".to_string(),
            [RmbPart::Flat(_)] => "Loose flat".to_string(),
            [RmbPart::Tree(_)] => "Tree".to_string(),
            _ => format!("{} selected", describe_count(parts.len())),
        });
        let mut turn = None;
        let mut delete = false;
        let mut duplicate = false;
        ui.horizontal(|ui| {
            if ui.button("⟲ Turn").on_hover_text("Turn a quarter round anticlockwise (Q)").clicked() {
                turn = Some(-90.0);
            }
            if ui.button("⟳ Turn").on_hover_text("Turn a quarter round clockwise (E)").clicked() {
                turn = Some(90.0);
            }
            if ui.button("Copy").on_hover_text("Ctrl+D").clicked() {
                duplicate = true;
            }
            if ui.button("Delete").on_hover_text("Delete").clicked() {
                delete = true;
            }
        });
        // Loose models (with flats) make a building, or join the one building selected.
        let buildings = parts.iter().filter(|part| matches!(part, RmbPart::Building(_))).count();
        let loose_models = parts.iter().any(|part| matches!(part, RmbPart::Model(_)));
        let mut make_building = false;
        let mut edit_inside = None;
        // One of Daggerfall's buildings is looked inside instead (below its details).
        let editable = self.is_editable_cell();
        ui.horizontal(|ui| {
            if buildings <= 1 && (loose_models || (buildings == 1 && parts.len() > 1)) {
                let (label, hint) = match buildings {
                    0 => (
                        "Make a building",
                        "Makes the selected loose models (and flats) one building, which can have an inside. \
                         Walking in is by the faces of its models drawn with a building door texture, so give \
                         it a Daggerfall model with a door",
                    ),
                    _ => ("Add to the building", "Makes the selected loose models and flats part of the building"),
                };
                make_building = ui.button(label).on_hover_text(hint).clicked();
            }
            if let ([RmbPart::Building(index)], true) = (parts.as_slice(), editable) {
                if ui
                    .button("Edit inside…")
                    .on_hover_text("Opens the building's inside in a window of its own (or double-click the building)")
                    .clicked()
                {
                    edit_inside = Some(*index);
                }
            }
        });
        if let [part] = parts.as_slice() {
            self.show_part_fields(ui, *part, &data, library);
        }
        if make_building {
            let mut made = None;
            self.change_cell(library, true, |data| {
                let building = data.make_building(&parts)?;
                made = Some(building);
                Ok(Some(vec![building]))
            });
            if let (Some(RmbPart::Building(index)), Some(edit)) = (made, self.cell_edit.as_mut()) {
                edit.status = match buildings {
                    0 => format!(
                        "Made building {} (a house). Choose its type here, and build its inside with Edit inside…",
                        index + 1
                    ),
                    _ => format!("Added to building {}", index + 1),
                };
            }
        }
        if let Some(index) = edit_inside {
            self.open_inside(index, library);
        }
        if let Some(degrees) = turn {
            self.turn_selection(degrees, library);
        }
        if duplicate {
            self.duplicate_selection(library);
        }
        if delete {
            self.delete_selection(library);
        }
        ui.separator();
    }

    /// Fields changing one selected part: where it is, its turn, and a building's type and quality.
    fn show_part_fields(
        &mut self,
        ui: &mut egui::Ui,
        part: RmbPart,
        data: &RmbData,
        library: &mut Arena2Library,
    ) {
        let Some(position) = data.part_position(part) else { return };
        let mut wanted = position;
        let mut yaw = match part {
            RmbPart::Building(index) => data.buildings.get(index).map(|building| building.yaw_degrees()),
            RmbPart::Model(index) => data
                .models
                .get(index)
                .map(|model| -(model.rotation.y as f32) / crate::arena2::NATIVE_ROTATION_UNITS_PER_DEGREE),
            _ => None,
        }
        .map(|yaw| yaw.rem_euclid(360.0));
        let old_yaw = yaw;
        let mut building = match part {
            RmbPart::Building(index) => data.buildings.get(index).map(|building| building.data),
            _ => None,
        };
        let old_building = building;
        let mut started = false;
        let mut stopped = false;
        let mut track = |response: egui::Response| {
            started |= response.drag_started() || response.gained_focus();
            stopped |= response.drag_stopped() || response.lost_focus();
        };
        egui::Grid::new("project_cell_part_grid").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
            if !matches!(part, RmbPart::Tree(_)) {
                ui.label("Place").on_hover_text("Metres from the cell's west and south edges");
                ui.horizontal(|ui| {
                    track(ui.add(egui::DragValue::new(&mut wanted.x).speed(0.1).prefix("x ").suffix(" m")));
                    track(ui.add(egui::DragValue::new(&mut wanted.z).speed(0.1).prefix("y ").suffix(" m")));
                });
                ui.end_row();
                ui.label("Height").on_hover_text("Metres above the ground");
                track(ui.add(egui::DragValue::new(&mut wanted.y).speed(0.05).suffix(" m")));
                ui.end_row();
            }
            if let Some(yaw) = yaw.as_mut() {
                ui.label("Turn");
                track(ui.add(egui::DragValue::new(yaw).speed(1.0).range(0.0..=359.9).suffix("°")));
                ui.end_row();
            }
            if let Some(building) = building.as_mut() {
                ui.label("Type").on_hover_text(
                    "What the building is. In a settlement, shops, taverns, temples, guild halls and other \
                     named buildings take their name, faction and quality from the settlement's list",
                );
                egui::ComboBox::from_id_salt("project_cell_building_type")
                    .selected_text(building_type_name(building.building_type))
                    .show_ui(ui, |ui| {
                        for building_type in BUILDING_TYPES {
                            ui.selectable_value(
                                &mut building.building_type,
                                building_type,
                                building_type_name(building_type),
                            );
                        }
                    });
                ui.end_row();
                ui.label("Quality")
                    .on_hover_text("How good the building is (1 to 20): a shop's wares and prices");
                track(ui.add(egui::Slider::new(&mut building.quality, 1..=20)));
                ui.end_row();
            }
        });
        let moved = wanted != position;
        let turned = yaw != old_yaw;
        let retyped = building != old_building;
        if (moved || turned || retyped) && !self.can_edit_cell() {
            return;
        }
        if started && self.is_editable_cell() {
            if let Some(edit) = self.cell_edit.as_mut() {
                edit.property_edit.get_or_insert_with(|| edit.cell.data.clone());
            }
        }
        if moved || turned || retyped {
            // A building turns round its middle, a model round its own point.
            let pivot = self.turn_pivot(&[part], library);
            let Some(edit) = self.cell_edit.as_mut() else { return };
            let before = edit.property_edit.clone().unwrap_or_else(|| edit.cell.data.clone());
            if moved {
                edit.cell.data.move_part(part, wanted - position);
            }
            if let (true, Some(new), Some(old)) = (turned, yaw, old_yaw) {
                edit.cell.data.turn_part(part, new - old, pivot);
            }
            if let (Some(new), RmbPart::Building(index)) = (building, part) {
                if let Some(record) = edit.cell.data.buildings.get_mut(index) {
                    record.data = new;
                }
            }
            // A type change is one step; dragged values are one step when the drag ends.
            if edit.property_edit.is_none() {
                edit.cell.data.automap = edit.cell.data.town_map(library);
                edit.push_undo(before);
                self.refresh_cell(library, true);
            } else {
                self.refresh_cell(library, false);
            }
        }
        if stopped {
            let Some(edit) = self.cell_edit.as_mut() else { return };
            if let Some(before) = edit.property_edit.take() {
                if before != edit.cell.data {
                    edit.cell.data.automap = edit.cell.data.town_map(library);
                    edit.push_undo(before);
                    self.refresh_cell(library, true);
                }
            }
        }
    }

    /// Whether the view shows an outdoor cell in the cell editor: one of the
    /// project's, or one of Daggerfall's read-only.
    pub(super) fn is_project_cell(&self) -> bool {
        self.cell_edit.is_some()
    }

    /// Whether the view shows a project outdoor cell, which can be changed.
    pub(super) fn is_editable_cell(&self) -> bool {
        self.cell_edit.as_ref().is_some_and(|edit| !edit.read_only)
    }

    /// The status bar text for an outdoor cell in the cell editor.
    pub(super) fn project_cell_status(&self) -> String {
        let Some(edit) = self.cell_edit.as_ref() else { return String::new() };
        if edit.read_only {
            return format!(
                "{}: Daggerfall's own outdoor cell, read-only; changing it offers to make a copy. Drawn in the {} \
                 climate, in {}.",
                edit.block_name,
                self.climate.name.to_lowercase(),
                self.season.name().to_lowercase()
            );
        }
        let hint = match edit.tool {
            CellTool::Select if edit.palette.armed.is_some() => {
                "Click to place, R or Q and E to turn it, Escape to stop placing"
            }
            CellTool::Select => {
                "Click to select, drag to move, Q/E to turn, Delete to remove, Ctrl+D to copy, Ctrl+Z to undo"
            }
            CellTool::Ground => "Click or drag to paint the ground; right-click a tile to take its look",
            CellTool::Trees => "Click or drag to plant trees; right-click a tile to take its tree",
            CellTool::Land => "Hold the left button to shape the land; Shift swaps raising and lowering, [ and ] size the brush",
        };
        format!("{}: your outdoor cell. {hint}", edit.cell.name)
    }

    /// Where a building dragged from the project panel would land, for drawing a marker there.
    pub(super) fn building_drop_point(&self) -> Option<Vec3> {
        self.cell_edit.as_ref()?.drop_point
    }
}

/// "1 part" or "N parts".
fn describe_count(count: usize) -> String {
    match count {
        1 => "1 part".to_string(),
        count => format!("{count} parts"),
    }
}

/// Draws the images of `records` of texture `archive` as a grid of tiles,
/// `chosen` outlined. Returns the record clicked, if one was.
fn picker(
    ui: &mut egui::Ui,
    id: &str,
    archive: u16,
    records: std::ops::Range<i32>,
    chosen: Option<i32>,
    images: &mut HashMap<TextureKey, Option<KeptTexture>>,
    library: &mut Arena2Library,
) -> Option<i32> {
    let mut clicked = None;
    egui::ScrollArea::vertical().id_salt(("project_cell_picker", id)).max_height(220.0).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            for record in records {
                let Ok(record_u8) = u8::try_from(record) else { continue };
                let key = TextureKey::new(archive, record_u8);
                let image = images.entry(key).or_insert_with(|| {
                    library.texture_image(key).map(|image| {
                        let color_image = egui::ColorImage::from_rgba_unmultiplied(
                            [image.width as usize, image.height as usize],
                            &image.pixels,
                        );
                        KeptTexture::new(ui.ctx().load_texture(
                            key.to_string(),
                            color_image,
                            egui::TextureOptions::NEAREST,
                        ))
                    })
                });
                let (rect, response) =
                    ui.allocate_exact_size(egui::vec2(PICKER_TILE, PICKER_TILE), egui::Sense::click());
                if let Some(image) = image {
                    let [width, height] = image.size();
                    let scale = (PICKER_TILE / width.max(height).max(1) as f32).min(4.0);
                    let size = egui::vec2(width as f32 * scale, height as f32 * scale);
                    let image_rect = egui::Rect::from_center_size(rect.center(), size);
                    ui.painter().image(
                        image.id(),
                        image_rect,
                        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                        egui::Color32::WHITE,
                    );
                } else {
                    ui.painter().text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        record.to_string(),
                        egui::FontId::proportional(11.0),
                        ui.visuals().weak_text_color(),
                    );
                }
                let selected = chosen == Some(record);
                let stroke = match (selected, response.hovered()) {
                    (true, _) => egui::Stroke::new(2.0_f32, ui.visuals().selection.stroke.color),
                    (false, true) => egui::Stroke::new(1.0_f32, ui.visuals().widgets.hovered.fg_stroke.color),
                    _ => egui::Stroke::NONE,
                };
                ui.painter().rect_stroke(rect, 2.0, stroke);
                if response.on_hover_text(format!("Record {record} of archive {archive}")).clicked() {
                    clicked = Some(record);
                }
            }
        });
    });
    clicked
}

impl ExteriorView {
    /// Clears the selection of a project outdoor cell's parts.
    pub(super) fn clear_cell_selection(&mut self) {
        if let Some(edit) = self.cell_edit.as_mut() {
            edit.selected.clear();
        }
    }

    /// Whether clicks select (and double-clicks open) things: always, but
    /// for a project outdoor cell being painted.
    pub(super) fn cell_selects(&self) -> bool {
        self.cell_edit.as_ref().is_none_or(|edit| edit.tool == CellTool::Select)
    }
}

#[cfg(test)]
mod tests {
    //! These read a real Daggerfall installation (see the settlement view's tests).

    use super::super::tests::open_library;
    use super::*;

    #[test]
    fn shows_daggerfall_cells_read_only_and_records_tries_to_change_them() {
        let Some(mut library) = open_library() else { return };
        let (mut view, problems) = ExteriorView::cell("TVRNAL01.RMB", &mut library);
        assert!(problems.is_empty(), "{problems:?}");
        assert!(view.is_project_cell() && !view.is_editable_cell());
        assert!(view.edited_cell().is_none(), "one of Daggerfall's cells is not stored in the project");
        assert_eq!(view.square_cell(0), Some("TVRNAL01.RMB"));
        let data =
            |view: &ExteriorView| view.cell_edit.as_ref().expect("in the cell editor").cell.data.clone();
        let before = data(&view);
        assert!(!before.buildings.is_empty());
        let objects = view.scene.objects.len();

        // A change is refused where it starts, and the try recorded once.
        view.change_cell(&mut library, true, |data| {
            data.buildings.clear();
            Ok(None)
        });
        assert_eq!(data(&view), before);
        assert!(view.take_blocked_edit());
        assert!(!view.take_blocked_edit());

        // One made around the editor is put back, and recorded too.
        view.cell_edit.as_mut().expect("in the cell editor").cell.data.buildings.clear();
        view.refresh_cell(&mut library, true);
        assert!(view.scene.objects.len() < objects);
        view.keep_read_only_cell(&mut library);
        assert_eq!(data(&view), before);
        assert_eq!(view.scene.objects.len(), objects);
        assert!(view.take_blocked_edit());
    }
}
