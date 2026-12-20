//! Editing the inside of a building of a project's outdoor cell, in a window
//! of its own (double-click the building, or **Edit inside…** in its
//! properties). The inside is drawn as Daggerfall Unity lays it out (see
//! [`crate::building_inside`]), and changed as the cell is: every change is a
//! step of the cell's own undo history (Ctrl+Z and Ctrl+Y work in either window).
//!
//! * Clicking a model, door, flat or person selects it (Shift adds), dragging
//!   moves what is selected across, Q and E (or R) turn it a quarter round,
//!   Z and X raise and lower it (by the snap step, or 0.1 m; with Shift by a
//!   storey), Delete removes it and Ctrl+D copies it; its place, height and
//!   turn, a marker's use and a person's gender and faction are changed in
//!   the properties. The asset palette along the bottom (the **Interior
//!   Models** tab first) places models, flats, markers and people with a
//!   click; Z and X raise and lower what is being placed too.
//! * The outliner on the left lists the parts, and a right-click on one (there
//!   or in the view) opens the menu a dungeon cell's objects have: rename,
//!   duplicate, delete, select all within, object lists, prefabs and Combine
//!   Objects (see [`objects`]). A placed prefab's parts stay together.
//! * A piece being placed, or one piece being dragged, snaps as in the
//!   dungeon editor (see [`crate::connectors`]): onto the open edge of a piece
//!   nearby, an inside door into a doorway. A model with an exit (faces drawn
//!   with a door texture) brought near a door into the building that no exit
//!   stands at yet snaps to stand its exit just inside that door, facing it,
//!   as Daggerfall's own insides have them (see
//!   [`crate::building_inside::exit_placement`]). Furniture does not snap,
//!   and holding Alt places or moves without snapping.
//! * The ways in and out are drawn as the game uses them: each door into the
//!   building (green, from its outside model) where it stands in the inside's
//!   space, with a line by the enter marker nearest to it to the exit walking
//!   in by it lands the player in front of; and each exit (orange: faces of
//!   the inside's models drawn with door textures). The outside can be drawn
//!   faded round the inside, to line the
//!   two up. The properties list them, and what stops the building from being
//!   entered or left.
//! * **Start from another inside** puts a copy of the inside of any of
//!   Daggerfall's buildings, or another of the project's, in place of this one.

mod objects;

use std::collections::HashMap;
use std::sync::Arc;

use eframe::egui;
use glam::{Mat4, Vec2, Vec3};

use super::super::{ExteriorView, NOTE_COLOR};
use super::describe_count;
use crate::app::interior_view::{faction_label, InteriorKey};
use crate::app::room_editor::asset_palette::{AssetPalette, PlaceableAsset, PREFAB_COLOR, PREFAB_MARK};
use crate::app::room_editor::{default_object_name, draw_prefab_boxes, ObjectMenuText};
use crate::app::view_options::ViewOptions;
use crate::app::viewport_tools::{
    aspect_ratio, handle_camera_input, paint_scene, size_in_pixels, EditorResources, ViewportProjection,
};
use crate::arena2::{
    building_type_name, Arena2Library, DoorKind, GameReferences, RmbData, Season, PROP_OBJECT_TYPE,
};
use crate::building_inside::{
    entrance_face, exit_placement, flat_record, flat_record_mut, has_part, inside_scene, is_prop_model,
    model_exits, move_part, part_position, part_yaw, remove_parts, set_part_yaw, turn_part, DoorFace,
    InsidePart, FEMALE_FLAG, MAX_INSIDE_RECORDS,
};
use crate::buildings::{
    arrival_exit, interior_exits, interior_marker_name, interior_marker_use, landing_markers, outside_doors,
    InteriorExit, OutsideDoor, ENTER_MARKER_RECORD, INTERIOR_DOOR_MODELS, REST_MARKER_RECORD,
};
use crate::camera::OrbitCamera;
use crate::connectors::{DoorSlots, OpenFace};
use crate::exterior::ClimateTextures;
use crate::picking::{intersect_horizontal_plane, pick_object, PickOptions, Ray};
use crate::render::{EntranceBox, EntranceKind, FrameRequest, ViewportTarget};
use crate::scene::{PrefabMember, Scene, SceneObject, SceneObjectKind, MARKER_TEXTURE_ARCHIVE};

/// Size of the window, in points.
const WINDOW_SIZE: [f32; 2] = [1380.0, 800.0];
/// How far a copy is put from what it copies, in world units (east).
const COPY_OFFSET: Vec3 = Vec3::new(1.0, 0.0, 0.0);
/// Snap steps offered for moving, in world units, with their labels.
const SNAP_STEPS: [(f32, &str); 5] = [
    (0.0, "Off"),
    (0.1, "0.1 m (4 units)"),
    (0.4, "0.4 m (16 units)"),
    (0.8, "0.8 m (32 units)"),
    (1.6, "1.6 m (64 units)"),
];
/// The markers an inside can hold, by record of archive 199, in the order offered.
const INSIDE_MARKERS: [u8; 7] = [8, 4, 11, 18, 19, 21, 22];
/// Most of Daggerfall's insides, and of the project's, listed at once under **Start from another inside**.
const LISTED_INSIDES: usize = 40;
/// Colours of the labels of the ways in and out, as their boxes are drawn.
const ENTRANCE_COLOR: egui::Color32 = egui::Color32::from_rgb(110, 230, 120);
const EXIT_COLOR: egui::Color32 = egui::Color32::from_rgb(255, 170, 70);
/// Colour of the problems that stop a building from being entered or left.
const PROBLEM_COLOR: egui::Color32 = egui::Color32::from_rgb(255, 140, 120);
/// Colour of the edge, doorway or door into the building what is placed or moved snaps to.
const SNAP_COLOR: egui::Color32 = egui::Color32::from_rgb(90, 255, 140);
/// How near (metres) the point under the pointer must come to the middle of
/// a door into the building for a model's exit to snap just inside it.
const EXIT_SNAP_REACH: f32 = 3.0;
/// How near (metres) an exit must stand to a door into the building to take
/// it: no other exit snaps there.
const EXIT_TAKEN_DISTANCE: f32 = 0.5;
/// How far Z and X raise and lower without a snap step, and with Shift, in
/// metres: 4 native units, and 128 (about a storey of Daggerfall's insides).
const RAISE_STEP: f32 = 0.1;
const STOREY: f32 = 3.2;

/// A way in or out of the inside, as drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InsideBox {
    /// A door into the building, by its place in [`InsideEdit::entrances`].
    Entrance(usize),
    /// An exit, by its place in [`InsideEdit::exits`].
    Exit(usize),
}

/// A building of one of the project's outdoor cells that has an inside, to copy it from.
pub struct OwnInside {
    pub key: InteriorKey,
    /// Its cell's name, and its place there.
    pub label: String,
    pub building_type: u8,
}

/// The inside of one building of the project outdoor cell being edited, and
/// what its window needs.
pub(in crate::app::exterior_view) struct InsideEdit {
    /// The building, by its place in the cell's list.
    pub(super) building: usize,
    /// Its inside laid out, and what each object comes from.
    scene: Scene,
    parts: Vec<InsidePart>,
    /// The building's outside, in the inside's space, drawn faded.
    outside: Scene,
    /// The ways back outdoors.
    exits: Vec<InteriorExit>,
    /// The doors into the building, each in the space of its model, which is
    /// the inside's when the player walks in by it.
    entrances: Vec<OutsideDoor>,
    /// For each entrance, where walking in by it lands the player.
    arrivals: Vec<Arrival>,
    /// For each exit, the entrance leaving by it puts the player outside of.
    exit_doors: Vec<Option<usize>>,
    /// Each entrance's face, to snap exits inside it (`None` if which way it
    /// looks cannot be told), in the order of `entrances`.
    entrance_faces: Vec<Option<DoorFace>>,
    /// Each model's open faces and exits, worked out once, for snapping.
    open_faces: HashMap<u32, Arc<[OpenFace]>>,
    model_exits: HashMap<u32, Arc<[DoorFace]>>,
    /// What the piece being placed or dragged snaps to, outlined.
    snapped: Option<InsideSnap>,
    /// How far what is being placed is raised above the point under the pointer (Z and X).
    placing_lift: f32,
    /// How many enter and rest markers it has.
    landing_markers: usize,
    camera: OrbitCamera,
    /// How it is drawn: the program's options, as they were when it was last drawn.
    view_options: ViewOptions,
    target: ViewportTarget,
    /// The selected parts, the main one last; placed prefabs are selected whole.
    selected: Vec<InsidePart>,
    /// The part clicked last without Shift in the outliner, where Shift+click selects from.
    selection_anchor: Option<InsidePart>,
    /// The outliner's rows drawn this frame (rows under a closed heading are not).
    outliner_shown: Vec<usize>,
    /// A row clicked in the outliner this frame and the keys held, handled once every row is drawn.
    outliner_click: Option<(usize, egui::Modifiers)>,
    /// Set when the selection changed outside the outliner, which then scrolls to it.
    scroll_to_selection: bool,
    /// The object the view's right-click menu is open for.
    context_object: Option<usize>,
    /// What is typed in the open right-click menu.
    menu_text: ObjectMenuText,
    /// The name typed for an object list in its right-click menu.
    folder_rename: String,
    /// Whether the name typed in the open menu has its undo step yet.
    rename_recorded: bool,
    /// The object under the pointer, the point of it there, and else the way in or out there.
    hovered: Option<usize>,
    hovered_point: Option<Vec3>,
    hovered_box: Option<InsideBox>,
    /// A way in or out clicked in the properties' lists, highlighted.
    selected_box: Option<InsideBox>,
    last_pointer_position: Option<egui::Pos2>,
    drag: Option<InsideDrag>,
    palette: AssetPalette,
    /// How far moves snap, in world units (0 for no snapping).
    snap: f32,
    /// Whether it was empty when it was opened.
    opened_empty: bool,
    /// The cell before the property being dragged in the properties panel changed.
    property_edit: Option<RmbData>,
    /// What is typed to find one of Daggerfall's insides to start from.
    copy_search: String,
    /// What the last change did, or why it could not be done.
    status: String,
    /// Set when the camera has been pointed at the inside.
    framed: bool,
    /// Set when the window is to close (asked to, or the building is gone).
    closed: bool,
}

/// Where walking in by one of the building's doors lands the player, as
/// Daggerfall Unity works it out (`PlayerEnterExit.TransitionInterior`).
#[derive(Debug, Clone, Copy, Default)]
struct Arrival {
    /// The enter (or rest) marker nearest to the door, an object of the scene.
    marker: Option<usize>,
    /// The exit nearest to that marker, which the player lands in front of
    /// (on the marker itself without exits).
    exit: Option<usize>,
}

/// Parts of the inside being dragged across.
struct InsideDrag {
    /// The cell when the drag began.
    before: RmbData,
    parts: Vec<InsidePart>,
    /// The point the drag began at; the parts move across at its height.
    start: Vec3,
    /// How far they have been moved.
    offset: Vec3,
    /// When one part is dragged, its object in the scene and the object as
    /// the drag began, which snaps as it is moved.
    single: Option<(usize, SceneObject)>,
    /// The turn snapping gave the part dragged, and what it snapped to.
    yaw: Option<f32>,
    snapped: Option<InsideSnap>,
}

/// Where a piece being placed or dragged snaps to.
#[derive(Debug, Clone, Copy, PartialEq)]
struct InsideSnap {
    /// Where its origin goes, and its turn (the editor's degrees) when snapping turns it.
    position: Vec3,
    yaw: Option<f32>,
    /// The edge, doorway or door into the building it snaps to, to outline.
    face: OpenFace,
    /// The entrance it stands its exit just inside, when it snaps to one.
    entrance: Option<usize>,
}

impl InsideSnap {
    /// What snapping does, for the status line: for example "its exit snaps just inside entrance 1".
    fn describe(&self) -> String {
        match self.entrance {
            Some(entrance) => format!("its exit snaps just inside entrance {}", entrance + 1),
            None => "it snaps to the piece outlined".to_string(),
        }
    }

    /// What snapping did, after a change: for example ", its exit just inside entrance 1".
    fn done(&self) -> String {
        match self.entrance {
            Some(entrance) => format!(", its exit just inside entrance {}", entrance + 1),
            None => ", snapped to the piece next to it".to_string(),
        }
    }
}

/// The face of the door `door` into the building, which looks `facing`, as
/// an [`OpenFace`] to outline.
fn entrance_outline(door: &OutsideDoor, facing: Vec3) -> OpenFace {
    let size = door.maximum - door.minimum;
    let across = Vec3::new(facing.z, 0.0, -facing.x);
    let width = size.x * across.x.abs() + size.z * across.z.abs();
    OpenFace {
        center: door.center(),
        normal: facing,
        axes: [across, Vec3::Y],
        half_size: Vec2::new(width, size.y) * 0.5,
        is_plug: false,
    }
}

