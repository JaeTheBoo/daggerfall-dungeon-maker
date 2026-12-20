//! Shows a settlement or an outdoor cell: a location's RMB blocks on their
//! grid (or one block alone), standing on their ground, with the ground
//! tiles, trees and building textures of the location's climate, in summer or
//! winter, as Daggerfall Unity draws them. Daggerfall's own are read-only, as
//! its dungeons are: trying to change one changes nothing and tells the
//! application (see [`ExteriorView::take_blocked_edit`]), which offers to copy
//! it into the project (as **Make an editable copy** does). A settlement of the
//! project is drawn as the location the game would make of it (see
//! [`crate::settlement`]); its name, type, size, port, travel map setting,
//! place on the world map and dungeon are changed in its properties, and its
//! squares in the view, as a dungeon's cells are in the dungeon view: outdoor
//! cells dragged from the project panel are dropped onto them, a cell dragged
//! from its square goes to another (swapping places with the cell there),
//! and Delete or a square's right-click menu empties one. Each change goes
//! back to the application as [`ExteriorOpen::EditSettlement`].
//!
//! Hovering a cell highlights it and its outline; double-clicking one opens it
//! in a window of its own ([`ExteriorOpen::EditCell`]), where a project cell is
//! edited and one of Daggerfall's is shown read-only, as a dungeon's cells
//! are. Buildings that can be entered show a green box round each
//! entrance; double-clicking one opens its inside in a window of its own.
//! Clicking an object selects it: the properties panel then tells what it is
//! (a building's name, quality and faction in the settlement, a person's
//! faction, an arrival point). Otherwise it tells what the location is (its
//! region, type, place on the map, whether it is a port, its buildings and the
//! dungeon under it) and lists its cells; for an outdoor cell, it lists its
//! buildings and every settlement that uses it. Another climate or the
//! season can be chosen there, to see how the cell looks elsewhere, or with snow.
//!
//! An outdoor cell is edited in the view (see [`cell_editor`]); one of
//! Daggerfall's own is shown there read-only.

use std::collections::HashMap;

use eframe::{egui, egui_wgpu};
use glam::{Vec2, Vec3};

use super::interior_view::{
    building_key_label, faction_groups_row, faction_label, object_rows, shop_stock_row, BuildingPlace,
    InteriorKey, ObjectPlace,
};
mod cell_editor;
pub use cell_editor::OwnInside;

use super::project_panel::{DragPayload, OpenedItem};
use super::room_browser::show_room_name_field;
use super::view_options::ViewOptions;
use super::viewport_tools::{
    aspect_ratio, handle_camera_input, paint_scene, size_in_pixels, EditorResources, ViewportProjection,
};
use super::world_map::{MapChoice, MapPickRequest, PlacedKind, WorldMapPicker};
use crate::arena2::{
    building_type_name, rmb_block_kind, ruler_title_name, Arena2Library, Climate, DoorKind,
    DungeonDefinition, GameReferences, LocationBuilding, LocationDefinition, LocationType, MapPixel,
    RmbBlock, Season, TextureKey, WorldMap, AUTOMAP_SIDE, INDIVIDUAL_FACTION_KIND, PROVINCE_FACTION_KIND,
    RMB_BLOCK_SIDE,
};
use crate::buildings::{
    building_access, door_boxes, dungeon_textured_entrances, people_leave_when_closed, settlement_buildings,
    BuildingNamer, InteriorSummary, OutsideDoor,
};
use crate::camera::OrbitCamera;
use crate::custom_names::CustomNames;
use crate::exterior::{ClimateTextures, GROUND_NAME};
use crate::land::{Brush, LandArea, LandGrid, LandShape, LandTool, CELL_TILES};
use crate::people::{building_key, outdoor_gender, person_details, PersonDetails, PersonPlace};
use crate::picking::{intersect_horizontal_plane, pick_object, PickOptions};
use crate::project::{DungeonReference, ItemId, ProjectSettlement, SettlementCell, MAX_SETTLEMENT_SIDE};
use crate::render::{EntranceBox, EntranceKind, FrameRequest, RoomOutline, ViewportTarget};
use crate::scene::{
    box_corners, Scene, SceneObject, SceneObjectKind, MARKER_TEXTURE_ARCHIVE, START_MARKER_RECORD,
};

/// Height of the cell outlines, just above the ground.
const OUTLINE_HEIGHT: f32 = 0.03;
/// What the season list does.
const SEASON_HOVER: &str =
    "The game draws locations with snow in the winter months: the ground, the trees and \
     the buildings' snowy textures (deserts have no winter). This only changes the view.";
/// Colour of notes about the climate.
const NOTE_COLOR: egui::Color32 = egui::Color32::from_rgb(170, 200, 255);

/// What the view shows.
#[derive(Debug, Clone, PartialEq)]
pub enum ExteriorSubject {
    /// A location, by index in the library's location list.
    Settlement(usize),
    /// An outdoor cell on its own, by RMB block name.
    Cell(String),
    /// A settlement of the project, by id: drawn as the game would draw it,
    /// and editable.
    Project(ItemId),
    /// An outdoor cell of the project, by id: editable.
    ProjectCell(ItemId),
}

/// Something the user asked to open from the view or its properties panel.
#[derive(Debug, Clone, PartialEq)]
pub enum ExteriorOpen {
    /// Open the outdoor cell with this RMB block name.
    Cell(String),
    /// Edit the cell of this square of the settlement shown in a window of
    /// its own (read-only for one of Daggerfall's cells).
    EditCell(usize),
    /// Open the location at this index in the library's location list.
    Settlement(usize),
    /// Open the dungeon at this index in the library's dungeon list.
    Dungeon(usize),
    /// Open the dungeon under the location at this index in the library's location list.
    DungeonUnder(usize),
    /// Show the inside of a building in a window of its own, in `climate`.
    Interior { key: InteriorKey, place: Option<BuildingPlace>, climate: Climate },
    /// Open Daggerfall's dungeon so named (the one under a project settlement).
    DaggerfallDungeon(DungeonReference),
    /// Make the project settlement shown this one.
    EditSettlement(Box<ProjectSettlement>),
    /// Add an editable copy of the Daggerfall settlement or cell shown to the
    /// project (for a cell shown in a settlement's window, for that settlement).
    CopyToProject,
}

/// What the world map window needs to place a project settlement.
pub struct SettlementMapRequest<'request> {
    pub world: &'request WorldMap,
    /// The project's other placed dungeons and settlements, which it cannot share a spot with.
    pub others: &'request [(&'request str, MapPixel)],
    pub daggerfall_dungeons: &'request [DungeonDefinition],
    pub daggerfall_locations: &'request [LocationDefinition],
}

/// A project settlement shown in the view, with what editing it needs.
struct ProjectSettlementEdit {
    /// The settlement as it is in the project.
    settlement: ProjectSettlement,
    /// The location the game would make of it (see [`crate::settlement::location_of`]).
    location: LocationDefinition,
    /// Its name as typed, kept until the field loses focus.
    name_draft: String,
    map_picker: WorldMapPicker,
    /// Shaping its land.
    land: LandEdit,
}

/// Shaping the land of a project settlement, or of a project outdoor cell
/// (see [`crate::land`]).
pub(super) struct LandEdit {
    /// Whether dragging in the view with the left button shapes the land,
    /// rather than moving cells or parts (the Land tool).
    pub(super) shaping: bool,
    brush: Brush,
    /// The height [`LandTool::SetHeight`] brings the land to.
    set_height: f32,
    /// Its own shape, as kept: for a settlement, laid on its cells' land.
    pub(super) shape: LandShape,
    /// The land a settlement's cells bring with them, under its own shape
    /// (see [`crate::land::cells_land`]); flat for a cell.
    base: LandShape,
    /// The land of the settlement's map pixel (or of the cell), as shaped so far.
    pub(super) grid: LandGrid,
    /// The land as it was when the stroke going on began, if one is: the
    /// brush follows it rather than the land it raises.
    stroke: Option<LandGrid>,
    /// Where the brush is: on the land under the pointer.
    brush_point: Option<Vec3>,
    /// The shapes before each change, to undo it, and the changes undone.
    undo: Vec<LandShape>,
    redo: Vec<LandShape>,
    /// Whether the land's model must be made again, after a change.
    remake: bool,
}

impl LandEdit {
    /// Shaping the land of `area`: `shape` laid on `base`.
    pub(super) fn new(area: LandArea, base: LandShape, shape: LandShape) -> Self {
        Self {
            shaping: false,
            brush: Brush { tool: LandTool::Raise, radius: 20.0, strength: 0.5, target: 0.0 },
            set_height: 0.0,
            grid: LandGrid::on(area, &base, &shape),
            shape,
            base,
            stroke: None,
            brush_point: None,
            undo: Vec::new(),
            redo: Vec::new(),
            remake: false,
        }
    }

    /// Keeps the shape as it is, before a change, to undo it.
    fn remember(&mut self) {
        self.undo.push(self.shape.clone());
        if self.undo.len() > LAND_UNDO_STEPS {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    /// Keeps the land as shaped in the grid as the shape. Returns whether
    /// it changed; if not, the undo step kept for the change goes.
    fn store(&mut self) -> bool {
        let mut shape = self.shape.clone();
        self.grid.store_in(&mut shape, &self.base);
        if shape == self.shape {
            self.undo.pop();
            return false;
        }
        self.shape = shape;
        true
    }

    /// Changes the land with `change` (which says whether it changed
    /// anything), as one undo step. Returns whether it changed.
    fn change(&mut self, change: impl FnOnce(&mut LandGrid) -> bool) -> bool {
        self.remember();
        if !change(&mut self.grid) {
            self.undo.pop();
            return false;
        }
        self.remake = true;
        self.store()
    }

    /// Takes away the whole shape, as one undo step (a settlement's cells'
    /// land stays). Returns whether it changed.
    fn clear(&mut self) -> bool {
        if self.shape.is_flat() {
            return false;
        }
        self.remember();
        self.shape = LandShape::default();
        self.grid = LandGrid::on(self.grid.area(), &self.base, &self.shape);
        self.remake = true;
        true
    }

    /// Puts back the land as it was before the last change (or, with
    /// `redo`, as it was before the last undo). Returns whether it changed.
    fn undo(&mut self, redo: bool) -> bool {
        let (from, to) = match redo {
            false => (&mut self.undo, &mut self.redo),
            true => (&mut self.redo, &mut self.undo),
        };
        let Some(shape) = from.pop() else { return false };
        to.push(std::mem::replace(&mut self.shape, shape));
        self.grid = LandGrid::on(self.grid.area(), &self.base, &self.shape);
        self.remake = true;
        true
    }

    /// Takes over the tool, brush and what can be undone from `old`, the
    /// editing of the same land this replaces.
    fn keep_from(&mut self, old: &mut LandEdit) {
        (self.shaping, self.brush, self.set_height) = (old.shaping, old.brush, old.set_height);
        self.undo = std::mem::take(&mut old.undo);
        self.redo = std::mem::take(&mut old.redo);
    }
}

/// A button of the land's tools that was clicked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LandButton {
    Undo,
    Redo,
    /// Puts the land under a settlement's cells back at its floor.
    LevelTown,
    /// Takes away the whole shape.
    Clear,
}

/// How many changes to a settlement's land can be undone.
const LAND_UNDO_STEPS: usize = 40;
/// The brush's smallest and largest reach, in world units (metres in the game).
const BRUSH_REACH: std::ops::RangeInclusive<f32> = 3.0..=150.0;
/// Colour of the brush's ring on the land.
const BRUSH_COLOR: egui::Color32 = egui::Color32::from_rgb(255, 210, 90);

/// Where `settlement`'s map pixel is round it (see [`LandArea::of`]).
fn land_area(settlement: &ProjectSettlement) -> LandArea {
    let first = settlement.cells.first().map_or("", |cell| cell.block_name.as_str());
    LandArea::of(settlement.width, settlement.height, first)
}

/// Makes (again) the model of the land `grid` of a settlement, known as
/// `key`, with the ground tiles of its cells (`blocks`) in `climate` and
/// `season`. Returns its id.
fn land_model(
    key: &str,
    blocks: &[ExteriorBlock],
    grid: &LandGrid,
    climate: Climate,
    season: Season,
    library: &mut Arena2Library,
) -> u32 {
    let archive = climate.ground_archive_in(season);
    let tile_at = |column: i32, row: i32| {
        if column < 0 || row < 0 {
            return None;
        }
        let (cell_column, cell_row) = ((column / CELL_TILES) as usize, (row / CELL_TILES) as usize);
        let cell = blocks.iter().find(|cell| cell.column == cell_column && cell.row == cell_row)?;
        let (tile_column, tile_row) = ((column % CELL_TILES) as usize, (row % CELL_TILES) as usize);
        crate::exterior::block_tile(cell.block.as_ref()?, tile_column, tile_row)
    };
    library.replace_generated_model(key, |library, id| {
        crate::exterior::land_mesh(id, grid, tile_at, archive, library)
    })
}

/// The land's tools: the brush's tool, size and strength (while shaping),
/// the buttons that undo and flatten, and what the land is like, for a
/// settlement (`town`) or an outdoor cell. Returns the button pressed, if any.
pub(super) fn land_tools(ui: &mut egui::Ui, land: &mut LandEdit, town: bool) -> Option<LandButton> {
    let floor = if town { "the town's floor" } else { "the cell's floor" };
    if land.shaping {
        ui.horizontal_wrapped(|ui| {
            for tool in LandTool::ALL {
                ui.selectable_value(&mut land.brush.tool, tool, tool.name())
                    .on_hover_text(tool.explanation());
            }
        });
        egui::Grid::new(("land_brush_grid", town)).num_columns(2).spacing([8.0, 4.0]).show(ui, |ui| {
            ui.label("Size").on_hover_text("How far the brush reaches from its middle ([ and ] change it)");
            ui.add(
                egui::Slider::new(&mut land.brush.radius, BRUSH_REACH)
                    .logarithmic(true)
                    .max_decimals(0)
                    .suffix(" m"),
            );
            ui.end_row();
            ui.label("Strength").on_hover_text("How fast the brush works");
            let mut percent = (land.brush.strength * 100.0).round();
            if ui.add(egui::Slider::new(&mut percent, 5.0..=100.0).max_decimals(0).suffix(" %")).changed() {
                land.brush.strength = percent / 100.0;
            }
            ui.end_row();
            if land.brush.tool == LandTool::SetHeight {
                ui.label("Height").on_hover_text(format!(
                    "The height Set height brings the land to, in metres above {floor}"
                ));
                ui.add(
                    egui::DragValue::new(&mut land.set_height)
                        .speed(0.1)
                        .range(-crate::land::MAX_LAND_HEIGHT..=crate::land::MAX_LAND_HEIGHT)
                        .max_decimals(2)
                        .suffix(" m"),
                );
                ui.end_row();
            }
        });
    }
    let mut pressed = None;
    ui.horizontal(|ui| {
        if ui
            .add_enabled(!land.undo.is_empty(), egui::Button::new("Undo"))
            .on_hover_text("Puts back the land as it was before the last change")
            .clicked()
        {
            pressed = Some(LandButton::Undo);
        }
        if ui
            .add_enabled(!land.redo.is_empty(), egui::Button::new("Redo"))
            .on_hover_text("Makes the change undone again")
            .clicked()
        {
            pressed = Some(LandButton::Redo);
        }
    });
    let cells_shaped = !land.base.is_flat();
    ui.horizontal(|ui| {
        if town && ui
            .button("Level the town")
            .on_hover_text(
                "Puts the land under the town's cells back at the town's floor, where the game makes it flat",
            )
            .clicked()
        {
            pressed = Some(LandButton::LevelTown);
        }
        let (label, hover) = match cells_shaped {
            true => (
                "Take away the town's shaping",
                "Takes away every change made to the land here; its cells' own land stays",
            ),
            false => ("Flatten everything", "Takes away every change to the land"),
        };
        if ui.add_enabled(!land.shape.is_flat(), egui::Button::new(label)).on_hover_text(hover).clicked() {
            pressed = Some(LandButton::Clear);
        }
    });
    let summary = match (land.grid.is_flat(), town) {
        (true, true) => "The land is as the game makes it: flat under the town.".to_string(),
        (true, false) => "The land under the cell is flat.".to_string(),
        (false, _) => {
            let (low, high) = land.grid.height_range();
            format!("Shaped from {low:+.1} m to {high:+.1} m, from {floor}.")
        }
    };
    ui.label(summary);
    if cells_shaped {
        ui.label(
            "Some of its cells have land of their own, shown here: shaping here is laid on top of theirs.",
        );
    }
    let note = match town {
        true => {
            "The land of the town's whole map pixel is shown; its edge stays as the game makes it, to meet the \
             land next to it. Where two cells with land of their own meet, the land is the average of theirs. \
             Buildings, models and trees keep their heights: land raised under one buries it, land lowered \
             leaves it in the air. Round the town the game's own hills lie under the shape. The game shapes \
             the land only with the mod built as a .dfmod (tests do too)."
        }
        false => {
            "Wherever the cell is used in one of your settlements, the land under it is raised and lowered so; \
             where it meets another cell with land of its own, the land is the average of theirs. Buildings, \
             models and trees keep their heights: land raised under one buries it, land lowered leaves it in \
             the air (things placed from the palette are put on the land). The game shapes the land only with \
             the mod built as a .dfmod (tests do too)."
        }
    };
    ui.label(egui::RichText::new(note).weak().small());
    pressed
}

/// A settlement's cell being dragged to another square.
#[derive(Debug, Clone, Copy)]
struct SquareDrag {
    /// The square it was picked up from.
    from: usize,
    /// The square under the pointer, where it would go.
    to: Option<usize>,
}

/// What the properties panel needs besides the view itself.
pub struct ExteriorDetails<'details> {
    /// Every location of the game, which [`ExteriorSubject::Settlement`] and `used_in` index.
    pub locations: &'details [LocationDefinition],
    /// The dungeon under the settlement shown: its index in the library's
    /// dungeon list, and its name.
    pub dungeon: Option<(usize, &'details str)>,
    /// For an outdoor cell: the locations using it, as indices into `locations`.
    pub used_in: &'details [usize],
    /// For an outdoor cell: the dungeons under the locations using it, by
    /// index in the library's dungeon list, and their names.
    pub cell_dungeons: &'details [(usize, &'details str)],
    /// Factions and other game data objects refer to by number.
    pub references: &'details GameReferences,
    /// The world map, if `MAPS.BSA` could be read: a project settlement is placed on it.
    pub world: Option<&'details WorldMap>,
    /// For a project outdoor cell: the names of the project's settlements using it.
    pub project_cell_users: &'details [&'details str],
}

