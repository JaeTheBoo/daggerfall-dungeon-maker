//! The window that brings a Daggerfall Unity mod (`.dfmod`) into the
//! project (**Import > Import Daggerfall Unity mod…**): it lists what the mod
//! holds that a project can use, each with a tick box, and brings in what is
//! ticked (see [`crate::dfmod::import`]), with what the ticked items need of
//! the mod: the cells its locations are built with, and the models and
//! images its cells use. Models its cells use that neither it nor Daggerfall
//! has are looked for while the window is open (see
//! [`crate::dfmod::borrowed`]): those of mods the user imported before come
//! in with them; for the rest, the window says which mod beside it has them.

use std::collections::BTreeMap;
use std::sync::mpsc::{Receiver, TryRecvError};

use eframe::egui;

use super::tick_list::{show_section, show_window, Part, Section, WARNING_COLOUR};
use crate::arena2::{Arena2Library, REGION_NAMES};
use crate::custom_models::CustomModelLibrary;
use crate::dfmod::borrowed::{BorrowedModel, BorrowedModels};
use crate::dfmod::import::{ImportChoice, ModNeeds};
use crate::dfmod::{ModArchive, ModContents};

/// A mod opened for import, and what the user ticked of it.
pub struct ModImportWindow {
    pub archive: ModArchive,
    pub contents: ModContents,
    pub choice: ImportChoice,
    /// What each of the mod's blocks uses, read once.
    needs: ModNeeds,
    /// What comes in for the ticks as they were last drawn: they, and what they need.
    needed: Option<(ImportChoice, ImportChoice)>,
    search: String,
    /// The models its cells use of other mods imported before, once found.
    borrowed: Vec<BorrowedModel>,
    /// Those found only in mods not imported, which stay out.
    not_imported: Vec<BorrowedModel>,
    /// What the search of the other mods found no mod has, and the mods it could not read.
    not_found: Vec<u32>,
    unread: Vec<String>,
    /// The search of the other mods under way, and how many models it looks for.
    finding: Option<(Receiver<BorrowedModels>, usize)>,
}

/// What the user did in the window.
pub enum ModImportAction {
    Import,
    Cancel,
}

impl ModImportWindow {
    /// The window for `archive`; `library` says which models Daggerfall has,
    /// and `models` which mods the user imported before.
    pub fn new(archive: ModArchive, library: &Arena2Library, models: &CustomModelLibrary) -> Self {
        let contents = archive.read();
        let mut choice = ImportChoice::everything(&contents);
        // Models and images are only brought in by default when what comes in needs them.
        choice.models.fill(false);
        choice.images.fill(false);
        let needs = ModNeeds::of(&archive, &contents);
        // The models its cells use that neither it nor Daggerfall has are looked for in the mods
        // imported before, and in the mods beside it to say where the rest are.
        let elsewhere = needs.models_from_elsewhere(&contents, |id| library.has_daggerfall_model(id));
        let finding = match (elsewhere.is_empty(), archive.path.parent()) {
            (false, Some(folder)) => {
                let (sender, receiver) = std::sync::mpsc::channel();
                let (folder, own, count) = (folder.to_path_buf(), archive.path.clone(), elsewhere.len());
                let imported = crate::dfmod::borrowed::imported_mods(models.models());
                std::thread::spawn(move || {
                    let found = crate::dfmod::borrowed::find_models(&folder, &own, &imported, &elsewhere);
                    let _ = sender.send(found);
                });
                Some((receiver, count))
            }
            _ => None,
        };
        Self {
            archive,
            contents,
            choice,
            needs,
            needed: None,
            search: String::new(),
            borrowed: Vec::new(),
            not_imported: Vec::new(),
            not_found: Vec::new(),
            unread: Vec::new(),
            finding,
        }
    }

    /// What will be brought in: what is ticked, and what that needs.
    pub fn final_choice(&self) -> ImportChoice {
        self.choice.clone().with_needs(&self.contents, &self.needs, &self.borrowed)
    }

    /// The models of other mods its cells use, as found so far.
    pub fn borrowed(&self) -> &[BorrowedModel] {
        &self.borrowed
    }

    /// Takes what the search of the other mods found, once it is done.
    fn take_found(&mut self, context: &egui::Context) {
        let Some((receiver, _)) = &self.finding else { return };
        match receiver.try_recv() {
            Ok(found) => {
                self.choice.borrowed_models = vec![false; found.found.len()];
                self.borrowed = found.found;
                self.not_imported = found.not_imported;
                self.not_found = found.missing;
                self.unread = found.problems;
                self.needed = None;
                self.finding = None;
            }
            Err(TryRecvError::Empty) => context.request_repaint_after(std::time::Duration::from_millis(100)),
            Err(TryRecvError::Disconnected) => self.finding = None,
        }
    }

