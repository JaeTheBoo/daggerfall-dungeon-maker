//! The "Random dungeon" window: how many cells and of which kind, a map of the
//! dungeon they give, and a button that makes it.
//!
//! The map shows the very dungeon **Create dungeon** makes; **Shuffle** lays
//! out another with the same options (see [`crate::random_dungeon`]).

use eframe::egui;

use crate::arena2::{Arena2Library, DungeonDefinition};
use crate::custom_names::CustomNames;
use crate::encounters::DungeonType;
use crate::project::{CellCategory, Project, ProjectDungeonRoom};
use crate::random_dungeon::{
    daggerfall_cells, generate, new_seed, pick, project_cells, CellChoice, RandomDungeonOptions,
    INTERIOR_CELLS,
};

/// Name suggested for a new dungeon; a number is added if it is taken.
const SUGGESTED_NAME: &str = "Random dungeon";
/// Height of the map, and the largest a cell is drawn on it.
const MAP_HEIGHT: f32 = 220.0;
const MAX_CELL_SIZE: f32 = 34.0;

const START_COLOR: egui::Color32 = egui::Color32::from_rgb(70, 160, 85);
const INTERIOR_COLOR: egui::Color32 = egui::Color32::from_rgb(150, 120, 70);
const WATER_COLOR: egui::Color32 = egui::Color32::from_rgb(60, 115, 175);
const BORDER_COLOR: egui::Color32 = egui::Color32::from_rgb(75, 75, 80);
const WARNING_COLOR: egui::Color32 = egui::Color32::from_rgb(255, 190, 70);

/// A dungeon the user asked for.
#[derive(Debug, Clone, PartialEq)]
pub struct NewDungeon {
    pub name: String,
    pub dungeon_type: DungeonType,
    pub rooms: Vec<ProjectDungeonRoom>,
}

/// State of the window, while it is open.
pub struct RandomDungeonWindow {
    name: String,
    /// The type chosen; `None` picks one at random.
    dungeon_type: Option<DungeonType>,
    options: RandomDungeonOptions,
    /// Whether the project's own cells are used, before Daggerfall's.
    use_own: bool,
    seed: u64,
    daggerfall: Vec<CellChoice>,
    own: Vec<CellChoice>,
    /// Why others of the project's cells cannot be used.
    unfit: Vec<String>,
    /// The dungeon shown on the map.
    rooms: Option<Vec<ProjectDungeonRoom>>,
}

impl RandomDungeonWindow {
    /// The window for a new dungeon in `project`.
    pub fn new(project: &Project, library: &mut Arena2Library) -> Self {
        let dungeons = library.dungeons();
        let name = std::iter::once(SUGGESTED_NAME.to_string())
            .chain((2..).map(|number| format!("{SUGGESTED_NAME} {number}")))
            .find(|name| name_problem(name, project, &dungeons).is_none())
            .unwrap_or_default();
        let mut window = Self {
            name,
            dungeon_type: None,
            options: RandomDungeonOptions::default(),
            use_own: false,
            seed: new_seed(),
            daggerfall: daggerfall_cells(library),
            own: Vec::new(),
            unfit: Vec::new(),
            rooms: None,
        };
        window.read_own_cells(project, library);
        window.lay_out();
        window
    }

    /// Finds which of the project's cells can be used.
    fn read_own_cells(&mut self, project: &Project, library: &mut Arena2Library) {
        (self.own, self.unfit) = project_cells(project, library);
        self.use_own &= !self.own.is_empty();
    }

    fn lay_out(&mut self) {
        let own: &[CellChoice] = if self.use_own { &self.own } else { &[] };
        self.rooms = generate(self.options, own, &self.daggerfall, self.seed);
    }

    /// The type chosen, or the one picked for this dungeon. Cemeteries are
    /// not picked: Daggerfall builds them from cells of their own.
    fn resolved_type(&self) -> Option<DungeonType> {
        let types: Vec<DungeonType> =
            DungeonType::all().filter(|dungeon_type| *dungeon_type != DungeonType::CEMETERY).collect();
        self.dungeon_type.or_else(|| pick(&types, self.seed))
    }

