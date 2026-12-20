//! Bringing what the user chose of a mod into the project.
//!
//! * Its models become imported models (see [`crate::custom_models`]) with ids
//!   of their own, noted as having come in with their mod's import; the
//!   blocks brought in with them use the new ids. So do the models its blocks
//!   use from other mods the user imported before ([`super::borrowed`]); one
//!   imported before from the same mod is used again.
//! * Its images of archives Daggerfall does not have are kept (see
//!   [`crate::imported_images`]).
//! * Its dungeon blocks become project cells, its outdoor blocks project
//!   outdoor cells, and the buildings it replaces in Daggerfall's outdoor
//!   blocks copies of those blocks with the buildings replaced.
//! * Its locations become project dungeons (those with a dungeon) or
//!   settlements, placed where the mod puts them (taking the place of
//!   Daggerfall's location, for a replacement), built with the cells brought
//!   in with them where the mod has its own.
//!
//! Everything goes into a folder named after the mod.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

use super::borrowed::BorrowedModel;
use super::world_data::{self, ModLocation};
use super::{assets, ModArchive, ModContents};
use crate::arena2::{
    Arena2Library, DungeonDefinition, LocationDefinition, LocationType, RdbObjectKind, RmbData, REGION_NAMES,
};
use crate::custom_models::{CustomModel, CustomModelLibrary};
use crate::encounters::DungeonType;
use crate::imported_images::{ImportedImage, ImportedImages};
use crate::project::{
    CellCategory, DungeonLocation, DungeonReference, ItemId, Project, ProjectDungeon, ProjectDungeonRoom,
    ProjectEntry, ProjectRoom, ProjectSettlement, SettlementCell, SettlementLocation, MAX_SETTLEMENT_SIDE,
};
use crate::scene::Scene;

/// What of a mod's contents to bring in: one flag per item, in the order of
/// each list of [`ModContents`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportChoice {
    pub dungeon_cells: Vec<bool>,
    pub outdoor_cells: Vec<bool>,
    pub buildings: Vec<bool>,
    pub locations: Vec<bool>,
    pub models: Vec<bool>,
    pub images: Vec<bool>,
    /// The models its blocks use of other mods imported before, in the order
    /// found (see [`super::borrowed`]).
    pub borrowed_models: Vec<bool>,
}

impl ImportChoice {
    /// Everything of `contents`.
    pub fn everything(contents: &ModContents) -> Self {
        Self {
            dungeon_cells: vec![true; contents.dungeon_cells.len()],
            outdoor_cells: vec![true; contents.outdoor_cells.len()],
            buildings: vec![true; contents.buildings.len()],
            locations: vec![true; contents.locations.len()],
            models: vec![true; contents.models.len()],
            images: vec![true; contents.images.len()],
            borrowed_models: Vec::new(),
        }
    }

    /// Also chooses what the chosen items need from the mod (see
    /// [`ModNeeds`]): the cells its chosen locations are built with, and the
    /// models and images its chosen cells use, the models of other mods
    /// (`borrowed`) among them.
    pub fn with_needs(
        mut self,
        contents: &ModContents,
        needs: &ModNeeds,
        borrowed: &[BorrowedModel],
    ) -> Self {
        let mut blocks = Vec::new();
        for (location, _) in contents.locations.iter().zip(&self.locations).filter(|(_, &chosen)| chosen) {
            blocks.extend(location.location.block_names.iter().map(|name| name.to_ascii_uppercase()));
            blocks
                .extend(location.location.dungeon_blocks.iter().map(|(name, ..)| name.to_ascii_uppercase()));
        }
        for (cells, flags) in [
            (&contents.dungeon_cells, &mut self.dungeon_cells),
            (&contents.outdoor_cells, &mut self.outdoor_cells),
        ] {
            for (cell, flag) in cells.iter().zip(flags.iter_mut()) {
                *flag |= blocks.contains(&cell.name);
            }
        }
        for (building, flag) in contents.buildings.iter().zip(self.buildings.iter_mut()) {
            *flag |= blocks.contains(&building.block);
        }
        let (mut models, mut archives) = (Vec::new(), Vec::new());
        for (flags, uses) in [
            (&self.dungeon_cells, &needs.dungeon_cells),
            (&self.outdoor_cells, &needs.outdoor_cells),
            (&self.buildings, &needs.buildings),
        ] {
            for (_, (cell_models, cell_archives)) in flags.iter().zip(uses).filter(|(&chosen, _)| chosen) {
                models.extend(cell_models);
                archives.extend(cell_archives);
            }
        }
        for (model, flag) in contents.models.iter().zip(self.models.iter_mut()) {
            *flag |= models.contains(&model.id);
        }
        self.borrowed_models.resize(borrowed.len(), false);
        for (model, flag) in borrowed.iter().zip(self.borrowed_models.iter_mut()) {
            *flag |= models.contains(&model.id);
        }
        for (image, flag) in contents.images.iter().zip(self.images.iter_mut()) {
            *flag |= archives.contains(&image.texture.archive);
        }
        self
    }
}

