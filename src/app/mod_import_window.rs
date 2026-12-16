//! The window that brings a Daggerfall Unity mod (`.dfmod`) into the
//! project (**File > Import Daggerfall Unity mod…**): it lists what the mod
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

use crate::arena2::{Arena2Library, REGION_NAMES};
use crate::custom_models::CustomModelLibrary;
use crate::dfmod::borrowed::{BorrowedModel, BorrowedModels};
use crate::dfmod::import::{ImportChoice, ModNeeds};
use crate::dfmod::{ModArchive, ModContents};

/// Rows listed under each heading before "Show all" is needed.
const SHOWN_ROWS: usize = 400;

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

/// One list of the window: its heading, what it holds, and the ticks.
struct Section<'rows> {
    heading: &'static str,
    /// What comes in because something ticked needs it.
    needed: &'rows [bool],
    hover: &'static str,
    rows: Vec<String>,
    flags: &'rows mut Vec<bool>,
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
        let mut action = None;
        let mut open = true;
        let title = format!("Import {}", self.archive.title);
        let screen = context.screen_rect();
        egui::Window::new(title)
            .id(egui::Id::new("mod_import_window"))
            .open(&mut open)
            .default_size([560.0, 620.0_f32.min(screen.height() - 80.0)])
            .max_height(screen.height() - 60.0)
            .resizable(true)
            .collapsible(false)
            .show(context, |ui| {
                ui.label(egui::RichText::new(self.archive.path.display().to_string()).weak().small());
                let contents = &self.contents;
                let total = contents.dungeon_cells.len()
                    + contents.outdoor_cells.len()
                    + contents.buildings.len()
                    + contents.locations.len()
                    + contents.models.len()
                    + contents.images.len();
                if total == 0 {
                    ui.add_space(8.0);
                    ui.label(
                        "This mod holds nothing a project can use: no locations, dungeon or outdoor blocks, \
                         replaced buildings, models or images. (It may change the game with scripts only.)",
                    );
                    ui.add_space(8.0);
                    if ui.button("Close").clicked() {
                        action = Some(ModImportAction::Cancel);
                    }
                    return;
                }
                ui.label(
                    "Tick what to bring into your project; it goes into a folder named after the mod. What the \
                     ticked items need of the mod comes too: the cells its locations are built with, and the \
                     models and images its cells use.",
                );
                ui.add(egui::TextEdit::singleline(&mut self.search).hint_text("Search").desired_width(f32::INFINITY));
                let search = self.search.trim().to_lowercase();
                let needed = match &self.needed {
                    Some((ticks, needed)) if *ticks == self.choice => needed.clone(),
                    _ => {
                        let needed = self.final_choice();
                        self.needed = Some((self.choice.clone(), needed.clone()));
                        needed
                    }
                };
                let sections = self.sections(&needed);
                egui::ScrollArea::vertical().auto_shrink([false, false]).max_height(ui.available_height() - 70.0).show(
                    ui,
                    |ui| {
                        for (index, section) in sections.into_iter().enumerate() {
                            show_section(ui, index, section, &search);
                        }
                    },
                );
                if let Some((_, count)) = &self.finding {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(format!(
                            "Looking in your other mods for {count} models its cells use that neither it nor \
                             Daggerfall has…"
                        ));
                    });
                }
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
                        egui::Color32::from_rgb(255, 190, 90),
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
                        egui::Color32::from_rgb(255, 190, 90),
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
                        egui::Color32::from_rgb(255, 190, 90),
                        format!(
                            "{} of its files could not be read: {}{}",
                            self.contents.problems.len(),
                            self.contents.problems.iter().take(3).cloned().collect::<Vec<_>>().join("; "),
                            if self.contents.problems.len() > 3 { "; …" } else { "" }
                        ),
                    );
                }
                ui.separator();
                ui.horizontal(|ui| {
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
                });
            });
        if !open {
            action = Some(ModImportAction::Cancel);
        }
        action
    }

    /// The window's lists; `needed` is what comes in for the ticks.
    fn sections<'window>(&'window mut self, needed: &'window ImportChoice) -> Vec<Section<'window>> {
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
        let dungeon_cells = contents.dungeon_cells.iter().map(|cell| cell.name.clone()).collect();
        let outdoor_cells = contents.outdoor_cells.iter().map(|cell| cell.name.clone()).collect();
        let buildings = contents
            .buildings
            .iter()
            .map(|building| format!("{}, building {}", building.block, building.record + 1))
            .collect();
        let models =
            contents.models.iter().map(|model| format!("{}   ·   {}", model.id, model.path)).collect();
        let images = contents
            .images
            .iter()
            .map(|image| format!("Archive {}, record {}", image.texture.archive, image.texture.record))
            .collect();
        let borrowed = self
            .borrowed
            .iter()
            .map(|model| format!("{}   ·   from {}", model.id, model.mod_title))
            .collect();

        vec![
            Section {
                heading: "Locations",
                needed: &needed.locations,
                hover: "Dungeons (locations with a dungeon) and settlements the mod adds, or puts in place of \
                        Daggerfall's: each becomes a project dungeon or settlement, placed where the mod puts it",
                rows: locations,
                flags: &mut self.choice.locations,
            },
            Section {
                heading: "Dungeon cells",
                needed: &needed.dungeon_cells,
                hover: "Dungeon blocks (RDB) the mod has: each becomes a cell of your project",
                rows: dungeon_cells,
                flags: &mut self.choice.dungeon_cells,
            },
            Section {
                heading: "Outdoor cells",
                needed: &needed.outdoor_cells,
                hover: "Outdoor blocks (RMB) the mod has: each becomes an outdoor cell of your project",
                rows: outdoor_cells,
                flags: &mut self.choice.outdoor_cells,
            },
            Section {
                heading: "Replaced buildings",
                needed: &needed.buildings,
                hover: "Buildings of Daggerfall's outdoor blocks the mod replaces (outside and inside): each \
                        block comes in as an outdoor cell of your project with its buildings replaced",
                rows: buildings,
                flags: &mut self.choice.buildings,
            },
            Section {
                heading: "Models",
                needed: &needed.models,
                hover: "The mod's models (prefabs named after a model id): each becomes an imported model, under \
                        Custom Models in the asset palette. Those the cells brought in use come with them",
                rows: models,
                flags: &mut self.choice.models,
            },
            Section {
                heading: "Models of other mods",
                needed: &needed.borrowed_models,
                hover: "Models its cells use that neither it nor Daggerfall has, found in mods you imported \
                        before (such as the hills and cliffs of RMB Resource Pack): each becomes an imported model, \
                        or one imported before is used again. Those the cells brought in use come with them. \
                        Models of mods you have not imported stay out. The game shows them only while that mod \
                        is installed too",
                rows: borrowed,
                flags: &mut self.choice.borrowed_models,
            },
            Section {
                heading: "Images",
                needed: &needed.images,
                hover: "The mod's images for texture archives Daggerfall does not have (flats, and models' \
                        textures): kept so they show in the editor. Those the cells brought in use come with them. \
                        The game shows them only while this mod is installed",
                rows: images,
                flags: &mut self.choice.images,
            },
        ]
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

/// Draws one list with its tick boxes, marking what comes in because something ticked needs it.
fn show_section(ui: &mut egui::Ui, index: usize, section: Section<'_>, search: &str) {
    let Section { heading, needed: needs, hover, rows, flags } = section;
    if rows.is_empty() {
        return;
    }
    let ticked = flags.iter().filter(|&&flag| flag).count();
    let header = format!("{heading} ({ticked} of {} ticked)", rows.len());
    egui::CollapsingHeader::new(header)
        .id_salt(("mod_import_section", index))
        .default_open(rows.len() <= 40)
        .show(ui, |ui| {
            ui.label(egui::RichText::new(hover).weak().small());
            ui.horizontal(|ui| {
                if ui.small_button("Tick all").clicked() {
                    flags.fill(true);
                }
                if ui.small_button("Tick none").clicked() {
                    flags.fill(false);
                }
            });
            let mut shown = 0;
            for (row, label) in rows.iter().enumerate() {
                if !search.is_empty() && !label.to_lowercase().contains(search) {
                    continue;
                }
                shown += 1;
                if shown > SHOWN_ROWS {
                    ui.label(egui::RichText::new("…and more: search to find them").weak());
                    break;
                }
                let Some(flag) = flags.get_mut(row) else { continue };
                let response = ui.checkbox(flag, label.as_str());
                if !*flag && needs.get(row).copied().unwrap_or(false) {
                    response.on_hover_text("Comes in anyway: something ticked needs it");
                    ui.label(egui::RichText::new("   (needed)").weak().small());
                }
            }
        });
}