/// The settlement shown, for naming its buildings.
#[derive(Debug, Clone)]
struct Settlement {
    index: usize,
    name: String,
    region_index: usize,
    region_name: &'static str,
    /// Its place in its region's list of locations.
    index_in_region: usize,
}

/// One building of the view's cells.
struct ExteriorBuilding {
    /// Its cell, as an index into the view's blocks, and its place in the cell.
    block: usize,
    record: usize,
    /// Its data as the game sees it here (in a settlement, from its list).
    data: LocationBuilding,
    /// What the game calls it here, if anything.
    name: Option<String>,
    has_interior: bool,
    summary: InteriorSummary,
    /// Its outside models, as indices into the scene; the first is the building itself.
    objects: Vec<usize>,
    /// The boxes round its entrances, in world space.
    entrances: Vec<[Vec3; 8]>,
}

impl ExteriorBuilding {
    /// Its name, or else its type.
    fn label(&self) -> String {
        self.name.clone().unwrap_or_else(|| building_type_name(self.data.building_type))
    }
}

/// A door into a dungeon: faces of a model drawn with dungeon door textures.
struct DungeonDoor {
    /// The scene object (a model) the door is part of.
    object: usize,
    /// The box round it, in world space.
    corners: [Vec3; 8],
}

/// The boxes round a model's doors, in its own space.
#[derive(Default)]
struct ModelDoors {
    /// Into a building.
    building: Vec<(Vec3, Vec3)>,
    /// Into a dungeon.
    dungeon: Vec<(Vec3, Vec3)>,
}

impl ModelDoors {
    fn of(model_id: u32, library: &mut Arena2Library) -> Self {
        library
            .model(model_id)
            .map(|mesh| Self {
                building: door_boxes(&mesh, DoorKind::Building),
                dungeon: door_boxes(&mesh, DoorKind::DungeonEntrance),
            })
            .unwrap_or_default()
    }
}

/// Colours of the town map, by what the game draws (`ExteriorAutomap`):
/// temples and guild halls, shops, taverns, and every other building.
const TOWN_MAP_TEMPLE: egui::Color32 = egui::Color32::from_rgb(80, 130, 230);
const TOWN_MAP_SHOP: egui::Color32 = egui::Color32::from_rgb(230, 150, 40);
const TOWN_MAP_TAVERN: egui::Color32 = egui::Color32::from_rgb(90, 180, 70);
const TOWN_MAP_HOUSE: egui::Color32 = egui::Color32::from_rgb(160, 115, 85);
/// The ground under the town map.
const TOWN_MAP_GROUND: egui::Color32 = egui::Color32::from_rgb(28, 30, 34);
const TOWN_MAP_LEGEND: [(egui::Color32, &str); 4] = [
    (TOWN_MAP_TEMPLE, "Temples, guild halls"),
    (TOWN_MAP_SHOP, "Shops"),
    (TOWN_MAP_TAVERN, "Taverns"),
    (TOWN_MAP_HOUSE, "Houses, palaces, others"),
];

/// The colour the game draws a town map byte in: the building type there
/// plus 1, as `ExteriorAutomap` colours it; `None` for nothing drawn (0, and
/// the ships and special types its map leaves out).
fn town_map_color(byte: u8) -> Option<egui::Color32> {
    match byte {
        12 | 15 => Some(TOWN_MAP_TEMPLE),
        1 | 3 | 4 | 6 | 7 | 9 | 10 | 11 | 13 | 14 => Some(TOWN_MAP_SHOP),
        16 => Some(TOWN_MAP_TAVERN),
        2 | 5 | 8 | 17..=24 => Some(TOWN_MAP_HOUSE),
        _ => None,
    }
}

/// The building type drawn at pixel (`x`, `y`) of the town map (from the
/// top left), if one is.
fn town_map_pixel(blocks: &[ExteriorBlock], x: usize, y: usize) -> Option<u8> {
    let rows = blocks.iter().map(|cell| cell.row + 1).max().unwrap_or(1);
    let (column, row) = (x / AUTOMAP_SIDE, rows - 1 - (y / AUTOMAP_SIDE).min(rows - 1));
    let cell = blocks.iter().find(|cell| cell.column == column && cell.row == row)?;
    let byte = *cell.block.as_ref()?.automap.get((y % AUTOMAP_SIDE) * AUTOMAP_SIDE + x % AUTOMAP_SIDE)?;
    town_map_color(byte).map(|_| byte - 1)
}

/// The town map of `blocks`: each cell's 64 × 64 map at its place on the
/// location's grid, north up (cells' rows count from the south, their
/// maps' rows from the north).
fn town_map_image(blocks: &[ExteriorBlock]) -> egui::ColorImage {
    let columns = blocks.iter().map(|cell| cell.column + 1).max().unwrap_or(1);
    let rows = blocks.iter().map(|cell| cell.row + 1).max().unwrap_or(1);
    let width = columns * AUTOMAP_SIDE;
    let mut image = egui::ColorImage::new([width, rows * AUTOMAP_SIDE], TOWN_MAP_GROUND);
    for cell in blocks {
        let Some(block) = &cell.block else { continue };
        let top = (rows - 1 - cell.row) * AUTOMAP_SIDE;
        let left = cell.column * AUTOMAP_SIDE;
        for (index, &byte) in block.automap.iter().enumerate() {
            if let Some(color) = town_map_color(byte) {
                let (y, x) = (index / AUTOMAP_SIDE, index % AUTOMAP_SIDE);
                image.pixels[(top + y) * width + left + x] = color;
            }
        }
    }
    image
}

/// A row of who rules region `region_index`: its province's ruler's title
/// (`FACTION.TXT`), with the named people of the province (its court) on
/// hover. A region without a province of its own takes the title of the
/// "Random Ruler", as Daggerfall Unity titles it.
fn ruler_row(ui: &mut egui::Ui, region_index: usize, references: &GameReferences) {
    let factions = &references.factions;
    let province = |region: i32| {
        factions.values().find(|faction| faction.kind == PROVINCE_FACTION_KIND && faction.region == region)
    };
    let own = province(region_index as i32);
    let Some(faction) = own.or_else(|| province(-1)) else { return };
    let title = ruler_title_name(faction.ruler);
    let court: Vec<&str> = faction
        .children
        .iter()
        .filter_map(|child| factions.get(child))
        .filter(|child| child.kind == INDIVIDUAL_FACTION_KIND)
        .map(|child| child.name.as_str())
        .collect();
    let response = ui.label("Ruler");
    let hover = match court.is_empty() {
        true => "The title of the region's ruler (FACTION.TXT), which palaces' and some shops' names use"
            .to_string(),
        false => format!(
            "The title of the region's ruler (FACTION.TXT), which palaces' and some shops' names use.\n\
             The province's named people (its court): {}",
            court.join(", ")
        ),
    };
    response.on_hover_text(hover);
    match own {
        Some(_) => ui.label(format!("{title} of {}", faction.name)),
        None => {
            ui.add(egui::Label::new(format!("{title}: the region has no province faction of its own")).wrap())
        }
    };
    ui.end_row();
    if !court.is_empty() {
        ui.label("Court").on_hover_text("The named people of the province's faction, whom quests can use");
        ui.add(egui::Label::new(court.join(", ")).wrap());
        ui.end_row();
    }
}

/// The models of a settlement's gate, open and shut (`RMBLayout.CityGateOpenModelID`, `…ClosedModelID`).
const CITY_GATE_OPEN_MODEL_ID: u32 = 446;
const CITY_GATE_SHUT_MODEL_ID: u32 = 447;

/// The square of `blocks` whose ground is under `pointer`, seen with
/// `camera`: on `land`, if the settlement has land of its own, else on the
/// flat ground.
fn square_at(
    camera: &OrbitCamera,
    blocks: &[ExteriorBlock],
    land: Option<&LandGrid>,
    projection: &ViewportProjection,
    pointer: egui::Pos2,
) -> Option<usize> {
    let ray = camera.ray_through(projection.screen_to_ndc(pointer), aspect_ratio(projection.rect));
    let point = match land {
        Some(land) => land.ray_hit(&ray)?,
        None => ray.point_at(intersect_horizontal_plane(&ray, 0.0)?),
    };
    square_of_point(blocks, point)
}

/// The square of `blocks` over or under `point`.
fn square_of_point(blocks: &[ExteriorBlock], point: Vec3) -> Option<usize> {
    blocks.iter().position(|cell| {
        let local = point - cell.origin;
        (0.0..RMB_BLOCK_SIDE).contains(&local.x) && (0.0..RMB_BLOCK_SIDE).contains(&local.z)
    })
}

/// Whether `model_id` is a settlement's gate, open or shut.
fn is_city_gate(model_id: u32) -> bool {
    model_id == CITY_GATE_OPEN_MODEL_ID || model_id == CITY_GATE_SHUT_MODEL_ID
}

/// Most dungeons listed for a dungeon door of a cell built into many locations.
const LISTED_CELL_DUNGEONS: usize = 8;

/// One outdoor cell of the view.
pub struct ExteriorBlock {
    /// The block's name as the location gives it.
    pub name: String,
    /// The block drawn: the same, or Daggerfall Unity's substitute for a name that does not exist.
    pub found_name: String,
    /// World position of the block's south-west corner.
    pub origin: Vec3,
    /// Column from the west and row from the south on the location's grid.
    pub column: usize,
    pub row: usize,
    /// The block as read, `None` if it could not be.
    block: Option<RmbBlock>,
}

/// State of the view.
pub struct ExteriorView {
    pub subject: ExteriorSubject,
    /// The location's name, or the cell's block name.
    pub title: String,
    /// Who each person outdoors is, by cell and flat.
    people: HashMap<(usize, usize), PersonDetails>,
    /// Who each person outdoors is, by scene object.
    person_of_object: HashMap<usize, PersonDetails>,
    /// The town map drawn from the cells' maps, made when first shown.
    town_map: Option<super::kept_texture::KeptTexture>,
    /// Whether the scene was built as at night (gates shut), for the game's lighting.
    scene_at_night: bool,
    blocks: Vec<ExteriorBlock>,
    /// The climate the cells are drawn in.
    climate: Climate,
    /// The season they are drawn in.
    season: Season,
    /// The climate the game gives the location; `None` for a cell on its own.
    location_climate: Option<Climate>,
    /// Every cell's objects in world space, each with its cell's index as `group_index`.
    scene: Scene,
    outlines: Vec<RoomOutline>,
    camera: OrbitCamera,
    /// How it is drawn: the program's options, as they were when it was last drawn.
    view_options: ViewOptions,
    target: ViewportTarget,
    hovered_block: Option<usize>,
    /// Cell whose row is hovered in the properties panel, highlighted like a hovered cell.
    list_hovered_block: Option<usize>,
    last_pointer_position: Option<egui::Pos2>,
    /// The settlement shown; `None` for a cell on its own.
    settlement: Option<Settlement>,
    /// Each cell's buildings' data and names, as the game sees them here.
    building_data: Vec<Vec<(LocationBuilding, Option<String>)>>,
    buildings: Vec<ExteriorBuilding>,
    /// The building each scene object belongs to, as an index into `buildings`.
    building_of_object: Vec<Option<usize>>,
    /// The boxes round each model's doors, in its own space, by model id.
    door_box_cache: HashMap<u32, ModelDoors>,
    /// The doors into the location's dungeon.
    dungeon_doors: Vec<DungeonDoor>,
    /// The doors drawn with dungeon door textures that lead into their
    /// building's own inside, by building (its cell's block name and its place there).
    inside_door_cache: HashMap<(String, usize), Vec<OutsideDoor>>,
    /// How many such doors each scene object has.
    doors_into_inside: HashMap<usize, usize>,
    selected_object: Option<usize>,
    hovered_object: Option<usize>,
    /// Set to point the camera at the selection when the view is next drawn.
    frame_selected: bool,
    /// For a project settlement: what it is, and what editing it needs.
    project: Option<Box<ProjectSettlementEdit>>,
    /// For an outdoor cell on its own: what it is, and what editing it needs
    /// (one of Daggerfall's own is shown in the editor read-only).
    cell_edit: Option<Box<cell_editor::CellEdit>>,
    /// Set when the user tried to change something of Daggerfall's (see [`Self::take_blocked_edit`]).
    edit_blocked: bool,
    /// For a settlement: the square an outdoor cell dragged from the project panel would be dropped on.
    drop_square: Option<usize>,
    /// The square whose right-click menu is open.
    menu_square: Option<usize>,
    /// A cell being dragged to another square of the settlement.
    square_drag: Option<SquareDrag>,
    /// For a cell in a window of its own: the settlement it was opened from.
    shown_in: Option<String>,
    /// For a project settlement: the land it is drawn on, as an index into the scene.
    land_object: Option<usize>,
    /// The land's model, once remade, whose old copy the renderer must drop.
    forget_land_model: Option<u32>,
}

impl ExteriorView {
    /// Loads the settlement `location` (at `location_index` in the library's
    /// list), drawn in `climate`, the climate the game gives it.
    pub fn settlement(
        location_index: usize,
        location: &LocationDefinition,
        climate: Climate,
        namer: &BuildingNamer<'_>,
        library: &mut Arena2Library,
    ) -> (Self, Vec<String>) {
        let exterior = &location.exterior;
        let settlement = Settlement {
            index: location_index,
            name: location.name.clone(),
            region_index: location.region_index,
            index_in_region: location.index_in_region,
            region_name: location.region_name,
        };
        Self::load(
            ExteriorSubject::Settlement(location_index),
            location.name.clone(),
            &exterior.block_names,
            exterior.width,
            climate,
            Some((settlement, location, namer)),
            library,
        )
    }