/// What each block of a mod uses: its models' ids, and the texture archives
/// of its flats. Read once, as working it out reads the blocks.
#[derive(Debug, Default)]
pub struct ModNeeds {
    pub dungeon_cells: Vec<(Vec<u32>, Vec<u16>)>,
    pub outdoor_cells: Vec<(Vec<u32>, Vec<u16>)>,
    pub buildings: Vec<(Vec<u32>, Vec<u16>)>,
}

impl ModNeeds {
    /// What each block of `contents` (read from `archive`) uses.
    pub fn of(archive: &ModArchive, contents: &ModContents) -> Self {
        let json = |asset: i64| archive.text(asset).and_then(|text| world_data::parse_json(&text));
        let dungeon_cells = contents
            .dungeon_cells
            .iter()
            .map(|cell| {
                let Ok(block) = json(cell.asset).and_then(|json| world_data::rdb_block(&cell.name, &json))
                else {
                    return Default::default();
                };
                let (mut models, mut archives) = (Vec::new(), Vec::new());
                for object in &block.objects {
                    match &object.kind {
                        RdbObjectKind::Model(model) => models.push(model.model_id),
                        RdbObjectKind::Flat(flat) => archives.push(flat.texture.archive),
                        RdbObjectKind::Light(_) => {}
                    }
                }
                (models, archives)
            })
            .collect();
        let outdoor_cells = contents
            .outdoor_cells
            .iter()
            .map(|cell| {
                json(cell.asset)
                    .and_then(|json| world_data::rmb_data(&json))
                    .map(|data| rmb_uses(&data))
                    .unwrap_or_default()
            })
            .collect();
        let buildings = contents
            .buildings
            .iter()
            .map(|building| {
                let Ok(json) = json(building.asset) else { return Default::default() };
                let mut data = RmbData::empty();
                data.buildings.resize(building.record + 1, Default::default());
                match world_data::apply_building_replacement(&mut data, building.record, &json) {
                    Ok(()) => rmb_uses(&data),
                    Err(_) => Default::default(),
                }
            })
            .collect();
        Self { dungeon_cells, outdoor_cells, buildings }
    }

    /// The models the mod's blocks use that neither it nor Daggerfall has
    /// (`daggerfall_has` says whether Daggerfall has a model).
    pub fn models_from_elsewhere(
        &self,
        contents: &ModContents,
        daggerfall_has: impl Fn(u32) -> bool,
    ) -> BTreeSet<u32> {
        let own: BTreeSet<u32> = contents.models.iter().map(|model| model.id).collect();
        [&self.dungeon_cells, &self.outdoor_cells, &self.buildings]
            .into_iter()
            .flatten()
            .flat_map(|(models, _)| models.iter().copied())
            .filter(|id| !own.contains(id) && !daggerfall_has(*id))
            .collect()
    }
}