    /// Draws the window. Returns what the user did, if anything.
    pub fn show(&mut self, context: &egui::Context) -> Option<ModImportAction> {
        self.take_found(context);
        let needed = match &self.needed {
            Some((ticks, needed)) if *ticks == self.choice => needed.clone(),
            _ => {
                let needed = self.final_choice();
                self.needed = Some((self.choice.clone(), needed.clone()));
                needed
            }
        };
        let mut action = None;
        let title = format!("Import {}", self.archive.title);
        let open = show_window(context, "mod_import_list", &title, |ui, part| match part {
            Part::Heading => self.show_heading(ui),
            Part::Lists => {
                self.show_warnings(ui);
                let search = self.search.trim().to_lowercase();
                self.show_lists(ui, &needed, &search);
            }
            Part::Buttons => {
                if let Some(done) = self.show_buttons(ui, &needed) {
                    action = Some(done);
                }
            }
        });
        if !open {
            action = Some(ModImportAction::Cancel);
        }
        action
    }

    /// Whether the mod holds nothing a project can use.
    fn is_empty(&self) -> bool {
        let contents = &self.contents;
        contents.dungeon_cells.is_empty()
            && contents.outdoor_cells.is_empty()
            && contents.buildings.is_empty()
            && contents.locations.is_empty()
            && contents.models.is_empty()
            && contents.images.is_empty()
    }

    fn show_heading(&mut self, ui: &mut egui::Ui) {
        ui.label(egui::RichText::new(self.archive.path.display().to_string()).weak().small());
        if self.is_empty() {
            ui.label(
                "This mod holds nothing a project can use: no locations, dungeon or outdoor blocks, \
                 replaced buildings, models or images. (It may change the game with scripts only.)",
            );
            return;
        }
        ui.label(
            "Tick what to bring into your project; it goes into a folder named after the mod. What the \
             ticked items need of the mod comes too: the cells its locations are built with, and the \
             models and images its cells use.",
        );
        ui.add(egui::TextEdit::singleline(&mut self.search).hint_text("Search").desired_width(f32::INFINITY));
    }

    /// What will be missing of what comes in. (Above the lists, where it
    /// scrolls with them: there can be a lot of it.)
    fn show_warnings(&self, ui: &mut egui::Ui) {
        // Models of mods not imported stay out: which mod has them.
        let mut not_imported: BTreeMap<&str, Vec<u32>> = BTreeMap::new();
        for model in &self.not_imported {
            not_imported.entry(model.mod_title.as_str()).or_default().push(model.id);
        }
        for (title, ids) in not_imported {
            let (models, are) = match ids.len() {
                1 => ("model", "is"),
                _ => ("models", "are"),
            };
            ui.colored_label(
                WARNING_COLOUR,
                format!(
                    "{} {models} its cells use {are} in {title}, which you have not imported ({}): left out, \
                     so what stands on them may float. To have them, import them from {title} first, then \
                     this mod.",
                    ids.len(),
                    id_list(&ids)
                ),
            );
        }
        if !self.not_found.is_empty() {
            ui.colored_label(
                WARNING_COLOUR,
                format!(
                    "{} models its cells use are in neither it, Daggerfall nor any mod beside it ({}): \
                     they will be missing.",
                    self.not_found.len(),
                    id_list(&self.not_found)
                ),
            );
        }
        if !self.contents.problems.is_empty() {
            ui.colored_label(
                WARNING_COLOUR,
                format!(
                    "{} of its files could not be read: {}{}",
                    self.contents.problems.len(),
                    self.contents.problems.iter().take(3).cloned().collect::<Vec<_>>().join("; "),
                    if self.contents.problems.len() > 3 { "; …" } else { "" }
                ),
            );
        }
    }

    /// Draws the buttons. Returns what the user did, if anything.
    fn show_buttons(&self, ui: &mut egui::Ui, needed: &ImportChoice) -> Option<ModImportAction> {
        if self.is_empty() {
            return ui.button("Close").clicked().then_some(ModImportAction::Cancel);
        }
        let mut action = None;
        let count = |flags: &[bool]| flags.iter().filter(|&&flag| flag).count();
        let chosen = count(&needed.dungeon_cells)
            + count(&needed.outdoor_cells)
            + count(&needed.buildings)
            + count(&needed.locations)
            + count(&needed.models)
            + count(&needed.images)
            + count(&needed.borrowed_models);
        let searching = self.finding.is_some();
        let import = ui
            .add_enabled(chosen > 0 && !searching, egui::Button::new(format!("Import {chosen} items")))
            .on_disabled_hover_text(match searching {
                true => "Still looking in your other mods for the models its cells use",
                false => "Tick something to bring in",
            });
        if import.clicked() {
            action = Some(ModImportAction::Import);
        }
        if ui.button("Cancel").clicked() {
            action = Some(ModImportAction::Cancel);
        }
        if let Some((_, count)) = &self.finding {
            ui.spinner();
            ui.add(
                egui::Label::new(format!("Looking in your other mods for {count} models its cells use…"))
                    .truncate(),
            )
            .on_hover_text("Models its cells use that neither it nor Daggerfall has");
        }
        action
    }

