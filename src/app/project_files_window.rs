//! The windows that choose what of a project to export to a file (**File >
//! Export Project Files…**), and what of such a file to bring into the
//! project (**Import > Import Project Files…**): both list dungeons, cells,
//! settlements, outdoor cells, interiors and custom models, each with a tick
//! box, and show what comes along because something ticked needs it (see
//! [`crate::project_files`]).

use std::collections::{BTreeSet, HashSet};

use eframe::egui;

use super::tick_list::{show_section, show_window, Part, Section, WARNING_COLOUR};
use crate::imported_images::ImportedImages;
use crate::project_files::{ItemKey, ItemKind, Listing, ProjectFiles};

/// The colour of what went well.
const DONE_COLOUR: egui::Color32 = egui::Color32::from_rgb(130, 210, 130);

/// What the window is for.
enum Purpose {
    Export {
        /// Whether the images of mods its cells show go along.
        with_images: bool,
        /// What the last export wrote.
        outcome: Option<String>,
    },
    Import(Box<ProjectFiles>),
}

/// The window: what it lists, and what the user ticked.
pub struct ProjectFilesWindow {
    purpose: Purpose,
    listing: Listing,
    /// How each thing listed is shown.
    rows: Vec<String>,
    ticked: Vec<bool>,
    /// The ticks as they were last drawn, and what goes along for them.
    needed: Option<(Vec<bool>, Vec<bool>)>,
    search: String,
}

/// What the user did in the window.
#[derive(Debug, PartialEq, Eq)]
pub enum FilesAction {
    /// Export, or import, what is ticked.
    Go,
    Close,
}

impl ProjectFilesWindow {
    /// The window to choose what to export of `listing`, with `open` ticked to start with.
    pub fn to_export(listing: Listing, open: &[ItemKey]) -> Self {
        let mut window = Self::new(Purpose::Export { with_images: true, outcome: None }, listing);
        window.tick(&open.iter().copied().collect());
        window
    }

    /// The window to choose what to import of `files`, all of it ticked to start with.
    pub fn to_import(files: ProjectFiles) -> Self {
        let listing = files.listing();
        let mut window = Self::new(Purpose::Import(Box::new(files)), listing);
        window.ticked.fill(true);
        window
    }

    fn new(purpose: Purpose, listing: Listing) -> Self {
        let rows = rows_of(&listing);
        let ticked = vec![false; rows.len()];
        Self { purpose, listing, rows, ticked, needed: None, search: String::new() }
    }

    fn tick(&mut self, keys: &HashSet<ItemKey>) {
        self.ticked = self.listing.items.iter().map(|item| keys.contains(&item.key)).collect();
    }

    /// Lists `listing` instead, what the project holds now. What was ticked stays so, if it is still there.
    pub fn refresh(&mut self, listing: Listing) {
        let ticked = self.listing.items.iter().zip(&self.ticked);
        let keys = ticked.filter(|(_, &ticked)| ticked).map(|(item, _)| item.key).collect();
        self.rows = rows_of(&listing);
        self.listing = listing;
        self.needed = None;
        self.tick(&keys);
    }

    /// What it lists, and what of it is ticked.
    pub fn choice(&self) -> (&Listing, &[bool]) {
        (&self.listing, &self.ticked)
    }

    /// The file it imports from, if it does.
    pub fn files(&self) -> Option<&ProjectFiles> {
        match &self.purpose {
            Purpose::Import(files) => Some(files),
            Purpose::Export { .. } => None,
        }
    }

    /// Whether the images of mods that what is exported shows go along.
    pub fn with_images(&self) -> bool {
        matches!(self.purpose, Purpose::Export { with_images: true, .. })
    }

    /// Says in the window what was exported.
    pub fn set_outcome(&mut self, written: String) {
        if let Purpose::Export { outcome, .. } = &mut self.purpose {
            *outcome = Some(written);
        }
    }