    /// Loads the project settlement `settlement`, drawn as `location`, the
    /// location the game would make of it (see [`crate::settlement::location_of`]),
    /// in `climate`.
    pub fn project_settlement(
        settlement: &ProjectSettlement,
        location: LocationDefinition,
        climate: Climate,
        namer: &BuildingNamer<'_>,
        library: &mut Arena2Library,
    ) -> (Self, Vec<String>) {
        let place = Settlement {
            // It is not in the library's list.
            index: usize::MAX,
            name: location.name.clone(),
            region_index: location.region_index,
            index_in_region: location.index_in_region,
            region_name: location.region_name,
        };
        let (mut view, problems) = Self::load(
            ExteriorSubject::Project(settlement.id),
            settlement.name.clone(),
            &location.exterior.block_names,
            location.exterior.width,
            climate,
            Some((place, &location, namer)),
            library,
        );
        view.project = Some(Box::new(ProjectSettlementEdit {
            settlement: settlement.clone(),
            location,
            name_draft: settlement.name.clone(),
            map_picker: WorldMapPicker::default(),
            land: LandEdit::new(
                land_area(settlement),
                crate::settlement::cells_land_of(settlement, library),
                settlement.land.clone(),
            ),
        }));
        view.add_land(library);
        (view, problems)
    }

    /// The shaping of the land of the project settlement or project outdoor cell shown, if one is.
    fn land(&self) -> Option<&LandEdit> {
        match &self.project {
            Some(project) => Some(&project.land),
            None => self.cell_edit.as_ref().and_then(|edit| edit.land.as_ref()),
        }
    }

    fn land_mut(&mut self) -> Option<&mut LandEdit> {
        match &mut self.project {
            Some(project) => Some(&mut project.land),
            None => self.cell_edit.as_mut().and_then(|edit| edit.land.as_mut()),
        }
    }

    /// The land shown, if it is the project's to shape.
    fn land_grid(&self) -> Option<&LandGrid> {
        self.land().map(|land| &land.grid)
    }

    /// Whether dragging in the view shapes the land (the Land tool is on).
    fn is_shaping_land(&self) -> bool {
        self.land().is_some_and(|land| land.shaping)
    }

    /// After the land's shape changed: a settlement with its new land, for
    /// the application to keep; a cell keeps it itself (the application
    /// copies the cell every frame).
    fn land_changed(&mut self) -> Option<ExteriorOpen> {
        if let Some(project) = self.project.as_mut() {
            project.settlement.land = project.land.shape.clone();
            return Some(ExteriorOpen::EditSettlement(Box::new(project.settlement.clone())));
        }
        if let Some(edit) = self.cell_edit.as_mut() {
            if let Some(land) = &edit.land {
                edit.cell.land = land.shape.clone();
            }
        }
        None
    }

    /// What the land's model is known by, for the settlement or cell shown.
    fn land_key(&self) -> Option<String> {
        match self.subject {
            ExteriorSubject::Project(id) => Some(format!("land {id}")),
            ExteriorSubject::ProjectCell(id) => Some(format!("cell land {id}")),
            _ => None,
        }
    }

    /// The id of the project settlement shown, if one is.
    pub fn project_id(&self) -> Option<ItemId> {
        match self.subject {
            ExteriorSubject::Project(id) => Some(id),
            _ => None,
        }
    }

    /// Takes over how `old` (the view this one replaces, of the same
    /// settlement) looked: its camera, climate, season and view settings.
    pub fn keep_view_of(&mut self, old: &mut ExteriorView, library: &mut Arena2Library) {
        self.camera = old.camera.clone();
        self.view_options = old.view_options;
        if old.season != self.season {
            self.set_climate(self.climate, old.season, library);
        }
        if let (Some(project), Some(old_project)) = (self.project.as_mut(), old.project.as_mut()) {
            // An open map window stays open.
            project.map_picker = std::mem::take(&mut old_project.map_picker);
            // So do the Land tool, its brush and what can be undone.
            project.land.keep_from(&mut old_project.land);
        }
    }

    /// Loads Daggerfall's outdoor cell `block_name` on its own, drawn in the
    /// default climate, in the cell editor read-only (see [`cell_editor`]).
    pub fn cell(block_name: &str, library: &mut Arena2Library) -> (Self, Vec<String>) {
        let (mut view, problems) = Self::load(
            ExteriorSubject::Cell(block_name.to_string()),
            block_name.to_string(),
            &[block_name.to_string()],
            1,
            Climate::DEFAULT,
            None,
            library,
        );
        view.edit_read_only(library);
        (view, problems)
    }

    /// Draws the view in `climate` and `season`, for example those of the
    /// settlement a cell is shown for.
    pub fn show_in(&mut self, climate: Climate, season: Season, library: &mut Arena2Library) {
        self.set_climate(climate, season, library);
    }

    /// Shows the cell as one of the settlement called `name`, opened from it
    /// in a window of its own.
    pub fn set_shown_in(&mut self, name: Option<String>) {
        self.shown_in = name;
    }

    /// The id of the panel `name`: a cell window's own, so it does not share
    /// its size and state with the main window's.
    fn panel_id(&self, name: &str) -> egui::Id {
        match self.shown_in {
            None => egui::Id::new(name),
            Some(_) => egui::Id::new((name, "cell_window")),
        }
    }

    /// How many squares the settlement shown has (1 for a cell on its own).
    pub fn square_count(&self) -> usize {
        self.blocks.len()
    }

    /// The outdoor cell filling `square` of the settlement shown, as drawn
    /// (Daggerfall Unity's substitute for a name that does not exist), or
    /// `None` for an empty square.
    pub fn square_cell(&self, square: usize) -> Option<&str> {
        let cell = self.blocks.get(square)?;
        (!cell.name.is_empty()).then_some(cell.found_name.as_str())
    }