impl InsideEdit {
    fn new(building: usize) -> Self {
        let mut palette = AssetPalette::default();
        palette.show_interior_models();
        Self {
            building,
            scene: Scene::default(),
            parts: Vec::new(),
            outside: Scene::default(),
            exits: Vec::new(),
            entrances: Vec::new(),
            arrivals: Vec::new(),
            exit_doors: Vec::new(),
            entrance_faces: Vec::new(),
            open_faces: HashMap::new(),
            model_exits: HashMap::new(),
            snapped: None,
            placing_lift: 0.0,
            landing_markers: 0,
            camera: OrbitCamera::default(),
            view_options: ViewOptions::default(),
            target: ViewportTarget::default(),
            selected: Vec::new(),
            selection_anchor: None,
            outliner_shown: Vec::new(),
            outliner_click: None,
            scroll_to_selection: false,
            context_object: None,
            menu_text: ObjectMenuText::default(),
            folder_rename: String::new(),
            rename_recorded: false,
            hovered: None,
            hovered_point: None,
            hovered_box: None,
            selected_box: None,
            last_pointer_position: None,
            drag: None,
            palette,
            snap: 0.0,
            opened_empty: false,
            property_edit: None,
            copy_search: String::new(),
            status: String::new(),
            framed: false,
            closed: false,
        }
    }

    /// The scene objects of the selected parts, the main one last.
    fn selected_objects(&self) -> Vec<usize> {
        if self.selected.is_empty() {
            return Vec::new();
        }
        let objects: HashMap<InsidePart, usize> =
            self.parts.iter().enumerate().map(|(object, part)| (*part, object)).collect();
        self.selected.iter().filter_map(|part| objects.get(part).copied()).collect()
    }

    /// Points the camera at the inside, or at the outside while the inside is empty.
    fn frame(&mut self, library: &mut Arena2Library) {
        let bounds = self.scene.bounds(library).or_else(|| self.outside.bounds(library));
        if let Some((minimum, maximum)) = bounds {
            self.camera.frame_bounds(minimum, maximum);
            self.framed = true;
        }
    }

    /// Whether the building's outside is drawn faded round the inside: as
    /// chosen, or else round one that was opened empty, to build it in.
    fn shows_outside(&self, options: &ViewOptions) -> bool {
        options.show_outside.unwrap_or(self.opened_empty)
    }

    /// The ray through `pointer`.
    fn ray(&self, projection: &ViewportProjection, pointer: egui::Pos2) -> Ray {
        self.camera.ray_through(projection.screen_to_ndc(pointer), aspect_ratio(projection.rect))
    }

    /// The object under `pointer` and the point of it there, or else the way in or out under it.
    fn under_pointer(
        &self,
        projection: &ViewportProjection,
        pointer: egui::Pos2,
        library: &mut Arena2Library,
    ) -> (Option<usize>, Option<Vec3>, Option<InsideBox>) {
        let ray = self.ray(projection, pointer);
        let settings = &self.view_options.insides;
        let options = PickOptions {
            ignore_back_faces: settings.cull_back_faces,
            include_models: settings.show_models,
            include_flats: settings.show_flats || settings.show_markers,
            include_lights: false,
            camera_right: self.camera.right(),
        };
        if let Some(hit) = pick_object(&self.scene, library, &ray, &options) {
            return (Some(hit.object_index), Some(ray.point_at(hit.distance)), None);
        }
        let boxes = self
            .exits
            .iter()
            .enumerate()
            .filter_map(|(index, exit)| Some((InsideBox::Exit(index), exit.hit_distance(&ray)?)))
            .chain(self.entrances.iter().enumerate().filter_map(|(index, door)| {
                Some((InsideBox::Entrance(index), entrance_box(door).hit_distance(&ray)?))
            }));
        let nearest = boxes.min_by(|a, b| a.1.total_cmp(&b.1)).map(|(found, _)| found);
        (None, None, nearest)
    }

    /// The point of whatever model is under `pointer` (or else of the floor at
    /// height 0), to place things on.
    fn surface_point(
        &self,
        projection: &ViewportProjection,
        pointer: egui::Pos2,
        library: &mut Arena2Library,
    ) -> Option<Vec3> {
        let ray = self.ray(projection, pointer);
        let options = PickOptions {
            ignore_back_faces: self.view_options.insides.cull_back_faces,
            include_models: true,
            include_flats: false,
            include_lights: false,
            camera_right: self.camera.right(),
        };
        match pick_object(&self.scene, library, &ray, &options) {
            Some(hit) => Some(ray.point_at(hit.distance)),
            None => intersect_horizontal_plane(&ray, 0.0).map(|distance| ray.point_at(distance)),
        }
    }

    /// What way in or out `found` is called.
    fn box_name(&self, found: InsideBox) -> String {
        match found {
            InsideBox::Entrance(index) => format!("Entrance {}", index + 1),
            InsideBox::Exit(index) => format!("Exit {}", index + 1),
        }
    }

    /// Where `moving` (a model being placed, or the one being dragged) snaps
    /// to, among the objects of the scene for which `fixed` is true. A model
    /// with an exit stands it just inside the door into the building nearest
    /// to `near` (the point under the pointer, or held), within
    /// [`EXIT_SNAP_REACH`], that no exit stands at yet; otherwise a piece
    /// snaps onto the open edge of one nearby, a door into a doorway, as in the
    /// dungeon editor. Furniture neither snaps nor is snapped to.
    fn find_snap(
        &mut self,
        moving: &SceneObject,
        near: Vec3,
        fixed: impl Fn(usize) -> bool,
        door_slots: &DoorSlots,
        library: &mut Arena2Library,
    ) -> Option<InsideSnap> {
        let SceneObjectKind::Model { model_id, .. } = moving.kind else { return None };
        if is_prop_model(model_id) {
            return None;
        }
        // The game never lets the player out by an inside door, door textures or not.
        let exits = self
            .model_exits
            .entry(model_id)
            .or_insert_with(|| match library.model(model_id) {
                Some(mesh) if !INTERIOR_DOOR_MODELS.contains(&model_id) => model_exits(&mesh).into(),
                _ => Vec::new().into(),
            })
            .clone();
        let entrance = (!exits.is_empty())
            .then(|| {
                self.entrances
                    .iter()
                    .zip(&self.entrance_faces)
                    .enumerate()
                    .filter_map(|(index, (door, face))| Some((index, door, (*face)?)))
                    .filter(|(_, door, _)| {
                        !self.exits.iter().any(|exit| {
                            fixed(exit.object) && exit.center().distance(door.center()) < EXIT_TAKEN_DISTANCE
                        })
                    })
                    .map(|(index, door, face)| (index, door, face, near.distance(face.center)))
                    .filter(|(.., distance)| *distance <= EXIT_SNAP_REACH)
                    .min_by(|a, b| a.3.total_cmp(&b.3))
            })
            .flatten();
        if let Some((index, door, face, _)) = entrance {
            // Of the model's exits, the one that moves it least.
            let placements = exits.iter().map(|exit| exit_placement(exit, &face));
            if let Some((position, yaw)) = placements
                .min_by(|a, b| a.0.distance(moving.position).total_cmp(&b.0.distance(moving.position)))
            {
                return Some(InsideSnap {
                    position,
                    yaw: Some(yaw),
                    face: entrance_outline(door, face.facing),
                    entrance: Some(index),
                });
            }
        }
        let objects = &self.scene.objects;
        let is_furniture = |index: usize| matches!(objects[index].kind, SceneObjectKind::Model { model_id, .. } if is_prop_model(model_id));
        let snap = crate::connectors::find_snap(
            moving,
            objects,
            |index| fixed(index) && !is_furniture(index),
            door_slots,
            library,
            &mut self.open_faces,
        )?;
        let yaw = snap.rotation.map(|rotation| {
            let mut turned = moving.clone();
            turned.set_rotation(rotation);
            turned.rotation_degrees.y
        });
        Some(InsideSnap { position: snap.position, yaw, face: snap.face, entrance: None })
    }
}

/// The box of the door `door` into a building, in the inside's space.
fn entrance_box(door: &OutsideDoor) -> InteriorExit {
    InteriorExit { object: 0, minimum: door.minimum, maximum: door.maximum, matrix: Mat4::IDENTITY }
}

/// The lowest point of model `model_id`'s mesh, which props are stored by.
fn bottom_of(library: &mut Arena2Library) -> impl FnMut(u32) -> f32 + '_ {
    move |model_id| library.model(model_id).map_or(0.0, |mesh| mesh.bounds_min.y)
}

/// What `part` is, for its heading: for example "Prop: model 41005" or "Enter marker".
fn part_label(data: &RmbData, building: usize, part: InsidePart) -> String {
    let Some(inside) = data.buildings.get(building).map(|record| &record.interior) else {
        return String::new();
    };
    match part {
        InsidePart::Model(index) => match inside.models.get(index) {
            Some(model) if model.object_type == PROP_OBJECT_TYPE => format!("Prop: model {}", model.model_id),
            Some(model) => format!("Model {}", model.model_id),
            None => String::new(),
        },
        InsidePart::Door(index) => inside.doors.get(index).map_or_else(String::new, |door| {
            format!("Inside door (model {})", 9000 + u32::from(door.model_index % 5))
        }),
        InsidePart::Flat(index) => match inside.flats.get(index) {
            Some(flat) if flat.texture.archive == MARKER_TEXTURE_ARCHIVE => {
                interior_marker_name(flat.texture.record).to_string()
            }
            Some(flat) => format!("Flat {}", flat.texture),
            None => String::new(),
        },
        InsidePart::Person(index) => {
            inside.people.get(index).map_or_else(String::new, |person| format!("Person {}", person.texture))
        }
    }
}

impl ExteriorView {
    /// The inside being edited, if its window is open.
    fn inside(&self) -> Option<&InsideEdit> {
        self.cell_edit.as_ref()?.inside.as_deref()
    }

    fn inside_mut(&mut self) -> Option<&mut InsideEdit> {
        self.cell_edit.as_mut()?.inside.as_deref_mut()
    }

    /// Opens the inside of building `building` of the project outdoor cell
    /// shown in the inside editor's window (in place of another building's).
    pub(in crate::app::exterior_view) fn open_inside(
        &mut self,
        building: usize,
        library: &mut Arena2Library,
    ) {
        let Some(edit) = self.cell_edit.as_mut() else { return };
        let Some(record) = edit.cell.data.buildings.get(building) else { return };
        let empty = record.interior.models.is_empty();
        let inside = edit.inside.get_or_insert_with(|| Box::new(InsideEdit::new(building)));
        if inside.building != building || inside.closed {
            inside.building = building;
            inside.selected.clear();
            inside.selection_anchor = None;
            inside.context_object = None;
            inside.selected_box = None;
            inside.framed = false;
            inside.status.clear();
        }
        inside.closed = false;
        if !inside.framed {
            inside.opened_empty = empty;
        }
        self.refresh_inside(library);
        if let Some(inside) = self.inside_mut() {
            if !inside.framed {
                inside.frame(library);
            }
        }
    }

