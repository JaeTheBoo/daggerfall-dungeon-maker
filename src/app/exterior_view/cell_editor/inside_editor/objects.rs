//! The inside editor's outliner and the right-click menu of an inside's parts,
//! as a dungeon cell's objects have them (see [`crate::app::room_editor`], whose
//! menu this is).
//!
//! The names, prefabs and object lists they give the parts are kept beside the
//! inside's records (see [`crate::building_inside::PartNote`]), so they are undone
//! with the cell and saved in the project; the game never sees them. The menu
//! has no actions: nothing inside a building has one.

use eframe::egui;

use super::{describe_count, ExteriorView, InsideEdit};
use crate::app::room_editor::asset_palette::PREFAB_MARK;
use crate::app::room_editor::{
    default_object_name, folder_menu, object_display_name, object_menu, objects_within, prefab_base,
    rows_between, shared_folder, FolderMenuChoice, MenuPlace, ObjectMenuChoice, ObjectMenuInfo,
    ObjectMenuText, FOLDER_MARK, NO_BOX_TO_SELECT_WITHIN,
};
use crate::app::viewport_tools::{EditorResources, ViewportProjection};
use crate::arena2::{Arena2Library, Season, TextureKey};
use crate::building_inside::{is_prop_model, remove_parts, InsidePart, FEMALE_FLAG};
use crate::combine::can_combine_inside;
use crate::exterior::{uses_climate_textures, ClimateTextures};
use crate::scene::{FlatData, ObjectFolder, PrefabMember, SceneObject, SceneObjectKind};

/// What the outliner lists a part under when it is in no object list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PartKind {
    Room,
    Prop,
    Door,
    Flat,
    Marker,
    Person,
}

impl PartKind {
    const ALL: [Self; 6] = [Self::Room, Self::Prop, Self::Door, Self::Flat, Self::Marker, Self::Person];

    fn of(part: InsidePart, object: &SceneObject) -> Self {
        match (part, &object.kind) {
            (InsidePart::Model(_), SceneObjectKind::Model { model_id, .. }) if is_prop_model(*model_id) => {
                Self::Prop
            }
            (InsidePart::Model(_), _) => Self::Room,
            (InsidePart::Door(_), _) => Self::Door,
            (InsidePart::Flat(_), _) if object.is_marker() => Self::Marker,
            (InsidePart::Flat(_), _) => Self::Flat,
            (InsidePart::Person(_), _) => Self::Person,
        }
    }

    /// The heading its parts are listed under, and what they are.
    fn heading(self) -> (&'static str, &'static str) {
        match self {
            Self::Room => {
                ("Rooms and walls", "The inside's own models: rooms, walls, stairs, and your models")
            }
            Self::Prop => ("Props", "Furniture and clutter, which stand on their bottom"),
            Self::Door => ("Inside doors", "Doors between rooms, which the game opens and closes"),
            Self::Flat => ("Flats", "Lamps, candles and clutter drawn as sprites"),
            Self::Marker => ("Markers", "Invisible in the game; they tell it where things go"),
            Self::Person => ("People", "Shopkeepers, residents, quest givers"),
        }
    }

    /// What one of them is called in its row.
    fn label(self) -> &'static str {
        match self {
            Self::Room => "Model",
            Self::Prop => "Prop",
            Self::Door => "Inside door",
            Self::Flat => "Flat",
            Self::Marker => "Marker",
            Self::Person => "Person",
        }
    }
}

/// A heading of the outliner.
enum Section {
    /// An object list the user made.
    Folder(ObjectFolder),
    /// The parts of a kind that are in no object list.
    Kind(PartKind),
}

impl InsideEdit {
    /// The part object `object` of the scene comes from.
    fn part(&self, object: usize) -> Option<InsidePart> {
        self.parts.get(object).copied()
    }

    /// The parts the objects `objects` of the scene come from.
    fn parts_of(&self, objects: &[usize]) -> Vec<InsidePart> {
        objects.iter().filter_map(|&object| self.part(object)).collect()
    }

    /// Selects exactly the objects `objects` (the last one is the main one),
    /// with the rest of each placed prefab among them.
    fn select_objects(&mut self, objects: Vec<usize>) {
        let whole = self.scene.with_whole_prefabs(objects);
        self.selected = self.parts_of(&whole);
    }