    fn load(
        subject: ExteriorSubject,
        title: String,
        block_names: &[String],
        width: usize,
        climate: Climate,
        settlement: Option<(Settlement, &LocationDefinition, &BuildingNamer<'_>)>,
        library: &mut Arena2Library,
    ) -> (Self, Vec<String>) {
        let location_climate = settlement.as_ref().map(|_| climate);
        let width = width.max(1);
        let mut problems = Vec::new();
        let blocks = block_names
            .iter()
            .enumerate()
            .map(|(index, name)| {
                let (column, row) = (index % width, index / width);
                // A project settlement's square without a cell yet stays empty.
                let block = match name.is_empty() {
                    true => None,
                    false => library
                        .rmb_block(name)
                        .map_err(|error| problems.push(format!("{name} could not be loaded: {error}")))
                        .ok(),
                };
                ExteriorBlock {
                    name: name.clone(),
                    found_name: block.as_ref().map_or_else(|| name.clone(), |block| block.name.clone()),
                    origin: Vec3::new(column as f32 * RMB_BLOCK_SIDE, 0.0, row as f32 * RMB_BLOCK_SIDE),
                    column,
                    row,
                    block,
                }
            })
            .collect::<Vec<ExteriorBlock>>();
        // What the game makes of each building here: in a settlement, its
        // named buildings take their data from its list, and get their names.
        let building_data: Vec<Vec<(LocationBuilding, Option<String>)>> = match &settlement {
            Some((place, location, namer)) => {
                let cells: Vec<Option<&RmbBlock>> = blocks.iter().map(|cell| cell.block.as_ref()).collect();
                settlement_buildings(location, &cells)
                    .into_iter()
                    .map(|buildings| {
                        buildings
                            .into_iter()
                            .map(|data| (data, namer.name(&data, &place.name, place.region_index)))
                            .collect()
                    })
                    .collect()
            }
            None => blocks
                .iter()
                .map(|cell| {
                    let buildings =
                        cell.block.as_ref().map(|block| block.buildings.as_slice()).unwrap_or_default();
                    buildings.iter().map(|building| (building.data, None)).collect()
                })
                .collect(),
        };
        // Who the people outdoors are; their names need the settlement.
        let references = library.references();
        let unity = settlement.as_ref().and_then(|(_, _, namer)| namer.unity);
        let person_place = settlement.as_ref().map(|(place, ..)| PersonPlace {
            region_index: place.region_index,
            index_in_region: place.index_in_region,
            building_key: 0,
        });
        let people = outdoor_people(&blocks, person_place, unity, &references);
        let mut view = Self {
            subject,
            title,
            people,
            person_of_object: HashMap::new(),
            town_map: None,
            scene_at_night: false,
            blocks,
            climate,
            season: Season::Summer,
            location_climate,
            scene: Scene::default(),
            outlines: Vec::new(),
            camera: OrbitCamera::default(),
            view_options: ViewOptions::default(),
            target: ViewportTarget::default(),
            hovered_block: None,
            list_hovered_block: None,
            last_pointer_position: None,
            settlement: settlement.map(|(place, ..)| place),
            building_data,
            buildings: Vec::new(),
            building_of_object: Vec::new(),
            door_box_cache: HashMap::new(),
            dungeon_doors: Vec::new(),
            inside_door_cache: HashMap::new(),
            doors_into_inside: HashMap::new(),
            selected_object: None,
            hovered_object: None,
            frame_selected: false,
            project: None,
            cell_edit: None,
            edit_blocked: false,
            drop_square: None,
            menu_square: None,
            square_drag: None,
            shown_in: None,
            land_object: None,
            forget_land_model: None,
        };
        view.rebuild_scene(library);
        view.frame(library);
        (view, problems)
    }

    /// Builds the world space scene and outlines from the cells, in the view's
    /// climate, with the buildings: their models and the boxes round their entrances.
    fn rebuild_scene(&mut self, library: &mut Arena2Library) {
        let mut objects: Vec<SceneObject> = Vec::new();
        let mut buildings = Vec::new();
        let mut person_of_object = HashMap::new();
        // The boxes of the doors drawn as dungeon doors that lead into their building's inside, by object.
        let mut doors_into_inside: HashMap<usize, Vec<(Vec3, Vec3)>> = HashMap::new();
        for (index, cell) in self.blocks.iter().enumerate() {
            let Some(block) = &cell.block else { continue };
            let scene = crate::exterior::cell_scene(block, self.climate, self.season, index, library);
            // The cell's scene is its ground (if it has one), its models, then its flats.
            let first_model = objects.len() + scene.objects.len() - block.models.len() - block.flats.len();
            objects.extend(
                scene
                    .objects
                    .into_iter()
                    .map(|object| SceneObject { position: object.position + cell.origin, ..object }),
            );
            // People outdoors go by their names.
            let first_flat = first_model + block.models.len();
            for flat_index in 0..block.flats.len() {
                let Some(person) = self.people.get(&(index, flat_index)) else { continue };
                let object = first_flat + flat_index;
                if let Some(name) = person.name.text() {
                    objects[object].name = name.to_string();
                }
                person_of_object.insert(object, person.clone());
            }
            for (record, building) in block.buildings.iter().enumerate() {
                let (data, name) = self
                    .building_data
                    .get(index)
                    .and_then(|data| data.get(record).cloned())
                    .unwrap_or((building.data, None));
                let models: Vec<usize> = building.models.clone().map(|model| first_model + model).collect();
                let mut entrances = Vec::new();
                // Doors drawn as dungeon doors that lead into the building's own inside are its entrances.
                let into_inside = self
                    .inside_door_cache
                    .entry((block.name.clone(), record))
                    .or_insert_with(|| dungeon_textured_entrances(block, record, library));
                for door in into_inside.iter() {
                    let object_index = first_model + door.model;
                    let matrix = objects[object_index].model_matrix();
                    entrances.push(
                        box_corners(door.minimum, door.maximum).map(|corner| matrix.transform_point3(corner)),
                    );
                    doors_into_inside.entry(object_index).or_default().push((door.minimum, door.maximum));
                }
                // A project cell's buildings show their doors before they have an inside, to build it to.
                if building.has_interior() || self.is_editable_cell() {
                    for &object_index in &models {
                        let object = &objects[object_index];
                        let crate::scene::SceneObjectKind::Model { model_id, .. } = object.kind else {
                            continue;
                        };
                        let doors = self
                            .door_box_cache
                            .entry(model_id)
                            .or_insert_with(|| ModelDoors::of(model_id, library));
                        let matrix = object.model_matrix();
                        entrances.extend(doors.building.iter().map(|&(minimum, maximum)| {
                            box_corners(minimum, maximum).map(|corner| matrix.transform_point3(corner))
                        }));
                    }
                }
                buildings.push(ExteriorBuilding {
                    block: index,
                    record,
                    data,
                    name,
                    has_interior: building.has_interior(),
                    summary: InteriorSummary::of(&building.interior),
                    objects: models,
                    entrances,
                });
            }
        }
        // Ids must be unique in the whole scene.
        for (number, object) in objects.iter_mut().enumerate() {
            object.id = number as u32 + 1;
        }
        // Gates stand open by day and shut at night, whichever way they are stored.
        let night = self.view_options.settlements.game_lighting;
        let gate = if night { CITY_GATE_SHUT_MODEL_ID } else { CITY_GATE_OPEN_MODEL_ID };
        for object in &mut objects {
            if let SceneObjectKind::Model { model_id, .. } = &mut object.kind {
                if is_city_gate(*model_id) {
                    *model_id = gate;
                }
            }
        }
        self.scene_at_night = night;
        self.dungeon_doors.clear();
        for (index, object) in objects.iter().enumerate() {
            let crate::scene::SceneObjectKind::Model { model_id, .. } = object.kind else { continue };
            let doors =
                self.door_box_cache.entry(model_id).or_insert_with(|| ModelDoors::of(model_id, library));
            let matrix = object.model_matrix();
            let into_inside = doors_into_inside.get(&index);
            self.dungeon_doors.extend(
                doors
                    .dungeon
                    .iter()
                    .filter(|door| !into_inside.is_some_and(|boxes| boxes.contains(door)))
                    .map(|&(minimum, maximum)| DungeonDoor {
                        object: index,
                        corners: box_corners(minimum, maximum).map(|corner| matrix.transform_point3(corner)),
                    }),
            );
        }
        self.doors_into_inside =
            doors_into_inside.into_iter().map(|(object, boxes)| (object, boxes.len())).collect();
        self.building_of_object = vec![None; objects.len()];
        for (building_index, building) in buildings.iter().enumerate() {
            for &object in &building.objects {
                self.building_of_object[object] = Some(building_index);
            }
        }
        self.buildings = buildings;
        self.person_of_object = person_of_object;
        self.scene = Scene { block_name: self.title.clone(), objects };
        self.outlines = self
            .blocks
            .iter()
            .map(|cell| RoomOutline { side: RMB_BLOCK_SIDE, ..RoomOutline::cell(cell.origin) })
            .collect();
        self.land_object = None;
        self.add_land(library);
    }

    /// For a project settlement: draws it on the land of its whole map
    /// pixel, shaped as its land is, in place of its cells' own flat ground;
    /// for a project outdoor cell, on its own land.
    fn add_land(&mut self, library: &mut Arena2Library) {
        let Some(key) = self.land_key() else { return };
        let Some(land) = self.land() else { return };
        let model_id = land_model(&key, &self.blocks, &land.grid, self.climate, self.season, library);
        if let Some(land) = self.land_mut() {
            land.remake = false;
        }
        self.forget_land_model = Some(model_id);
        for object in &mut self.scene.objects {
            if object.name == GROUND_NAME {
                object.visible = false;
            }
        }
        self.land_object = Some(self.scene.objects.len());
        self.scene.objects.push(SceneObject {
            id: self.scene.objects.len() as u32 + 1,
            name: GROUND_NAME.to_string(),
            // It belongs to no cell.
            group_index: usize::MAX,
            kind: SceneObjectKind::Model { model_id, data: Default::default() },
            position: Vec3::ZERO,
            rotation_degrees: Vec3::ZERO,
            visible: true,
            next: None,
            scale: None,
            prefab: None,
            folder: None,
        });
        self.building_of_object.push(None);
    }

    /// Makes the land's model again after the land changed.
    fn remake_land(&mut self, library: &mut Arena2Library) {
        let Some(key) = self.land_key() else { return };
        let Some(land) = self.land() else { return };
        self.forget_land_model =
            Some(land_model(&key, &self.blocks, &land.grid, self.climate, self.season, library));
        if let Some(land) = self.land_mut() {
            land.remake = false;
        }
    }

    /// Points the camera at the whole location (its cells, not the land round them).
    fn frame(&mut self, library: &mut Arena2Library) {
        let cells: Vec<usize> =
            (0..self.scene.objects.len()).filter(|&index| Some(index) != self.land_object).collect();
        if let Some((minimum, maximum)) = self.scene.bounds_of(&cells, library) {
            self.camera.frame_bounds(minimum, maximum);
        }
    }

    /// Draws the cells in another climate or season.
    fn set_climate(&mut self, climate: Climate, season: Season, library: &mut Arena2Library) {
        if climate != self.climate || season != self.season {
            self.climate = climate;
            self.season = season;
            self.rebuild_scene(library);
        }
    }

    /// Frees the GPU images.
    pub fn release(&mut self, render_state: &egui_wgpu::RenderState) {
        self.target.release(render_state);
        self.release_inside(render_state);
    }

    /// Adds the View menu entries.
    pub fn view_menu(&mut self, ui: &mut egui::Ui, library: &mut Arena2Library, options: &mut ViewOptions) {
        let label = match self.subject {
            ExteriorSubject::Settlement(_) | ExteriorSubject::Project(_) => "Frame settlement",
            ExteriorSubject::Cell(_) | ExteriorSubject::ProjectCell(_) => "Frame cell",
        };
        if ui.add(egui::Button::new(label).shortcut_text("Home")).clicked() {
            self.frame(library);
            ui.close_menu();
        }
        ui.separator();
        ui.checkbox(&mut options.show_building_entrances, "Building entrances")
            .on_hover_text("Green boxes round the entrances of the buildings that can be entered");
        ui.checkbox(&mut options.show_dungeon_entrances, "Dungeon entrances")
            .on_hover_text("Red boxes round the doors into the dungeon");
        super::room_editor::view_settings_menu(ui, &mut options.settlements);
    }

    /// Handles the view's keyboard shortcuts: Home frames the view, Escape clears the selection.
    pub fn handle_shortcuts(&mut self, context: &egui::Context, library: &mut Arena2Library) {
        self.handle_cell_shortcuts(context, library);
        if context.wants_keyboard_input() {
            return;
        }
        let frame_shortcut = egui::KeyboardShortcut::new(egui::Modifiers::NONE, egui::Key::Home);
        if context.input_mut(|input| input.consume_shortcut(&frame_shortcut)) {
            self.frame(library);
        }
        if context.input(|input| input.key_pressed(egui::Key::Escape)) {
            self.selected_object = None;
        }
    }

    /// The building object `index` belongs to, if any.
    fn building_of(&self, index: Option<usize>) -> Option<&ExteriorBuilding> {
        let building = (*self.building_of_object.get(index?)?)?;
        self.buildings.get(building)
    }

    /// What opening the inside of `building` asks the application for.
    fn interior_request(&self, building: &ExteriorBuilding) -> Option<ExteriorOpen> {
        let cell = self.blocks.get(building.block)?;
        let key = InteriorKey { block: cell.found_name.clone(), record: building.record };
        let place = self.settlement.as_ref().map(|settlement| BuildingPlace {
            location_index: settlement.index,
            location_name: settlement.name.clone(),
            region_index: settlement.region_index,
            region_name: settlement.region_name,
            index_in_region: settlement.index_in_region,
            building_key: building_key(cell.column, cell.row, building.record),
            data: building.data,
            name: building.name.clone(),
        });
        Some(ExteriorOpen::Interior { key, place, climate: self.climate })
    }

    /// The climate the cells are drawn in.
    pub fn climate(&self) -> Climate {
        self.climate
    }

    /// The season they are drawn in.
    pub fn season(&self) -> Season {
        self.season
    }

    /// Where a test of the location on its own starts the player (see
    /// [`crate::playtest`]): the clear spot nearest its middle, in metres
    /// from its south-west corner (x to the east, y to the north).
    pub fn test_spot(&self, library: &mut Arena2Library) -> glam::Vec2 {
        let columns = self.blocks.iter().map(|cell| cell.column + 1).max().unwrap_or(1);
        let rows = self.blocks.iter().map(|cell| cell.row + 1).max().unwrap_or(1);
        let size = glam::Vec2::new(columns as f32, rows as f32) * RMB_BLOCK_SIDE;
        let obstacles = crate::playtest::places::obstacles(&self.scene.objects, library);
        crate::playtest::places::clear_spot(&obstacles, size / 2.0, glam::Vec2::ZERO, size)
    }

    /// Name and kind, for example "Daggerfall (City, Daggerfall)", for the window title.
    pub fn description(&self, locations: &[LocationDefinition]) -> String {
        match &self.subject {
            ExteriorSubject::Settlement(index) => match locations.get(*index) {
                Some(location) => format!(
                    "{} ({}, {})",
                    location.name,
                    location.location_type.map_or("Location", |kind| kind.name()),
                    location.region_name
                ),
                None => self.title.clone(),
            },
            ExteriorSubject::Cell(name) => format!("{name} ({})", rmb_block_kind(name)),
            ExteriorSubject::ProjectCell(_) => format!("{} (your outdoor cell)", self.title),
            ExteriorSubject::Project(_) => match &self.project {
                Some(project) => {
                    let location = &project.location;
                    let kind = location.location_type.map_or("Location", |kind| kind.name());
                    let placement = &project.settlement.location;
                    match placement.map_pixel.is_some() || placement.replaces.is_some() {
                        true => format!("{} ({kind}, {})", location.name, location.region_name),
                        false => format!("{} ({kind}, not placed)", location.name),
                    }
                }
                None => self.title.clone(),
            },
        }
    }

    /// The status bar text.
    pub fn status_text(&self, custom_names: &CustomNames, locations: &[LocationDefinition]) -> String {
        let description = self.description(locations);
        if let Some(building) = self.building_of(self.hovered_object) {
            let hint = match (self.is_editable_cell(), building.has_interior) {
                (true, true) => "double-click to edit its inside",
                (true, false) => "double-click to build its inside",
                (false, true) => "double-click to look inside",
                (false, false) => "it has no inside",
            };
            return format!(
                "{description}: {} ({}) - {hint}",
                building.label(),
                building_type_name(building.data.building_type)
            );
        }
        match &self.subject {
            ExteriorSubject::Settlement(_) => {
                let hint = match self.hovered_block.and_then(|index| self.blocks.get(index)) {
                    Some(cell) => format!(
                        "{} ({}) - double-click to open it in a window of its own, right-click for more",
                        custom_names.room_label(&cell.found_name),
                        rmb_block_kind(&cell.found_name)
                    ),
                    None => "Hover a cell to highlight it, double-click to open it in a window of its own; \
                             double-click a building with a green entrance box to look inside, or a model with a \
                             red dungeon door to open the dungeon. Changing it offers to make a copy."
                        .to_string(),
                };
                format!("{description}: {} cells, read-only. {hint}", self.blocks.len())
            }
            ExteriorSubject::Project(_) => {
                let hint = match self.hovered_block.and_then(|index| self.blocks.get(index)) {
                    Some(cell) if cell.name.is_empty() => {
                        "An empty square - drag an outdoor cell from the project panel onto it".to_string()
                    }
                    Some(cell) => format!(
                        "{} ({}) - double-click to edit it in a window of its own, drag to move it to another \
                         square, Delete to empty its square, right-click for more",
                        custom_names.room_label(&cell.found_name),
                        rmb_block_kind(&cell.found_name)
                    ),
                    None => {
                        "Drag outdoor cells from the project panel onto its squares, and drag its cells from \
                             square to square; double-click a cell to edit it. Its name, type, size and place \
                             are in its properties."
                            .to_string()
                    }
                };
                format!("{description}: {} squares. {hint}", self.blocks.len())
            }
            ExteriorSubject::ProjectCell(_) => self.project_cell_status(),
            ExteriorSubject::Cell(_) if self.is_project_cell() => self.project_cell_status(),
            ExteriorSubject::Cell(_) => {
                format!(
                    "{description}, read-only. Drawn in the {} climate, in {}.",
                    self.climate.name.to_lowercase(),
                    self.season.name().to_lowercase()
                )
            }
        }
    }

    /// Draws the 3D view. Returns what the user asked for (opening the cell they double-clicked).
    pub fn show(&mut self, ui: &mut egui::Ui, resources: &mut EditorResources<'_>) -> Option<ExteriorOpen> {
        self.view_options = *resources.view_options;
        // The game's lighting shows night, when the gates are shut.
        if self.view_options.settlements.game_lighting != self.scene_at_night {
            self.rebuild_scene(resources.library);
        }
        // Whatever changed one of Daggerfall's own cells (in its properties, say) is put back.
        self.keep_read_only_cell(resources.library);
        let rect = ui.available_rect_before_wrap();
        let response = ui.allocate_rect(rect, egui::Sense::click_and_drag());
        if handle_camera_input(&mut self.camera, ui, &response) {
            self.last_pointer_position = None;
        }
        let projection = ViewportProjection::new(&self.camera, rect);
        // A settlement's cell dragged to another square: the square under the pointer.
        if let Some(drag) = self.square_drag.as_mut() {
            let to = response.interact_pointer_pos().or_else(|| response.hover_pos());
            let land = self.project.as_ref().map(|project| &project.land.grid);
            drag.to =
                to.and_then(|pointer| square_at(&self.camera, &self.blocks, land, &projection, pointer));
        }
        // With the Land tool on, the pointer shapes the land instead of picking things.
        self.sync_cell_land_tool();
        let land_edit = self.shape_land(ui, &response, &projection);
        let shaping = self.is_shaping_land();
        if shaping {
            (self.hovered_block, self.hovered_object) = (None, None);
            self.last_pointer_position = None;
        } else if !response.dragged() {
            let pointer_position = response.hover_pos();
            if pointer_position != self.last_pointer_position {
                self.last_pointer_position = pointer_position;
                (self.hovered_block, self.hovered_object) = match pointer_position {
                    Some(pointer) => self.under_pointer(&projection, pointer, resources.library),
                    None => (None, None),
                };
            }
        }
        // The land's model is made again after it changed, and the renderer drops the old one.
        if self.land().is_some_and(|land| land.remake) {
            self.remake_land(resources.library);
        }
        if let Some(model_id) = self.forget_land_model.take() {
            if let (Some(render_state), Some(renderer)) =
                (resources.render_state, resources.renderer.as_deref_mut())
            {
                renderer.forget_model(render_state, model_id, &[]);
            }
        }
        // A project outdoor cell is edited with the pointer; others are only looked at.
        let (placement_preview, click_used) = match self.is_project_cell() {
            true => self.edit_cell_in_view(ui, &response, &projection, resources),
            false => (Vec::new(), false),
        };
        if response.clicked_by(egui::PointerButton::Primary) && !self.is_project_cell() && !shaping {
            self.selected_object = self.hovered_object;
        }
        let selected_objects = self.objects_of_parts(&self.selected_parts());
        if std::mem::take(&mut self.frame_selected) {
            self.frame_selection(resources.library);
        }
        let is_settlement =
            matches!(self.subject, ExteriorSubject::Settlement(_) | ExteriorSubject::Project(_));
        // The building under the pointer (its cell and place, and its models), and the selected one.
        let hovered_building = self
            .building_of(self.hovered_object)
            .map(|building| ((building.block, building.record), building.objects.clone()));
        let selected_building =
            self.building_of(self.selected_object).map(|building| (building.block, building.record));
        // A building under the pointer is highlighted rather than its cell;
        // the square a dragged cell would land on is highlighted above all,
        // with the square a cell moved from the view comes from.
        let moved_from = self.square_drag.map(|drag| drag.from);
        let highlighted = self
            .drop_square
            .or(self.square_drag.and_then(|drag| drag.to))
            .or(self.list_hovered_block)
            .or(self.hovered_block.filter(|_| hovered_building.is_none() && self.square_drag.is_none()))
            .filter(|_| is_settlement);
        for (index, outline) in self.outlines.iter_mut().enumerate() {
            outline.highlighted = highlighted == Some(index) || moved_from == Some(index);
        }
        let hovered_key = hovered_building.as_ref().map(|(key, _)| *key);
        let highlighted_objects: Vec<usize> =
            hovered_building.map(|(_, objects)| objects).unwrap_or_default();
        let mut entrance_boxes: Vec<EntranceBox> = match self.view_options.show_building_entrances {
            true => self
                .buildings
                .iter()
                .flat_map(|building| {
                    let key = Some((building.block, building.record));
                    let highlighted = key == hovered_key || key == selected_building;
                    building.entrances.iter().map(move |&corners| EntranceBox {
                        corners,
                        highlighted,
                        kind: EntranceKind::Entrance,
                    })
                })
                .collect(),
            false => Vec::new(),
        };
        if self.view_options.show_dungeon_entrances {
            // A dungeon door is highlighted with its model, or with the building it is part of.
            let highlighted_objects = &highlighted_objects;
            entrance_boxes.extend(self.dungeon_doors.iter().map(|door| {
                let object = Some(door.object);
                let highlighted = object == self.hovered_object
                    || object == self.selected_object
                    || highlighted_objects.contains(&door.object)
                    || (selected_building.is_some()
                        && self.building_of(object).map(|building| (building.block, building.record))
                            == selected_building);
                EntranceBox { corners: door.corners, highlighted, kind: EntranceKind::DungeonEntrance }
            }));
        }
        let request = FrameRequest {
            scene: Some(&self.scene),
            camera: &self.camera,
            selected_object: self.selected_object,
            hovered_object: self.hovered_object,
            selected_objects: &selected_objects,
            hovered_objects: &[],
            highlighted_group: highlighted,
            highlighted_groups: &[],
            selected_groups: &[],
            placement_preview: &placement_preview,
            highlighted_objects: &highlighted_objects,
            context_scene: None,
            water_planes: &[],
            room_outlines: &self.outlines,
            settings: &self.view_options.settlements,
            grid_height: OUTLINE_HEIGHT,
            snap_grid_spacing: None,
            size_in_pixels: size_in_pixels(ui, rect),
            sky: None,
            dungeon_textures: None,
            climate_textures: Some(ClimateTextures::new(self.climate, self.season)),
            warned_objects: &[],
            entrance_boxes: &entrance_boxes,
            lighting: match self.view_options.settlements.game_lighting {
                true => crate::lighting::GameLighting::Night,
                false => crate::lighting::GameLighting::Off,
            },
        };
        paint_scene(ui, rect, resources, &mut self.target, &request);
        let square_edit = self.edit_squares(ui, &response, &projection, resources.custom_names);
        // Where a building dragged from the project panel would be put.
        if let Some(point) = self.building_drop_point().and_then(|point| projection.world_to_screen(point)) {
            let stroke = egui::Stroke::new(2.0_f32, ui.visuals().selection.stroke.color);
            ui.painter_at(rect).circle_stroke(point, 10.0, stroke);
            ui.painter_at(rect).text(
                point + egui::vec2(14.0, -8.0),
                egui::Align2::LEFT_BOTTOM,
                "Drop to add this building here",
                egui::FontId::proportional(13.0),
                egui::Color32::WHITE,
            );
        }

        // The hovered building's name, or else the hovered cell's, next to the pointer.
        let hovered = self.hovered_block.filter(|_| is_settlement).and_then(|index| self.blocks.get(index));
        let editable = self.is_editable_cell();
        let label = match (self.building_of(self.hovered_object), hovered) {
            (Some(building), _) => Some(match (editable, building.has_interior) {
                (true, true) => format!("{}\nDouble-click to edit its inside", building.label()),
                (true, false) => format!("{}\nDouble-click to build its inside", building.label()),
                (false, true) => format!("{}\nDouble-click to look inside", building.label()),
                (false, false) => format!("{}\nIt has no inside", building.label()),
            }),
            (None, Some(cell)) if !cell.name.is_empty() => Some(format!(
                "{} ({})\nDouble-click to {} this cell",
                resources.custom_names.room_label(&cell.found_name),
                rmb_block_kind(&cell.found_name),
                if self.project.is_some() { "edit" } else { "open" }
            )),
            (None, _) => None,
        };
        // A cell being moved says where it goes instead, and the land brush what it does.
        let label = match self.square_drag {
            Some(drag) => Some(self.square_drag_label(drag, resources.custom_names)),
            None => label,
        };
        let label = match shaping {
            true => self.draw_brush(ui, rect, &projection),
            false => label,
        };
        let pointer = response.hover_pos().or_else(|| response.interact_pointer_pos());
        if let (Some(label), Some(pointer)) = (label, pointer) {
            ui.painter_at(rect).text(
                pointer + egui::vec2(16.0, 16.0),
                egui::Align2::LEFT_TOP,
                label,
                egui::FontId::proportional(13.0),
                egui::Color32::WHITE,
            );
        }

        if let Some(edit) = land_edit.or(square_edit) {
            return Some(edit);
        }
        // Painting or placing in a project outdoor cell, or shaping the land, does not open anything.
        if click_used
            || shaping
            || !self.cell_selects()
            || !response.double_clicked_by(egui::PointerButton::Primary)
        {
            return None;
        }
        // A building of a project outdoor cell opens its inside to edit.
        if self.is_editable_cell() {
            if let Some(record) = self.building_of(self.hovered_object).map(|building| building.record) {
                self.open_inside(record, resources.library);
                return None;
            }
        }
        // A building with an inside opens it, a dungeon door the dungeon; anything else in a settlement opens its cell.
        if let Some(building) = self.building_of(self.hovered_object).filter(|building| building.has_interior)
        {
            return self.interior_request(building);
        }
        if let Some(object) =
            self.hovered_object.filter(|&object| self.dungeon_doors.iter().any(|door| door.object == object))
        {
            match (&self.subject, &self.project) {
                (ExteriorSubject::Settlement(location), _) => {
                    return Some(ExteriorOpen::DungeonUnder(*location))
                }
                (ExteriorSubject::Project(_), Some(project)) => {
                    if let Some(dungeon) = &project.settlement.location.dungeon {
                        return Some(ExteriorOpen::DaggerfallDungeon(dungeon.clone()));
                    }
                }
                _ => {}
            }
            let _ = object;
        }
        // A settlement's cell opens in a window of its own, as a dungeon's cell does.
        let square =
            self.hovered_block.filter(|&square| self.square_cell(square).is_some() && is_settlement)?;
        Some(ExteriorOpen::EditCell(square))
    }

    /// Shapes the land of a project settlement or project outdoor cell with
    /// the pointer while its Land tool is on: holding the left button works
    /// the brush on the land under the pointer (Shift swaps raising and
    /// lowering), [ and ] make the brush smaller and larger, and Ctrl+Z and
    /// Ctrl+Y undo and redo. Returns the settlement with its new land after a
    /// stroke, an undo or a redo (a cell keeps its new land itself).
    fn shape_land(
        &mut self,
        ui: &egui::Ui,
        response: &egui::Response,
        projection: &ViewportProjection,
    ) -> Option<ExteriorOpen> {
        let pointer = response.hover_pos().or_else(|| response.interact_pointer_pos());
        let ray = pointer.map(|pointer| {
            self.camera.ray_through(projection.screen_to_ndc(pointer), aspect_ratio(projection.rect))
        });
        let land = self.land_mut()?;
        if !land.shaping {
            land.brush_point = None;
            land.stroke = None;
            return None;
        }
        let mut changed = false;
        if !ui.ctx().wants_keyboard_input() {
            use egui::{Key, KeyboardShortcut, Modifiers};
            let shortcut = |modifiers, key| KeyboardShortcut::new(modifiers, key);
            let (redo, undo, smaller, larger) = ui.input_mut(|input| {
                // Ctrl+Shift+Z first: Ctrl+Z would match it too.
                let redo = input.consume_shortcut(&shortcut(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z))
                    || input.consume_shortcut(&shortcut(Modifiers::COMMAND, Key::Y));
                let undo = input.consume_shortcut(&shortcut(Modifiers::COMMAND, Key::Z));
                (redo, undo, input.key_pressed(Key::OpenBracket), input.key_pressed(Key::CloseBracket))
            });
            if land.stroke.is_none() && (undo || redo) {
                changed = land.undo(redo);
            }
            let reach = &mut land.brush.radius;
            if smaller {
                *reach = (*reach / 1.25).max(*BRUSH_REACH.start());
            }
            if larger {
                *reach = (*reach * 1.25).min(*BRUSH_REACH.end());
            }
        }
        // The brush follows the land as it was when the stroke began, not the land it raises.
        let followed = land.stroke.as_ref().unwrap_or(&land.grid);
        land.brush_point = ray.and_then(|ray| followed.ray_hit(&ray));
        let painting = response.is_pointer_button_down_on() && ui.input(|input| input.pointer.primary_down());
        if painting {
            if land.stroke.is_none() {
                land.stroke = Some(land.grid.clone());
                // Flattening brings the land to where the stroke begins.
                land.brush.target = match land.brush.tool {
                    LandTool::Flatten => land.brush_point.map_or(0.0, |point| point.y),
                    _ => land.set_height,
                };
                land.remember();
            }
            if let Some(point) = land.brush_point {
                let mut brush = land.brush;
                if ui.input(|input| input.modifiers.shift) {
                    brush.tool = match brush.tool {
                        LandTool::Raise => LandTool::Lower,
                        LandTool::Lower => LandTool::Raise,
                        tool => tool,
                    };
                }
                let seconds = ui.input(|input| input.stable_dt).min(0.1);
                land.remake |= land.grid.paint(&brush, Vec2::new(point.x, point.z), seconds);
            }
            ui.ctx().request_repaint();
        } else if land.stroke.take().is_some() {
            changed = land.store();
        }
        match changed {
            true => self.land_changed(),
            false => None,
        }
    }

    /// Draws the land brush's ring on the land under the pointer. Returns
    /// what to say next to the pointer.
    fn draw_brush(&self, ui: &egui::Ui, rect: egui::Rect, projection: &ViewportProjection) -> Option<String> {
        let land = self.land()?;
        let Some(point) = land.brush_point else {
            return Some("Point at the land to shape it".to_string());
        };
        let (grid, middle) = (&land.grid, Vec2::new(point.x, point.z));
        const STEPS: usize = 64;
        let ring: Vec<egui::Pos2> = (0..STEPS)
            .filter_map(|step| {
                let angle = step as f32 / STEPS as f32 * std::f32::consts::TAU;
                let at = middle + Vec2::new(angle.cos(), angle.sin()) * land.brush.radius;
                projection.world_to_screen(Vec3::new(at.x, grid.height_at(at) + 0.1, at.y))
            })
            .collect();
        let painter = ui.painter_at(rect);
        let stroke = egui::Stroke::new(2.0_f32, BRUSH_COLOR);
        match ring.len() == STEPS {
            true => painter.add(egui::Shape::closed_line(ring, stroke)),
            false => painter.add(egui::Shape::line(ring, stroke)),
        };
        let height = grid.height_at(middle);
        if let Some(centre) = projection.world_to_screen(Vec3::new(point.x, height + 0.1, point.z)) {
            painter.circle_filled(centre, 3.0, BRUSH_COLOR);
        }
        let tool = land.brush.tool;
        let what = match tool {
            LandTool::Raise => "Raise (Shift lowers)".to_string(),
            LandTool::Lower => "Lower (Shift raises)".to_string(),
            LandTool::Flatten if land.stroke.is_some() => format!("Flatten to {:+.1} m", land.brush.target),
            LandTool::SetHeight => format!("Set height to {:+.1} m", land.set_height),
            tool => tool.name().to_string(),
        };
        Some(format!("{what}\nLand here: {height:+.1} m"))
    }

    /// Does what a button of the land's tools does. Returns the settlement
    /// with its new land, if it changed (a cell keeps its new land itself).
    pub(super) fn press_land_button(&mut self, button: LandButton) -> Option<ExteriorOpen> {
        let town = self.project.as_ref().map(|project| {
            (project.settlement.width as i32 * CELL_TILES, project.settlement.height as i32 * CELL_TILES)
        });
        let land = self.land_mut()?;
        let changed = match button {
            LandButton::Undo => land.undo(false),
            LandButton::Redo => land.undo(true),
            LandButton::LevelTown => match town {
                Some(corners) => land.change(|grid| grid.level((0, 0), corners)),
                None => false,
            },
            LandButton::Clear => land.clear(),
        };
        match changed {
            true => self.land_changed(),
            false => None,
        }
    }

    /// The Land section of a project settlement's properties: the Land
    /// tool and its brush, undoing, and putting the land back.
    fn show_land(&mut self, ui: &mut egui::Ui, action: &mut Option<ExteriorOpen>) {
        let Some(project) = self.project.as_mut() else { return };
        let mut pressed = None;
        egui::CollapsingHeader::new("Land").id_salt("project_settlement_land").default_open(true).show(
            ui,
            |ui| {
                let land = &mut project.land;
                ui.toggle_value(&mut land.shaping, "⛰ Shape the land").on_hover_text(
                    "While this is on, holding the left button in the view shapes the land under the brush, \
                 instead of moving cells; the right button still turns the view. [ and ] change the \
                 brush's size, and Ctrl+Z undoes.",
                );
                pressed = land_tools(ui, land, true);
            },
        );
        if let Some(edit) = pressed.and_then(|button| self.press_land_button(button)) {
            *action = Some(edit);
        }
    }

    /// What a cell being moved to another square says next to the pointer.
    fn square_drag_label(&self, drag: SquareDrag, custom_names: &CustomNames) -> String {
        let label = |square: usize| {
            self.square_cell(square).map(|name| custom_names.room_label(name)).unwrap_or_default()
        };
        let moved = label(drag.from);
        match drag.to {
            None => format!("{moved}\nDrop on a square of the settlement"),
            Some(to) if to == drag.from => format!("{moved}\nDrag to another square"),
            Some(to) => match self.square_cell(to) {
                Some(_) => format!("{moved}\nDrop to swap it with {}", label(to)),
                None => format!("{moved}\nDrop to move it here"),
            },
        }
    }

    /// For a settlement, what is done to its squares in the view, as a
    /// dungeon's cells are moved in the dungeon view: an outdoor cell dragged
    /// from the project panel is dropped onto the square under the pointer, a
    /// cell dragged from its square goes to another (swapping places with
    /// the cell there), Delete empties the square under the pointer, and a
    /// square's right-click menu offers the rest. Returns a project
    /// settlement as changed; one of Daggerfall's is not changed, and the
    /// attempt is recorded (see [`Self::take_blocked_edit`]).
    fn edit_squares(
        &mut self,
        ui: &egui::Ui,
        response: &egui::Response,
        projection: &ViewportProjection,
        custom_names: &mut CustomNames,
    ) -> Option<ExteriorOpen> {
        if !matches!(self.subject, ExteriorSubject::Settlement(_) | ExteriorSubject::Project(_)) {
            return None;
        }
        let hovered_block = self.hovered_block;
        let mut edited = None;
        // An outdoor cell dragged from the panel, over the view.
        let dragged = egui::DragAndDrop::payload::<DragPayload>(ui.ctx())
            .and_then(|payload| match payload.as_ref() {
                DragPayload::Daggerfall(OpenedItem::DaggerfallOutdoorCell(name)) => {
                    Some(SettlementCell::daggerfall(name))
                }
                // One of the project's outdoor cells (the application checks it is one).
                DragPayload::Project(id) => Some(SettlementCell {
                    block_name: crate::project::outdoor_block_name(*id),
                    cell: Some(*id),
                }),
                _ => None,
            })
            .filter(|_| response.contains_pointer());
        self.drop_square = dragged.as_ref().and(hovered_block);
        if let Some(square_cell) = dragged {
            if ui.input(|input| input.pointer.any_released()) {
                if let Some(square) = hovered_block {
                    edited = self.change_squares(|cells| {
                        if let Some(cell) = cells.get_mut(square) {
                            *cell = square_cell;
                        }
                    });
                }
                egui::DragAndDrop::clear_payload(ui.ctx());
                self.drop_square = None;
            }
        }

        // A cell dragged from its square to another.
        if response.drag_started_by(egui::PointerButton::Primary)
            && self.drop_square.is_none()
            && !self.is_shaping_land()
        {
            let start =
                ui.input(|input| input.pointer.press_origin()).or_else(|| response.interact_pointer_pos());
            let from = start.and_then(|pointer| {
                square_at(&self.camera, &self.blocks, self.land_grid(), projection, pointer)
            });
            self.square_drag = from
                .filter(|&square| self.square_cell(square).is_some())
                .map(|from| SquareDrag { from, to: Some(from) });
        }
        if response.drag_stopped() {
            if let Some(drag) = self.square_drag.take() {
                if let Some(to) = drag.to.filter(|&to| to != drag.from) {
                    edited = self.change_squares(|cells| {
                        if drag.from < cells.len() && to < cells.len() {
                            cells.swap(drag.from, to);
                        }
                    });
                }
            }
        }

        // Delete empties the square under the pointer, in the view or in the cell list.
        let target = match response.contains_pointer() {
            true => hovered_block,
            false => self.list_hovered_block,
        };
        if let Some(square) =
            target.filter(|&square| self.square_cell(square).is_some() && self.square_drag.is_none())
        {
            if !ui.ctx().wants_keyboard_input()
                && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Delete))
            {
                edited = self.change_squares(|cells| {
                    if let Some(cell) = cells.get_mut(square) {
                        *cell = SettlementCell::default();
                    }
                });
            }
        }