    /// Draws the window; `images` are those of mods the user imported.
    /// Returns what the user did, if anything.
    pub fn show(&mut self, context: &egui::Context, images: &ImportedImages) -> Option<FilesAction> {
        let needed = match &self.needed {
            Some((ticks, needed)) if *ticks == self.ticked => needed.clone(),
            _ => {
                let needed = self.listing.with_needs(&self.ticked);
                self.needed = Some((self.ticked.clone(), needed.clone()));
                needed
            }
        };
        let (id, title) = match &self.purpose {
            Purpose::Export { .. } => ("project_files_export", "Export Project Files".to_string()),
            Purpose::Import(files) => ("project_files_import", format!("Import {}", files.title())),
        };
        let mut action = None;
        let open = show_window(context, id, &title, |ui, part| match part {
            Part::Heading => self.show_heading(ui),
            Part::Lists => {
                self.show_warnings(ui, &needed);
                let search = self.search.trim().to_lowercase();
                self.show_lists(ui, &needed, &search);
                self.show_images(ui, &needed, images);
            }
            Part::Buttons => {
                if let Some(done) = self.show_buttons(ui, &needed) {
                    action = Some(done);
                }
            }
        });
        if !open {
            action = Some(FilesAction::Close);
        }
        action
    }

    fn show_heading(&mut self, ui: &mut egui::Ui) {
        if let Purpose::Import(files) = &self.purpose {
            ui.label(egui::RichText::new(files.path.display().to_string()).weak().small());
        }
        ui.label(match (&self.purpose, self.rows.is_empty()) {
            (Purpose::Export { .. }, true) => {
                "Your project has nothing to export yet: no dungeons, cells, settlements, outdoor cells or custom \
                 models of your own."
            }
            (Purpose::Export { .. }, false) => {
                "Tick what to put in the file, to import into another project or share. What the ticked items need \
                 goes along: the cells a dungeon or settlement is built with, and the custom models cells use."
            }
            (Purpose::Import(_), true) => "This file holds nothing.",
            (Purpose::Import(_), false) => {
                "Tick what to bring into your project; it goes into a folder named after the file. What the ticked \
                 items need comes too. Nothing you have is replaced."
            }
        });
        if !self.rows.is_empty() {
            ui.add(
                egui::TextEdit::singleline(&mut self.search).hint_text("Search").desired_width(f32::INFINITY),
            );
        }
    }

    fn show_warnings(&self, ui: &mut egui::Ui, needed: &[bool]) {
        if let Purpose::Export { outcome: Some(written), .. } = &self.purpose {
            ui.colored_label(DONE_COLOUR, format!("Exported {written}"));
        }
        let missing = self.listing.with_missing_models(needed);
        if !missing.is_empty() {
            const SHOWN: usize = 10;
            let mut names: Vec<&str> = missing.iter().take(SHOWN).map(|&(name, _)| name).collect();
            if missing.len() > SHOWN {
                names.push("…");
            }
            let whose = match self.purpose {
                Purpose::Export { .. } => "that you no longer have",
                Purpose::Import(_) => "that the file does not hold",
            };
            ui.colored_label(
                WARNING_COLOUR,
                format!("Some use custom models {whose}; those will be missing: {}", names.join(", ")),
            );
        }
    }

    /// Draws the lists, kind by kind; `needed` is what goes along for the ticks.
    fn show_lists(&mut self, ui: &mut egui::Ui, needed: &[bool], search: &str) {
        let exporting = matches!(self.purpose, Purpose::Export { .. });
        let mut first = 0;
        for kind in ItemKind::ALL {
            // The listing is in the order of the kinds.
            let count = self.listing.items[first..].iter().take_while(|item| item.key.kind() == kind).count();
            let range = first..first + count;
            let section = Section {
                heading: heading(kind),
                explanation: explanation(kind, exporting),
                rows: &self.rows[range.clone()],
                ticked: &mut self.ticked[range.clone()],
                needed: &needed[range],
            };
            show_section(ui, section, search);
            first += count;
        }
    }