    /// Lays the inside edited out again from the cell (after a change), with
    /// its ways in and out. Closes its window if the building is gone.
    pub(super) fn refresh_inside(&mut self, library: &mut Arena2Library) {
        let block = self.blocks.first().and_then(|square| square.block.as_ref());
        let Some(edit) = self.cell_edit.as_mut() else { return };
        let Some(inside) = edit.inside.as_deref_mut() else { return };
        let Some(record) = edit.cell.data.buildings.get(inside.building) else {
            inside.closed = true;
            return;
        };
        let (scene, parts) = inside_scene(&record.interior, library);
        inside.exits = interior_exits(&scene, library);
        inside.entrances = match block.filter(|block| inside.building < block.buildings.len()) {
            Some(block) => outside_doors(block, inside.building, library)
                .into_iter()
                .filter(|door| door.kind == DoorKind::Building)
                .collect(),
            None => Vec::new(),
        };
        inside.entrance_faces = match block {
            Some(block) => inside.entrances.iter().map(|door| entrance_face(block, door, library)).collect(),
            None => Vec::new(),
        };
        inside.outside = match block {
            Some(block) => crate::building_inside::outside_in_inside_space(block, inside.building, library),
            None => Scene::default(),
        };
        // Walking in, the game finds the enter (or rest) marker nearest the
        // door, and lands the player in front of the exit nearest to it.
        let landings: Vec<usize> = (0..scene.objects.len())
            .filter(|&object| {
                scene.objects[object].is_marker_record(ENTER_MARKER_RECORD)
                    || scene.objects[object].is_marker_record(REST_MARKER_RECORD)
            })
            .collect();
        let nearest = |to: Vec3, among: &mut dyn Iterator<Item = (usize, Vec3)>| {
            among
                .min_by(|a, b| a.1.distance_squared(to).total_cmp(&b.1.distance_squared(to)))
                .map(|(found, _)| found)
        };
        let markers = landing_markers(&record.interior.to_interior());
        inside.arrivals = inside
            .entrances
            .iter()
            .map(|door| Arrival {
                marker: nearest(
                    door.center(),
                    &mut landings.iter().map(|&object| (object, scene.objects[object].position)),
                ),
                exit: match markers.is_empty() {
                    true => None,
                    false => arrival_exit(door.center(), &markers, &inside.exits),
                },
            })
            .collect();
        inside.exit_doors = inside
            .exits
            .iter()
            .map(|exit| {
                nearest(
                    exit.center(),
                    &mut inside.entrances.iter().enumerate().map(|(index, door)| (index, door.center())),
                )
            })
            .collect();
        inside.landing_markers = landings.len();
        inside.scene = scene;
        inside.parts = parts;
        let interior = &record.interior;
        let mut selected = std::mem::take(&mut inside.selected);
        selected.retain(|part| has_part(interior, *part));
        inside.select(selected);
        let box_count = |found: &InsideBox| match found {
            InsideBox::Entrance(index) => *index < inside.entrances.len(),
            InsideBox::Exit(index) => *index < inside.exits.len(),
        };
        if !inside.selected_box.as_ref().is_some_and(box_count) {
            inside.selected_box = None;
        }
        inside.hovered = None;
        inside.hovered_box = None;
        inside.last_pointer_position = None;
    }

    /// Changes the inside edited with `change` (given the cell and the
    /// building's place in it), as one undo step of the cell. `change` returns
    /// the parts to select afterwards (or `None` to keep the selection), or why
    /// it cannot be done.
    fn change_inside(
        &mut self,
        library: &mut Arena2Library,
        change: impl FnOnce(&mut RmbData, usize) -> Result<Option<Vec<InsidePart>>, String>,
    ) -> bool {
        let Some(edit) = self.cell_edit.as_mut() else { return false };
        let Some(building) = edit.inside.as_ref().map(|inside| inside.building) else { return false };
        let before = edit.cell.data.clone();
        let result = change(&mut edit.cell.data, building);
        let changed = result.is_ok() && edit.cell.data != before;
        if result.is_err() {
            edit.cell.data = before.clone();
        }
        if changed {
            edit.push_undo(before);
        }
        let Some(inside) = edit.inside.as_deref_mut() else { return false };
        match result {
            Ok(selection) => {
                if let Some(selection) = selection {
                    inside.selected = selection;
                }
                if changed {
                    inside.status.clear();
                }
            }
            Err(message) => inside.status = message,
        }
        if changed {
            self.refresh_cell(library, true);
        }
        changed
    }

    /// Shows what the cell's last change did (an undo, say) in the inside's window too.
    fn show_cell_status_inside(&mut self) {
        let status = self.cell_edit.as_ref().map(|edit| edit.status.clone()).unwrap_or_default();
        self.set_inside_status(status);
    }

    /// Sets the status line of the inside's window.
    fn set_inside_status(&mut self, status: String) {
        if let Some(inside) = self.inside_mut() {
            inside.status = status;
        }
    }

    /// Where the selected parts turn round: one part's own point, or the middle of several.
    fn inside_pivot(&self, parts: &[InsidePart], library: &mut Arena2Library) -> Vec3 {
        let (Some(edit), Some(inside)) = (self.cell_edit.as_ref(), self.inside()) else { return Vec3::ZERO };
        let Some(record) = edit.cell.data.buildings.get(inside.building) else { return Vec3::ZERO };
        let mut bottom = bottom_of(library);
        let points: Vec<Vec3> =
            parts.iter().filter_map(|&part| part_position(&record.interior, part, &mut bottom)).collect();
        match points.len() {
            0 => Vec3::ZERO,
            count => points.iter().sum::<Vec3>() / count as f32,
        }
    }

    /// Turns the selected parts of the inside by `degrees` round the vertical.
    fn turn_inside_selection(&mut self, degrees: f32, library: &mut Arena2Library) {
        let parts = self.inside().map(|inside| inside.selected.clone()).unwrap_or_default();
        if parts.is_empty() {
            return;
        }
        let pivot = self.inside_pivot(&parts, library);
        let mut bottoms: Vec<(u32, f32)> = Vec::new();
        if let Some(record) = self
            .cell_edit
            .as_ref()
            .and_then(|edit| edit.cell.data.buildings.get(self.inside().map_or(0, |inside| inside.building)))
        {
            for model in &record.interior.models {
                if !bottoms.iter().any(|(id, _)| *id == model.model_id) {
                    bottoms.push((
                        model.model_id,
                        library.model(model.model_id).map_or(0.0, |mesh| mesh.bounds_min.y),
                    ));
                }
            }
        }
        let mut bottom =
            |model_id: u32| bottoms.iter().find(|(id, _)| *id == model_id).map_or(0.0, |(_, bottom)| *bottom);
        self.change_inside(library, |data, building| {
            let inside = &mut data.buildings[building].interior;
            for &part in &parts {
                turn_part(inside, part, degrees, pivot, &mut bottom);
            }
            Ok(None)
        });
    }

    /// Raises the selected parts of the inside by `rise` metres (lowers them when it is below 0).
    fn raise_inside_selection(&mut self, rise: f32, library: &mut Arena2Library) {
        let parts = self.inside().map(|inside| inside.selected.clone()).unwrap_or_default();
        if parts.is_empty() {
            self.set_inside_status("Select what to raise or lower first (Z and X)".to_string());
            return;
        }
        if self.change_inside(library, |data, building| {
            for &part in &parts {
                move_part(&mut data.buildings[building].interior, part, Vec3::Y * rise);
            }
            Ok(None)
        }) {
            let raised = if rise > 0.0 { "Raised" } else { "Lowered" };
            self.set_inside_status(format!(
                "{raised} {} by {:.2} m",
                describe_count(parts.len()),
                rise.abs()
            ));
        }
    }

    /// How far Z and X raise and lower: the snap step, or [`RAISE_STEP`] without one.
    fn raise_step(&self) -> f32 {
        match self.inside().map_or(0.0, |inside| inside.snap) {
            step if step > 0.0 => step,
            _ => RAISE_STEP,
        }
    }

    /// Takes the selected parts out of the inside.
    fn delete_inside_selection(&mut self, library: &mut Arena2Library) {
        let parts = self.inside().map(|inside| inside.selected.clone()).unwrap_or_default();
        if parts.is_empty() {
            return;
        }
        if self.change_inside(library, |data, building| {
            remove_parts(&mut data.buildings[building].interior, &parts);
            Ok(Some(Vec::new()))
        }) {
            self.set_inside_status(format!("Deleted {}", describe_count(parts.len())));
        }
    }

    /// Copies the selected parts, a little to the east, and selects the copies.
    fn duplicate_inside_selection(&mut self, library: &mut Arena2Library) {
        let parts = self.inside().map(|inside| inside.selected.clone()).unwrap_or_default();
        if parts.is_empty() {
            return;
        }
        if self.change_inside(library, |data, building| {
            data.duplicate_inside_parts(building, &parts, COPY_OFFSET).map(Some)
        }) {
            self.set_inside_status(format!("Copied {}", describe_count(parts.len())));
        }
    }

    /// Adds `objects` (made from `asset` by the asset palette, and `snapped`
    /// into place) to the inside, as one undo step.
    fn place_inside(
        &mut self,
        objects: &[SceneObject],
        asset: PlaceableAsset,
        snapped: Option<InsideSnap>,
        library: &mut Arena2Library,
    ) {
        // What each object needs from the game data: a model's lowest point, a flat's height.
        let sizes: Vec<f32> = objects
            .iter()
            .map(|object| match object.kind {
                SceneObjectKind::Model { model_id, .. } => {
                    library.model(model_id).map_or(0.0, |mesh| mesh.bounds_min.y)
                }
                SceneObjectKind::Flat { texture, .. } => {
                    library.billboard_world_size(texture).map_or(0.0, |size| size.y)
                        * object.billboard_scale().y
                }
                SceneObjectKind::Light { .. } => 0.0,
            })
            .collect();
        if objects.iter().all(|object| matches!(object.kind, SceneObjectKind::Light { .. })) {
            self.set_inside_status(
                "Insides have no lights of their own: place a lamp or candle (a flat of archive 210), which \
                 Daggerfall Unity lights"
                    .to_string(),
            );
            return;
        }
        let placed = self.change_inside(library, |data, building| {
            let mut placed = Vec::new();
            let instance =
                data.buildings.get(building).map_or(1, |record| record.interior.new_prefab_instance());
            for (object, size) in objects.iter().zip(sizes) {
                let part = match &object.kind {
                    SceneObjectKind::Model { model_id, .. } => data.add_inside_model(
                        building,
                        *model_id,
                        object.position,
                        object.rotation_degrees.y,
                        size,
                    )?,
                    SceneObjectKind::Flat { texture, .. } => {
                        // Flats stand on their point; the editor keeps their middle.
                        let base = object.position - Vec3::Y * (size / 2.0);
                        data.add_inside_flat(building, *texture, base)?
                    }
                    SceneObjectKind::Light { .. } => continue,
                };
                placed.push(part);
                let interior = &mut data.buildings[building].interior;
                // A person of a prefab keeps the gender and faction they had.
                if let (SceneObjectKind::Flat { data: kept, .. }, InsidePart::Person(_)) =
                    (&object.kind, part)
                {
                    if let Some(person) = flat_record_mut(interior, part) {
                        person.faction_id = kept.faction_or_mobile_id;
                        person.flags |= kept.flags as u8 & FEMALE_FLAG;
                    }
                }
                // Its parts stay together, called as they were in it.
                if let Some(member) = &object.prefab {
                    interior.change_note(part, |note| {
                        note.prefab = Some(PrefabMember { instance, name: member.name.clone() });
                        note.name = (object.name != default_object_name(object)).then(|| object.name.clone());
                    });
                }
            }
            Ok(Some(placed))
        });
        if placed {
            let what = match asset {
                PlaceableAsset::Prefab { .. } => format!(
                    "the prefab {} ({})",
                    objects[0].prefab.as_ref().map_or("", |member| member.name.as_str()),
                    describe_count(self.inside().map_or(0, |inside| inside.selected.len()))
                ),
                PlaceableAsset::Model { model_id } if INTERIOR_DOOR_MODELS.contains(&model_id) => {
                    "an inside door, which the game opens and closes".to_string()
                }
                PlaceableAsset::Flat { texture } if crate::building_inside::is_person_texture(texture) => {
                    "a person: choose their gender and faction in the properties".to_string()
                }
                asset => asset.name(),
            };
            let snapped = snapped.map(|snap| snap.done()).unwrap_or_default();
            self.set_inside_status(format!("Placed {what}{snapped}"));
        }
    }

    /// Puts a copy of the inside of the building `key` (Daggerfall's, or one
    /// of the project's), called `label`, in place of the one edited.
    fn copy_inside(&mut self, key: &InteriorKey, label: &str, library: &mut Arena2Library) {
        let copied = library
            .rmb_data(&key.block)
            .ok()
            .and_then(|data| data.buildings.get(key.record).map(|building| building.interior.clone()))
            .ok_or_else(|| format!("Could not read {label}"));
        match copied {
            Ok(copied) => {
                if self.change_inside(library, |data, building| {
                    data.set_inside(building, copied)?;
                    Ok(Some(Vec::new()))
                }) {
                    self.set_inside_status(format!(
                        "Copied the inside of {label} (Ctrl+Z puts this one's back)"
                    ));
                    if let Some(inside) = self.inside_mut() {
                        inside.framed = false;
                        inside.frame(library);
                    }
                }
            }
            Err(message) => self.set_inside_status(message),
        }
    }