/// The models and flat texture archives `data` uses.
pub(crate) fn rmb_uses(data: &RmbData) -> (Vec<u32>, Vec<u16>) {
    let models = data.model_ids().into_iter().collect();
    let mut archives: Vec<u16> = data.flats.iter().map(|flat| flat.texture.archive).collect();
    for building in &data.buildings {
        for side in [&building.exterior, &building.interior] {
            archives.extend(side.flats.iter().chain(&side.people).map(|flat| flat.texture.archive));
        }
    }
    archives.sort_unstable();
    archives.dedup();
    (models, archives)
}

/// Where an import puts what it brings in.
pub struct ImportTargets<'targets> {
    pub project: &'targets mut Project,
    pub library: &'targets mut Arena2Library,
    pub models: &'targets mut CustomModelLibrary,
    pub images: &'targets mut ImportedImages,
}

/// What an import brought in, of a mod or of exported project files (see
/// [`crate::project_files`]).
#[derive(Default)]
pub struct ImportReport {
    /// The folder of the project it went into.
    pub folder: Option<ItemId>,
    pub dungeons: usize,
    pub settlements: usize,
    pub dungeon_cells: usize,
    pub outdoor_cells: usize,
    /// Buildings brought in for their inside, each an outdoor cell of its own.
    pub insides: usize,
    /// The models made, for the application to show.
    pub models: Vec<CustomModel>,
    /// How many models were there already, just like those to bring in, and are used instead.
    pub reused_models: usize,
    /// How many models came from other mods (made, or imported before and used again).
    pub borrowed_models: usize,
    pub images: usize,
    /// What could not be brought in, and why.
    pub problems: Vec<String>,
    /// What came in, but not quite as the game has it.
    pub notes: Vec<String>,
}

impl ImportReport {
    /// One line saying what came in.
    pub fn summary(&self) -> String {
        let parts = [
            (self.dungeons, "dungeon", "dungeons"),
            (self.settlements, "settlement", "settlements"),
            (self.dungeon_cells, "cell", "cells"),
            (self.outdoor_cells, "outdoor cell", "outdoor cells"),
            (self.insides, "interior", "interiors"),
            (self.models.len(), "model", "models"),
            (self.images, "image", "images"),
        ]
        .into_iter()
        .filter(|(count, ..)| *count > 0)
        .map(|(count, one, many)| format!("{count} {}", if count == 1 { one } else { many }))
        .collect::<Vec<_>>();
        let mut parts = parts;
        if self.borrowed_models > 0 {
            parts.push(format!(
                "{} {} of other mods",
                self.borrowed_models,
                if self.borrowed_models == 1 { "model" } else { "models" }
            ));
        }
        if self.reused_models > 0 {
            parts.push(format!(
                "{} {} you had already",
                self.reused_models,
                if self.reused_models == 1 { "model" } else { "models" }
            ));
        }
        match parts.is_empty() {
            true => "nothing".to_string(),
            false => parts.join(", "),
        }
    }
}