    /// Draws the window. Returns the dungeon to make when the user asks for
    /// it. Sets `is_open` to `false` when it is to be closed.
    pub fn show(
        &mut self,
        context: &egui::Context,
        project: &Project,
        library: &mut Arena2Library,
        custom_names: &CustomNames,
        is_open: &mut bool,
    ) -> Option<NewDungeon> {
        // A cell it uses may have been deleted meanwhile.
        let is_gone =
            |room: &ProjectDungeonRoom| room.room.is_some_and(|room_id| project.room(room_id).is_none());
        if self.rooms.iter().flatten().any(is_gone) {
            self.read_own_cells(project, library);
            self.lay_out();
        }

        let mut created = None;
        let mut cancelled = false;
        egui::Window::new("Random dungeon")
            .open(is_open)
            .default_width(380.0)
            .resizable(false)
            .collapsible(false)
            .show(context, |ui| {
                let problem = name_problem(&self.name, project, &library.dungeons());
                let before = (self.options, self.use_own, self.seed);
                self.show_options(ui, problem.as_deref());
                if (self.options, self.use_own, self.seed) != before {
                    self.lay_out();
                }
                ui.add_space(4.0);
                self.show_map(ui, project, custom_names);
                ui.separator();
                ui.horizontal(|ui| {
                    let shuffle =
                        ui.button("Shuffle").on_hover_text("Lays out another dungeon with the same options");
                    if shuffle.clicked() {
                        self.seed = new_seed();
                        self.lay_out();
                    }
                    let dungeon = match (&self.rooms, self.resolved_type(), &problem) {
                        (Some(rooms), Some(dungeon_type), None) => Some(NewDungeon {
                            name: self.name.trim().to_string(),
                            dungeon_type,
                            rooms: rooms.clone(),
                        }),
                        _ => None,
                    };
                    let create = ui
                        .add_enabled(dungeon.is_some(), egui::Button::new("Create dungeon"))
                        .on_hover_text("Adds the dungeon on the map to your project and opens it")
                        .on_disabled_hover_text(
                            problem
                                .unwrap_or_else(|| "There are not enough cells to make it from".to_string()),
                        );
                    if create.clicked() {
                        created = dungeon;
                    }
                    if ui.button("Cancel").clicked() {
                        cancelled = true;
                    }
                });
            });
        if cancelled || created.is_some() {
            *is_open = false;
        }
        created
    }