    /// Selects exactly `parts`, with the rest of each placed prefab among them.
    pub(super) fn select(&mut self, parts: Vec<InsidePart>) {
        self.selected = parts;
        self.select_objects(self.selected_objects());
    }

    /// Adds `part` to the selection, or takes it out if it is selected; with
    /// it, the rest of the placed prefab it is part of.
    pub(super) fn toggle(&mut self, part: InsidePart) {
        let Some(object) = self.parts.iter().position(|found| *found == part) else { return };
        let mut objects = self.selected_objects();
        if objects.contains(&object) {
            let prefab = self.scene.prefab_of(object);
            objects.retain(|selected| !prefab.contains(selected));
        } else {
            objects.push(object);
        }
        self.select_objects(objects);
    }

    /// The objects of the placed prefab under the pointer, if one is.
    pub(super) fn hovered_prefab(&self) -> Vec<usize> {
        match self.hovered {
            Some(object) if self.scene.objects.get(object).is_some_and(|object| object.prefab.is_some()) => {
                self.scene.prefab_of(object)
            }
            _ => Vec::new(),
        }
    }

    /// What object `object` is called by the pointer, with the prefab it is part of.
    pub(super) fn hover_text(&self, object: usize, resources: &EditorResources<'_>) -> Option<String> {
        let object = self.scene.objects.get(object)?;
        let name = object_display_name(object, resources.custom_names, resources.catalog);
        Some(match &object.prefab {
            Some(member) => format!(
                "{PREFAB_MARK} Prefab: {} ({})\n{name}\nRight-click to break it up",
                member.name,
                describe_count(self.scene.prefab_members(member.instance).len())
            ),
            None => name,
        })
    }

    /// The outliner's headings in order, each with its objects in order: the
    /// object lists the user made, oldest first, then the parts in no list by
    /// what they are.
    fn outliner_sections(&self) -> Vec<(Section, Vec<usize>)> {
        let folders = self.scene.folders().into_iter().map(|folder| {
            let members = self.scene.folder_members(folder.id);
            (Section::Folder(folder), members)
        });
        let kinds = PartKind::ALL.into_iter().map(|kind| {
            let members = self.scene.objects.iter().zip(&self.parts).enumerate();
            let members = members
                .filter(|(_, (object, &part))| object.folder.is_none() && PartKind::of(part, object) == kind)
                .map(|(index, _)| index)
                .collect();
            (Section::Kind(kind), members)
        });
        folders.chain(kinds).filter(|(_, members)| !members.is_empty()).collect()
    }

    /// Selects as a click on the outliner's row of object `clicked` does with
    /// `modifiers` held: the row; with Ctrl, as well as the rest or not any
    /// more; with Shift, every row shown from the one clicked last without it.
    fn click_row(&mut self, clicked: usize, modifiers: egui::Modifiers) {
        let Some(part) = self.part(clicked) else { return };
        if !modifiers.shift {
            match modifiers.command {
                true => self.toggle(part),
                false => self.select(vec![part]),
            }
            self.selection_anchor = Some(part);
            return;
        }
        let order: Vec<usize> = self.outliner_sections().into_iter().flat_map(|(_, rows)| rows).collect();
        let anchor = self
            .selection_anchor
            .and_then(|anchor| self.parts.iter().position(|part| *part == anchor))
            .or(self.selected_objects().last().copied());
        let range = anchor.and_then(|anchor| rows_between(&order, &self.outliner_shown, anchor, clicked));
        let Some(mut range) = range else {
            self.select(vec![part]);
            self.selection_anchor = Some(part);
            return;
        };
        if modifiers.command {
            let mut selection = self.selected_objects();
            selection.retain(|row| !range.contains(row));
            selection.extend(range);
            range = selection;
        }
        self.select_objects(range);
    }
}