/// Brings `choice` of `contents` (read from `archive`), and of the models its
/// blocks use of other mods imported before (`borrowed`), into `targets`.
pub fn import(
    archive: &ModArchive,
    contents: &ModContents,
    choice: &ImportChoice,
    borrowed: &[BorrowedModel],
    targets: ImportTargets<'_>,
) -> ImportReport {
    let ImportTargets { project, library, models, images } = targets;
    let mut report = ImportReport::default();
    let source = archive.path.display().to_string();
    let chosen = |flags: &[bool], index: usize| flags.get(index).copied().unwrap_or(false);

    // Images first, so models can use them.
    let mut mod_images: HashMap<crate::arena2::TextureKey, crate::arena2::RgbaImage> = HashMap::new();
    for (index, image) in contents.images.iter().enumerate() {
        let wanted = chosen(&choice.images, index);
        // Images of Daggerfall's own archives replace its images: not brought in.
        if library.has_daggerfall_image(image.texture) {
            continue;
        }
        match archive.texture(image.asset) {
            Ok(texture) => {
                if wanted {
                    let imported = ImportedImage {
                        image: texture.image.clone(),
                        scale: image.scale,
                        source: archive.title.clone(),
                    };
                    match images.add(image.texture, imported.clone()) {
                        Ok(()) => {
                            library.add_extra_image(
                                image.texture,
                                imported.image.clone(),
                                imported.billboard_size(),
                            );
                            report.images += 1;
                        }
                        Err(error) => report.problems.push(error),
                    }
                }
                mod_images.insert(image.texture, texture.image);
            }
            Err(error) if wanted => report.problems.push(format!("Image {}: {error}", image.texture)),
            Err(_) => {}
        }
    }

    // Models, with ids of their own.
    let mut model_ids: HashMap<u32, u32> = HashMap::new();
    for (_, model) in contents.models.iter().enumerate().filter(|&(index, _)| chosen(&choice.models, index)) {
        match import_model(archive, contents, model, &mut |key| mod_images.get(&key).cloned(), library) {
            Ok((submeshes, model_images)) => {
                let name = format!("{} ({})", model.id, archive.title);
                match models.add_model(&name, &source, true, submeshes, model_images) {
                    Ok(added) => {
                        model_ids.insert(model.id, added.id);
                        report.models.push(added);
                    }
                    Err(error) => report.problems.push(format!("Model {}: {error}", model.id)),
                }
            }
            Err(error) => report.problems.push(format!("Model {}: {error}", model.id)),
        }
    }
    // Models of other mods, mod by mod.
    let mut by_mod: BTreeMap<&Path, Vec<u32>> = BTreeMap::new();
    for (_, model) in borrowed.iter().enumerate().filter(|&(index, _)| chosen(&choice.borrowed_models, index))
    {
        by_mod.entry(model.mod_path.as_path()).or_default().push(model.id);
    }
    for (path, ids) in by_mod {
        import_borrowed(path, &ids, library, models, &mut model_ids, &mut report);
    }
    let new_model = |id: u32| model_ids.get(&id).copied().unwrap_or(id);

    let folder = project.add_folder(&archive.title, None);
    report.folder = Some(folder);
    let mut added: Vec<ItemId> = Vec::new();

    // Dungeon cells.
    let mut cells_by_name: HashMap<String, ItemId> = HashMap::new();
    for (_, cell) in
        contents.dungeon_cells.iter().enumerate().filter(|&(index, _)| chosen(&choice.dungeon_cells, index))
    {
        let read = archive
            .text(cell.asset)
            .and_then(|text| world_data::parse_json(&text))
            .and_then(|json| world_data::rdb_block(&cell.name, &json));
        let mut block = match read {
            Ok(block) => block,
            Err(error) => {
                report.problems.push(format!("{}: {error}", cell.name));
                continue;
            }
        };
        for object in &mut block.objects {
            if let RdbObjectKind::Model(model) = &mut object.kind {
                model.model_id = new_model(model.model_id);
            }
        }
        let scene = Scene::from_rdb_block(&block);
        let stem = cell.name.trim_end_matches(".RDB").to_string();
        let replaces_daggerfall = library.has_block(&cell.name);
        let id = project.new_id();
        project.add(
            ProjectEntry::Room(ProjectRoom {
                id,
                name: unique_name(project, &stem),
                based_on: replaces_daggerfall.then(|| cell.name.clone()),
                category: CellCategory::of_block(&cell.name).unwrap_or_default(),
                objects: scene.objects,
            }),
            Some(folder),
        );
        cells_by_name.insert(cell.name.clone(), id);
        added.push(id);
        report.dungeon_cells += 1;
    }

    // Outdoor cells: the mod's own, then Daggerfall's with buildings replaced.
    let mut outdoor: BTreeMap<String, (RmbData, Option<String>)> = BTreeMap::new();
    for (_, cell) in
        contents.outdoor_cells.iter().enumerate().filter(|&(index, _)| chosen(&choice.outdoor_cells, index))
    {
        let read = archive
            .text(cell.asset)
            .and_then(|text| world_data::parse_json(&text))
            .and_then(|json| world_data::rmb_data(&json));
        match read {
            Ok(data) => {
                let based_on = library.has_block(&cell.name).then(|| cell.name.clone());
                outdoor.insert(cell.name.clone(), (data, based_on));
            }
            Err(error) => report.problems.push(format!("{}: {error}", cell.name)),
        }
    }
    for (_, building) in
        contents.buildings.iter().enumerate().filter(|&(index, _)| chosen(&choice.buildings, index))
    {
        if !outdoor.contains_key(&building.block) {
            match library.rmb_data(&building.block) {
                Ok(data) => {
                    outdoor.insert(building.block.clone(), (data, Some(building.block.clone())));
                }
                Err(error) => {
                    report.problems.push(format!("{}: {error}", building.block));
                    continue;
                }
            }
        }
        let applied =
            archive.text(building.asset).and_then(|text| world_data::parse_json(&text)).and_then(|json| {
                let (data, _) = outdoor.get_mut(&building.block).expect("added above");
                world_data::apply_building_replacement(data, building.record, &json)
            });
        if let Err(error) = applied {
            report.problems.push(format!("Building {} of {}: {error}", building.record + 1, building.block));
        }
    }
    for (name, (mut data, based_on)) in outdoor {
        remap_rmb_models(&mut data, &new_model);
        let id =
            project.add_outdoor_cell(&unique_name(project, name.trim_end_matches(".RMB")), based_on, data);
        project.move_entry(id, Some(folder));
        cells_by_name.insert(name, id);
        added.push(id);
        report.outdoor_cells += 1;
    }

    // Locations.
    let dungeons = library.dungeons();
    let locations = library.locations();
    for (_, file) in
        contents.locations.iter().enumerate().filter(|&(index, _)| chosen(&choice.locations, index))
    {
        let location = &file.location;
        let id = match location.dungeon_blocks.is_empty() {
            false => {
                let (dungeon, notes) = dungeon_of(project, location, &cells_by_name, &dungeons, &locations);
                report.notes.extend(notes.into_iter().map(|note| format!("{}: {note}", location.name)));
                report.dungeons += 1;
                let id = dungeon.id;
                project.add(ProjectEntry::Dungeon(dungeon), Some(folder));
                id
            }
            true => {
                let settlement = settlement_of(project, location, &cells_by_name, &dungeons, &locations);
                report.settlements += 1;
                let id = settlement.id;
                project.add(ProjectEntry::Settlement(settlement), Some(folder));
                id
            }
        };
        added.push(id);
    }
    if added.is_empty() {
        project.remove(folder);
        report.folder = None;
    }

    report
}