    /// Handles the keys of the inside's window: undo and redo (the cell's),
    /// turning, deleting and copying the selection, Home and Escape.
    fn handle_inside_shortcuts(&mut self, context: &egui::Context, library: &mut Arena2Library) {
        use egui::{Key, KeyboardShortcut, Modifiers};
        let shortcut = |modifiers, key| {
            context.input_mut(|input| input.consume_shortcut(&KeyboardShortcut::new(modifiers, key)))
        };
        if shortcut(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z) || shortcut(Modifiers::COMMAND, Key::Y) {
            self.redo_cell(library);
            self.show_cell_status_inside();
        }
        if shortcut(Modifiers::COMMAND, Key::Z) {
            self.undo_cell(library);
            self.show_cell_status_inside();
        }
        if shortcut(Modifiers::COMMAND, Key::D) {
            self.duplicate_inside_selection(library);
        }
        if context.wants_keyboard_input() {
            return;
        }
        if shortcut(Modifiers::NONE, Key::Delete) {
            self.delete_inside_selection(library);
        }
        if shortcut(Modifiers::NONE, Key::Home) {
            if let Some(inside) = self.inside_mut() {
                inside.frame(library);
            }
        }
        if shortcut(Modifiers::NONE, Key::Escape) {
            if let Some(inside) = self.inside_mut() {
                match inside.palette.armed.is_some() {
                    true => inside.palette.armed = None,
                    false => {
                        inside.selected.clear();
                        inside.selected_box = None;
                    }
                }
            }
        }
        // R (Shift+R the other way), and Q and E, turn the selection or what is
        // being placed by a quarter turn; Q and E fly the camera while the right
        // mouse button is held.
        let flying = context.input(|input| input.pointer.secondary_down());
        let mut turns = vec![(Modifiers::SHIFT, Key::R, -90.0), (Modifiers::NONE, Key::R, 90.0)];
        if !flying {
            turns.extend([(Modifiers::NONE, Key::Q, -90.0), (Modifiers::NONE, Key::E, 90.0)]);
        }
        for (modifiers, key, degrees) in turns {
            if shortcut(modifiers, key) {
                match self.inside_mut() {
                    Some(inside) if inside.palette.armed.is_some() => inside.palette.rotate_armed(degrees),
                    Some(_) => self.turn_inside_selection(degrees, library),
                    None => {}
                }
            }
        }
        // Z raises and X lowers the selection, or what is being placed: by the
        // snap step, with Shift by a storey. (Shift first: the plain keys match it too.)
        let step = self.raise_step();
        let heights = [
            (Modifiers::SHIFT, Key::Z, STOREY),
            (Modifiers::SHIFT, Key::X, -STOREY),
            (Modifiers::NONE, Key::Z, step),
            (Modifiers::NONE, Key::X, -step),
        ];
        for (modifiers, key, rise) in heights {
            if shortcut(modifiers, key) {
                match self.inside_mut() {
                    Some(inside) if inside.palette.armed.is_some() => {
                        inside.placing_lift += rise;
                        let lift = inside.placing_lift;
                        inside.status = match lift {
                            _ if lift.abs() < 1e-4 => "Placing on what is under the pointer".to_string(),
                            _ if lift > 0.0 => format!("Placing {lift:.2} m above what is under the pointer"),
                            _ => format!("Placing {:.2} m below what is under the pointer", -lift),
                        };
                    }
                    Some(_) => self.raise_inside_selection(rise, library),
                    None => {}
                }
            }
        }
    }

    /// Draws the window of the inside edited, if one is open: its view, its
    /// properties and the asset palette. `interiors` are Daggerfall's
    /// buildings with insides, and `own` the project's, to start from.
    pub fn show_inside_window(
        &mut self,
        context: &egui::Context,
        resources: &mut EditorResources<'_>,
        interiors: &[(InteriorKey, u8)],
        own: &[OwnInside],
    ) {
        let Some(edit) = self.cell_edit.as_mut() else { return };
        let Some(inside) = edit.inside.as_mut() else { return };
        if inside.closed {
            if let Some(render_state) = resources.render_state {
                inside.target.release(render_state);
            }
            edit.inside = None;
            return;
        }
        let title = self.inside_title();
        let references = resources.library.references();
        let builder = egui::ViewportBuilder::default()
            .with_title(format!("{title} - {}", crate::app::APPLICATION_NAME))
            .with_inner_size(WINDOW_SIZE);
        let mut close = false;
        context.show_viewport_immediate(
            egui::ViewportId::from_hash_of("building_inside_editor"),
            builder,
            |window, _class| {
                self.handle_inside_shortcuts(window, resources.library);
                let status = self.inside_status();
                egui::TopBottomPanel::bottom("inside_editor_status").show(window, |ui| ui.label(status));
                if let Some(inside) = self.inside_mut() {
                    inside.palette.show(window, egui::Id::new("building_inside_editor"), resources);
                }
                self.show_inside_outliner(window, resources);
                egui::SidePanel::right("inside_editor_properties").resizable(true).default_width(330.0).show(
                    window,
                    |ui| {
                        ui.heading(&title);
                        ui.separator();
                        let options = &mut *resources.view_options;
                        let insides = (interiors, own);
                        self.show_inside_properties(ui, resources.library, &references, insides, options);
                    },
                );
                egui::CentralPanel::default()
                    .frame(egui::Frame::none())
                    .show(window, |ui| self.show_inside_viewport(ui, resources));
                if window.input(|input| input.viewport().close_requested()) {
                    close = true;
                }
            },
        );
        if close {
            if let Some(inside) = self.inside_mut() {
                inside.closed = true;
            }
        }
    }

    /// The title of the inside's window, for example "Inside building 3 (Tavern) of Market square".
    fn inside_title(&self) -> String {
        let Some(edit) = self.cell_edit.as_ref() else { return String::new() };
        let Some(inside) = edit.inside.as_ref() else { return String::new() };
        let kind = edit
            .cell
            .data
            .buildings
            .get(inside.building)
            .map_or_else(String::new, |record| building_type_name(record.data.building_type));
        format!("Inside building {} ({kind}) of {}", inside.building + 1, edit.cell.name)
    }

    /// The status bar text of the inside's window.
    fn inside_status(&self) -> String {
        let Some(inside) = self.inside() else { return String::new() };
        let hovered = inside.hovered.and_then(|object| inside.scene.objects.get(object));
        if let Some(drag) = inside.drag.as_ref() {
            let snapped = drag.snapped.map(|snap| format!(": {}", snap.describe())).unwrap_or_default();
            let alt = match drag.single {
                Some(_) => "; hold Alt not to snap",
                None => "",
            };
            return format!(
                "{}. Moving {}{snapped}{alt}",
                self.inside_title(),
                describe_count(drag.parts.len())
            );
        }
        let hint = match (inside.palette.armed.is_some(), hovered, inside.hovered_box) {
            (true, ..) => {
                let snapped = inside.snapped.map(|snap| format!("Here {}. ", snap.describe())).unwrap_or_default();
                format!(
                    "{snapped}Click to place, R or Q and E to turn it, Z and X to raise or lower it, Alt not to \
                     snap, Escape to stop placing"
                )
            }
            (false, Some(object), _) => format!("{} - click to select it, drag to move it", object.name),
            (false, None, Some(found)) => match found {
                InsideBox::Entrance(_) => format!(
                    "{}: the door into the building, where it stands inside (its outside model's door)",
                    inside.box_name(found)
                ),
                InsideBox::Exit(_) => {
                    format!(
                        "{}: a way back outdoors (faces drawn with a door texture)",
                        inside.box_name(found)
                    )
                }
            },
            (false, None, None) => {
                "Click to select (Shift adds), drag to move (Alt: without snapping), Q and E turn, Z and X raise \
                 and lower, Delete removes, Ctrl+D copies, Ctrl+Z undoes, right-click for more; place things \
                 from the asset palette"
                    .to_string()
            }
        };
        format!("{}. {hint}", self.inside_title())
    }