    /// Draws the lists; `needed` is what comes in for the ticks, and only
    /// rows holding `search` are listed.
    fn show_lists(&mut self, ui: &mut egui::Ui, needed: &ImportChoice, search: &str) {
        let contents = &self.contents;
        let region = |index: usize| REGION_NAMES.get(index).copied().unwrap_or("unknown region");
        let locations: Vec<String> = contents
            .locations
            .iter()
            .map(|file| {
                let location = &file.location;
                let kind = match location.dungeon_blocks.is_empty() {
                    true => format!("settlement, {} × {} cells", location.width, location.height),
                    false => format!("dungeon, {} cells", location.dungeon_blocks.len()),
                };
                let place = match location.replaces_index {
                    Some(_) => "replaces Daggerfall's",
                    None => "new",
                };
                format!("{}   ·   {kind}   ·   {}, {place}", location.name, region(location.region_index))
            })
            .collect();
        let dungeon_cells: Vec<String> =
            contents.dungeon_cells.iter().map(|cell| cell.name.clone()).collect();
        let outdoor_cells: Vec<String> =
            contents.outdoor_cells.iter().map(|cell| cell.name.clone()).collect();
        let buildings: Vec<String> = contents
            .buildings
            .iter()
            .map(|building| format!("{}, building {}", building.block, building.record + 1))
            .collect();
        let models: Vec<String> =
            contents.models.iter().map(|model| format!("{}   ·   {}", model.id, model.path)).collect();
        let images: Vec<String> = contents
            .images
            .iter()
            .map(|image| format!("Archive {}, record {}", image.texture.archive, image.texture.record))
            .collect();
        let borrowed: Vec<String> = self
            .borrowed
            .iter()
            .map(|model| format!("{}   ·   from {}", model.id, model.mod_title))
            .collect();

        for section in [
            Section {
                heading: "Locations",
                needed: &needed.locations,
                explanation: "Dungeons (locations with a dungeon) and settlements the mod adds, or puts in place of \
                        Daggerfall's: each becomes a project dungeon or settlement, placed where the mod puts it",
                rows: &locations,
                ticked: &mut self.choice.locations,
            },
            Section {
                heading: "Dungeon cells",
                needed: &needed.dungeon_cells,
                explanation: "Dungeon blocks (RDB) the mod has: each becomes a cell of your project",
                rows: &dungeon_cells,
                ticked: &mut self.choice.dungeon_cells,
            },
            Section {
                heading: "Outdoor cells",
                needed: &needed.outdoor_cells,
                explanation: "Outdoor blocks (RMB) the mod has: each becomes an outdoor cell of your project",
                rows: &outdoor_cells,
                ticked: &mut self.choice.outdoor_cells,
            },
            Section {
                heading: "Replaced buildings",
                needed: &needed.buildings,
                explanation: "Buildings of Daggerfall's outdoor blocks the mod replaces (outside and inside): each \
                        block comes in as an outdoor cell of your project with its buildings replaced",
                rows: &buildings,
                ticked: &mut self.choice.buildings,
            },
            Section {
                heading: "Models",
                needed: &needed.models,
                explanation: "The mod's models (prefabs named after a model id): each becomes an imported model, under \
                        Custom Models in the asset palette. Those the cells brought in use come with them",
                rows: &models,
                ticked: &mut self.choice.models,
            },
            Section {
                heading: "Models of other mods",
                needed: &needed.borrowed_models,
                explanation: "Models its cells use that neither it nor Daggerfall has, found in mods you imported \
                        before (such as the hills and cliffs of RMB Resource Pack): each becomes an imported model, \
                        or one imported before is used again. Those the cells brought in use come with them. \
                        Models of mods you have not imported stay out. The game shows them only while that mod \
                        is installed too",
                rows: &borrowed,
                ticked: &mut self.choice.borrowed_models,
            },
            Section {
                heading: "Images",
                needed: &needed.images,
                explanation: "The mod's images for texture archives Daggerfall does not have (flats, and models' \
                        textures): kept so they show in the editor. Those the cells brought in use come with them. \
                        The game shows them only while this mod is installed",
                rows: &images,
                ticked: &mut self.choice.images,
            },
        ] {
            show_section(ui, section, search);
        }
    }
}

/// Up to 20 of `ids`, written out.
fn id_list(ids: &[u32]) -> String {
    const SHOWN: usize = 20;
    let mut text = ids.iter().take(SHOWN).map(u32::to_string).collect::<Vec<_>>().join(", ");
    if ids.len() > SHOWN {
        text.push_str(&format!(" and {} more", ids.len() - SHOWN));
    }
    text
}