/// Brings in the models `ids` of the mod at `path`, which another mod's
/// blocks use, adding their new ids to `model_ids`. One imported before from
/// that mod (by its name and file) is used again; those made are not noted
/// as having come in with their own mod's import.
fn import_borrowed(
    path: &Path,
    ids: &[u32],
    library: &mut Arena2Library,
    models: &mut CustomModelLibrary,
    model_ids: &mut HashMap<u32, u32>,
    report: &mut ImportReport,
) {
    let archive = match ModArchive::open(path) {
        Ok(archive) => archive,
        Err(error) => {
            report.problems.push(format!("Models {ids:?}: {error}"));
            return;
        }
    };
    let contents = archive.read();
    let source = archive.path.display().to_string();
    // Its images, read as its models need them.
    let mut images: HashMap<crate::arena2::TextureKey, Option<crate::arena2::RgbaImage>> = HashMap::new();
    for &id in ids {
        let name = format!("{id} ({})", archive.title);
        if let Some(before) =
            models.models().iter().find(|model| model.name == name && model.source == source)
        {
            model_ids.insert(id, before.id);
            report.borrowed_models += 1;
            continue;
        }
        let Some(model) = contents.models.iter().find(|model| model.id == id) else {
            report.problems.push(format!("Model {id}: {} does not have it", archive.title));
            continue;
        };
        let mut image_of = |key: crate::arena2::TextureKey| {
            images
                .entry(key)
                .or_insert_with(|| {
                    let image = contents.images.iter().find(|image| image.texture == key)?;
                    archive.texture(image.asset).ok().map(|texture| texture.image)
                })
                .clone()
        };
        let made = import_model(&archive, &contents, model, &mut image_of, library).and_then(
            |(submeshes, model_images)| models.add_model(&name, &source, false, submeshes, model_images),
        );
        match made {
            Ok(added) => {
                model_ids.insert(id, added.id);
                report.borrowed_models += 1;
                report.models.push(added);
            }
            Err(error) => report.problems.push(format!("Model {id} of {}: {error}", archive.title)),
        }
    }
}