    /// Draws the inside, and handles the pointer there: selecting, dragging and placing.
    fn show_inside_viewport(&mut self, ui: &mut egui::Ui, resources: &mut EditorResources<'_>) {
        let climate = self.climate;
        let rect = ui.available_rect_before_wrap();
        let response = ui.allocate_rect(rect, egui::Sense::click_and_drag());
        let (shift, alt) = ui.input(|input| (input.modifiers.shift, input.modifiers.alt));
        let catalog = resources.catalog;
        let door_slots = &catalog.door_slots;
        let Some(edit) = self.cell_edit.as_mut() else { return };
        let Some(inside) = edit.inside.as_deref_mut() else { return };
        inside.snapped = None;
        inside.view_options = *resources.view_options;
        if handle_camera_input(&mut inside.camera, ui, &response) {
            inside.last_pointer_position = None;
        }
        let projection = ViewportProjection::new(&inside.camera, rect);
        if !response.dragged() {
            let pointer = response.hover_pos();
            if pointer != inside.last_pointer_position {
                inside.last_pointer_position = pointer;
                (inside.hovered, inside.hovered_point, inside.hovered_box) = match pointer {
                    Some(pointer) => inside.under_pointer(&projection, pointer, resources.library),
                    None => (None, None, None),
                };
            }
        }

        // Placing from the asset palette.
        let mut ghosts = Vec::new();
        let mut place = None;
        if let Some(armed) = inside.palette.armed {
            let point = response
                .hover_pos()
                .and_then(|pointer| inside.surface_point(&projection, pointer, resources.library))
                .map(|point| point + Vec3::Y * inside.placing_lift);
            if let Some(point) = point {
                let mut objects = armed.asset.create_objects(
                    resources.library,
                    resources.prefabs,
                    point,
                    armed.yaw_degrees,
                );
                // One piece snaps, unless Alt is held.
                if let ([object], false) = (objects.as_mut_slice(), alt) {
                    if let Some(snap) =
                        inside.find_snap(object, point, |_| true, door_slots, resources.library)
                    {
                        object.position = snap.position;
                        if let Some(yaw) = snap.yaw {
                            object.rotation_degrees.y = yaw;
                        }
                        inside.snapped = Some(snap);
                    }
                }
                match response.clicked_by(egui::PointerButton::Primary) {
                    true => place = Some((objects, armed.asset, inside.snapped)),
                    false => ghosts = objects,
                }
            }
        } else {
            inside.placing_lift = 0.0;
        }

        // Selecting and dragging.
        let hovered_part = inside.hovered.and_then(|object| inside.parts.get(object).copied());
        let mut moved = false;
        let mut finished: Option<InsideDrag> = None;
        if inside.palette.armed.is_none() {
            if response.drag_started_by(egui::PointerButton::Primary) {
                if let (Some(part), Some(start)) = (hovered_part, inside.hovered_point) {
                    if !inside.selected.contains(&part) {
                        match shift {
                            true => inside.toggle(part),
                            false => inside.select(vec![part]),
                        }
                        inside.scroll_to_selection = true;
                    }
                    // One part dragged snaps as it moves.
                    let single = match inside.selected.as_slice() {
                        [only] => inside
                            .parts
                            .iter()
                            .position(|part| part == only)
                            .and_then(|object| Some((object, inside.scene.objects.get(object)?.clone()))),
                        _ => None,
                    };
                    inside.drag = Some(InsideDrag {
                        before: edit.cell.data.clone(),
                        parts: inside.selected.clone(),
                        start,
                        offset: Vec3::ZERO,
                        single,
                        yaw: None,
                        snapped: None,
                    });
                }
            }
            if response.dragged_by(egui::PointerButton::Primary) {
                let pointer = response.interact_pointer_pos();
                let snap = inside.snap;
                let ray = pointer.map(|pointer| inside.ray(&projection, pointer));
                if let Some((mut drag, ray)) = ray.and_then(|ray| Some((inside.drag.take()?, ray))) {
                    if let Some(distance) = intersect_horizontal_plane(&ray, drag.start.y) {
                        let mut offset = ray.point_at(distance) - drag.start;
                        offset.y = 0.0;
                        if snap > 0.0 {
                            offset = (offset / snap).round() * snap;
                        }
                        let held = drag.start + offset;
                        let mut yaw = None;
                        drag.snapped = None;
                        if let (Some((object, start_object)), false) = (drag.single.as_ref(), alt) {
                            let mut moving = start_object.clone();
                            moving.position += offset;
                            let found = inside.find_snap(
                                &moving,
                                held,
                                |other| other != *object,
                                door_slots,
                                resources.library,
                            );
                            if let Some(found) = found {
                                offset = found.position - start_object.position;
                                yaw = found.yaw;
                                drag.snapped = Some(found);
                            }
                        }
                        if offset != drag.offset || yaw != drag.yaw {
                            drag.offset = offset;
                            drag.yaw = yaw;
                            let mut data = drag.before.clone();
                            if let Some(record) = data.buildings.get_mut(inside.building) {
                                for &part in &drag.parts {
                                    move_part(&mut record.interior, part, offset);
                                }
                                if let (Some(yaw), [part]) = (yaw, drag.parts.as_slice()) {
                                    set_part_yaw(&mut record.interior, *part, yaw);
                                }
                            }
                            edit.cell.data = data;
                            moved = true;
                        }
                    }
                    inside.snapped = drag.snapped;
                    inside.drag = Some(drag);
                }
            }
            if response.drag_stopped() {
                finished = inside.drag.take();
            }
            if response.clicked_by(egui::PointerButton::Primary) {
                match (hovered_part, shift) {
                    (Some(part), true) => inside.toggle(part),
                    (Some(part), false) => inside.select(vec![part]),
                    (None, false) => inside.selected.clear(),
                    (None, true) => {}
                }
                inside.scroll_to_selection = true;
                inside.selection_anchor = hovered_part.or(inside.selection_anchor);
                inside.selected_box = match hovered_part {
                    Some(_) => None,
                    None => inside.hovered_box,
                };
            }
        }

        // Drawing.
        let selected_objects = inside.selected_objects();
        // A prefab under the pointer lights up whole.
        let hovered_prefab = inside.hovered_prefab();
        let highlighted =
            |found: InsideBox| Some(found) == inside.hovered_box || Some(found) == inside.selected_box;
        let boxes: Vec<EntranceBox> = inside
            .exits
            .iter()
            .enumerate()
            .map(|(index, exit)| EntranceBox {
                corners: exit.corners(),
                highlighted: highlighted(InsideBox::Exit(index)),
                kind: EntranceKind::Exit,
            })
            .chain(inside.entrances.iter().enumerate().map(|(index, door)| EntranceBox {
                corners: entrance_box(door).corners(),
                highlighted: highlighted(InsideBox::Entrance(index)),
                kind: EntranceKind::Entrance,
            }))
            .collect();
        let request = FrameRequest {
            scene: Some(&inside.scene),
            camera: &inside.camera,
            selected_object: selected_objects.last().copied(),
            hovered_object: inside.hovered,
            selected_objects: &selected_objects,
            hovered_objects: &[],
            highlighted_objects: &hovered_prefab,
            highlighted_group: None,
            highlighted_groups: &[],
            selected_groups: &[],
            placement_preview: &ghosts,
            water_planes: &[],
            context_scene: inside.shows_outside(&inside.view_options).then_some(&inside.outside),
            room_outlines: &[],
            settings: &inside.view_options.insides,
            grid_height: 0.0,
            snap_grid_spacing: None,
            size_in_pixels: size_in_pixels(ui, rect),
            sky: None,
            dungeon_textures: None,
            climate_textures: Some(ClimateTextures::new(climate, Season::Summer)),
            warned_objects: &[],
            entrance_boxes: &boxes,
            lighting: match inside.view_options.insides.game_lighting {
                true => crate::lighting::GameLighting::Interior,
                false => crate::lighting::GameLighting::Off,
            },
        };
        paint_scene(ui, rect, resources, &mut inside.target, &request);

        // The entrances' names, and a line from each by the marker nearest to
        // it to where walking in by it lands the player.
        let painter = ui.painter_at(rect);
        draw_prefab_boxes(
            &painter,
            &projection,
            &inside.scene,
            &hovered_prefab,
            &selected_objects,
            resources.library,
        );
        if let Some(snap) = inside.snapped {
            let corners: Option<Vec<egui::Pos2>> =
                snap.face.corners().iter().map(|&corner| projection.world_to_screen(corner)).collect();
            if let Some(mut corners) = corners {
                corners.push(corners[0]);
                painter.add(egui::Shape::line(corners, egui::Stroke::new(2.5_f32, SNAP_COLOR)));
            }
        }
        let font = egui::FontId::proportional(13.0);
        let stroke = egui::Stroke::new(1.5_f32, ENTRANCE_COLOR);
        for (index, door) in inside.entrances.iter().enumerate() {
            let Some(at) = projection.world_to_screen(door.center()) else { continue };
            painter.text(
                at,
                egui::Align2::CENTER_BOTTOM,
                format!("Entrance {}", index + 1),
                font.clone(),
                ENTRANCE_COLOR,
            );
            let arrival = inside.arrivals.get(index).copied().unwrap_or_default();
            let marker = arrival
                .marker
                .and_then(|object| inside.scene.objects.get(object))
                .map(|marker| marker.position);
            let exit = arrival.exit.and_then(|exit| inside.exits.get(exit)).map(InteriorExit::center);
            let path: Vec<egui::Pos2> = std::iter::once(Some(at))
                .chain([marker, exit].into_iter().flatten().map(|point| projection.world_to_screen(point)))
                .collect::<Option<Vec<_>>>()
                .unwrap_or_default();
            if let Some(&end) = path.last().filter(|_| path.len() > 1) {
                painter.extend(egui::Shape::dashed_line(&path, stroke, 6.0, 4.0));
                painter.text(
                    end + egui::vec2(0.0, -12.0),
                    egui::Align2::CENTER_BOTTOM,
                    format!("Walking in by entrance {} lands here", index + 1),
                    font.clone(),
                    ENTRANCE_COLOR,
                );
            }
        }
        let hovered_name = match (inside.hovered, inside.hovered_box) {
            (Some(object), _) => inside.hover_text(object, resources),
            (None, Some(found)) => Some(inside.box_name(found)),
            (None, None) => None,
        };
        if let (Some(name), Some(pointer)) = (hovered_name, response.hover_pos()) {
            painter.text(
                pointer + egui::vec2(16.0, 16.0),
                egui::Align2::LEFT_TOP,
                name,
                font,
                egui::Color32::WHITE,
            );
        }

        // Changes, once nothing of the inside is borrowed.
        if inside.palette.armed.is_none() && inside.drag.is_none() && !moved {
            self.handle_inside_menu(&response, &projection, resources);
        }
        if moved {
            self.refresh_inside(resources.library);
        }
        if let Some(drag) = finished {
            let Some(edit) = self.cell_edit.as_mut() else { return };
            if edit.cell.data != drag.before {
                edit.push_undo(drag.before);
                let snapped = drag.snapped.map(|snap| snap.done()).unwrap_or_default();
                self.set_inside_status(format!("Moved {}{snapped}", describe_count(drag.parts.len())));
                self.refresh_cell(resources.library, true);
            }
        }
        if let Some((objects, asset, snapped)) = place {
            self.place_inside(&objects, asset, snapped, resources.library);
        }
    }