    fn show_options(&mut self, ui: &mut egui::Ui, problem: Option<&str>) {
        egui::Grid::new("random_dungeon_options").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
            ui.label("Name");
            ui.add(egui::TextEdit::singleline(&mut self.name).desired_width(220.0));
            ui.end_row();

            ui.label("Type").on_hover_text("Decides which enemies appear at random enemy markers");
            let selected = self.dungeon_type.map_or("Random", DungeonType::name);
            egui::ComboBox::from_id_salt("random_dungeon_type").selected_text(selected).width(180.0).show_ui(
                ui,
                |ui| {
                    ui.selectable_value(&mut self.dungeon_type, None, "Random");
                    for dungeon_type in DungeonType::all() {
                        ui.selectable_value(&mut self.dungeon_type, Some(dungeon_type), dungeon_type.name());
                    }
                },
            );
            ui.end_row();

            ui.label("Interior cells").on_hover_text(
                "How many cells there are to explore; the border cells that close the dungeon come on top. \
                 Daggerfall's random dungeons have two to four, those of its main story up to nine.",
            );
            ui.add(egui::Slider::new(&mut self.options.interior_cells, INTERIOR_CELLS));
            ui.end_row();

            ui.label("Cells");
            ui.vertical(|ui| {
                ui.checkbox(&mut self.options.water, "With water")
                    .on_hover_text("Uses cells with water for one interior cell in three, as Daggerfall does");
                let unfit = match self.unfit.is_empty() {
                    true => String::new(),
                    false => format!("\n\nNot used:\n{}", self.unfit.join("\n")),
                };
                let rules = "A cell needs all eight doorways on its edge (View > Expected Doorways in the cell \
                             editor shows where), and a border cell must not lead from one side to another.";
                ui.add_enabled(
                    !self.own.is_empty(),
                    egui::Checkbox::new(
                        &mut self.use_own,
                        format!("My own cells first ({} can be used)", self.own.len()),
                    ),
                )
                .on_hover_text(format!(
                    "Uses each of your project's interior, water and border cells that fit, then Daggerfall's. \
                     {rules}{unfit}"
                ))
                .on_disabled_hover_text(format!("None of your project's cells fits yet. {rules}{unfit}"));
            });
            ui.end_row();
        });
        if let Some(problem) = problem {
            ui.colored_label(WARNING_COLOR, problem);
        }
    }

    /// Draws the dungeon's cells as squares, north up, and what it is made of.
    fn show_map(&self, ui: &mut egui::Ui, project: &Project, custom_names: &CustomNames) {
        let size = egui::vec2(ui.available_width(), MAP_HEIGHT);
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 4.0, ui.visuals().extreme_bg_color);
        let Some(rooms) = &self.rooms else {
            ui.colored_label(WARNING_COLOR, "There are not enough cells to make it from.");
            return;
        };

        let category = |room: &ProjectDungeonRoom| {
            room.room
                .and_then(|room_id| project.room(room_id))
                .map(|room| room.category)
                .or_else(|| CellCategory::of_block(&room.block_name))
                .unwrap_or_default()
        };
        let edge = |of: fn(&ProjectDungeonRoom) -> i32| {
            let places = || rooms.iter().map(of);
            (places().min().unwrap_or(0), places().max().unwrap_or(0))
        };
        let ((west, east), (south, north)) = (edge(|room| room.grid_x), edge(|room| room.grid_z));
        let (across, up) = ((east - west + 1) as f32, (north - south + 1) as f32);
        let cell = ((rect.width() - 16.0) / across).min((rect.height() - 16.0) / up).min(MAX_CELL_SIZE);
        let corner = rect.center() - egui::vec2(across, up) * cell * 0.5;
        let mut hovered = None;
        for room in rooms {
            let at = egui::vec2((room.grid_x - west) as f32, (north - room.grid_z) as f32) * cell;
            let square = egui::Rect::from_min_size(corner + at, egui::Vec2::splat(cell)).shrink(1.0);
            let color = match (room.is_starting_block, category(room)) {
                (true, _) => START_COLOR,
                (false, CellCategory::Border) => BORDER_COLOR,
                (false, CellCategory::Water) => WATER_COLOR,
                (false, _) => INTERIOR_COLOR,
            };
            painter.rect_filled(square, 2.0, color);
            if response.hover_pos().is_some_and(|pointer| square.contains(pointer)) {
                painter.rect_stroke(square, 2.0, egui::Stroke::new(1.5_f32, egui::Color32::WHITE));
                hovered = Some(room);
            }
        }
        if let Some(room) = hovered {
            let name = match room.room.and_then(|room_id| project.room(room_id)) {
                Some(own) => format!("{} (your cell)", own.name),
                None => custom_names.room_label(&room.block_name),
            };
            let start = if room.is_starting_block { "\nThe player arrives here" } else { "" };
            response.on_hover_text_at_pointer(format!("{name}\n{}{start}", category(room).label()));
        }

        let count = |wanted: CellCategory| rooms.iter().filter(|room| category(room) == wanted).count();
        let borders = count(CellCategory::Border);
        let interiors = rooms.len() - borders;
        let plural = if interiors == 1 { "" } else { "s" };
        let kind = self.resolved_type().map_or("", DungeonType::name);
        ui.label(format!(
            "{kind}: {interiors} interior cell{plural} ({} with water), {borders} border cells",
            count(CellCategory::Water)
        ));
        ui.horizontal(|ui| {
            for (color, name) in [
                (START_COLOR, "Start"),
                (INTERIOR_COLOR, "Interior"),
                (WATER_COLOR, "With water"),
                (BORDER_COLOR, "Border"),
            ] {
                let (square, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
                ui.painter().rect_filled(square, 2.0, color);
                ui.label(egui::RichText::new(name).weak().small());
            }
        });
    }
}