/// The parts of `model` and an image for each: its materials' textures, or
/// the textures the game gives its parts at run time (by archive and record:
/// the mod's own images, from `mod_image`, or Daggerfall's), or its
/// materials' colours.
fn import_model(
    archive: &ModArchive,
    contents: &ModContents,
    model: &super::ModModel,
    mod_image: &mut dyn FnMut(crate::arena2::TextureKey) -> Option<crate::arena2::RgbaImage>,
    library: &mut Arena2Library,
) -> Result<(Vec<crate::custom_models::SubmeshFile>, Vec<crate::arena2::RgbaImage>), String> {
    let prefab = assets::prefab_model(&archive.file, &archive.resources, model.root)?;
    let runtime = contents.runtime_materials.get(&model.id);
    let mut images = Vec::with_capacity(prefab.submeshes.len());
    let mut submeshes = prefab.submeshes;
    for (index, (submesh, material)) in submeshes.iter_mut().zip(prefab.materials).enumerate() {
        // The image a script of the prefab, or the mod's list of materials,
        // gives the part in the game: the mod's own, or else Daggerfall's.
        let key = material.archive_image.or_else(|| {
            runtime
                .and_then(|materials| materials.get(index))
                .map(|&(texture_archive, record)| crate::arena2::TextureKey::new(texture_archive, record))
        });
        let runtime_image = key.and_then(|key| mod_image(key).or_else(|| library.texture_image(key)));
        let own_image =
            material.texture.and_then(|texture| archive.texture(texture).ok()).map(|texture| texture.image);
        let colour = material.colour;
        let image = match runtime_image.or(own_image) {
            Some(image) => {
                submesh.textured = true;
                image
            }
            None => crate::custom_models::colour_image([colour[0], colour[1], colour[2]]),
        };
        submesh.material = format!("part {}", index + 1);
        images.push(image);
    }
    Ok((submeshes, images))
}

/// Gives every model of `data` its id among the imported models, if it has one.
pub(crate) fn remap_rmb_models(data: &mut RmbData, new_model: &impl Fn(u32) -> u32) {
    for model in &mut data.models {
        model.model_id = new_model(model.model_id);
    }
    for building in &mut data.buildings {
        for side in [&mut building.exterior, &mut building.interior] {
            for model in &mut side.models {
                model.model_id = new_model(model.model_id);
            }
        }
    }
}

/// `name`, or a variant of it no item of `project` has.
pub(crate) fn unique_name(project: &Project, name: &str) -> String {
    match project.has_item_named(name) {
        true => project.copy_name(name),
        false => name.to_string(),
    }
}

/// The location type Daggerfall Unity calls `name`.
fn location_type_named(name: &str) -> Option<LocationType> {
    LocationType::ALL
        .into_iter()
        .find(|&kind| crate::export::json::location_type_name(kind).eq_ignore_ascii_case(name))
}

/// The dungeon type Daggerfall Unity calls `name`.
fn dungeon_type_named(name: &str) -> Option<DungeonType> {
    (0..=u8::MAX)
        .find(|&raw| crate::export::json::dungeon_type_name(raw).eq_ignore_ascii_case(name))
        .and_then(DungeonType::from_raw)
}

/// Daggerfall's location the mod's `location` takes the place of, if it is a replacement.
fn replaced<'locations>(
    location: &ModLocation,
    locations: &'locations [LocationDefinition],
) -> Option<&'locations LocationDefinition> {
    let index = location.replaces_index?;
    locations
        .iter()
        .find(|known| known.region_index == location.region_index && known.index_in_region == index)
}