    /// Draws the properties of the inside: the selection, the ways in and out
    /// and what stops them, what it holds, how it is drawn, and Daggerfall's
    /// insides to start from.
    fn show_inside_properties(
        &mut self,
        ui: &mut egui::Ui,
        library: &mut Arena2Library,
        references: &GameReferences,
        insides: (&[(InteriorKey, u8)], &[OwnInside]),
        options: &mut ViewOptions,
    ) {
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let Some(inside) = self.inside() else { return };
            if !inside.status.is_empty() {
                ui.colored_label(NOTE_COLOR, &inside.status);
                ui.add_space(4.0);
            }
            if !inside.selected.is_empty() {
                self.show_inside_selection(ui, library, references);
                ui.separator();
            }
            self.show_ways_in_and_out(ui);
            ui.add_space(6.0);
            self.show_inside_contents(ui);
            ui.add_space(6.0);
            self.show_inside_view_options(ui, library, options);
            ui.add_space(6.0);
            if let Some((key, label)) = self.show_insides_to_copy(ui, insides.0, insides.1) {
                self.copy_inside(&key, &label, library);
            }
        });
    }

    /// The selected parts: buttons to turn, copy and delete them, and for one
    /// part, its place, turn, and what it is.
    fn show_inside_selection(
        &mut self,
        ui: &mut egui::Ui,
        library: &mut Arena2Library,
        references: &GameReferences,
    ) {
        let (Some(edit), Some(inside)) = (self.cell_edit.as_ref(), self.inside()) else { return };
        let parts = inside.selected.clone();
        let building = inside.building;
        let data = edit.cell.data.clone();
        let selected = inside.selected_objects();
        let prefab = inside.scene.as_one_prefab(&selected).map(|(member, _)| member.name);
        let named = match parts.as_slice() {
            [part] => data
                .buildings
                .get(building)
                .and_then(|record| record.interior.note(*part))
                .and_then(|note| note.name.clone()),
            _ => None,
        };
        let mut clear = false;
        ui.horizontal(|ui| {
            match (&prefab, &named, parts.as_slice()) {
                (Some(name), ..) => {
                    ui.label(
                        egui::RichText::new(format!("{PREFAB_MARK} Prefab: {name}")).strong().color(PREFAB_COLOR),
                    )
                    .on_hover_text(
                        "A placed prefab. Its objects stay together: they move, turn, copy and delete as one, and \
                         cannot be changed one by one until the prefab is broken up.",
                    );
                }
                (None, Some(name), _) => {
                    ui.strong(name);
                }
                (None, None, [part]) => {
                    ui.strong(part_label(&data, building, *part));
                }
                (None, None, _) => {
                    ui.strong(format!("{} selected", describe_count(parts.len())));
                }
            }
            clear = ui.small_button("Clear").on_hover_text("Clear the selection (Esc)").clicked();
        });
        match (&prefab, &named, parts.as_slice()) {
            (Some(_), ..) => {
                ui.label(egui::RichText::new(describe_count(parts.len())).weak());
            }
            // What a part the user named is.
            (None, Some(_), [part]) => {
                ui.label(egui::RichText::new(part_label(&data, building, *part)).weak());
            }
            _ => {}
        }
        let (mut turn, mut delete, mut duplicate, mut break_up) = (None, false, false, false);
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
            let hover = "Turns the prefab back into separate objects, each of which can then be changed";
            if prefab.is_some() && ui.button("Break Prefab").on_hover_text(hover).clicked() {
                break_up = true;
            }
        });
        if let ([part], None) = (parts.as_slice(), &prefab) {
            self.show_inside_part_fields(ui, *part, &data, library, references);
        }
        if clear {
            if let Some(inside) = self.inside_mut() {
                inside.selected.clear();
            }
        }
        if let Some(degrees) = turn {
            self.turn_inside_selection(degrees, library);
        }
        if duplicate {
            self.duplicate_inside_selection(library);
        }
        if delete {
            self.delete_inside_selection(library);
        }
        if let (true, Some(&object)) = (break_up, selected.last()) {
            self.break_inside_prefab(object, library);
        }
    }

    /// Fields changing one selected part: its place and turn, a marker's use,
    /// a person's gender and faction.
    fn show_inside_part_fields(
        &mut self,
        ui: &mut egui::Ui,
        part: InsidePart,
        data: &RmbData,
        library: &mut Arena2Library,
        references: &GameReferences,
    ) {
        let Some(building) = self.inside().map(|inside| inside.building) else { return };
        let Some(interior) = data.buildings.get(building).map(|record| &record.interior) else { return };
        let Some(position) = part_position(interior, part, &mut bottom_of(library)) else { return };
        let mut wanted = position;
        let old_yaw = part_yaw(interior, part).map(|yaw| yaw.rem_euclid(360.0));
        let mut yaw = old_yaw;
        let old_flat = flat_record(interior, part).copied();
        let mut flat = old_flat;
        let (mut started, mut stopped) = (false, false);
        let mut track = |response: egui::Response| {
            started |= response.drag_started() || response.gained_focus();
            stopped |= response.drag_stopped() || response.lost_focus();
        };
        egui::Grid::new("inside_part_grid").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
            ui.label("Place").on_hover_text(
                "Metres across the inside's space, which is that of the building's outside model with the door",
            );
            ui.horizontal(|ui| {
                track(ui.add(egui::DragValue::new(&mut wanted.x).speed(0.05).prefix("x ").suffix(" m")));
                track(ui.add(egui::DragValue::new(&mut wanted.z).speed(0.05).prefix("y ").suffix(" m")));
            });
            ui.end_row();
            ui.label("Height").on_hover_text(match part {
                InsidePart::Model(_) | InsidePart::Door(_) => "Metres up to its own point",
                _ => "Metres up to the point it stands on",
            });
            track(ui.add(egui::DragValue::new(&mut wanted.y).speed(0.05).suffix(" m")));
            ui.end_row();
            if let Some(yaw) = yaw.as_mut() {
                ui.label("Turn");
                track(ui.add(egui::DragValue::new(yaw).speed(1.0).range(0.0..=359.9).suffix("°")));
                ui.end_row();
            }
            match (part, flat.as_mut()) {
                (InsidePart::Door(_), _) => {
                    ui.label("Use");
                    ui.add(egui::Label::new("Opens and closes between rooms; it never leads outdoors").wrap());
                    ui.end_row();
                }
                (InsidePart::Flat(_), Some(flat)) if flat.texture.archive == MARKER_TEXTURE_ARCHIVE => {
                    ui.label("Marker").on_hover_text("Markers are invisible in the game; they tell it where things go");
                    egui::ComboBox::from_id_salt("inside_marker_kind")
                        .selected_text(interior_marker_name(flat.texture.record))
                        .show_ui(ui, |ui| {
                            for record in INSIDE_MARKERS {
                                ui.selectable_value(&mut flat.texture.record, record, interior_marker_name(record))
                                    .on_hover_text(interior_marker_use(record));
                            }
                        });
                    ui.end_row();
                    ui.label("Use");
                    ui.add(egui::Label::new(interior_marker_use(flat.texture.record)).wrap());
                    ui.end_row();
                }
                (InsidePart::Person(_), Some(person)) => {
                    ui.label("Gender").on_hover_text("Bit 32 of the person's flags makes a woman");
                    ui.horizontal(|ui| {
                        let mut woman = person.flags & FEMALE_FLAG != 0;
                        ui.radio_value(&mut woman, false, "Man");
                        ui.radio_value(&mut woman, true, "Woman");
                        person.flags = match woman {
                            true => person.flags | FEMALE_FLAG,
                            false => person.flags & !FEMALE_FLAG,
                        };
                    });
                    ui.end_row();
                    ui.label("Faction").on_hover_text(
                        "The faction they belong to (FACTION.TXT), which decides how they talk and which \
                         services and quests they give; 0 for none, as most townspeople",
                    );
                    track(ui.add(egui::DragValue::new(&mut person.faction_id).speed(1.0)));
                    ui.end_row();
                    ui.label("");
                    ui.add(egui::Label::new(faction_label(person.faction_id, references)).wrap());
                    ui.end_row();
                }
                (_, Some(flat)) => {
                    ui.label("Image").on_hover_text("Its TEXTURE.### archive and record");
                    ui.label(flat.texture.to_string());
                    ui.end_row();
                }
                _ => {}
            }
        });
        if started {
            if let Some(edit) = self.cell_edit.as_mut() {
                let data = edit.cell.data.clone();
                if let Some(inside) = edit.inside.as_deref_mut() {
                    inside.property_edit.get_or_insert(data);
                }
            }
        }
        let moved = wanted != position;
        let turned = yaw != old_yaw;
        let retyped = flat != old_flat;
        if moved || turned || retyped {
            let Some(edit) = self.cell_edit.as_mut() else { return };
            let property_edit = edit.inside.as_ref().and_then(|inside| inside.property_edit.clone());
            let before = property_edit.clone().unwrap_or_else(|| edit.cell.data.clone());
            if let Some(record) = edit.cell.data.buildings.get_mut(building) {
                let interior = &mut record.interior;
                if moved {
                    move_part(interior, part, wanted - position);
                }
                if let (true, Some(yaw)) = (turned, yaw) {
                    set_part_yaw(interior, part, yaw);
                }
                // What it is changes; where it stands stays.
                if let (true, Some(new), Some(record)) = (retyped, flat, flat_record_mut(interior, part)) {
                    record.texture = new.texture;
                    record.flags = new.flags;
                    record.faction_id = new.faction_id;
                }
            }
            // A choice is one step; dragged values are one step when the drag ends.
            match property_edit {
                None => {
                    edit.push_undo(before);
                    self.refresh_cell(library, true);
                }
                Some(_) => self.refresh_inside(library),
            }
        }
        if stopped {
            let Some(edit) = self.cell_edit.as_mut() else { return };
            let before = edit.inside.as_deref_mut().and_then(|inside| inside.property_edit.take());
            if let Some(before) = before {
                if before != edit.cell.data {
                    edit.push_undo(before);
                    self.refresh_cell(library, true);
                }
            }
        }
    }

    /// Each way into the building and out of it, as the game uses them, and
    /// what stops the building from being entered or left.
    fn show_ways_in_and_out(&mut self, ui: &mut egui::Ui) {
        let Some(edit) = self.cell_edit.as_ref() else { return };
        let Some(inside) = edit.inside.as_deref() else { return };
        let empty = edit
            .cell
            .data
            .buildings
            .get(inside.building)
            .is_none_or(|record| record.interior.models.is_empty());
        ui.strong("Ways in and out").on_hover_text(
            "Walking in by a door of the building's outside (green), Daggerfall Unity lays the inside out in the \
             space of that door's model, finds the enter (or rest) marker nearest to the door, and lands the \
             player in front of the exit nearest to that marker (on the marker, without exits). Leaving by an \
             exit (orange: faces of the inside's models drawn with door textures) puts the player outside the \
             building's door nearest to it.",
        );
        let mut problems: Vec<&str> = Vec::new();
        if inside.entrances.is_empty() {
            problems.push(
                "Its outside has no door (faces drawn with a door texture), so it cannot be entered. In the cell, \
                 add a Daggerfall model with a door to the building; your own imported models have none.",
            );
        }
        if empty {
            problems.push("Its inside has no models yet, so the game does not let the player in.");
        } else {
            if inside.landing_markers == 0 {
                problems.push(
                    "No enter marker: the game has nowhere to put the player, so it does not let them in. Place an \
                     Enter marker (palette: Markers) where walking in should land them.",
                );
            }
            if inside.exits.is_empty() {
                problems.push(
                    "No exit: once in, the player cannot leave by a door. Use a room model with a door drawn on a \
                     wall (most of Daggerfall's rooms have one) where the way out should be.",
                );
            }
        }
        for problem in problems {
            ui.add(egui::Label::new(egui::RichText::new(problem).color(PROBLEM_COLOR)).wrap());
        }
        let mut chosen = None;
        let rows: Vec<(InsideBox, String, String)> = inside
            .entrances
            .iter()
            .enumerate()
            .map(|(index, _)| {
                let found = InsideBox::Entrance(index);
                let arrival = inside.arrivals.get(index).copied().unwrap_or_default();
                let marker = arrival.marker.and_then(|object| inside.scene.objects.get(object));
                let text = match (marker, arrival.exit) {
                    (None, _) => "no enter marker to land by".to_string(),
                    (Some(_), Some(exit)) => format!("lands the player in front of exit {}", exit + 1),
                    (Some(marker), None) => format!("lands the player on the {}", marker.name.to_lowercase()),
                };
                (
                    found,
                    format!("{} · {text}", inside.box_name(found)),
                    "Walking in, the player follows its dashed line: by the enter marker nearest to the door, to the \
                     exit nearest to that marker. Click to select it"
                        .to_string(),
                )
            })
            .chain(inside.exits.iter().enumerate().map(|(index, exit)| {
                let found = InsideBox::Exit(index);
                let part_of = inside.scene.objects.get(exit.object).map_or("", |object| object.name.as_str());
                let out = match inside.exit_doors.get(index).copied().flatten() {
                    Some(entrance) => format!("out by entrance {}", entrance + 1),
                    None => "out by the building's door nearest to it".to_string(),
                };
                (found, format!("{} · {out}", inside.box_name(found)), format!("Part of {part_of}. Click to select it"))
            }))
            .collect();
        for (found, label, hint) in rows {
            let color = match found {
                InsideBox::Entrance(_) => ENTRANCE_COLOR,
                InsideBox::Exit(_) => EXIT_COLOR,
            };
            let text = egui::RichText::new(label).color(color);
            if ui.selectable_label(inside.selected_box == Some(found), text).on_hover_text(hint).clicked() {
                chosen = Some(found);
            }
        }
        if let Some(found) = chosen {
            if let Some(inside) = self.inside_mut() {
                inside.selected_box = Some(found);
                let center = match found {
                    InsideBox::Entrance(index) => inside.entrances.get(index).map(OutsideDoor::center),
                    InsideBox::Exit(index) => inside.exits.get(index).map(InteriorExit::center),
                };
                if let Some(center) = center {
                    let around = Vec3::splat(2.5);
                    inside.camera.frame_bounds(center - around, center + around);
                }
            }
        }
    }

    /// What the inside holds.
    fn show_inside_contents(&self, ui: &mut egui::Ui) {
        let (Some(edit), Some(inside)) = (self.cell_edit.as_ref(), self.inside()) else { return };
        let Some(record) = edit.cell.data.buildings.get(inside.building) else { return };
        let interior = &record.interior;
        let props = interior.models.iter().filter(|model| model.object_type == PROP_OBJECT_TYPE).count();
        let markers =
            interior.flats.iter().filter(|flat| flat.texture.archive == MARKER_TEXTURE_ARCHIVE).count();
        egui::CollapsingHeader::new("Holds").id_salt("inside_contents").default_open(true).show(ui, |ui| {
            egui::Grid::new("inside_contents_grid").num_columns(2).spacing([8.0, 4.0]).show(ui, |ui| {
                let mut row = |label: &str, hint: &str, value: String| {
                    ui.label(label).on_hover_text(hint);
                    ui.label(value);
                    ui.end_row();
                };
                let of = |count: usize| format!("{count} of {MAX_INSIDE_RECORDS}");
                row("Models", "Rooms, walls, stairs, and props: furniture and clutter", of(interior.models.len()));
                row("Props", "Furniture and clutter, which stand on their bottom; shelves, chests and ladders work in the game", props.to_string());
                row("Inside doors", "Doors between rooms, which open and close", of(interior.doors.len()));
                row("Flats", "Lamps, candles, clutter, and the markers", of(interior.flats.len()));
                row("Markers", "Enter, rest, quest, treasure and ladder markers", markers.to_string());
                row("People", "Shopkeepers, residents, quest givers", of(interior.people.len()));
            });
        });
    }

    /// How the inside is drawn and moved: the outside round it, snapping, the game's lighting.
    fn show_inside_view_options(
        &mut self,
        ui: &mut egui::Ui,
        library: &mut Arena2Library,
        options: &mut ViewOptions,
    ) {
        let Some(inside) = self.inside_mut() else { return };
        ui.horizontal(|ui| {
            let mut is_shown = inside.shows_outside(options);
            let response = ui.checkbox(&mut is_shown, "Show the outside").on_hover_text(
                "Draws the building's outside models faded, where they stand in the inside's space, to line the \
                 inside up with them",
            );
            if response.changed() {
                options.show_outside = Some(is_shown);
            }
            if ui.button("Frame").on_hover_text("Point the camera at the whole inside (Home)").clicked() {
                inside.frame(library);
            }
        });
        ui.horizontal(|ui| {
            ui.label("Snap moves to").on_hover_text("Also how far Z and X raise and lower (0.1 m when off)");
            let label =
                SNAP_STEPS.iter().find(|(step, _)| *step == inside.snap).map_or("Off", |(_, label)| label);
            egui::ComboBox::from_id_salt("inside_snap").selected_text(label).show_ui(ui, |ui| {
                for (step, label) in SNAP_STEPS {
                    ui.selectable_value(&mut inside.snap, step, label);
                }
            });
        });
        ui.add(
            egui::Label::new(
                egui::RichText::new(
                    "A piece placed or dragged snaps onto the open edge of one next to it, and an inside door into \
                     a doorway; a model with an exit snaps it just inside a door into the building. Hold Alt not \
                     to snap.",
                )
                .weak(),
            )
            .wrap(),
        );
        ui.checkbox(&mut options.insides.game_lighting, "Light it as the game does")
            .on_hover_text("Dim but for each lamp's light, as Daggerfall Unity lights insides");
    }

    /// The buildings whose inside can be copied in place of this one, the
    /// project's (`own`) before Daggerfall's (`interiors`), found by what is
    /// typed. Returns the one chosen, and what it is called.
    fn show_insides_to_copy(
        &mut self,
        ui: &mut egui::Ui,
        interiors: &[(InteriorKey, u8)],
        own: &[OwnInside],
    ) -> Option<(InteriorKey, String)> {
        let edit = self.cell_edit.as_mut()?;
        let this_cell = edit.cell.block_name();
        let inside = edit.inside.as_mut()?;
        let this = InteriorKey { block: this_cell, record: inside.building };
        let mut chosen = None;
        egui::CollapsingHeader::new("Start from another inside").id_salt("inside_copy").show(ui, |ui| {
            ui.add(
                egui::Label::new(
                    egui::RichText::new(
                        "Puts a copy of the inside of another building, yours or Daggerfall's, in place of this \
                         one (Ctrl+Z undoes it). It fits that building's own outside model: give this building the \
                         same one, or move the inside to fit.",
                    )
                    .weak(),
                )
                .wrap(),
            );
            ui.add(
                egui::TextEdit::singleline(&mut inside.copy_search)
                    .hint_text("Search: cell or kind, for example TVRN or Tavern")
                    .desired_width(f32::INFINITY),
            );
            let search = inside.copy_search.trim().to_lowercase();
            let mut offer = |ui: &mut egui::Ui, key: &InteriorKey, label: String, kind: u8| {
                ui.horizontal(|ui| {
                    if ui.small_button("Use").on_hover_text("Copy its inside in place of this one").clicked() {
                        chosen = Some((key.clone(), label.clone()));
                    }
                    ui.label(format!("{label} · {}", building_type_name(kind)));
                });
            };
            let found = own.iter().filter(|other| {
                other.key != this
                    && (other.label.to_lowercase().contains(&search)
                        || building_type_name(other.building_type).to_lowercase().contains(&search))
            });
            for other in found.take(LISTED_INSIDES) {
                offer(ui, &other.key, other.label.clone(), other.building_type);
            }
            if search.is_empty() {
                let count = interiors.len();
                ui.label(egui::RichText::new(format!("{count} of Daggerfall's buildings; type to find one")).weak());
                return;
            }
            let matches: Vec<&(InteriorKey, u8)> = interiors
                .iter()
                .filter(|(key, kind)| {
                    key.block.to_lowercase().contains(&search)
                        || building_type_name(*kind).to_lowercase().contains(&search)
                })
                .collect();
            for (key, kind) in matches.iter().take(LISTED_INSIDES) {
                offer(ui, key, key.label(), *kind);
            }
            if matches.is_empty() {
                ui.label(egui::RichText::new("None of Daggerfall's found").weak());
            } else if matches.len() > LISTED_INSIDES {
                ui.label(egui::RichText::new(format!("and {} more: type more to narrow it", matches.len() - LISTED_INSIDES)).weak());
            }
        });
        chosen
    }

    /// What the user asked to do with one of their imported models in the inside's asset palette, once.
    pub(super) fn take_inside_custom_model_request(
        &mut self,
    ) -> Option<crate::app::room_editor::CustomModelRequest> {
        self.inside_mut()?.palette.take_model_request()
    }

    /// Stops placing the imported model `model_id` in the inside, which was deleted.
    pub(super) fn forget_inside_custom_model(&mut self, model_id: u32) {
        if let Some(inside) = self.inside_mut() {
            inside.palette.forget_model(model_id);
        }
    }

    /// Frees the inside window's GPU images.
    pub(in crate::app::exterior_view) fn release_inside(
        &mut self,
        render_state: &eframe::egui_wgpu::RenderState,
    ) {
        if let Some(inside) = self.inside_mut() {
            inside.target.release(render_state);
        }
    }

    /// Keeps the inside edited on its building when buildings `removed` (by
    /// place) are taken out of the cell; closes it if its building is one of them.
    pub(super) fn forget_inside_buildings(&mut self, removed: &[usize]) {
        let Some(inside) = self.inside_mut() else { return };
        if removed.contains(&inside.building) {
            inside.closed = true;
            return;
        }
        inside.building -= removed.iter().filter(|&&index| index < inside.building).count();
    }
}