    /// The images of mods that go along.
    fn show_images(&mut self, ui: &mut egui::Ui, needed: &[bool], images: &ImportedImages) {
        match &mut self.purpose {
            Purpose::Export { with_images, .. } => {
                let used = self.listing.images_used(needed, images);
                if used.is_empty() {
                    return;
                }
                let mods: BTreeSet<&str> = used.iter().map(|(_, image)| image.source.as_str()).collect();
                let mods = mods.into_iter().collect::<Vec<_>>().join(", ");
                ui.add_space(4.0);
                ui.checkbox(
                    with_images,
                    format!("Include the {} images of mods these show ({mods})", used.len()),
                )
                .on_hover_text(
                    "Images you imported from Daggerfall Unity mods, which the flats of these cells show. Without \
                     them, whoever imports the file sees those flats only after importing that mod too.",
                );
            }
            Purpose::Import(files) if files.image_count() > 0 => {
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(format!(
                        "The file also holds {} images of mods: those that what is ticked shows come along, \
                         unless you have them.",
                        files.image_count()
                    ))
                    .weak(),
                );
            }
            Purpose::Import(_) => {}
        }
    }

    /// Draws the buttons. Returns what the user did, if anything.
    fn show_buttons(&self, ui: &mut egui::Ui, needed: &[bool]) -> Option<FilesAction> {
        let chosen = needed.iter().filter(|&&flag| flag).count();
        let items = if chosen == 1 { "item" } else { "items" };
        let (go, hint, close) = match self.purpose {
            Purpose::Export { outcome: None, .. } => {
                (format!("Export {chosen} {items}…"), "Tick something to export", "Cancel")
            }
            Purpose::Export { .. } => {
                (format!("Export {chosen} {items}…"), "Tick something to export", "Close")
            }
            Purpose::Import(_) => {
                (format!("Import {chosen} {items}"), "Tick something to bring in", "Cancel")
            }
        };
        let mut action = None;
        if ui.add_enabled(chosen > 0, egui::Button::new(go)).on_disabled_hover_text(hint).clicked() {
            action = Some(FilesAction::Go);
        }
        if ui.button(close).clicked() {
            action = Some(FilesAction::Close);
        }
        action
    }
}

/// How each thing of `listing` is shown: its name, and a little about it.
fn rows_of(listing: &Listing) -> Vec<String> {
    let row = |name: &str, about: &str| match about.is_empty() {
        true => name.to_string(),
        false => format!("{name}   ·   {about}"),
    };
    listing.items.iter().map(|item| row(&item.name, &item.about)).collect()
}

fn heading(kind: ItemKind) -> &'static str {
    match kind {
        ItemKind::Dungeon => "Dungeons",
        ItemKind::DungeonCell => "Dungeon cells",
        ItemKind::Settlement => "Settlements",
        ItemKind::OutdoorCell => "Outdoor cells",
        ItemKind::Inside => "Interiors",
        ItemKind::Model => "Custom models",
    }
}