/// The project dungeon the mod's `location` makes, with notes on what it could not keep.
fn dungeon_of(
    project: &mut Project,
    location: &ModLocation,
    cells: &HashMap<String, ItemId>,
    dungeons: &[DungeonDefinition],
    locations: &[LocationDefinition],
) -> (ProjectDungeon, Vec<String>) {
    let mut notes = Vec::new();
    let rooms = location
        .dungeon_blocks
        .iter()
        .map(|(name, x, z, start)| {
            let name = name.to_ascii_uppercase();
            ProjectDungeonRoom {
                room: cells.get(&name).copied(),
                block_name: name,
                grid_x: *x,
                grid_z: *z,
                is_starting_block: *start,
            }
        })
        .collect();
    let replaced_location = replaced(location, locations);
    let replaced_dungeon = replaced_location.and_then(|replaced| {
        dungeons
            .iter()
            .find(|dungeon| dungeon.region_index == replaced.region_index && dungeon.name == replaced.name)
    });
    // Its way in: the Daggerfall dungeon built with the same outdoor cells, if one is.
    let entrance = dungeons
        .iter()
        .find(|dungeon| {
            dungeon.exterior.as_ref().is_some_and(|exterior| exterior.block_names == location.block_names)
        })
        .or(replaced_dungeon);
    if entrance.is_none() && !location.block_names.is_empty() {
        notes.push(format!(
            "its entrance ({}) is no Daggerfall dungeon's: choose one in its properties",
            location.block_names.join(", ")
        ));
    }
    let map_pixel = replaced_location.map_or(location.map_pixel, |replaced| replaced.map_pixel);
    let dungeon = ProjectDungeon {
        id: project.new_id(),
        name: location.name.clone(),
        region_name: REGION_NAMES.get(location.region_index).copied().unwrap_or_default().to_string(),
        dungeon_type: dungeon_type_named(&location.dungeon_type),
        based_on: replaced_dungeon.map(|dungeon| dungeon.name.clone()),
        rooms,
        location: DungeonLocation {
            map_pixel: Some(map_pixel),
            location_type: location_type_named(&location.location_type)
                .filter(|kind| LocationType::DUNGEON_TYPES.contains(kind))
                .unwrap_or(LocationType::MediumDungeon),
            discovered: location.discovered,
            entrance: entrance.map(DungeonReference::to),
            replaces: replaced_dungeon.map(DungeonReference::to),
            ..DungeonLocation::default()
        },
    };
    (dungeon, notes)
}

/// The project settlement the mod's `location` makes.
fn settlement_of(
    project: &mut Project,
    location: &ModLocation,
    cells: &HashMap<String, ItemId>,
    dungeons: &[DungeonDefinition],
    locations: &[LocationDefinition],
) -> ProjectSettlement {
    let (width, height) = (location.width.min(MAX_SETTLEMENT_SIDE), location.height.min(MAX_SETTLEMENT_SIDE));
    let mut squares: Vec<SettlementCell> = location
        .block_names
        .iter()
        .take(width * height)
        .map(|name| {
            let name = name.to_ascii_uppercase();
            match cells.get(&name) {
                Some(&id) => {
                    SettlementCell { block_name: crate::project::outdoor_block_name(id), cell: Some(id) }
                }
                None => SettlementCell::daggerfall(&name),
            }
        })
        .collect();
    squares.resize(width * height, SettlementCell::default());
    let replaced_location = replaced(location, locations);
    ProjectSettlement {
        id: project.new_id(),
        name: location.name.clone(),
        based_on: replaced_location.map(crate::project::LocationReference::to_location),
        width,
        height,
        cells: squares,
        buildings: location.buildings.clone(),
        location: SettlementLocation {
            map_pixel: Some(replaced_location.map_or(location.map_pixel, |replaced| replaced.map_pixel)),
            location_type: location_type_named(&location.location_type).unwrap_or(LocationType::Village),
            discovered: location.discovered,
            port_town: location.port_town,
            replaces: replaced_location.map(crate::project::LocationReference::to_location),
            dungeon: replaced_location.and_then(|replaced| {
                dungeons
                    .iter()
                    .find(|dungeon| {
                        dungeon.region_index == replaced.region_index && dungeon.name == replaced.name
                    })
                    .map(DungeonReference::to)
            }),
        },
        land: crate::land::LandShape::default(),
    }
}