#[cfg(test)]
mod tests {
    //! These read a real Daggerfall installation (see the settlement view's tests).

    use super::super::super::tests::open_library;
    use super::*;
    use crate::app::headless::{self, click, find_text};
    use crate::app::room_editor::tests::{corners, same_triangles, Shared};
    use crate::app::room_editor::{FolderMenuChoice, ObjectMenuChoice};
    use crate::combine::can_combine_inside;
    use crate::exterior::uses_climate_textures;
    use crate::project::ProjectOutdoorCell;

    /// A project copy of TVRNAL01.RMB in the cell editor, with its tavern's inside open.
    fn tavern_inside(library: &mut Arena2Library) -> ExteriorView {
        let data = library.rmb_data("TVRNAL01.RMB").expect("the cell reads");
        let tavern =
            data.buildings.iter().position(|building| building.data.building_type == 15).expect("a tavern");
        let cell = ProjectOutdoorCell {
            id: 1,
            name: "Tavern".into(),
            based_on: Some("TVRNAL01.RMB".into()),
            data,
            land: Default::default(),
        };
        let mut view = ExteriorView::project_cell(&cell, library);
        view.open_inside(tavern, library);
        view
    }

    fn position_of(view: &ExteriorView, part: InsidePart) -> Vec3 {
        let inside = view.inside().expect("the inside is open");
        let object = inside.parts.iter().position(|found| *found == part).expect("the part is laid out");
        inside.scene.objects[object].position
    }

    /// The records of the inside open in `view`.
    fn interior(view: &ExteriorView) -> &crate::arena2::RmbObjects {
        let edit = view.cell_edit.as_ref().unwrap();
        &edit.cell.data.buildings[edit.inside.as_ref().unwrap().building].interior
    }

    /// Right-clicks `part` with `selected` selected, and chooses `choice` in
    /// its menu once `typed` has typed there.
    fn choose(
        view: &mut ExteriorView,
        selected: &[InsidePart],
        part: InsidePart,
        choice: ObjectMenuChoice,
        typed: impl FnOnce(&mut ObjectMenuText),
        resources: &mut EditorResources<'_>,
    ) {
        let inside = view.inside_mut().unwrap();
        inside.select(selected.to_vec());
        let object = inside.parts.iter().position(|found| *found == part).unwrap();
        view.prepare_inside_menu(Some(object), resources);
        typed(&mut view.inside_mut().unwrap().menu_text);
        view.apply_inside_menu(choice, object, resources);
    }

    fn status(view: &ExteriorView) -> &str {
        &view.inside().unwrap().status
    }

    /// The first `count` models of the inside that can be combined.
    fn plain_models(view: &ExteriorView, count: usize, library: &mut Arena2Library) -> Vec<InsidePart> {
        let models = interior(view).models.iter().enumerate();
        let found: Vec<InsidePart> = models
            .filter(|(_, model)| can_combine_inside(model.model_id, library))
            .map(|(index, _)| InsidePart::Model(index))
            .take(count)
            .collect();
        assert_eq!(found.len(), count, "the tavern has enough of them");
        found
    }

    #[test]
    fn the_menu_renames_and_groups_the_parts_of_an_inside() {
        let Some(mut shared) = Shared::open("inside-menu") else { return };
        let mut view = tavern_inside(&mut shared.library);
        let mut resources = shared.resources();
        let original = interior(&view).clone();
        let person = InsidePart::Person(0);

        // A right-click on a part that is not selected selects it.
        let letters = ["J", "Jo", "Joan"];
        choose(
            &mut view,
            &[],
            person,
            ObjectMenuChoice::Rename,
            |text| text.rename = "J".into(),
            &mut resources,
        );
        assert_eq!(view.inside().unwrap().selected, [person]);
        let object = view.inside().unwrap().selected_objects()[0];
        for letter in &letters[1..] {
            view.inside_mut().unwrap().menu_text.rename = letter.to_string();
            view.apply_inside_menu(ObjectMenuChoice::Rename, object, &mut resources);
        }
        assert_eq!(view.inside().unwrap().scene.objects[object].name, "Joan");
        view.undo_cell(resources.library);
        assert_eq!(*interior(&view), original, "the whole rename is one undo step");
        view.redo_cell(resources.library);

        // Two parts and the person become a prefab, selected by any one of them.
        let [table, chair] = plain_models(&view, 2, resources.library)[..] else { unreachable!() };
        let group = [table, chair, person];
        let name = |text: &mut ObjectMenuText| text.prefab_name = " Corner ".into();
        choose(&mut view, &group, chair, ObjectMenuChoice::CreatePrefab, name, &mut resources);
        assert!(status(&view).starts_with("Created the prefab Corner from 3 parts"), "{}", status(&view));
        let inside = view.inside_mut().unwrap();
        inside.select(vec![chair]);
        assert_eq!(inside.selected.len(), 3);
        assert_eq!(inside.selected.last(), Some(&chair), "the one clicked stays the main one");
        inside.toggle(table);
        assert!(inside.selected.is_empty(), "a prefab is taken out whole");

        // A copy is a prefab of its own.
        choose(&mut view, &[table], table, ObjectMenuChoice::Duplicate, |_| (), &mut resources);
        let copy = view.inside().unwrap().selected.clone();
        assert_eq!(copy.len(), 3);
        assert!(copy.iter().all(|part| !group.contains(part)));
        view.delete_inside_selection(resources.library);
        assert_eq!(interior(&view).people.len(), original.people.len());

        // Placed again from the palette, it stands as it did where it is put, the person as they were.
        let [prefab] = resources.prefabs.prefabs() else { panic!("one prefab is made") };
        assert_eq!((prefab.name.as_str(), prefab.objects.len()), ("Corner", 3));
        assert!(prefab.objects.iter().all(|object| object.prefab.is_none() && object.folder.is_none()));
        let asset = PlaceableAsset::Prefab { id: prefab.id };
        let offset = Vec3::new(4.0, 3.2, -2.0);
        let place = position_of(&view, table) - prefab.objects[0].position + offset;
        let objects = asset.create_objects(resources.library, resources.prefabs, place, 0.0);
        view.place_inside(&objects, asset, None, resources.library);
        assert_eq!(status(&view), "Placed the prefab Corner (3 parts)");
        let placed = view.inside().unwrap().selected.clone();
        assert_eq!(placed.len(), 3);
        for (part, new) in group.iter().zip(&placed) {
            let moved = position_of(&view, *new) - position_of(&view, *part);
            assert!(moved.distance(offset) < 0.06, "{part:?} moved {moved}");
        }
        let (old, new) = (flat_record(interior(&view), person), flat_record(interior(&view), placed[2]));
        let (old, new) = (old.unwrap(), new.unwrap());
        assert_eq!((old.texture, old.faction_id), (new.texture, new.faction_id));
        assert_eq!(old.flags & FEMALE_FLAG, new.flags & FEMALE_FLAG);
        let instance = |part| interior(&view).note(part).unwrap().prefab.as_ref().unwrap().instance;
        assert_ne!(instance(placed[2]), instance(person));
        assert_eq!(interior(&view).note(placed[2]).unwrap().name.as_deref(), Some("Joan"));

        // Broken up, its parts are selected one by one again, and the copy stays together.
        choose(&mut view, &[table], table, ObjectMenuChoice::BreakPrefab, |_| (), &mut resources);
        let inside = view.inside_mut().unwrap();
        inside.select(vec![chair]);
        assert_eq!(inside.selected, [chair]);
        inside.select(vec![placed[1]]);
        assert_eq!(inside.selected.len(), 3);
    }

    /// Draws the outliner and the view of the inside open in `view`, without a
    /// screen, once for each of `events` and then until they settle. Returns
    /// where each text drawn is.
    fn draw(
        context: &egui::Context,
        view: &mut ExteriorView,
        resources: &mut EditorResources<'_>,
        events: &[egui::Event],
    ) -> Vec<(String, egui::Pos2)> {
        headless::draw(context, events, |context| {
            view.show_inside_outliner(context, resources);
            egui::CentralPanel::default()
                .frame(egui::Frame::none())
                .show(context, |ui| view.show_inside_viewport(ui, resources));
        })
    }

    #[test]
    fn the_outside_is_shown_round_an_empty_inside_until_chosen_otherwise() {
        let Some(mut shared) = Shared::open("inside-options") else { return };
        let mut view = tavern_inside(&mut shared.library);
        let inside = view.inside_mut().unwrap();
        let mut options = ViewOptions::default();
        assert!(!inside.shows_outside(&options), "Daggerfall's is furnished");
        inside.opened_empty = true;
        assert!(inside.shows_outside(&options));
        options.show_outside = Some(false);
        assert!(!inside.shows_outside(&options));
        inside.opened_empty = false;
        options.show_outside = Some(true);
        assert!(inside.shows_outside(&options));

        // An inside is drawn as the program's options say.
        options.insides.show_flats = false;
        shared.view_options = options;
        let mut resources = shared.resources();
        draw(&egui::Context::default(), &mut view, &mut resources, &[]);
        assert_eq!(view.inside().unwrap().view_options, options);
    }