impl ExteriorView {
    /// Draws the outliner of the inside's window: the object lists the user
    /// made, each with its parts, then the rest by what they are.
    pub(super) fn show_inside_outliner(
        &mut self,
        context: &egui::Context,
        resources: &mut EditorResources<'_>,
    ) {
        egui::SidePanel::left("inside_editor_outliner").resizable(true).default_width(230.0).show(
            context,
            |ui| {
                let Some(inside) = self.inside_mut() else { return };
                inside.outliner_shown.clear();
                let sections = inside.outliner_sections();
                ui.heading("Objects");
                ui.label(egui::RichText::new(format!("{} objects", inside.parts.len())).weak());
                ui.separator();
                let mut folder_choice = None;
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    for (section, rows) in sections {
                        match section {
                            Section::Folder(folder) => {
                                let header = egui::CollapsingHeader::new(format!(
                                    "{FOLDER_MARK} {} ({})",
                                    folder.name,
                                    rows.len()
                                ))
                                .id_salt(("inside_object_list", folder.id))
                                .default_open(true)
                                .show(ui, |ui| self.show_inside_rows(ui, &rows, resources))
                                .header_response
                                .on_hover_text(
                                    "An object list you made, to keep the inside organised; the game never sees \
                                     it. Right-click it to rename it, select its objects or remove it",
                                );
                                let Some(inside) = self.inside_mut() else { return };
                                if header.secondary_clicked() {
                                    inside.folder_rename = folder.name.clone();
                                    inside.rename_recorded = false;
                                }
                                header.context_menu(|ui| {
                                    if let Some(choice) = folder_menu(ui, &folder, &mut inside.folder_rename) {
                                        folder_choice = Some((choice, folder.id));
                                    }
                                });
                            }
                            Section::Kind(kind) => {
                                let (heading, hint) = kind.heading();
                                egui::CollapsingHeader::new(format!("{heading} ({})", rows.len()))
                                    .id_salt(("inside_parts", heading))
                                    .default_open(true)
                                    .show(ui, |ui| self.show_inside_rows(ui, &rows, resources))
                                    .header_response
                                    .on_hover_text(hint);
                            }
                        }
                    }
                });
                if let Some((choice, id)) = folder_choice {
                    self.apply_inside_folder_menu(choice, id, resources.library);
                }
                // Every row is drawn now, so Shift+click knows what lies between.
                if let Some(inside) = self.inside_mut() {
                    inside.scroll_to_selection = false;
                    if let Some((clicked, modifiers)) = inside.outliner_click.take() {
                        inside.click_row(clicked, modifiers);
                        inside.selected_box = None;
                    }
                }
            },
        );
    }

    /// Draws the outliner's row of each of the objects `rows`, with its right-click menu.
    fn show_inside_rows(&mut self, ui: &mut egui::Ui, rows: &[usize], resources: &mut EditorResources<'_>) {
        let Some(inside) = self.inside_mut() else { return };
        let selected = inside.selected_objects();
        let scroll = inside.scroll_to_selection;
        let mut menu_text = std::mem::take(&mut inside.menu_text);
        let (mut clicked, mut menu_opened, mut menu_choice) = (None, None, None);
        for &index in rows {
            let Some(inside) = self.inside_mut() else { break };
            inside.outliner_shown.push(index);
            let (Some(object), Some(part)) = (inside.scene.objects.get(index), inside.part(index)) else {
                continue;
            };
            let name = object_display_name(object, resources.custom_names, resources.catalog);
            let mark = if object.prefab.is_some() { format!("{PREFAB_MARK} ") } else { String::new() };
            let is_selected = selected.contains(&index);
            let label = format!("{mark}{name}  ·  {}", PartKind::of(part, object).label());
            let mut response = ui.selectable_label(is_selected, label);
            if let Some(member) = &object.prefab {
                response = response.on_hover_text(format!(
                    "Part of the prefab {}: clicking it selects the whole prefab. Right-click to break it up",
                    member.name
                ));
            }
            if response.clicked() {
                clicked = Some(index);
            }
            if response.secondary_clicked() {
                menu_opened = Some(index);
            }
            if is_selected && scroll {
                response.scroll_to_me(Some(egui::Align::Center));
            }
            response.context_menu(|ui| {
                if let Some(info) = self.inside_menu_info(index, resources) {
                    if let Some(choice) = object_menu(ui, &info, &mut menu_text) {
                        menu_choice = Some((choice, index));
                    }
                }
            });
        }
        let modifiers = ui.input(|input| input.modifiers);
        let Some(inside) = self.inside_mut() else { return };
        inside.menu_text = menu_text;
        if let Some(index) = clicked {
            inside.outliner_click = Some((index, modifiers));
        }
        if let Some(index) = menu_opened {
            self.prepare_inside_menu(Some(index), resources);
        }
        if let Some((choice, index)) = menu_choice {
            self.apply_inside_menu(choice, index, resources);
        }
    }

    /// Opens the menu of the part under the pointer on right-click (without
    /// dragging, which orbits) in the view `response` is of, and carries out
    /// the choice. Right-clicking empty space while several parts are selected
    /// opens it for them.
    pub(super) fn handle_inside_menu(
        &mut self,
        response: &egui::Response,
        projection: &ViewportProjection,
        resources: &mut EditorResources<'_>,
    ) {
        let Some(inside) = self.inside_mut() else { return };
        if response.secondary_clicked() {
            let picked = response
                .interact_pointer_pos()
                .and_then(|pointer| inside.under_pointer(projection, pointer, resources.library).0);
            let selected = inside.selected_objects();
            inside.context_object = match picked {
                Some(index) => Some(index),
                None if selected.len() > 1 => selected.last().copied(),
                None => None,
            };
            let context_object = inside.context_object;
            self.prepare_inside_menu(context_object, resources);
        }
        let Some(inside) = self.inside_mut() else { return };
        let context_object = inside.context_object;
        let mut menu_text = std::mem::take(&mut inside.menu_text);
        let info = context_object.and_then(|index| self.inside_menu_info(index, resources));
        let mut choice = None;
        response.context_menu(|ui| match &info {
            Some(info) => choice = object_menu(ui, info, &mut menu_text),
            None => ui.close_menu(),
        });
        if let Some(inside) = self.inside_mut() {
            inside.menu_text = menu_text;
        }
        if let (Some(choice), Some(index)) = (choice, context_object) {
            self.apply_inside_menu(choice, index, resources);
        }
    }

    /// What the right-click menu of object `index` of the inside offers, with the current selection.
    fn inside_menu_info(&self, index: usize, resources: &EditorResources<'_>) -> Option<ObjectMenuInfo> {
        let inside = self.inside()?;
        // Inside doors are drawn as models, but are not among the inside's.
        let models = inside.selected.iter().filter(|part| matches!(part, InsidePart::Model(_))).count();
        let selected = inside.selected_objects();
        ObjectMenuInfo::of(&inside.scene, index, &selected, models, MenuPlace::Inside, resources)
    }

    /// Gets the right-click menu of object `index` ready to open: selects it
    /// (with its prefab) unless it is selected, so that the menu is for what is
    /// selected, and works out the names the menu offers.
    pub(super) fn prepare_inside_menu(&mut self, index: Option<usize>, resources: &EditorResources<'_>) {
        let Some(inside) = self.inside_mut() else { return };
        if let Some(index) = index.filter(|index| !inside.selected_objects().contains(index)) {
            inside.select_objects(vec![index]);
            inside.selection_anchor = inside.part(index);
            inside.selected_box = None;
        }
        inside.menu_text = ObjectMenuText::ready(&inside.scene, index, &inside.selected_objects(), resources);
        inside.rename_recorded = false;
    }

    /// Carries out the choice made in the right-click menu of object `index` of the inside.
    pub(super) fn apply_inside_menu(
        &mut self,
        choice: ObjectMenuChoice,
        index: usize,
        resources: &mut EditorResources<'_>,
    ) {
        match choice {
            ObjectMenuChoice::Rename => self.rename_inside(index, resources.library),
            ObjectMenuChoice::Duplicate => self.duplicate_inside_selection(resources.library),
            ObjectMenuChoice::Delete => self.delete_inside_selection(resources.library),
            ObjectMenuChoice::SelectAllWithin => self.select_all_within_inside(index, resources.library),
            ObjectMenuChoice::CreatePrefab => self.create_inside_prefab(resources),
            ObjectMenuChoice::BreakPrefab => self.break_inside_prefab(index, resources.library),
            ObjectMenuChoice::CombineObjects => self.combine_inside(resources),
            ObjectMenuChoice::CreateObjectList => self.create_inside_list(index, resources.library),
            ObjectMenuChoice::LeaveObjectList => self.leave_inside_lists(resources.library),
            // Not offered: nothing inside a building has an action.
            ObjectMenuChoice::TieAction | ObjectMenuChoice::RemoveActions => {}
        }
    }

    /// Renames object `index` (or the placed prefab it is part of) to the name
    /// typed in its right-click menu. The whole rename, however many letters
    /// are typed, is one undo step. A blank name goes back to its usual one.
    fn rename_inside(&mut self, index: usize, library: &mut Arena2Library) {
        let Some(inside) = self.inside() else { return };
        let parts = inside.parts_of(&inside.scene.prefab_of(index));
        let name = inside.menu_text.rename.clone();
        let what = match inside.scene.objects.get(index).and_then(|object| object.prefab.as_ref()) {
            Some(_) => "the prefab",
            None => "the object",
        };
        self.type_inside_name(&parts, library, |note| match note.prefab.as_mut() {
            Some(member) => member.name = name.clone(),
            None => note.name = (!name.trim().is_empty()).then(|| name.clone()),
        });
        self.set_inside_status(format!("Renamed {what} to {}", name.trim()));
    }

    /// Changes what the editor keeps of `parts` with `change` as a name is
    /// typed: every letter until a menu opens again is one undo step.
    fn type_inside_name(
        &mut self,
        parts: &[InsidePart],
        library: &mut Arena2Library,
        change: impl Fn(&mut crate::building_inside::PartNote),
    ) {
        let Some(edit) = self.cell_edit.as_mut() else { return };
        let Some(inside) = edit.inside.as_deref_mut() else { return };
        let before = edit.cell.data.clone();
        let Some(record) = edit.cell.data.buildings.get_mut(inside.building) else { return };
        for &part in parts {
            record.interior.change_note(part, &change);
        }
        if edit.cell.data == before {
            return;
        }
        if !std::mem::replace(&mut inside.rename_recorded, true) {
            edit.push_undo(before);
        }
        self.refresh_inside(library);
    }

    /// Selects every object of the inside within the box of what is selected
    /// (see [`objects_within`]); what was selected stays selected.
    fn select_all_within_inside(&mut self, index: usize, library: &mut Arena2Library) {
        let Some(inside) = self.inside_mut() else { return };
        let selected = inside.selected_objects();
        let before = selected.len().max(1);
        let Some(found) =
            objects_within(&inside.scene, selected, index, &inside.view_options.insides, library)
        else {
            inside.status = NO_BOX_TO_SELECT_WITHIN.to_string();
            return;
        };
        inside.status = format!(
            "Selected {} within the box ({} more than before)",
            describe_count(found.len()),
            found.len().saturating_sub(before)
        );
        inside.select_objects(found);
        inside.scroll_to_selection = true;
    }

    /// Makes the selected parts a prefab: adds it to the user's prefabs, called
    /// as typed in the right-click menu, and groups the parts as a placed copy
    /// of it (one undo step).
    fn create_inside_prefab(&mut self, resources: &mut EditorResources<'_>) {
        let Some(edit) = self.cell_edit.as_mut() else { return };
        let Some(inside) = edit.inside.as_deref_mut() else { return };
        let Some(record) = edit.cell.data.buildings.get(inside.building) else { return };
        let indices = inside.selected_objects();
        let parts = inside.parts_of(&indices);
        if indices.len() < 2 {
            inside.status = "Select at least two objects to make a prefab of them".to_string();
            return;
        }
        let name = inside.menu_text.prefab_name(resources);
        let base = prefab_base(&inside.scene, &indices, resources.library);
        let objects: Vec<SceneObject> = indices
            .iter()
            .zip(&parts)
            .map(|(&index, &part)| {
                let named = record.interior.note(part).is_some_and(|note| note.name.is_some());
                prefab_object(&inside.scene.objects[index], part, named)
            })
            .collect();
        resources.prefabs.add(&name, &objects, base);
        inside.palette.show_prefabs();
        self.change_inside(resources.library, |data, building| {
            let interior = &mut data.buildings[building].interior;
            let member = PrefabMember { instance: interior.new_prefab_instance(), name: name.clone() };
            for &part in &parts {
                interior.change_note(part, |note| note.prefab = Some(member.clone()));
            }
            Ok(None)
        });
        self.set_inside_status(format!(
            "Created the prefab {name} from {}; it is in the Prefabs tab of the asset palette",
            describe_count(parts.len())
        ));
    }

    /// Turns the placed prefab object `index` is part of back into separate
    /// parts, which stay selected (one undo step).
    pub(super) fn break_inside_prefab(&mut self, index: usize, library: &mut Arena2Library) {
        let Some(inside) = self.inside() else { return };
        let Some(member) = inside.scene.objects.get(index).and_then(|object| object.prefab.clone()) else {
            return;
        };
        let parts = inside.parts_of(&inside.scene.prefab_members(member.instance));
        if self.change_inside(library, |data, building| {
            for &part in &parts {
                data.buildings[building].interior.change_note(part, |note| note.prefab = None);
            }
            Ok(None)
        }) {
            self.set_inside_status(format!(
                "Broke up the prefab {}: its {} can now be changed one by one",
                member.name,
                describe_count(parts.len())
            ));
        }
    }

    /// Makes the selected models one custom model, called as typed in the
    /// right-click menu, and puts it in their place (one undo step). Parts that
    /// cannot be part of it (see [`can_combine_inside`]) stay as they are;
    /// those of a prefab stay a prefab, with the new model.
    fn combine_inside(&mut self, resources: &mut EditorResources<'_>) {
        // As the view draws them: with the textures of the climate shown.
        let climate = ClimateTextures::new(self.climate, Season::Summer);
        let drawn_with = |object: &SceneObject, texture: TextureKey| match uses_climate_textures(object) {
            true => climate.apply(texture),
            false => texture,
        };
        let Some(edit) = self.cell_edit.as_mut() else { return };
        let of = match edit.inside.as_deref() {
            Some(inside) => format!("the inside of building {}, {}", inside.building + 1, edit.cell.name),
            None => return,
        };
        let Some(inside) = edit.inside.as_deref_mut() else { return };
        let selected = inside.selected_objects();
        let mut indices: Vec<usize> = selected
            .iter()
            .copied()
            .filter(|&index| match (inside.part(index), &inside.scene.objects[index].kind) {
                (Some(InsidePart::Model(_)), SceneObjectKind::Model { model_id, .. }) => {
                    can_combine_inside(*model_id, resources.library)
                }
                _ => false,
            })
            .collect();
        indices.sort_unstable();
        if indices.len() < 2 {
            inside.status =
                "Nothing to combine: it takes at least two models that are not inside doors, rooms \
                             with an exit, shelves, containers or ladders"
                    .to_string();
            return;
        }
        let name = inside.menu_text.combined_name(resources);
        let objects: Vec<&SceneObject> = indices.iter().map(|&index| &inside.scene.objects[index]).collect();
        let (model_id, base) = match resources.combine_models(&objects, drawn_with, &name, &of) {
            Ok(made) => made,
            Err(error) => {
                inside.status = format!("Could not combine the objects: {error}");
                return;
            }
        };
        let kept = selected.len() - indices.len();
        // What is left of a prefab stays one, the new model with it.
        let prefab = inside.scene.as_one_prefab(&selected).filter(|_| kept > 0).map(|(member, _)| member);
        let folder = shared_folder(&objects);
        let parts = inside.parts_of(&indices);
        inside.palette.show_custom_models();
        let bottom = resources.library.model(model_id).map_or(0.0, |mesh| mesh.bounds_min.y);
        if !self.change_inside(resources.library, |data, building| {
            remove_parts(&mut data.buildings[building].interior, &parts);
            let made = data.add_inside_model(building, model_id, base, 0.0, bottom)?;
            data.buildings[building].interior.change_note(made, |note| {
                note.prefab = prefab;
                note.folder = folder;
            });
            Ok(Some(vec![made]))
        }) {
            return;
        }
        let mut message =
            format!("Combined {} models into {name}, under Custom Models in the asset palette", parts.len());
        if kept > 0 {
            message.push_str(&format!(
                "; {kept} selected {} separate (flats, markers, people, inside doors, rooms with an exit, \
                 shelves, containers and ladders do)",
                if kept == 1 { "object stays" } else { "objects stay" }
            ));
        }
        self.set_inside_status(message);
        if let Some(inside) = self.inside_mut() {
            inside.scroll_to_selection = true;
        }
    }

    /// Puts every object within the box of what is selected (see
    /// [`objects_within`]; a lone flat or person on its own) in a new object
    /// list, called as typed in the right-click menu, and selects them. Objects
    /// already in a list move to the new one. One undo step.
    fn create_inside_list(&mut self, index: usize, library: &mut Arena2Library) {
        let Some(inside) = self.inside() else { return };
        let selected = inside.selected_objects();
        let members =
            objects_within(&inside.scene, selected.clone(), index, &inside.view_options.insides, library)
                .unwrap_or(selected);
        let parts = inside.parts_of(&members);
        let folder = inside.menu_text.new_list(&inside.scene);
        if self.change_inside(library, |data, building| {
            for &part in &parts {
                data.buildings[building]
                    .interior
                    .change_note(part, |note| note.folder = Some(folder.clone()));
            }
            Ok(Some(parts.clone()))
        }) {
            self.set_inside_status(format!(
                "Made the object list {} of {}",
                folder.name,
                describe_count(parts.len())
            ));
            if let Some(inside) = self.inside_mut() {
                inside.scroll_to_selection = true;
            }
        }
    }

    /// Takes the selected parts out of their object lists (one undo step).
    fn leave_inside_lists(&mut self, library: &mut Arena2Library) {
        let Some(inside) = self.inside() else { return };
        let mut listed = inside.selected_objects();
        listed.retain(|&index| inside.scene.objects[index].folder.is_some());
        let parts = inside.parts_of(&listed);
        if self.take_out_of_lists(&parts, library) {
            self.set_inside_status(format!("Took {} out of their object lists", describe_count(parts.len())));
        }
    }

    /// Takes `parts` out of their object lists, as one undo step.
    fn take_out_of_lists(&mut self, parts: &[InsidePart], library: &mut Arena2Library) -> bool {
        self.change_inside(library, |data, building| {
            for &part in parts {
                data.buildings[building].interior.change_note(part, |note| note.folder = None);
            }
            Ok(None)
        })
    }

    /// Carries out the choice made in the right-click menu of the inside's object list `id`.
    pub(super) fn apply_inside_folder_menu(
        &mut self,
        choice: FolderMenuChoice,
        id: u32,
        library: &mut Arena2Library,
    ) {
        let Some(inside) = self.inside_mut() else { return };
        let members = inside.scene.folder_members(id);
        let parts = inside.parts_of(&members);
        match choice {
            FolderMenuChoice::Rename => {
                let name = inside.folder_rename.clone();
                self.type_inside_name(&parts, library, |note| {
                    if let Some(folder) = note.folder.as_mut() {
                        folder.name = name.clone();
                    }
                });
                self.set_inside_status(format!("Renamed the object list to {}", name.trim()));
            }
            FolderMenuChoice::SelectAll => {
                inside.select_objects(members);
                inside.selected_box = None;
                inside.status = format!("Selected the {} of the list", describe_count(parts.len()));
            }
            FolderMenuChoice::Delete => {
                if self.take_out_of_lists(&parts, library) {
                    self.set_inside_status(format!(
                        "Removed the object list; its {} are listed by what they are again",
                        describe_count(parts.len())
                    ));
                }
            }
        }
    }
}

/// The object `object` of an inside, which comes from `part`, as a prefab
/// keeps it: with its usual name in a dungeon cell unless the user `named` it,
/// out of the inside's object lists, and with what its record says only of
/// people (their gender and faction, which a dungeon's people have too).
fn prefab_object(object: &SceneObject, part: InsidePart, named: bool) -> SceneObject {
    let mut kept = SceneObject { folder: None, ..object.clone() };
    if !named {
        kept.name = default_object_name(object);
    }
    if let SceneObjectKind::Flat { data, .. } = &mut kept.kind {
        *data = match part {
            InsidePart::Person(_) => FlatData {
                flags: data.flags & u16::from(FEMALE_FLAG),
                faction_or_mobile_id: data.faction_or_mobile_id,
                action: 0,
            },
            _ => FlatData::default(),
        };
    }
    kept
}