        if response.secondary_clicked() {
            self.menu_square = hovered_block;
        }
        let menu_square = self.menu_square;
        // A project cell is named in the project panel; Daggerfall's cells get the user's own names.
        let project_cell = menu_square
            .and_then(|square| self.project.as_ref()?.settlement.cells.get(square)?.cell)
            .is_some();
        let is_project = self.project.is_some();
        let mut emptied = None;
        response.context_menu(|ui| {
            let Some((square, cell)) = menu_square.and_then(|square| Some((square, self.blocks.get(square)?)))
            else {
                ui.label("Right-click a square of the settlement");
                return;
            };
            ui.label(egui::RichText::new(format!("Column {}, row {}", cell.column + 1, cell.row + 1)).weak());
            if cell.name.is_empty() {
                ui.label("Empty: drag an outdoor cell from the project panel onto it");
                return;
            }
            ui.strong(&cell.found_name);
            if !project_cell {
                show_room_name_field(ui, &cell.found_name, custom_names);
            }
            ui.separator();
            let (label, hover) = match is_project {
                true => ("Edit this cell…", "Edits the cell in a window of its own (or double-click it)"),
                false => (
                    "Open this cell…",
                    "Opens the cell in a window of its own (or double-click it); changing it there offers to copy \
                     it and the settlement",
                ),
            };
            if ui.button(label).on_hover_text(hover).clicked() {
                edited = Some(ExteriorOpen::EditCell(square));
                ui.close_menu();
            }
            if ui
                .button("Open on its own")
                .on_hover_text("Opens the cell alone in the main window, with where it is used")
                .clicked()
            {
                edited = Some(ExteriorOpen::Cell(cell.found_name.clone()));
                ui.close_menu();
            }
            ui.separator();
            if ui
                .button("Empty this square")
                .on_hover_text(
                    "Takes the cell out of the settlement (Delete); drag another onto the square to fill it",
                )
                .clicked()
            {
                emptied = Some(square);
                ui.close_menu();
            }
        });
        if let Some(square) = emptied {
            edited = self.change_squares(|cells| {
                if let Some(cell) = cells.get_mut(square) {
                    *cell = SettlementCell::default();
                }
            });
        }
        edited
    }

    /// The project settlement shown with `change` made to its squares, for
    /// the application to make it so. One of Daggerfall's settlements is not
    /// changed: the attempt is recorded instead (see [`Self::take_blocked_edit`]).
    fn change_squares(&mut self, change: impl FnOnce(&mut Vec<SettlementCell>)) -> Option<ExteriorOpen> {
        let Some(project) = self.project.as_ref() else {
            self.edit_blocked = true;
            return None;
        };
        let mut settlement = project.settlement.clone();
        change(&mut settlement.cells);
        (settlement != project.settlement).then(|| ExteriorOpen::EditSettlement(Box::new(settlement)))
    }

    /// The cell and the object under the pointer: the cell owning the object
    /// hit, or else the one whose square the pointer is over.
    fn under_pointer(
        &self,
        projection: &ViewportProjection,
        pointer: egui::Pos2,
        library: &mut Arena2Library,
    ) -> (Option<usize>, Option<usize>) {
        let ray = self.camera.ray_through(projection.screen_to_ndc(pointer), aspect_ratio(projection.rect));
        let settings = &self.view_options.settlements;
        let options = PickOptions {
            ignore_back_faces: settings.cull_back_faces,
            include_models: settings.show_models,
            include_flats: settings.show_flats,
            include_lights: false,
            camera_right: self.camera.right(),
        };
        if let Some(hit) = pick_object(&self.scene, library, &ray, &options) {
            // The land round a project settlement is part of the cell over it, if any.
            if Some(hit.object_index) == self.land_object {
                return (square_of_point(&self.blocks, ray.point_at(hit.distance)), None);
            }
            // The ground is part of its cell but not an object to select.
            let object = &self.scene.objects[hit.object_index];
            let selectable = object.name != GROUND_NAME;
            return (Some(object.group_index), selectable.then_some(hit.object_index));
        }
        (square_at(&self.camera, &self.blocks, self.land_grid(), projection, pointer), None)
    }

    /// Draws the properties panel on the right of `context`. Call it before [`Self::show`].
    pub fn show_properties(
        &mut self,
        context: &egui::Context,
        details: &ExteriorDetails<'_>,
        custom_names: &mut CustomNames,
        library: &mut Arena2Library,
    ) -> Option<ExteriorOpen> {
        let mut action = None;
        let exterior_properties_id = self.panel_id("exterior_properties");
        egui::SidePanel::right(exterior_properties_id).resizable(true).default_width(280.0).show(
            context,
            |ui| {
                ui.heading("Properties");
                ui.separator();
                if self.selected_object.is_some() {
                    egui::ScrollArea::vertical().id_salt("exterior_selected_scroll").show(ui, |ui| {
                        self.show_selected_parts(ui, library);
                        self.show_selected_object(ui, details, &mut action);
                    });
                    return;
                }
                match self.subject.clone() {
                    ExteriorSubject::ProjectCell(_) => {
                        egui::ScrollArea::vertical().id_salt("project_cell_scroll").show(ui, |ui| {
                            self.show_project_cell_properties(ui, details, library, &mut action);
                        });
                    }
                    ExteriorSubject::Settlement(index) => {
                        if let Some(location) = details.locations.get(index) {
                            self.show_settlement_properties(
                                ui,
                                location,
                                details,
                                custom_names,
                                library,
                                &mut action,
                            );
                        }
                    }
                    ExteriorSubject::Cell(name) => {
                        self.show_cell_properties(ui, &name, details, custom_names, library, &mut action);
                    }
                    ExteriorSubject::Project(_) => {
                        if let Some(location) = self.project.as_ref().map(|project| project.location.clone())
                        {
                            self.show_settlement_properties(
                                ui,
                                &location,
                                details,
                                custom_names,
                                library,
                                &mut action,
                            );
                        }
                    }
                }
            },
        );
        action
    }

    /// For a selected model with doors into a dungeon, where they lead.
    fn show_dungeon_door(
        &self,
        ui: &mut egui::Ui,
        index: usize,
        details: &ExteriorDetails<'_>,
        action: &mut Option<ExteriorOpen>,
    ) {
        let doors = self.dungeon_doors.iter().filter(|door| door.object == index).count();
        let into_inside = self.doors_into_inside.get(&index).copied().unwrap_or(0);
        if doors > 0 {
            ui.add_space(6.0);
            ui.strong("Dungeon entrance").on_hover_text(
                "Faces of this model drawn as a dungeon door (boxed in red): the player goes into the location's \
                 dungeon through them. Double-click the model to open the dungeon.",
            );
            egui::Grid::new("exterior_dungeon_door").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
                ui.label("Doors");
                ui.label(doors.to_string());
                ui.end_row();
                ui.label("Leads into");
                self.dungeon_links(ui, details, action);
                ui.end_row();
            });
        }
        if into_inside > 0 {
            ui.add_space(6.0);
            ui.strong("Doors into its rooms").on_hover_text(
                "Faces of this model drawn as a dungeon door that stand where an exit of the building's own inside \
                 is: the data means them as doors into the building (boxed in green)",
            );
            egui::Grid::new("exterior_doors_into_inside").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
                ui.label("Doors");
                ui.label(into_inside.to_string());
                ui.end_row();
                ui.label("In the game").on_hover_text("Daggerfall Unity tells doors apart by their texture alone");
                ui.add(
                    egui::Label::new(
                        "Drawn as dungeon doors, so Daggerfall Unity takes the player into the location's dungeon \
                         through them instead",
                    )
                    .wrap(),
                );
                ui.end_row();
            });
        }
    }

    /// The dungeon a dungeon door leads into: the settlement's, or those of
    /// the locations built with the cell; each a link to open it.
    fn dungeon_links(
        &self,
        ui: &mut egui::Ui,
        details: &ExteriorDetails<'_>,
        action: &mut Option<ExteriorOpen>,
    ) {
        let dungeons: Vec<(usize, &str)> = match &self.subject {
            ExteriorSubject::Settlement(_) | ExteriorSubject::Project(_) => {
                details.dungeon.into_iter().collect()
            }
            ExteriorSubject::Cell(_) | ExteriorSubject::ProjectCell(_) => details.cell_dungeons.to_vec(),
        };
        if dungeons.is_empty() {
            let text = match self.subject {
                ExteriorSubject::Settlement(_) | ExteriorSubject::Project(_) => "The location's dungeon",
                ExteriorSubject::Cell(_) | ExteriorSubject::ProjectCell(_) => {
                    "The dungeon of each location built with this cell"
                }
            };
            ui.add(egui::Label::new(text).wrap());
            return;
        }
        ui.vertical(|ui| {
            for &(dungeon_index, name) in dungeons.iter().take(LISTED_CELL_DUNGEONS) {
                if ui.link(name).on_hover_text("Open the dungeon").clicked() {
                    *action = Some(ExteriorOpen::Dungeon(dungeon_index));
                }
            }
            if dungeons.len() > LISTED_CELL_DUNGEONS {
                ui.label(
                    egui::RichText::new(format!(
                        "and {} more (see Used in)",
                        dungeons.len() - LISTED_CELL_DUNGEONS
                    ))
                    .weak(),
                );
            }
        });
    }

    /// The properties of the selected object: what it is and, for a
    /// building, what the game makes of it here and what is inside.
    fn show_selected_object(
        &mut self,
        ui: &mut egui::Ui,
        details: &ExteriorDetails<'_>,
        action: &mut Option<ExteriorOpen>,
    ) {
        let references = details.references;
        let Some(index) = self.selected_object.filter(|&index| index < self.scene.objects.len()) else {
            return;
        };
        let mut clear = false;
        ui.horizontal(|ui| {
            ui.strong("Selected object");
            clear = ui
                .small_button("Back")
                .on_hover_text("Clear the selection and show the properties (Esc)")
                .clicked();
            if ui.small_button("Frame").on_hover_text("Point the camera at it (its whole building)").clicked()
            {
                self.frame_selected = true;
            }
        });
        object_rows(
            ui,
            "exterior_object",
            &self.scene.objects[index],
            references,
            ObjectPlace::Outdoors,
            self.person_of_object.get(&index),
        );
        self.show_dungeon_door(ui, index, details, action);
        if matches!(self.scene.objects[index].kind, SceneObjectKind::Model { model_id, .. } if is_city_gate(model_id))
        {
            ui.add_space(6.0);
            ui.strong("City gate")
                .on_hover_text("Daggerfall Unity opens and shuts it by the hour (DaggerfallCityGate)");
            egui::Grid::new("exterior_city_gate").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
                ui.label("Open");
                ui.label("6:00 to 18:00");
                ui.end_row();
                ui.label("At night");
                ui.add(
                    egui::Label::new(
                        "Shut: Daggerfall Unity draws model 447 instead of the open gate's 446 (View > Game \
                         lighting shows it shut)",
                    )
                    .wrap(),
                );
                ui.end_row();
            });
        }
        if let Some(building) = self.building_of(Some(index)) {
            ui.add_space(6.0);
            ui.strong("Building").on_hover_text("The building this model is part of");
            egui::Grid::new("exterior_building").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
                if self.settlement.is_some() {
                    ui.label("Name").on_hover_text(
                        "What Daggerfall Unity calls the building in this settlement, from its name seed, \
                         type and faction",
                    );
                    match &building.name {
                        Some(name) => ui.strong(name),
                        None if crate::buildings::is_named_building(building.data.building_type) => ui.label(
                            egui::RichText::new(
                                "Needs Daggerfall Unity's folder (File > Set Daggerfall Unity folder…)",
                            )
                            .weak(),
                        ),
                        None => {
                            ui.label(egui::RichText::new("None: the game does not name this kind").weak())
                        }
                    };
                    ui.end_row();
                }
                ui.label("Type");
                ui.label(building_type_name(building.data.building_type));
                ui.end_row();
                if self.settlement.is_some() {
                    ui.label("Quality")
                        .on_hover_text("How good the building is (1 to 20): a shop's wares and prices");
                    ui.label(format!("{} of 20", building.data.quality));
                    ui.end_row();
                    ui.label("Faction").on_hover_text("The faction the building belongs to (FACTION.TXT)");
                    ui.add(egui::Label::new(faction_label(building.data.faction_id, references)).wrap());
                    ui.end_row();
                    faction_groups_row(ui, building.data.faction_id, references);
                }
                if let Some(cell) = self.blocks.get(building.block) {
                    ui.label("Cell")
                        .on_hover_text("The outdoor cell it stands in, and its place in the cell");
                    ui.label(format!("{}, building {}", cell.found_name, building.record + 1));
                    ui.end_row();
                    if self.settlement.is_some() {
                        ui.label("Building key").on_hover_text(
                            "How quests and saved games refer to the building in this settlement \
                             (BuildingDirectory.MakeBuildingKey): its cell's column and row on the settlement's \
                             grid, and its place in the cell",
                        );
                        ui.label(building_key_label(building_key(cell.column, cell.row, building.record)));
                        ui.end_row();
                    }
                }
                if building.has_interior {
                    ui.label("Open").on_hover_text(
                        "When the player can walk in without picking the lock, as Daggerfall Unity decides it \
                         (PlayerActivate.BuildingIsUnlocked). Any building is open to its owner, and a \
                         residence while a quest sends the player there.",
                    );
                    let access = building_access(building.data.building_type, building.data.faction_id);
                    ui.add(egui::Label::new(access.describe()).wrap());
                    ui.end_row();
                    let quality = self.settlement.as_ref().map(|_| building.data.quality);
                    shop_stock_row(ui, building.data.building_type, quality);
                    if people_leave_when_closed(building.data.building_type) && building.summary.people > 0 {
                        ui.label("People").on_hover_text(
                            "Daggerfall Unity takes the people out of a closed shop, and out of other buildings \
                             that keep hours while they are closed (not for members of the guild a guild hall \
                             or house belongs to)",
                        );
                        ui.label("Away while it is closed");
                        ui.end_row();
                    }
                }
                ui.label("Inside");
                match building.has_interior {
                    true => {
                        let summary = building.summary;
                        let count = |count: usize, one: &str, many: &str| {
                            format!("{count} {}", if count == 1 { one } else { many })
                        };
                        let text = [
                            count(summary.models, "model", "models"),
                            count(summary.people, "person", "people"),
                            count(summary.doors, "inside door", "inside doors"),
                            count(
                                summary.quest_markers + summary.quest_item_markers,
                                "quest marker",
                                "quest markers",
                            ),
                        ]
                        .join(", ");
                        ui.add(egui::Label::new(text).wrap());
                    }
                    false => {
                        ui.label(egui::RichText::new("None: it cannot be entered").weak());
                    }
                }
                ui.end_row();
            });
            // A project cell's buildings have Edit inside… with their fields instead.
            if building.has_interior && !self.is_editable_cell() {
                ui.add_space(4.0);
                let button = ui.button("Look inside").on_hover_text(
                    "Opens the building's inside in a window of its own (or double-click the building). The \
                     green box shows its entrance.",
                );
                if button.clicked() {
                    *action = self.interior_request(building);
                }
            }
        }
        if clear {
            self.selected_object = None;
            self.clear_cell_selection();
        }
    }

    /// The town map of the cells, as the game shows it, with what its colours mean.
    fn show_town_map(&mut self, ui: &mut egui::Ui) {
        ui.add_space(6.0);
        egui::CollapsingHeader::new("Town map").id_salt("exterior_town_map").default_open(true).show(
            ui,
            |ui| {
                let texture = self.town_map.get_or_insert_with(|| {
                    super::kept_texture::KeptTexture::new(ui.ctx().load_texture(
                        "town_map",
                        town_map_image(&self.blocks),
                        egui::TextureOptions::NEAREST,
                    ))
                });
                let [width, height] = texture.size().map(|side| side as f32);
                // Drawn at whole pixels, as large as fits.
                let scale = (ui.available_width() / width).clamp(1.0, 4.0).floor();
                let response = ui
                    .add(
                        egui::Image::new((texture.id(), egui::vec2(width, height) * scale))
                            .sense(egui::Sense::hover()),
                    )
                    .on_hover_text_at_pointer("The map the player sees in town, north up");
                if let Some(pointer) = response.hover_pos() {
                    let pixel = (pointer - response.rect.min) / scale;
                    if let Some(kind) = town_map_pixel(&self.blocks, pixel.x as usize, pixel.y as usize) {
                        response.on_hover_text_at_pointer(building_type_name(kind));
                    }
                }
                ui.horizontal_wrapped(|ui| {
                    for (color, label) in TOWN_MAP_LEGEND {
                        let (rect, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
                        ui.painter().rect_filled(rect, 1.0, color);
                        ui.label(label);
                    }
                });
            },
        );
    }

    /// The settlement's named buildings, by name: clicking one selects it.
    fn show_named_buildings(&mut self, ui: &mut egui::Ui, action: &mut Option<ExteriorOpen>) {
        let mut named: Vec<(String, usize)> = self
            .buildings
            .iter()
            .enumerate()
            .filter(|(_, building)| crate::buildings::is_named_building(building.data.building_type))
            .map(|(index, building)| {
                (format!("{} · {}", building.label(), building_type_name(building.data.building_type)), index)
            })
            .collect();
        named.sort();
        egui::CollapsingHeader::new(format!("Named buildings ({})", named.len()))
            .id_salt("settlement_named_buildings")
            .show(ui, |ui| {
                if named.is_empty() {
                    ui.label(egui::RichText::new("None").weak());
                }
                for (label, index) in named {
                    let building = &self.buildings[index];
                    let hint = match building.has_interior {
                        true => "Click to select it, double-click to look inside",
                        false => "Click to select it",
                    };
                    let response = ui.selectable_label(false, label).on_hover_text(hint);
                    if response.clicked() {
                        self.selected_object = building.objects.first().copied();
                        self.frame_selected = true;
                    }
                    if response.double_clicked() && building.has_interior {
                        *action = self.interior_request(building);
                    }
                }
            });
    }

    /// The properties of a settlement: what and where it is, its buildings and its cells.
    fn show_settlement_properties(
        &mut self,
        ui: &mut egui::Ui,
        location: &LocationDefinition,
        details: &ExteriorDetails<'_>,
        custom_names: &CustomNames,
        library: &mut Arena2Library,
        action: &mut Option<ExteriorOpen>,
    ) {
        let is_project = self.project.is_some();
        if is_project {
            self.show_project_settlement(ui, details, action);
            self.show_land(ui, action);
            ui.add_space(8.0);
            ui.strong("In the game")
                .on_hover_text("What the game makes of the settlement where it is placed");
        } else {
            let copy = ui.button("Make an editable copy").on_hover_text(
                "Adds a copy of this settlement to your project, to change its cells, name, type and size \
                 and place it in the world",
            );
            if copy.clicked() {
                *action = Some(ExteriorOpen::CopyToProject);
            }
            ui.add_space(4.0);
        }
        // Not placed yet, a project settlement has no region or ids of its own.
        let placed = self.project.as_ref().is_none_or(|project| {
            project.settlement.location.map_pixel.is_some() || project.settlement.location.replaces.is_some()
        });
        egui::Grid::new("settlement_property_grid").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
            if !is_project {
                ui.label("Name");
                ui.label(&location.name);
                ui.end_row();
            }

            ui.label("Region");
            ui.label(if placed { location.region_name } else { "Not placed yet" });
            ui.end_row();

            if placed {
                ruler_row(ui, location.region_index, details.references);
            }

            if !is_project {
                ui.label("Type")
                    .on_hover_text("The kind of location, which decides its icon on the travel map");
                ui.label(location.location_type.map_or("Unknown", |kind| kind.name()));
                ui.end_row();

                ui.label("Source").on_hover_text("Daggerfall's own locations are shown, not changed");
                ui.label("Daggerfall (read-only)");
                ui.end_row();

                ui.label("Map").on_hover_text("Its pixel on the world map (column, row)");
                ui.label(location.map_pixel.to_string());
                ui.end_row();
            }

            if placed {
                // A new location's ids are given on export.
                let given_on_export = |value: String| match is_project && location.location_id == 0 {
                    true => "Given on export".to_string(),
                    false => value,
                };
                ui.label("Map id").on_hover_text(
                    "The location's map id as stored (MapTableData.MapId), which Daggerfall Unity's location \
                     files and quests refer to it by",
                );
                ui.label(location.map_id.to_string());
                ui.end_row();

                ui.label("Location id").on_hover_text(
                    "The id of the location's record, which the dungeon under it names as its exterior",
                );
                ui.label(given_on_export(location.location_id.to_string()));
                ui.end_row();

                ui.label("Index").on_hover_text(
                    "Its place in its region's list of locations (LocationIndex): with the region, how \
                     Daggerfall Unity's location files name it; it also seeds the names of its people",
                );
                ui.label(given_on_export(location.index_in_region.to_string()));
                ui.end_row();
            }

            if !is_project {
                ui.label("Travel map")
                    .on_hover_text("Whether the travel map shows it from the start of the game");
                ui.label(if location.discovered { "Shown from the start" } else { "Found while playing" });
                ui.end_row();
            }

            ui.label("Climate").on_hover_text(
                "The climate decides the ground, the trees and the buildings' textures, as the game draws \
                 them. Choose another to see the location in it (this only changes the view).",
            );
            self.show_climate_choice(ui, library);
            ui.end_row();

            ui.label("Season").on_hover_text(SEASON_HOVER);
            self.show_season_choice(ui, library);
            ui.end_row();

            if !is_project {
                ui.label("Size")
                    .on_hover_text("Cells (RMB blocks) from west to east, and from south to north");
                ui.label(format!("{} × {} cells", location.exterior.width, location.exterior.height));
                ui.end_row();

                ui.label("Port").on_hover_text("Whether it is a port town, whose bank sells ships");
                ui.label(if location.exterior.port_town { "Yes: its bank sells ships" } else { "No" });
                ui.end_row();
            }

            let arrivals = self.arrival_points();
            ui.label("Arrival points").on_hover_text(
                "Start markers among the cells' loose flats: fast travel here puts the player at the one \
                 nearest to where they come in. Without any, at the edge they come in from.",
            );
            ui.label(match arrivals {
                0 => "None".to_string(),
                count => count.to_string(),
            });
            ui.end_row();

            if !is_project {
                ui.label("Dungeon").on_hover_text("The dungeon under the location, if it has one");
                match details.dungeon {
                    Some((dungeon_index, name)) => {
                        if ui.link(name).on_hover_text("Open the dungeon").clicked() {
                            *action = Some(ExteriorOpen::Dungeon(dungeon_index));
                        }
                    }
                    None if location.has_dungeon => {
                        ui.label("Yes");
                    }
                    None => {
                        ui.label("None");
                    }
                }
                ui.end_row();
            }
        });
        self.show_climate_note(ui);

        self.show_town_map(ui);

        ui.add_space(6.0);
        let buildings: Vec<u8> =
            location.exterior.buildings.iter().map(|building| building.building_type).collect();
        show_buildings(ui, "settlement_buildings", &buildings);
        self.show_named_buildings(ui, action);

        ui.add_space(6.0);
        ui.strong("Cells")
            .on_hover_text("Every cell (RMB block) of the location, row by row from the south-west");
        let hint = match is_project {
            true => {
                "Hover to highlight, double-click to edit in a window of its own, Delete to empty its square"
            }
            false => "Hover to highlight, double-click to open in a window of its own",
        };
        ui.label(egui::RichText::new(hint).weak());
        let mut hovered_row = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for (index, cell) in self.blocks.iter().enumerate() {
                let response = ui
                    .horizontal(|ui| {
                        let highlighted = self.hovered_block == Some(index);
                        let response =
                            ui.selectable_label(highlighted, custom_names.room_label(&cell.found_name));
                        ui.label(egui::RichText::new(rmb_block_kind(&cell.found_name)).weak().small());
                        response
                    })
                    .inner;
                let substitute = match cell.found_name == cell.name {
                    true => String::new(),
                    false => {
                        format!("\nThe location names {}, which the game replaces with this cell", cell.name)
                    }
                };
                let response = response.on_hover_text(format!(
                    "{}, column {} from the west, row {} from the south{substitute}\nDouble-click to {} it in a \
                     window of its own",
                    cell.found_name,
                    cell.column + 1,
                    cell.row + 1,
                    if is_project { "edit" } else { "open" }
                ));
                if response.hovered() {
                    hovered_row = Some(index);
                }
                if response.double_clicked() && !cell.name.is_empty() {
                    *action = Some(ExteriorOpen::EditCell(index));
                }
            }
        });
        self.list_hovered_block = hovered_row;
    }

    /// The editable part of a project settlement's properties: its name,
    /// type, size and port, whether the travel map shows it, where it goes
    /// in the world and the dungeon under it.
    fn show_project_settlement(
        &mut self,
        ui: &mut egui::Ui,
        details: &ExteriorDetails<'_>,
        action: &mut Option<ExteriorOpen>,
    ) {
        let Some(project) = self.project.as_mut() else { return };
        let original = project.settlement.clone();
        let mut edited = original.clone();
        let mut open_map = false;
        ui.strong("Your settlement");
        egui::Grid::new("project_settlement_grid").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
            ui.label("Name").on_hover_text("Its name in the game, on the travel map and in quests");
            let field = ui.text_edit_singleline(&mut project.name_draft);
            let typed = project.name_draft.trim();
            if field.lost_focus() && !typed.is_empty() && typed != original.name {
                edited.name = typed.to_string();
            }
            if !field.has_focus() && typed.is_empty() {
                project.name_draft = original.name.clone();
            }
            ui.end_row();

            ui.label("Source");
            ui.label(match &original.based_on {
                Some(source) => format!("Your project (a copy of {})", source.label()),
                None => "Your project".to_string(),
            });
            ui.end_row();

            ui.label("Type").on_hover_text("The kind of location, which decides its icon on the travel map");
            egui::ComboBox::from_id_salt("project_settlement_type")
                .selected_text(edited.location.location_type.name())
                .show_ui(ui, |ui| {
                    for kind in LocationType::ALL {
                        ui.selectable_value(&mut edited.location.location_type, kind, kind.name());
                    }
                });
            ui.end_row();

            ui.label("Size").on_hover_text(format!(
                "Cells (RMB blocks) from west to east, and from south to north, up to {MAX_SETTLEMENT_SIDE} \
                 each. Cells keep their place; new squares are empty."
            ));
            ui.horizontal(|ui| {
                let (mut width, mut height) = (original.width, original.height);
                ui.add(egui::DragValue::new(&mut width).range(1..=MAX_SETTLEMENT_SIDE).speed(0.05));
                ui.label("×");
                ui.add(egui::DragValue::new(&mut height).range(1..=MAX_SETTLEMENT_SIDE).speed(0.05));
                ui.label("cells");
                if (width, height) != (original.width, original.height) {
                    edited.resize(width, height);
                }
            });
            ui.end_row();

            ui.label("Port").on_hover_text("Whether it is a port town, whose bank sells ships");
            ui.checkbox(&mut edited.location.port_town, "Its bank sells ships");
            ui.end_row();

            ui.label("Travel map").on_hover_text("Whether the travel map shows it from the start of the game");
            ui.checkbox(&mut edited.location.discovered, "Shown from the start");
            ui.end_row();

            ui.label("Map position").on_hover_text(
                "Its spot on the world map, in map pixels. It belongs to the region of that spot. It can also \
                 take the place of one of Daggerfall's locations.",
            );
            ui.horizontal(|ui| {
                match (&original.location.replaces, original.location.map_pixel) {
                    (Some(_), _) => {
                        ui.label(project.location.map_pixel.to_string());
                    }
                    (None, Some(pixel)) => {
                        ui.label(pixel.to_string());
                    }
                    (None, None) => {
                        ui.label("Not placed");
                    }
                }
                let button = ui
                    .add_enabled(details.world.is_some(), egui::Button::new("Map…"))
                    .on_hover_text("Opens the world map to choose its spot, or a location to replace")
                    .on_disabled_hover_text("The world map needs MAPS.BSA in the ARENA2 folder");
                open_map = button.clicked();
                if original.location.map_pixel.is_some() || original.location.replaces.is_some() {
                    let remove = ui.button("Remove").on_hover_text("Takes it off the world map");
                    if remove.clicked() {
                        edited.location.map_pixel = None;
                        edited.location.replaces = None;
                    }
                }
            });
            ui.end_row();

            if let Some(replaced) = &original.location.replaces {
                ui.label("Replaces").on_hover_text(
                    "The Daggerfall location it takes the place of: on export it replaces that location in the \
                     game, keeping its spot and its ids, which quests know it by",
                );
                ui.label(replaced.label());
                ui.end_row();
            }

            ui.label("Dungeon").on_hover_text(
                "The Daggerfall dungeon under it, which its cells' dungeon doors lead into. A copy keeps its \
                 original's; replacing a location keeps that location's.",
            );
            ui.horizontal(|ui| {
                match (&original.location.dungeon, details.dungeon) {
                    (Some(_), Some((dungeon_index, name))) => {
                        if ui.link(name).on_hover_text("Open the dungeon").clicked() {
                            *action = Some(ExteriorOpen::Dungeon(dungeon_index));
                        }
                    }
                    (Some(dungeon), None) => {
                        ui.label(dungeon.label());
                    }
                    (None, _) => {
                        ui.label("None");
                    }
                }
                if original.location.dungeon.is_some() {
                    let remove = ui
                        .small_button("✖")
                        .on_hover_text("No dungeon under it: its dungeon doors then lead nowhere");
                    if remove.clicked() {
                        edited.location.dungeon = None;
                    }
                }
            });
            ui.end_row();
        });
        let empty = original.cells.iter().filter(|cell| cell.is_empty()).count();
        if empty > 0 {
            ui.colored_label(
                NOTE_COLOR,
                format!(
                    "{empty} square(s) have no cell yet: drag outdoor cells from the project panel (Settlements > \
                     Cells) onto them in the view"
                ),
            );
        }
        if open_map {
            let pixel = original
                .location
                .map_pixel
                .or_else(|| original.location.replaces.as_ref().map(|_| project.location.map_pixel));
            project.map_picker.open(pixel);
        }
        if edited != original {
            *action = Some(ExteriorOpen::EditSettlement(Box::new(edited)));
        }
    }

    /// Draws the world map window of a project settlement, when it is open.
    /// Returns the settlement placed where the user chose.
    pub fn show_map_window(
        &mut self,
        context: &egui::Context,
        request: &SettlementMapRequest<'_>,
    ) -> Option<ExteriorOpen> {
        let project = self.project.as_mut()?;
        let placement = &project.settlement.location;
        let current =
            placement.map_pixel.or_else(|| placement.replaces.as_ref().map(|_| project.location.map_pixel));
        let map_request = MapPickRequest {
            world: request.world,
            dungeon_name: &project.settlement.name,
            current,
            current_is_project_dungeon: true,
            other_dungeons: request.others,
            read_only: false,
            placement_blocked: None,
            daggerfall_dungeons: request.daggerfall_dungeons,
            kind: PlacedKind::Settlement,
            daggerfall_locations: request.daggerfall_locations,
        };
        let choice = project.map_picker.show(context, &map_request)?;
        let mut settlement = project.settlement.clone();
        settlement.location.map_pixel = Some(choice.pixel());
        settlement.location.replaces = match choice {
            MapChoice::Spot(_) => None,
            MapChoice::Replace(replaced, _) => {
                // The dungeon under the location replaced stays under it, unless the settlement has one.
                if settlement.location.dungeon.is_none() {
                    settlement.location.dungeon = request
                        .daggerfall_dungeons
                        .iter()
                        .find(|dungeon| {
                            dungeon.region_index == replaced.region_index && dungeon.name == replaced.name
                        })
                        .map(DungeonReference::to);
                }
                Some(replaced)
            }
        };
        Some(ExteriorOpen::EditSettlement(Box::new(settlement)))
    }

    /// The properties of an outdoor cell: what it holds, and the settlements using it.
    fn show_cell_properties(
        &mut self,
        ui: &mut egui::Ui,
        name: &str,
        details: &ExteriorDetails<'_>,
        custom_names: &mut CustomNames,
        library: &mut Arena2Library,
        action: &mut Option<ExteriorOpen>,
    ) {
        let copy = match &self.shown_in {
            Some(settlement) => ui.button(format!("Make an editable copy for {settlement}")).on_hover_text(
                format!(
                    "Adds a copy of this cell to your project, in its place in {settlement}, to change its \
                     buildings, models, flats, ground and trees here. A settlement of Daggerfall's own is \
                     copied first. Daggerfall's own cell is not changed."
                ),
            ),
            None => ui.button("Make an editable copy").on_hover_text(
                "Adds a copy of this cell to your project and opens it, to change its buildings, models, flats, \
                 ground and trees. Daggerfall's own cell is not changed.",
            ),
        };
        if copy.clicked() {
            *action = Some(ExteriorOpen::CopyToProject);
        }
        // The cell editor's tools, which offer a copy when used.
        if self.is_project_cell() {
            self.show_cell_tools(ui, library);
            ui.add_space(4.0);
        }
        let block = self.blocks.first().and_then(|cell| cell.block.as_ref());
        let buildings = block.map(RmbBlock::building_types).unwrap_or_default();
        let (models, flats) = block.map_or((0, 0), |block| (block.models.len(), block.flats.len()));
        egui::Grid::new("outdoor_cell_property_grid").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
            ui.label("Cell").on_hover_text("The RMB block's name in BLOCKS.BSA");
            ui.label(name);
            ui.end_row();

            ui.label("Name").on_hover_text("Your own name for the cell, shown in the editor only");
            show_room_name_field(ui, name, custom_names);
            ui.end_row();

            ui.label("Kind").on_hover_text("What the cell holds, from the first letters of its name");
            ui.label(rmb_block_kind(name));
            ui.end_row();

            ui.label("Source").on_hover_text("Daggerfall's own cells are shown, not changed");
            ui.label("Daggerfall (read-only)");
            ui.end_row();

            ui.label("Climate").on_hover_text(
                "The climate decides the ground, the trees and the buildings' textures, as the game draws \
                 them where the cell is used. Choose one to see the cell in it.",
            );
            self.show_climate_choice(ui, library);
            ui.end_row();

            ui.label("Season").on_hover_text(SEASON_HOVER);
            self.show_season_choice(ui, library);
            ui.end_row();

            ui.label("Objects")
                .on_hover_text("Models (buildings and scenery) and flats (sprites) in the cell");
            ui.label(format!("{models} models, {flats} flats"));
            ui.end_row();

            let interiors = self.buildings.iter().filter(|building| building.has_interior).count();
            ui.label("Interiors").on_hover_text(
                "Buildings with an inside to enter. Their entrances have green boxes; double-click one to look inside.",
            );
            ui.label(interiors.to_string());
            ui.end_row();

            let arrivals = self.arrival_points();
            ui.label("Arrival points").on_hover_text(
                "Start markers among the cell's loose flats: fast travel to a settlement puts the player at \
                 the nearest one",
            );
            ui.label(arrivals.to_string());
            ui.end_row();
        });

        ui.add_space(6.0);
        show_buildings(ui, "outdoor_cell_buildings", &buildings);
        self.show_town_map(ui);

        ui.add_space(6.0);
        let used_in = details.used_in;
        ui.strong(format!("Used in ({})", used_in.len()))
            .on_hover_text("Every location of the game built with this cell. Click one to open it.");
        if used_in.is_empty() {
            ui.label(egui::RichText::new("No location uses this cell").weak());
            return;
        }
        let row_height = ui.text_style_height(&egui::TextStyle::Body) + 4.0;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(
            ui,
            row_height,
            used_in.len(),
            |ui, rows| {
                for &location_index in &used_in[rows] {
                    let Some(location) = details.locations.get(location_index) else { continue };
                    let label = format!(
                        "{} · {} · {}",
                        location.name,
                        location.location_type.map_or("Location", |kind| kind.name()),
                        location.region_name
                    );
                    if ui.selectable_label(false, label).on_hover_text("Click to open the location").clicked()
                    {
                        *action = Some(ExteriorOpen::Settlement(location_index));
                    }
                }
            },
        );
    }

    /// Points the camera at the selected object: at its whole building, if it is part of one.
    fn frame_selection(&mut self, library: &mut Arena2Library) {
        let Some(index) = self.selected_object else { return };
        let objects =
            self.building_of(Some(index)).map_or_else(|| vec![index], |building| building.objects.clone());
        let (mut minimum, mut maximum) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
        for object in objects.iter().filter_map(|&object| self.scene.objects.get(object)) {
            let corners = match object.kind {
                crate::scene::SceneObjectKind::Model { model_id, .. } => match library.model(model_id) {
                    Some(mesh) => box_corners(mesh.bounds_min, mesh.bounds_max)
                        .map(|corner| object.model_matrix().transform_point3(corner)),
                    None => continue,
                },
                _ => box_corners(object.position - Vec3::ONE, object.position + Vec3::ONE),
            };
            for corner in corners {
                minimum = minimum.min(corner);
                maximum = maximum.max(corner);
            }
        }
        if minimum.x <= maximum.x {
            self.camera.frame_bounds(minimum, maximum);
        }
    }

    /// How many start markers (arrival points after fast travel) the cells have.
    fn arrival_points(&self) -> usize {
        let start = TextureKey::new(MARKER_TEXTURE_ARCHIVE, START_MARKER_RECORD);
        self.blocks
            .iter()
            .filter_map(|cell| cell.block.as_ref())
            .map(|block| block.flats.iter().filter(|flat| flat.texture == start).count())
            .sum()
    }

    /// A drop-down list choosing the climate the cells are drawn in.
    fn show_climate_choice(&mut self, ui: &mut egui::Ui, library: &mut Arena2Library) {
        let mut chosen = self.climate;
        egui::ComboBox::from_id_salt("exterior_climate").selected_text(chosen.name).show_ui(ui, |ui| {
            for climate in Climate::ALL {
                let label = match Some(climate) == self.location_climate {
                    true => format!("{} (its own)", climate.name),
                    false => climate.name.to_string(),
                };
                ui.selectable_value(&mut chosen, climate, label);
            }
        });
        self.set_climate(chosen, self.season, library);
    }

    /// A drop-down list choosing the season the cells are drawn in.
    fn show_season_choice(&mut self, ui: &mut egui::Ui, library: &mut Arena2Library) {
        let mut chosen = self.season;
        egui::ComboBox::from_id_salt("exterior_season").selected_text(chosen.name()).show_ui(ui, |ui| {
            for season in Season::ALL {
                ui.selectable_value(&mut chosen, season, season.name());
            }
        });
        self.set_climate(self.climate, chosen, library);
    }

    /// Says when the location is drawn in a climate other than its own.
    fn show_climate_note(&self, ui: &mut egui::Ui) {
        if let Some(own) = self.location_climate.filter(|own| *own != self.climate) {
            ui.colored_label(
                NOTE_COLOR,
                format!(
                    "Drawn in the {} climate; the game draws it in its own, {}.",
                    self.climate.name, own.name
                ),
            );
        }
    }
}