    #[test]
    fn a_right_click_in_the_view_or_the_outliner_opens_the_menu() {
        use egui::PointerButton::{Primary, Secondary};
        let Some(mut shared) = Shared::open("inside-clicks") else { return };
        let mut view = tavern_inside(&mut shared.library);
        let mut resources = shared.resources();
        let context = egui::Context::default();
        let original = interior(&view).clone();
        let texts = draw(&context, &mut view, &mut resources, &[]);
        assert!(find_text(&texts, "Duplicate").is_none(), "no menu is open");

        // In the view: whatever part is under the pointer.
        let at = egui::pos2(800.0, 450.0);
        let texts = draw(&context, &mut view, &mut resources, &click(at, Secondary));
        let inside = view.inside().unwrap();
        let [part] = inside.selected[..] else { panic!("the part under the pointer is selected") };
        for entry in ["Rename", "Duplicate", "Delete", "Select All Within", "Create Object List"] {
            assert!(find_text(&texts, entry).is_some(), "{entry} is in the menu: {texts:?}");
        }
        for entry in ["Tie action to…", "Break Prefab", "Create Prefab", "Combine Objects"] {
            assert!(find_text(&texts, entry).is_none(), "{entry} is not for one part");
        }
        let button = find_text(&texts, "Duplicate").unwrap();
        let texts = draw(&context, &mut view, &mut resources, &click(button, Primary));
        assert!(find_text(&texts, "Duplicate").is_none(), "a choice closes the menu");
        let copy = view.inside().unwrap().selected.clone();
        assert!(copy.len() == 1 && copy[0] != part, "the copy is selected");
        view.undo_cell(resources.library);
        assert_eq!(*interior(&view), original);

        // In the outliner, on one of several selected rows: the menu is for them all.
        let plain = plain_models(&view, 2, resources.library);
        let inside = view.inside_mut().unwrap();
        inside.select(plain.clone());
        inside.scroll_to_selection = true;
        let row = inside.parts.iter().position(|found| *found == plain[0]).unwrap();
        let name = crate::app::room_editor::object_display_name(
            &inside.scene.objects[row],
            resources.custom_names,
            resources.catalog,
        );
        // The list scrolls to them over a few frames.
        let mut texts = Vec::new();
        for _ in 0..20 {
            texts = draw(&context, &mut view, &mut resources, &[]);
        }
        let shown = texts.iter().find(|(text, at)| {
            text.starts_with(&format!("{name}  ·")) && (60.0..890.0).contains(&at.y) && at.x < 230.0
        });
        let (_, at) = shown.unwrap_or_else(|| panic!("the row of {name} is shown: {texts:?}"));
        let same_name = texts.iter().filter(|(text, _)| text.starts_with(&format!("{name}  ·"))).count();
        println!("{same_name} rows are called {name}");
        let texts = draw(&context, &mut view, &mut resources, &click(*at, Secondary));
        assert_eq!(view.inside().unwrap().selected, plain, "the selection stays");
        assert!(find_text(&texts, "2 objects selected").is_some(), "{texts:?}");
        assert!(find_text(&texts, "Create Prefab").is_some());
        let button = find_text(&texts, "Combine Objects").expect("several parts can be combined");
        draw(&context, &mut view, &mut resources, &click(button, Primary));
        assert_eq!(resources.custom_models.models().len(), 1, "{}", status(&view));
        assert_eq!(interior(&view).models.len(), original.models.len() - 1);
    }

    #[test]
    fn combining_inside_leaves_one_model_that_looks_the_same() {
        let Some(mut shared) = Shared::open("inside-combine") else { return };
        let mut view = tavern_inside(&mut shared.library);
        let mut resources = shared.resources();
        let original = interior(&view).clone();
        let plain = plain_models(&view, 6, resources.library);
        // Those that cannot be part of it: a room with an exit, a person, and furniture with a use.
        let inside = view.inside().unwrap();
        let room = inside.parts[inside.exits[0].object];
        let used = original.models.iter().position(|model| {
            crate::buildings::furniture_use(model.model_id, crate::buildings::HOUSE_2).is_some()
        });
        let person = InsidePart::Person(0);
        let mut selected = plain.clone();
        selected.extend([room, person]);
        selected.extend(used.map(InsidePart::Model));
        let kept = selected.len() - plain.len();

        let climate = ClimateTextures::new(view.climate, Season::Summer);
        let drawn_with = |object: &SceneObject, own| match uses_climate_textures(object) {
            true => climate.apply(own),
            false => own,
        };
        let object_of = |view: &ExteriorView, part: InsidePart| {
            let inside = view.inside().unwrap();
            let index = inside.parts.iter().position(|found| *found == part).unwrap();
            inside.scene.objects[index].clone()
        };
        let before: Vec<SceneObject> = plain.iter().map(|&part| object_of(&view, part)).collect();
        let looks = corners(&before, drawn_with, resources.library);
        let exits = view.inside().unwrap().exits.len();

        let name = |text: &mut ObjectMenuText| text.combined_name = "Furnishings".into();
        choose(&mut view, &selected, plain[0], ObjectMenuChoice::CombineObjects, name, &mut resources);
        let message = status(&view).to_string();
        assert!(message.starts_with("Combined 6 models into Furnishings"), "{message}");
        assert!(message.contains(&format!("{kept} selected objects stay separate")), "{message}");
        assert_eq!(interior(&view).models.len(), original.models.len() - 5);
        assert_eq!(interior(&view).people, original.people);
        assert_eq!(view.inside().unwrap().exits.len(), exits, "every way out still works");
        let [made] = resources.custom_models.models() else { panic!("one custom model is made") };
        assert_eq!(made.name, "Furnishings");
        assert!(resources.library.custom_model_files(made.id).is_some(), "an export can carry it");
        let [combined] = view.inside().unwrap().selected[..] else { panic!("it is selected") };
        let after = [object_of(&view, combined)];
        assert!(after[0].is_model(made.id));
        assert!(same_triangles(&looks, &corners(&after, drawn_with, resources.library)), "it looks the same");

        // One undo step brings them back, and the model stays in the palette.
        view.undo_cell(resources.library);
        assert_eq!(*interior(&view), original);
        assert_eq!(resources.custom_models.models().len(), 1);

        // A prefab's model is called after it, and what is left of the prefab stays one with it.
        let group = [plain[0], plain[1], person];
        let name = |text: &mut ObjectMenuText| text.prefab_name = "Nook".into();
        choose(&mut view, &group, person, ObjectMenuChoice::CreatePrefab, name, &mut resources);
        choose(&mut view, &[person], person, ObjectMenuChoice::CombineObjects, |_| (), &mut resources);
        assert_eq!(resources.custom_models.models()[1].name, "Nook");
        assert_eq!(view.inside().unwrap().selected.len(), 2);
        assert!(interior(&view).note(person).unwrap().prefab.is_some());

        // With nothing that can be combined, it says so. (The room's place moved up meanwhile.)
        let inside = view.inside().unwrap();
        let room = inside.parts[inside.exits[0].object];
        choose(&mut view, &[room, person], person, ObjectMenuChoice::CombineObjects, |_| (), &mut resources);
        assert!(status(&view).starts_with("Nothing to combine"), "{}", status(&view));
        assert_eq!(resources.custom_models.models().len(), 2);
    }

    #[test]
    fn object_lists_organise_an_inside() {
        let Some(mut shared) = Shared::open("inside-lists") else { return };
        let mut view = tavern_inside(&mut shared.library);
        let mut resources = shared.resources();
        let original = interior(&view).clone();

        // Everything standing in the biggest room goes in a list with it.
        let room = (0..original.models.len())
            .filter(|&index| original.models[index].object_type != PROP_OBJECT_TYPE)
            .max_by(|&a, &b| {
                let mut size = |index: usize| {
                    resources
                        .library
                        .model(original.models[index].model_id)
                        .map_or(0.0, |mesh| mesh.bounding_radius())
                };
                size(a).total_cmp(&size(b))
            })
            .map(InsidePart::Model)
            .unwrap();
        choose(&mut view, &[], room, ObjectMenuChoice::SelectAllWithin, |_| (), &mut resources);
        let within = view.inside().unwrap().selected.clone();
        assert!(within.len() > 1 && within.contains(&room), "{}", status(&view));
        let name = |text: &mut ObjectMenuText| text.list_name = "Common room".into();
        choose(&mut view, &[room], room, ObjectMenuChoice::CreateObjectList, name, &mut resources);
        let inside = view.inside().unwrap();
        let [list] = inside.scene.folders().try_into().unwrap();
        assert_eq!(list.name, "Common room");
        assert_eq!(inside.scene.folder_members(list.id).len(), within.len());

        // A part taken out of it is listed by what it is; the list is renamed as one step, then removed.
        let other = *within.iter().find(|part| **part != room).unwrap();
        choose(&mut view, &[other], other, ObjectMenuChoice::LeaveObjectList, |_| (), &mut resources);
        assert!(interior(&view).note(other).is_none());
        let listed = interior(&view).clone();
        view.inside_mut().unwrap().rename_recorded = false;
        for name in ["T", "Taproom"] {
            view.inside_mut().unwrap().folder_rename = name.to_string();
            view.apply_inside_folder_menu(FolderMenuChoice::Rename, list.id, resources.library);
        }
        assert_eq!(view.inside().unwrap().scene.folders()[0].name, "Taproom");
        view.undo_cell(resources.library);
        assert_eq!(*interior(&view), listed);
        view.apply_inside_folder_menu(FolderMenuChoice::SelectAll, list.id, resources.library);
        assert_eq!(view.inside().unwrap().selected.len(), within.len() - 1);
        view.apply_inside_folder_menu(FolderMenuChoice::Delete, list.id, resources.library);
        assert_eq!(*interior(&view), original, "nothing is left of the list");
    }

    #[test]
    fn z_and_x_raise_and_lower_the_selection_as_one_step_each() {
        let Some(mut library) = open_library() else { return };
        let mut view = tavern_inside(&mut library);
        let part = InsidePart::Model(0);
        let before = position_of(&view, part);
        view.inside_mut().unwrap().selected = vec![part];

        assert_eq!(view.raise_step(), RAISE_STEP);
        view.raise_inside_selection(RAISE_STEP, &mut library);
        assert!((position_of(&view, part) - before - Vec3::Y * RAISE_STEP).length() < 1e-3);
        view.raise_inside_selection(-STOREY, &mut library);
        assert!((position_of(&view, part).y - (before.y + RAISE_STEP - STOREY)).abs() < 1e-3);
        assert!(view.inside().unwrap().status.starts_with("Lowered 1 part by 3.20 m"));

        // With a snap step, Z and X go by it.
        view.inside_mut().unwrap().snap = 0.8;
        assert_eq!(view.raise_step(), 0.8);

        view.undo_cell(&mut library);
        view.undo_cell(&mut library);
        assert!(position_of(&view, part).distance(before) < 1e-3, "each press is one undo step");
    }

    #[test]
    fn a_room_with_an_exit_snaps_just_inside_a_free_door_and_furniture_does_not_snap() {
        let Some(mut library) = open_library() else { return };
        let mut view = tavern_inside(&mut library);
        let inside = view.inside_mut().unwrap();
        assert!(!inside.entrances.is_empty() && inside.entrance_faces.iter().all(Option::is_some));
        // The room whose exit stands just inside the first door.
        let door = inside.entrances[0];
        let exit = *inside
            .exits
            .iter()
            .find(|exit| exit.center().distance(door.center()) < EXIT_TAKEN_DISTANCE)
            .expect("an exit by the door");
        let room = inside.scene.objects[exit.object].clone();
        let mut moved = room.clone();
        moved.position += Vec3::new(1.5, 0.0, -1.0);
        moved.rotation_degrees.y += 90.0;
        let doorstep = door.center() - Vec3::Y;
        let slots = DoorSlots::default();

        // Taken while the room stands there: then it snaps as any piece does, if at all.
        let snap = inside.find_snap(&moved, doorstep, |_| true, &slots, &mut library);
        assert!(snap.is_none_or(|snap| snap.entrance.is_none()));

        // Without it, the door is free, and the room goes back where Daggerfall has it.
        let snap = inside
            .find_snap(&moved, doorstep, |object| object != exit.object, &slots, &mut library)
            .expect("the room snaps");
        assert_eq!(snap.entrance, Some(0));
        assert!(snap.position.distance(room.position) < 0.06, "{} against {}", snap.position, room.position);
        let turn = (snap.yaw.unwrap() - room.rotation_degrees.y).rem_euclid(360.0);
        assert!(!(0.5..359.5).contains(&turn), "turned {turn}°");
        assert!(snap.done().contains("entrance 1"));

        // Not from across the inside.
        let far = doorstep + Vec3::new(EXIT_SNAP_REACH + 1.0, 0.0, 0.0);
        let snap = inside.find_snap(&moved, far, |object| object != exit.object, &slots, &mut library);
        assert!(snap.is_none_or(|snap| snap.entrance.is_none()));

        // An inside door never leads out, so it does not snap into the free door either.
        let mut inside_door = room.clone();
        inside_door.kind = SceneObjectKind::Model {
            model_id: INTERIOR_DOOR_MODELS.start,
            data: crate::scene::ModelData::default(),
        };
        inside_door.position = door.center();
        let snap =
            inside.find_snap(&inside_door, doorstep, |object| object != exit.object, &slots, &mut library);
        assert!(snap.is_none_or(|snap| snap.entrance.is_none()));

        // Furniture stays where it is put.
        let chair = inside
            .scene
            .objects
            .iter()
            .find(|object| matches!(object.kind, SceneObjectKind::Model { model_id, .. } if is_prop_model(model_id)))
            .expect("the tavern has furniture")
            .clone();
        assert!(inside.find_snap(&chair, chair.position, |_| true, &slots, &mut library).is_none());
    }
}