/// Why a new dungeon cannot be called `name`, if it cannot.
fn name_problem(name: &str, project: &Project, dungeons: &[DungeonDefinition]) -> Option<String> {
    let name = name.trim();
    if name.is_empty() {
        Some("Give the dungeon a name".to_string())
    } else if project.has_item_named(name) {
        Some(format!("Your project already has something called \"{name}\""))
    } else if dungeons.iter().any(|dungeon| dungeon.name.eq_ignore_ascii_case(name)) {
        Some(format!("Daggerfall already has a dungeon called \"{name}\""))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    //! These read a real Daggerfall installation (see the room editor's tests).

    use super::*;
    use crate::app::headless::{self, click, find_text};

    #[test]
    fn the_dungeon_on_the_map_is_the_one_made() {
        let Some(root) = std::env::var_os("DAGGERFALL_ARENA2") else { return };
        let mut library = Arena2Library::open(std::path::Path::new(&root)).unwrap();
        let mut project = Project::default();
        project.add_empty_dungeon("random dungeon");
        let names = CustomNames::default();
        let context = egui::Context::default();
        let mut window = RandomDungeonWindow::new(&project, &mut library);
        assert_eq!(window.name, "Random dungeon 2", "the first name is taken");

        let mut draw = |window: &mut RandomDungeonWindow, events: &[egui::Event]| {
            let (mut is_open, mut made) = (true, None);
            let texts = headless::draw(&context, events, |context| {
                if is_open {
                    made = window.show(context, &project, &mut library, &names, &mut is_open).or(made.take());
                }
            });
            (texts, is_open, made)
        };
        let press = |texts: &[(String, egui::Pos2)], button: &str| {
            let at = find_text(texts, button).unwrap_or_else(|| panic!("{button} is shown: {texts:?}"));
            click(at, egui::PointerButton::Primary)
        };

        let (texts, ..) = draw(&mut window, &[]);
        let first = window.rooms.clone().unwrap();
        assert!(texts.iter().any(|(text, _)| text.contains("3 interior cells")), "{texts:?}");
        assert!(find_text(&texts, "My own cells first (0 can be used)").is_some());
        let (texts, is_open, made) = draw(&mut window, &press(&texts, "Shuffle"));
        assert!(is_open && made.is_none());
        let second = window.rooms.clone().unwrap();
        assert_ne!(first, second);

        // Without water there is none on the map.
        let (texts, ..) = draw(&mut window, &press(&texts, "With water"));
        assert!(!window.options.water);
        assert!(window.rooms.iter().flatten().all(|room| !room.block_name.starts_with('W')));

        // A name that is taken cannot be used.
        let free = std::mem::replace(&mut window.name, "Random Dungeon".into());
        let (taken, ..) = draw(&mut window, &[]);
        assert!(taken.iter().any(|(text, _)| text.contains("already has something called")), "{taken:?}");
        let (_, is_open, made) = draw(&mut window, &press(&taken, "Create dungeon"));
        assert!(is_open && made.is_none());
        window.name = format!(" {free} ");

        let (_, is_open, made) = draw(&mut window, &press(&texts, "Create dungeon"));
        let made = made.expect("a dungeon is made");
        assert!(!is_open, "the window closes");
        assert_eq!(made.name, free);
        assert_eq!(Some(made.rooms), window.rooms);
        assert_eq!(Some(made.dungeon_type), window.resolved_type());
        assert_ne!(made.dungeon_type, DungeonType::CEMETERY);
    }
}