/// Lists `buildings` (building type numbers) by type, the most common first.
fn show_buildings(ui: &mut egui::Ui, id: &str, buildings: &[u8]) {
    let mut counts: Vec<(String, usize)> = Vec::new();
    for &building in buildings {
        let name = building_type_name(building);
        match counts.iter_mut().find(|(known, _)| *known == name) {
            Some((_, count)) => *count += 1,
            None => counts.push((name, 1)),
        }
    }
    counts.sort_by(|first, second| second.1.cmp(&first.1).then_with(|| first.0.cmp(&second.0)));
    let header = format!("Buildings ({})", buildings.len());
    egui::CollapsingHeader::new(header).id_salt(id).default_open(buildings.len() <= 8).show(ui, |ui| {
        if counts.is_empty() {
            ui.label(egui::RichText::new("None: only scenery").weak());
        }
        for (name, count) in counts {
            ui.label(match count {
                1 => name,
                _ => format!("{name} × {count}"),
            });
        }
    });
}

/// Who each person outdoors in `blocks` is, by cell and flat. Their names
/// are made from where they stand: `person_place`, the settlement (without
/// one they have none), with Daggerfall Unity's word lists `unity`.
fn outdoor_people(
    blocks: &[ExteriorBlock],
    person_place: Option<PersonPlace>,
    unity: Option<&crate::unity_install::UnityText>,
    references: &GameReferences,
) -> HashMap<(usize, usize), PersonDetails> {
    let mut people = HashMap::new();
    for (cell_index, cell) in blocks.iter().enumerate() {
        let Some(block) = &cell.block else { continue };
        for (flat_index, flat) in block.flats.iter().enumerate() {
            if flat.faction_id == 0 || flat.texture.archive == MARKER_TEXTURE_ARCHIVE {
                continue;
            }
            let gender = outdoor_gender(flat.texture, flat.flags, &references.flats);
            let details = person_details(
                flat.texture,
                flat.faction_id,
                gender,
                flat.record_offset,
                person_place.ok_or("Made up where the person stands: open a settlement built with this cell"),
                unity,
                references,
            );
            people.insert((cell_index, flat_index), details);
        }
    }
    people
}