fn explanation(kind: ItemKind, exporting: bool) -> &'static str {
    match (kind, exporting) {
        (ItemKind::Dungeon, _) => {
            "With the cells of their own they are built with, and their place on the world map. A dungeon's own music \
             file and sky image stay out"
        }
        (ItemKind::DungeonCell, _) => "Single cells. Those a ticked dungeon uses go along with it",
        (ItemKind::Settlement, _) => {
            "With the outdoor cells of their own they are built with, their land and their place on the world map"
        }
        (ItemKind::OutdoorCell, _) => {
            "With their buildings, outside and inside. Those a ticked settlement uses go along with it"
        }
        (ItemKind::Inside, true) => {
            "Single buildings with an inside you made or changed. Each is imported as an outdoor cell with that \
             building alone"
        }
        (ItemKind::Inside, false) => {
            "Single buildings with their inside. Each comes in as an outdoor cell with that building alone; from \
             there, its inside can be copied into any building of yours"
        }
        (ItemKind::Model, true) => {
            "Models you imported or combined, with their textures. Those the ticked cells use go along with them"
        }
        (ItemKind::Model, false) => {
            "They are listed under Custom Models in the asset palette. One just like a model you have is not added again"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::headless::{click, draw, find_text};
    use super::*;
    use crate::custom_models::CustomModelLibrary;
    use crate::project::{Project, ProjectDungeonRoom};

    /// A project with a dungeon that uses one of its two cells.
    fn project() -> Project {
        let mut project = Project::default();
        let hall = project.add_empty_room("Hall");
        project.add_empty_room("Spare");
        let keep = project.add_empty_dungeon("Keep");
        project.dungeon_mut(keep).unwrap().rooms = vec![ProjectDungeonRoom {
            block_name: "N0000004.RDB".to_string(),
            grid_x: 0,
            grid_z: 0,
            is_starting_block: true,
            room: Some(hall),
        }];
        project
    }

    fn listing(project: &Project) -> Listing {
        Listing::of_project(project, &CustomModelLibrary::default(), &|_| None, None)
    }

    #[test]
    fn what_is_clicked_is_exported_and_imported() {
        let context = egui::Context::default();
        let images = ImportedImages::default();
        let mut project = project();
        let mut window = ProjectFilesWindow::to_export(listing(&project), &[]);
        let mut action = None;
        let mut frame = |window: &mut ProjectFilesWindow, events: &[egui::Event]| {
            let texts = draw(&context, events, |context| {
                if let Some(done) = window.show(context, &images) {
                    action = Some(done);
                }
            });
            (texts, action.take())
        };
        let at = |texts: &[(String, egui::Pos2)], wanted: &str| {
            find_text(texts, wanted).unwrap_or_else(|| panic!("{wanted} is not shown in {texts:?}"))
        };
        let primary = egui::PointerButton::Primary;

        // Nothing is ticked, so there is nothing to export.
        let (texts, _) = frame(&mut window, &[]);
        let (_, done) = frame(&mut window, &click(at(&texts, "Export 0 items…"), primary));
        assert_eq!(done, None);
        // Its cell goes with the dungeon.
        let (texts, _) = frame(&mut window, &click(at(&texts, "Keep   ·   1 cell"), primary));
        assert!(texts.iter().any(|(text, _)| text.starts_with("Hall") && text.ends_with("(needed)")));
        let (_, done) = frame(&mut window, &click(at(&texts, "Export 2 items…"), primary));
        assert_eq!(done, Some(FilesAction::Go));

        // What is ticked stays so when the project changes.
        project.add_empty_dungeon("Another");
        window.refresh(listing(&project));
        assert_eq!(window.choice().0.summary(window.choice().1), "1 dungeon");
        window.set_outcome("1 dungeon to somewhere".to_string());
        let (texts, _) = frame(&mut window, &[]);
        assert!(find_text(&texts, "Exported 1 dungeon to somewhere").is_some());

        // The file written from it, to import: all of it is ticked.
        let path = std::env::temp_dir().join(format!("ddm-files-window-{}.ddm", std::process::id()));
        let models = CustomModelLibrary::default();
        let sources =
            crate::project_files::ExportSources { project: &project, models: &models, images: None };
        crate::project_files::export(&sources, window.choice().0, window.choice().1, &path).unwrap();
        let files = ProjectFiles::read(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        let mut window = ProjectFilesWindow::to_import(files);
        let (texts, _) = frame(&mut window, &[]);
        let (_, done) = frame(&mut window, &click(at(&texts, "Import 2 items"), primary));
        assert_eq!(done, Some(FilesAction::Go));
        let (texts, _) = frame(&mut window, &click(at(&texts, "Keep   ·   1 cell"), primary));
        let (_, done) = frame(&mut window, &click(at(&texts, "Cancel"), primary));
        assert_eq!(done, Some(FilesAction::Close));
        assert_eq!(window.choice().0.summary(window.choice().1), "1 dungeon cell");
    }
}