#[cfg(test)]
mod tests {
    //! These read a real Daggerfall installation, as `tests/real_data.rs`
    //! does: set `DAGGERFALL_ARENA2` to an `ARENA2` folder to run them;
    //! without it they return at once.

    use super::*;

    /// The library in the folder `DAGGERFALL_ARENA2` names, if it is set.
    pub(super) fn open_library() -> Option<Arena2Library> {
        let folder = std::path::PathBuf::from(std::env::var_os("DAGGERFALL_ARENA2")?);
        Some(Arena2Library::open(&folder).expect("ARENA2 folder should load"))
    }

    #[test]
    fn moves_and_empties_only_a_project_settlements_squares() {
        let Some(mut library) = open_library() else { return };
        let locations = library.locations();
        let index = locations
            .iter()
            .position(|location| {
                let names = &location.exterior.block_names;
                names.len() >= 2 && names[0] != names[1]
            })
            .expect("a location with two different cells");
        let location = &locations[index];
        let references = library.references();
        let namer = BuildingNamer { unity: None, references: &references };

        // Daggerfall's own: nothing changes, and the try is recorded.
        let (mut view, _) = ExteriorView::settlement(index, location, Climate::DEFAULT, &namer, &mut library);
        assert_eq!(view.square_count(), location.exterior.block_names.len());
        assert!(view.square_cell(0).is_some() && view.square_cell(1).is_some());
        assert!(view.change_squares(|cells| cells.swap(0, 1)).is_none());
        assert!(view.take_blocked_edit());

        // A copy in the project: the two cells swap places, or one square empties.
        let settlement = ProjectSettlement::copied_from(1, "Copy", location, None);
        let world = library.world_map();
        let place = crate::settlement::location_of(&settlement, world.as_deref(), &locations);
        let (mut view, _) =
            ExteriorView::project_settlement(&settlement, place, Climate::DEFAULT, &namer, &mut library);
        let Some(ExteriorOpen::EditSettlement(swapped)) = view.change_squares(|cells| cells.swap(0, 1))
        else {
            panic!("a project settlement's cells move");
        };
        assert_eq!((&swapped.cells[0], &swapped.cells[1]), (&settlement.cells[1], &settlement.cells[0]));
        let Some(ExteriorOpen::EditSettlement(emptied)) =
            view.change_squares(|cells| cells[1] = SettlementCell::default())
        else {
            panic!("a project settlement's square empties");
        };
        assert!(emptied.cells[1].is_empty() && !emptied.cells[0].is_empty());
        // Nothing changed is nothing to do.
        assert!(view.change_squares(|_| {}).is_none());
        assert!(!view.take_blocked_edit());
    }

    #[test]
    fn a_project_settlement_stands_on_its_shaped_land_which_can_be_undone() {
        let Some(mut library) = open_library() else { return };
        let locations = library.locations();
        let location = locations
            .iter()
            .find(|location| location.exterior.width == 2 && location.exterior.height == 2)
            .expect("a location of two by two cells");
        let references = library.references();
        let namer = BuildingNamer { unity: None, references: &references };
        let mut settlement = ProjectSettlement::copied_from(7, "Hill", location, None);
        settlement.land.set(8, 8, 5.0);
        let world = library.world_map();
        let place = crate::settlement::location_of(&settlement, world.as_deref(), &locations);
        let (mut view, _) = ExteriorView::project_settlement(
            &settlement,
            place.clone(),
            Climate::DEFAULT,
            &namer,
            &mut library,
        );

        // The land of the whole map pixel is drawn, raised as shaped, in place of the cells' flat ground.
        let land = view.land_object.expect("the land is drawn");
        let SceneObjectKind::Model { model_id, .. } = view.scene.objects[land].kind else { panic!() };
        let mesh = library.model(model_id).unwrap();
        let side = crate::land::MAP_PIXEL_TILES as f32 * crate::land::TILE_SIDE;
        assert!((mesh.bounds_max.x - mesh.bounds_min.x - side).abs() < 0.01);
        assert!((mesh.bounds_max.y - 5.0).abs() < 0.05, "{}", mesh.bounds_max.y);
        let grounds = view.scene.objects.iter().filter(|object| object.name == GROUND_NAME);
        assert!(grounds.filter(|object| object.visible).count() == 1);
        // Framing the view frames the town, not its whole map pixel.
        view.frame(&mut library);
        assert!(view.camera.target.x > 0.0 && view.camera.target.x < 2.0 * RMB_BLOCK_SIDE);

        // Levelling the town keeps the shape before, to undo.
        let Some(ExteriorOpen::EditSettlement(level)) = view.press_land_button(LandButton::LevelTown) else {
            panic!("levelling the shaped town changes it");
        };
        assert!(level.land.is_flat() && view.land().unwrap().remake);
        let Some(ExteriorOpen::EditSettlement(undone)) = view.press_land_button(LandButton::Undo) else {
            panic!("undo")
        };
        assert_eq!(undone.land.height(8, 8), 5.0);
        assert_eq!(view.land_grid().unwrap().height(8, 8), 5.0);
        let Some(ExteriorOpen::EditSettlement(redone)) = view.press_land_button(LandButton::Redo) else {
            panic!("redo")
        };
        assert!(redone.land.is_flat());
        // Levelling level land changes nothing, and keeps no undo step.
        let steps = view.land().unwrap().undo.len();
        assert!(view.press_land_button(LandButton::LevelTown).is_none());
        assert_eq!(view.land().unwrap().undo.len(), steps);

        // The land's model is made again, with the same id, and a new view of
        // the settlement keeps the brush and what can be undone.
        view.remake_land(&mut library);
        assert_eq!(view.forget_land_model, Some(model_id));
        let (mut again, _) =
            ExteriorView::project_settlement(&redone, place, Climate::DEFAULT, &namer, &mut library);
        again.keep_view_of(&mut view, &mut library);
        assert_eq!(again.project.as_ref().unwrap().land.undo.len(), steps);
    }

    #[test]
    fn a_cell_opens_at_night_once_that_was_chosen() {
        use crate::app::headless::{self, click, find_text};
        let Some(mut shared) = crate::app::room_editor::tests::Shared::open("cell-options") else { return };
        let data = shared.library.rmb_data("TVRNAL01.RMB").unwrap();
        let mut project = crate::project::Project::default();
        let id = project.add_outdoor_cell("Tavern", None, data);
        let cell = project.outdoor_cell(id).unwrap().clone();
        let mut first = ExteriorView::project_cell(&cell, &mut shared.library);
        let mut next = ExteriorView::project_cell(&cell, &mut shared.library);
        let context = egui::Context::default();
        let mut resources = shared.resources();
        let mut draw = |view: &mut ExteriorView, events: &[egui::Event]| {
            headless::draw(&context, events, |context| {
                egui::SidePanel::left("menu")
                    .show(context, |ui| view.view_menu(ui, resources.library, resources.view_options));
                egui::CentralPanel::default().show(context, |ui| view.show(ui, &mut resources));
            })
        };
        let texts = draw(&mut first, &[]);
        assert!(!first.scene_at_night && first.view_options.show_building_entrances);
        for entry in ["Game lighting", "Building entrances"] {
            let at = find_text(&texts, entry).unwrap();
            draw(&mut first, &click(at, egui::PointerButton::Primary));
        }
        assert!(first.scene_at_night);
        draw(&mut next, &[]);
        assert!(next.scene_at_night && !next.view_options.show_building_entrances);
        assert!(!next.view_options.dungeons.game_lighting, "dungeons keep their own");
    }

    #[test]
    fn an_outdoor_cells_land_goes_with_it_into_the_settlements_that_use_it() {
        use crate::project::{outdoor_block_name, Project};
        let Some(mut library) = open_library() else { return };
        let data = library.rmb_data("TVRNAL01.RMB").unwrap();
        let mut project = Project::default();
        let id = project.add_outdoor_cell("Hill", None, data);
        project.outdoor_cell_mut(id).unwrap().land.set(8, 8, 6.0);
        let cell = project.outdoor_cell(id).unwrap().clone();

        // In the cell editor it stands on its land, drawn after its parts, which are still found.
        let mut view = ExteriorView::project_cell(&cell, &mut library);
        let land = view.land_object.expect("the cell's land is drawn");
        assert_eq!(land, view.scene.objects.len() - 1);
        let edit = view.cell_edit.as_ref().unwrap();
        assert_eq!(edit.first_flat + edit.parts.flats.len(), land);
        let SceneObjectKind::Model { model_id, .. } = view.scene.objects[land].kind else { panic!() };
        let mesh = library.model(model_id).unwrap();
        assert!((mesh.bounds_max.x - mesh.bounds_min.x - RMB_BLOCK_SIDE).abs() < 0.01);
        assert!((mesh.bounds_max.y - 6.0).abs() < 0.05, "{}", mesh.bounds_max.y);
        // Flattened with the Land tool, the cell keeps its new land; undone, its hill again.
        assert!(view.press_land_button(LandButton::Clear).is_none());
        assert!(view.edited_cell().unwrap().land.is_flat());
        view.press_land_button(LandButton::Undo);
        assert_eq!(view.edited_cell().unwrap().land.height(8, 8), 6.0);
        // One of Daggerfall's own cells has no land to shape.
        let (daggerfall, _) = ExteriorView::cell("TVRNAL01.RMB", &mut library);
        assert!(daggerfall.land().is_none() && daggerfall.land_object.is_none());

        // A settlement of two cells, Daggerfall's to the west and this one to the east.
        crate::outdoor_cell::register_project_cells(&project, &mut library);
        let town = project.add_empty_settlement("Hillside");
        let mut settlement = project.settlement(town).unwrap().clone();
        settlement.resize(2, 1);
        settlement.cells[0] = SettlementCell::daggerfall("TVRNAL01.RMB");
        settlement.cells[1] = SettlementCell { block_name: outdoor_block_name(id), cell: Some(id) };
        settlement.land.set(3, 3, 1.0);
        let land = crate::settlement::land_of(&settlement, &library);
        assert_eq!(land.height(24, 8), 6.0);
        // Where the two cells meet, half of it.
        assert_eq!(land.height(16, 8), 0.0);
        assert_eq!((land.height(3, 3), land.height(24, 9)), (1.0, 0.0));
        let mut hill_edge = cell.land.clone();
        hill_edge.set(0, 8, 3.0);
        library.set_project_rmb_land(&outdoor_block_name(id), &hill_edge);
        assert_eq!(crate::settlement::land_of(&settlement, &library).height(16, 8), 1.5);
        library.set_project_rmb_land(&outdoor_block_name(id), &cell.land);

        // The settlement's view shows the cell's hill under its own shape, and keeps only its own.
        let locations = library.locations();
        let world = library.world_map();
        let place = crate::settlement::location_of(&settlement, world.as_deref(), &locations);
        let references = library.references();
        let namer = BuildingNamer { unity: None, references: &references };
        let (mut view, _) =
            ExteriorView::project_settlement(&settlement, place, Climate::DEFAULT, &namer, &mut library);
        assert_eq!(view.land_grid().unwrap().height(24, 8), 6.0);
        assert_eq!(view.land_grid().unwrap().height(3, 3), 1.0);
        let Some(ExteriorOpen::EditSettlement(level)) = view.press_land_button(LandButton::LevelTown) else {
            panic!("levelling changes the town");
        };
        // Levelled, its own shape cancels the cell's hill in the town.
        assert_eq!(level.land.height(24, 8), -6.0);
        assert_eq!(view.land_grid().unwrap().height(24, 8), 0.0);
        let Some(ExteriorOpen::EditSettlement(cleared)) = view.press_land_button(LandButton::Clear) else {
            panic!("clearing changes the town");
        };
        assert!(cleared.land.is_flat());
        assert_eq!(view.land_grid().unwrap().height(24, 8), 6.0);
    }
}
