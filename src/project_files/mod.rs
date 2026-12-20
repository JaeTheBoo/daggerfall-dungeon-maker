//! Exported project files: some of a project's dungeons, cells, settlements,
//! outdoor cells, insides and custom models in one compressed file, to bring
//! into another project, perhaps someone else's.
//!
//! Such a file has the extension of a saved project (`.ddm`), but a saved
//! project is plain text while this is compressed (see [`is_packed`]), and it
//! holds the custom models its cells use, which a saved project only names by
//! their numbers. Unpacked, its first line is a [`Header`] and each other
//! line one item ([`Line`]), written as a project saves it.
//!
//! * What is exported brings what it needs: a dungeon or settlement its own
//!   cells, and cells their custom models, with the images of mods they show.
//! * Nothing of the computer it was made on goes along: not where models were
//!   imported from, nor the music and sky files a dungeon uses.
//! * An inside comes in as a small outdoor cell with its building alone.
//! * What is imported gets numbers of its own, so it never takes the place of
//!   anything in the project or among the user's models.
//!
//! A file is never trusted, since anyone can make one: [`stream`] limits what
//! it unpacks to and checks that it is whole, [`check`] checks every item, and
//! the file is refused whole if anything in it is wrong. It can hold no
//! programs or scripts, and nothing in it names a file to open or to write.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

use crate::arena2::{
    building_type_name, Arena2Library, MapPixel, RgbaImage, RmbBuildingRecord, RmbData, TextureKey,
    RMB_BLOCK_SIDE,
};
use crate::custom_models::{is_custom_model, CustomModel, CustomModelLibrary, SubmeshFile};
use crate::dfmod::import::{remap_rmb_models, rmb_uses, unique_name, ImportReport, ImportTargets};
use crate::imported_images::{ImportedImage, ImportedImages};
use crate::land::LandShape;
use crate::project::{
    outdoor_block_name, DungeonReference, ItemId, Project, ProjectDungeon, ProjectEntry, ProjectOutdoorCell,
    ProjectSettlement, SavedEntry,
};
use crate::scene::{SceneObject, SceneObjectKind};

mod check;
mod stream;

pub use stream::is_packed;
use stream::{Limits, Packer};

/// Value of the header's `format`.
const FORMAT_NAME: &str = "daggerfall-dungeon-maker-files";
/// Version of the layout written by this program.
const FORMAT_VERSION: u32 = 1;
/// The most a line may hold, in bytes: one with a custom model, and any other.
const MAX_MODEL_LINE: u64 = 512 << 20;
const MAX_LINE: u64 = 16 << 20;
/// What the line of a custom model starts with.
const MODEL_LINE_START: &[u8] = b"{\"model\":";
/// The largest number a saved item can have; those saved without one are numbered after it.
const LARGEST_SAVED_ID: ItemId = 1 << 40;
/// The longest an error about a file is shown, in characters (it may quote the file).
const MAX_ERROR_LENGTH: usize = 400;

/// The first line of a file.
#[derive(Serialize, Deserialize)]
struct Header {
    format: String,
    version: u32,
}

/// Any other line of a file: one thing it holds.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Line {
    /// A dungeon, dungeon cell, settlement or outdoor cell.
    Item(SavedEntry),
    /// A building with its inside: an outdoor cell holding nothing else.
    Inside(SavedEntry),
    Model(ModelItem),
    Image(ImageItem),
}

/// A custom model in a file.
#[derive(Serialize, Deserialize)]
struct ModelItem {
    /// What the file's cells call it by.
    id: u32,
    name: String,
    parts: Vec<PartItem>,
}

/// One part of a [`ModelItem`].
#[derive(Serialize, Deserialize)]
struct PartItem {
    /// Its image: a PNG file, in base 64.
    #[serde(with = "base64_bytes")]
    image: Vec<u8>,
    /// Its shape. (The name of its image file is left empty, and not used.)
    geometry: SubmeshFile,
}

/// An image of a mod's, for a texture archive Daggerfall does not have (see
/// [`crate::imported_images`]).
#[derive(Serialize, Deserialize)]
struct ImageItem {
    archive: u16,
    record: u8,
    scale: [f32; 2],
    /// The mod it came from.
    source: String,
    /// A PNG file, in base 64.
    #[serde(with = "base64_bytes")]
    png: Vec<u8>,
}

impl ImageItem {
    fn texture(&self) -> TextureKey {
        TextureKey::new(self.archive, self.record)
    }
}

/// Bytes as base 64 text.
mod base64_bytes {
    use base64::engine::general_purpose::STANDARD;
    use base64::Engine;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(bytes: &[u8], serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&STANDARD.encode(bytes))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<u8>, D::Error> {
        let text = String::deserialize(deserializer)?;
        STANDARD.decode(text).map_err(serde::de::Error::custom)
    }
}

/// The kinds of things that can be exported, in the order they are listed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ItemKind {
    Dungeon,
    DungeonCell,
    Settlement,
    OutdoorCell,
    Inside,
    Model,
}

impl ItemKind {
    pub const ALL: [Self; 6] =
        [Self::Dungeon, Self::DungeonCell, Self::Settlement, Self::OutdoorCell, Self::Inside, Self::Model];

    /// What one, and several, of them are called.
    fn names(self) -> (&'static str, &'static str) {
        match self {
            Self::Dungeon => ("dungeon", "dungeons"),
            Self::DungeonCell => ("dungeon cell", "dungeon cells"),
            Self::Settlement => ("settlement", "settlements"),
            Self::OutdoorCell => ("outdoor cell", "outdoor cells"),
            Self::Inside => ("interior", "interiors"),
            Self::Model => ("custom model", "custom models"),
        }
    }
}

/// One thing that can be exported, or imported from a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ItemKey {
    Dungeon(ItemId),
    DungeonCell(ItemId),
    Settlement(ItemId),
    OutdoorCell(ItemId),
    /// A building of an outdoor cell, with its inside.
    Inside(ItemId, usize),
    Model(u32),
}

impl ItemKey {
    pub fn kind(self) -> ItemKind {
        match self {
            Self::Dungeon(_) => ItemKind::Dungeon,
            Self::DungeonCell(_) => ItemKind::DungeonCell,
            Self::Settlement(_) => ItemKind::Settlement,
            Self::OutdoorCell(_) => ItemKind::OutdoorCell,
            Self::Inside(..) => ItemKind::Inside,
            Self::Model(_) => ItemKind::Model,
        }
    }
}

/// A thing listed to choose from.
#[derive(Debug, Clone, PartialEq)]
pub struct ListedItem {
    pub key: ItemKey,
    pub name: String,
    /// A little about it, to show after its name; empty for nothing.
    pub about: String,
    /// What it cannot go without, if that is listed too.
    needs: Vec<ItemKey>,
    /// The texture archives its flats show.
    archives: BTreeSet<u16>,
    /// The custom models it uses that there are none of.
    missing_models: Vec<u32>,
}

/// What can be exported from a project, or imported from a file, kind by kind.
/// (What is chosen of it is one flag an item, in its order.)
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Listing {
    pub items: Vec<ListedItem>,
}

/// Which of a project's buildings have an inside to list.
enum Insides<'from> {
    /// Those with one of the user's own: not just as Daggerfall has it.
    Changed(Option<&'from Arena2Library>),
    /// Those of these outdoor cells, which hold nothing else (and so are not listed as cells).
    Cells(&'from HashSet<ItemId>),
}

impl Listing {
    /// What can be exported of `project`, with `models` called by the name
    /// `model_name` gives them, if it does. `library` tells which insides are
    /// Daggerfall's own, which are not listed.
    pub fn of_project(
        project: &Project,
        models: &CustomModelLibrary,
        model_name: &dyn Fn(u32) -> Option<String>,
        library: Option<&Arena2Library>,
    ) -> Self {
        let models = models.models().iter();
        let models =
            models.map(|model| (model.id, model_name(model.id).unwrap_or_else(|| model.name.clone())));
        Self::new(project, Insides::Changed(library), models.collect())
    }

    fn new(project: &Project, insides: Insides<'_>, models: BTreeMap<u32, String>) -> Self {
        let mut items: Vec<ListedItem> = Vec::new();
        let mut list =
            |key, name: String, about, needs: Vec<ItemKey>, (used, archives): (Vec<u32>, Vec<u16>)| {
                let used: BTreeSet<u32> = used.into_iter().filter(|&id| is_custom_model(id)).collect();
                let (known, missing_models): (Vec<u32>, Vec<u32>) =
                    used.into_iter().partition(|id| models.contains_key(id));
                let needs = needs.into_iter().chain(known.into_iter().map(ItemKey::Model)).collect();
                let archives = archives.into_iter().collect();
                items.push(ListedItem { key, name, about, needs, archives, missing_models });
            };
        let nothing = || (Vec::new(), Vec::new());
        for dungeon in project.dungeons() {
            let cells = dungeon.rooms.iter().filter_map(|placed| placed.room).map(ItemKey::DungeonCell);
            let about = count(dungeon.rooms.len(), "cell", "cells");
            list(ItemKey::Dungeon(dungeon.id), dungeon.name.clone(), about, cells.collect(), nothing());
        }
        for room in project.rooms() {
            let objects = count(room.objects.len(), "object", "objects");
            let about = format!("{}, {objects}", room.category.label());
            let uses = objects_use(&room.objects);
            list(ItemKey::DungeonCell(room.id), room.name.clone(), about, Vec::new(), uses);
        }
        for settlement in project.settlements() {
            let cells = settlement.cells.iter().filter_map(|square| square.cell).map(ItemKey::OutdoorCell);
            let about = format!("{} × {} cells", settlement.width, settlement.height);
            let key = ItemKey::Settlement(settlement.id);
            list(key, settlement.name.clone(), about, cells.collect(), nothing());
        }
        let outdoor_cells = project.outdoor_cells();
        for cell in &outdoor_cells {
            if matches!(insides, Insides::Cells(alone) if alone.contains(&cell.id)) {
                continue;
            }
            let about = count(cell.data.buildings.len(), "building", "buildings");
            let uses = rmb_uses(&cell.data);
            list(ItemKey::OutdoorCell(cell.id), cell.name.clone(), about, Vec::new(), uses);
        }
        for cell in &outdoor_cells {
            let original = match insides {
                Insides::Changed(library) => {
                    let based_on = cell.based_on.as_ref().zip(library);
                    based_on.and_then(|(block, library)| library.rmb_data(block).ok())
                }
                Insides::Cells(alone) if alone.contains(&cell.id) => None,
                Insides::Cells(_) => continue,
            };
            for (index, building) in cell.data.buildings.iter().enumerate() {
                let is_daggerfalls = original
                    .as_ref()
                    .is_some_and(|block| block.buildings.iter().any(|own| own.interior == building.interior));
                if building.interior.models.is_empty() || is_daggerfalls {
                    continue;
                }
                let name = match insides {
                    Insides::Changed(_) => inside_name(cell, index),
                    Insides::Cells(_) => cell.name.clone(),
                };
                let pieces = count(building.interior.models.len(), "model", "models");
                let about = format!("{}, {pieces}", building_type_name(building.data.building_type));
                let alone = RmbData { buildings: vec![building.clone()], ..RmbData::default() };
                list(ItemKey::Inside(cell.id, index), name, about, Vec::new(), rmb_uses(&alone));
            }
        }
        for (&id, name) in &models {
            list(ItemKey::Model(id), name.clone(), String::new(), Vec::new(), nothing());
        }
        Self { items }
    }

    /// `chosen`, and everything that needs.
    pub fn with_needs(&self, chosen: &[bool]) -> Vec<bool> {
        let places: HashMap<ItemKey, usize> =
            self.items.iter().enumerate().map(|(index, item)| (item.key, index)).collect();
        let mut all = vec![false; self.items.len()];
        let mut waiting: Vec<usize> =
            (0..self.items.len()).filter(|&index| chosen.get(index).copied().unwrap_or(false)).collect();
        while let Some(index) = waiting.pop() {
            if !std::mem::replace(&mut all[index], true) {
                waiting.extend(self.items[index].needs.iter().filter_map(|key| places.get(key)));
            }
        }
        all
    }

    /// The things flagged in `chosen`.
    fn chosen<'listing>(
        &'listing self,
        chosen: &'listing [bool],
    ) -> impl Iterator<Item = &'listing ListedItem> {
        self.items.iter().zip(chosen).filter(|&(_, &chosen)| chosen).map(|(item, _)| item)
    }

    /// How many of each kind `chosen` flags, for example "2 dungeons, 1 custom model".
    pub fn summary(&self, chosen: &[bool]) -> String {
        let mut counts: BTreeMap<ItemKind, usize> = BTreeMap::new();
        self.chosen(chosen).for_each(|item| *counts.entry(item.key.kind()).or_default() += 1);
        let parts: Vec<String> =
            counts.into_iter().map(|(kind, number)| count(number, kind.names().0, kind.names().1)).collect();
        parts.join(", ")
    }

    /// Those flagged in `chosen` that use custom models there are none of, with how many.
    pub fn with_missing_models<'listing>(
        &'listing self,
        chosen: &'listing [bool],
    ) -> Vec<(&'listing str, usize)> {
        self.chosen(chosen)
            .filter(|item| !item.missing_models.is_empty())
            .map(|item| (item.name.as_str(), item.missing_models.len()))
            .collect()
    }

    /// The images of mods among `images` that the flats of those flagged in `chosen` show.
    pub fn images_used<'images>(
        &self,
        chosen: &[bool],
        images: &'images ImportedImages,
    ) -> Vec<(TextureKey, &'images ImportedImage)> {
        let archives: BTreeSet<u16> =
            self.chosen(chosen).flat_map(|item| item.archives.iter().copied()).collect();
        images
            .images()
            .iter()
            .filter(|(key, _)| archives.contains(&key.archive))
            .map(|(&key, image)| (key, image))
            .collect()
    }
}

/// The models and flat texture archives `objects` use.
fn objects_use(objects: &[SceneObject]) -> (Vec<u32>, Vec<u16>) {
    let (mut models, mut archives) = (Vec::new(), Vec::new());
    for object in objects {
        match object.kind {
            SceneObjectKind::Model { model_id, .. } => models.push(model_id),
            SceneObjectKind::Flat { texture, .. } => archives.push(texture.archive),
            SceneObjectKind::Light { .. } => {}
        }
    }
    (models, archives)
}

/// What the inside of building `building` of `cell` is called on its own.
fn inside_name(cell: &ProjectOutdoorCell, building: usize) -> String {
    format!("{}, building {}", cell.name, building + 1)
}

/// `number` with the word for one or for several, for example "3 cells".
fn count(number: usize, one: &str, many: &str) -> String {
    format!("{number} {}", if number == 1 { one } else { many })
}

/// What an export takes its things from.
pub struct ExportSources<'sources> {
    pub project: &'sources Project,
    pub models: &'sources CustomModelLibrary,
    /// The images of mods; `None` leaves them out.
    pub images: Option<&'sources ImportedImages>,
}

/// Writes what `chosen` flags of `listing` (made from `sources`), and what
/// that needs, to the file `path`. Returns what was written.
///
/// The file is written beside its place and read back whole, as an import
/// will read it, before it goes there: a file that could not be imported, or
/// half of one, is never left behind. A file at `path` that is not exported
/// project files (a saved project, say) is left alone.
pub fn export(
    sources: &ExportSources<'_>,
    listing: &Listing,
    chosen: &[bool],
    path: &Path,
) -> Result<String, String> {
    if path.exists() && !is_packed(path) {
        return Err(format!(
            "'{}' is another kind of file, such as a saved project, and would be lost. Choose another name.",
            path.display()
        ));
    }
    let chosen = listing.with_needs(chosen);
    let mut beside = path.as_os_str().to_owned();
    beside.push(".part");
    let beside = PathBuf::from(beside);
    let written = write(sources, listing, &chosen, &beside)
        .and_then(|()| {
            let read = ProjectFiles::read(&beside)?;
            let items = read.contents.entries.len() + read.models.len();
            match items == chosen.iter().filter(|&&chosen| chosen).count() {
                true => Ok(()),
                false => Err("not everything could be read back".to_string()),
            }
        })
        .and_then(|()| std::fs::rename(&beside, path).map_err(|error| error.to_string()));
    if let Err(error) = written {
        let _ = std::fs::remove_file(&beside);
        return Err(format!("Could not export to '{}': {error}", path.display()));
    }
    let size = std::fs::metadata(path).map_or(0, |file| file.len());
    Ok(format!("{} to {} ({})", listing.summary(&chosen), path.display(), size_text(size)))
}

/// `bytes` in KB or MB.
fn size_text(bytes: u64) -> String {
    match bytes {
        0..=1_048_575 => format!("{} KB", bytes.div_ceil(1024)),
        _ => format!("{:.1} MB", bytes as f64 / 1_048_576.0),
    }
}

fn write(sources: &ExportSources<'_>, listing: &Listing, chosen: &[bool], path: &Path) -> Result<(), String> {
    let file = std::fs::File::create(path).map_err(|error| error.to_string())?;
    let mut packer = Packer::new(std::io::BufWriter::new(file));
    packer.add(&Header { format: FORMAT_NAME.to_string(), version: FORMAT_VERSION })?;
    for item in listing.chosen(chosen) {
        packer.add(&line_of(sources, item)?)?;
    }
    if let Some(images) = sources.images {
        for (key, image) in listing.images_used(chosen, images) {
            packer.add(&Line::Image(ImageItem {
                archive: key.archive,
                record: key.record,
                scale: image.scale.to_array(),
                source: image.source.clone(),
                png: check::encode_image(&image.image)?,
            }))?;
        }
    }
    let file = packer.finish()?.into_inner().map_err(|error| error.to_string())?;
    file.sync_all().map_err(|error| error.to_string())
}

/// `item` as a file holds it.
fn line_of(sources: &ExportSources<'_>, item: &ListedItem) -> Result<Line, String> {
    let gone = || format!("{} is no longer there", item.name);
    match item.key {
        ItemKey::Dungeon(id)
        | ItemKey::DungeonCell(id)
        | ItemKey::Settlement(id)
        | ItemKey::OutdoorCell(id) => {
            let mut entry = sources.project.find(id).ok_or_else(gone)?.clone();
            if let ProjectEntry::Dungeon(dungeon) = &mut entry {
                // That it has them is kept, to tell whoever imports it.
                dungeon.location.custom_music_file = String::new();
                dungeon.location.skybox_file = String::new();
            }
            Ok(Line::Item(SavedEntry::of(&entry)))
        }
        ItemKey::Inside(id, index) => {
            let cell = sources.project.outdoor_cell(id).ok_or_else(gone)?;
            let building = cell.data.buildings.get(index).ok_or_else(gone)?;
            let alone = cell_with_building(inside_name(cell, index), building)?;
            Ok(Line::Inside(SavedEntry::of(&ProjectEntry::OutdoorCell(alone))))
        }
        ItemKey::Model(id) => {
            let model = sources.models.get(id).ok_or_else(gone)?;
            let geometry = sources.models.geometry(id).map_err(|error| format!("{}: {error}", item.name))?;
            let parts = geometry.into_iter().zip(&model.textures).map(|(geometry, (_, image))| {
                let geometry = SubmeshFile { texture: String::new(), ..geometry };
                Ok(PartItem { image: check::encode_image(image)?, geometry })
            });
            let parts = parts.collect::<Result<_, String>>()?;
            Ok(Line::Model(ModelItem { id, name: item.name.clone(), parts }))
        }
    }
}

/// An outdoor cell called `name` with `building` alone, in its middle.
fn cell_with_building(name: String, building: &RmbBuildingRecord) -> Result<ProjectOutdoorCell, String> {
    let mut data = RmbData::empty();
    let middle = Vec3::new(RMB_BLOCK_SIDE / 2.0, 0.0, RMB_BLOCK_SIDE / 2.0);
    data.add_building_at(building.clone(), middle, 0.0)?;
    // Without a number: whoever reads it gives it one.
    Ok(ProjectOutdoorCell { id: 0, name, based_on: None, data, land: LandShape::default() })
}

/// A file of exported project files, read and checked, to choose from and import.
pub struct ProjectFiles {
    pub path: PathBuf,
    /// Its dungeons, cells, settlements and outdoor cells (and insides, as outdoor cells).
    contents: Project,
    /// The outdoor cells that hold an inside.
    insides: HashSet<ItemId>,
    models: Vec<ModelItem>,
    images: Vec<ImageItem>,
}

impl ProjectFiles {
    /// Reads the file at `path`, and checks all of it. Nothing it holds is
    /// used, or kept, if anything in it is wrong.
    pub fn read(path: &Path) -> Result<Self, String> {
        stream::read_file(path, Limits::USUAL)
            .and_then(|bytes| Self::unpack(path, &bytes))
            .map_err(|error| check::clean_text(&error, MAX_ERROR_LENGTH))
    }

    fn unpack(path: &Path, bytes: &[u8]) -> Result<Self, String> {
        if bytes.first() == Some(&b'{') {
            return Err(
                "it is a saved project, not exported project files. Open it with File > Open project…, \
                        and export what you want of it with File > Export Project Files…"
                    .to_string(),
            );
        }
        let mut files = Self {
            path: path.to_path_buf(),
            contents: Project::numbered_after(LARGEST_SAVED_ID),
            insides: HashSet::new(),
            models: Vec::new(),
            images: Vec::new(),
        };
        let line_limit = |start: &[u8]| match start.starts_with(MODEL_LINE_START) {
            true => MAX_MODEL_LINE,
            false => MAX_LINE,
        };
        let mut has_header = false;
        stream::unpack(bytes, Limits::USUAL, line_limit, |number, line| {
            if number > check::MAX_ITEMS {
                return Err(format!("it holds more than {} items", check::MAX_ITEMS));
            }
            if number == 0 {
                has_header = true;
                return check_header(line);
            }
            let line = serde_json::from_slice(line)
                .map_err(|error| format!("item {number} cannot be read ({error})"))?;
            files.add(line)
        })?;
        if !has_header {
            return Err("it is empty".to_string());
        }
        files.check_together()?;
        Ok(files)
    }

    /// Checks what `line` holds, and adds it.
    fn add(&mut self, line: Line) -> Result<(), String> {
        match line {
            Line::Item(saved) => {
                self.add_entry(saved)?;
            }
            Line::Inside(saved) => {
                let id = self.add_entry(saved)?;
                let cell = self.contents.outdoor_cell(id).ok_or("one of its insides is not a building")?;
                if cell.data.buildings.len() != 1 || cell.data.buildings[0].interior.models.is_empty() {
                    return Err(format!("{} is not one building with an inside", cell.name));
                }
                self.insides.insert(id);
            }
            Line::Model(mut model) => {
                check::check_model(&mut model)?;
                self.models.push(model);
            }
            Line::Image(mut image) => {
                check::check_image(&mut image)?;
                self.images.push(image);
            }
        }
        Ok(())
    }

    fn add_entry(&mut self, saved: SavedEntry) -> Result<ItemId, String> {
        if saved.largest_id() > LARGEST_SAVED_ID {
            return Err("one of its items has a number that is too large".to_string());
        }
        let mut entry = saved.into_entry(&mut self.contents)?;
        check::check_entry(&mut entry)?;
        let id = entry.id();
        self.contents.entries.push(entry);
        Ok(id)
    }

    /// Checks what can only be seen of all its items together: that each is
    /// there once, and that the cells its dungeons and settlements use are there.
    fn check_together(&self) -> Result<(), String> {
        let (mut ids, mut models, mut images) = (HashSet::new(), HashSet::new(), HashSet::new());
        if !self.contents.entries.iter().all(|entry| ids.insert(entry.id()))
            || !self.models.iter().all(|model| models.insert(model.id))
            || !self.images.iter().all(|image| images.insert(image.texture()))
        {
            return Err("two of its items have the same number".to_string());
        }
        let rooms: HashSet<ItemId> = self.contents.rooms().into_iter().map(|room| room.id).collect();
        for dungeon in self.contents.dungeons() {
            if !dungeon.rooms.iter().filter_map(|placed| placed.room).all(|id| rooms.contains(&id)) {
                return Err(format!("it does not hold a cell the dungeon {} uses", dungeon.name));
            }
        }
        let cells: HashSet<ItemId> = self.contents.outdoor_cells().into_iter().map(|cell| cell.id).collect();
        for settlement in self.contents.settlements() {
            let mut used = settlement.cells.iter().filter_map(|square| square.cell);
            if !used.all(|id| cells.contains(&id) && !self.insides.contains(&id)) {
                return Err(format!("it does not hold a cell the settlement {} uses", settlement.name));
            }
        }
        Ok(())
    }

    /// What it is called: its file's name.
    pub fn title(&self) -> String {
        let stem = self.path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
        check::item_name(&stem, "files")
    }

    /// What it holds, to choose from.
    pub fn listing(&self) -> Listing {
        let models = self.models.iter().map(|model| (model.id, model.name.clone())).collect();
        Listing::new(&self.contents, Insides::Cells(&self.insides), models)
    }

    /// How many images of mods it holds, for the flats of its cells.
    pub fn image_count(&self) -> usize {
        self.images.len()
    }

    /// Brings what `chosen` flags of its `listing`, and what that needs, into
    /// `targets`: everything goes into a folder named after the file, with
    /// numbers of its own.
    pub fn import(&self, listing: &Listing, chosen: &[bool], targets: ImportTargets<'_>) -> ImportReport {
        let ImportTargets { project, library, models, images } = targets;
        let mut report = ImportReport::default();
        let chosen = listing.with_needs(chosen);
        let keys: HashSet<ItemKey> = listing.chosen(&chosen).map(|item| item.key).collect();
        let archives: BTreeSet<u16> =
            listing.chosen(&chosen).flat_map(|item| item.archives.iter().copied()).collect();

        self.import_images(&archives, library, images, &mut report);
        let model_ids = self.import_models(&keys, library, models, &mut report);

        // What comes in, as the file has it, and the new number of each.
        let mut incoming = Project::default();
        let mut ids: HashMap<ItemId, ItemId> = HashMap::new();
        for entry in &self.contents.entries {
            let id = entry.id();
            let key = match entry {
                ProjectEntry::Room(_) => ItemKey::DungeonCell(id),
                ProjectEntry::Dungeon(_) => ItemKey::Dungeon(id),
                ProjectEntry::Settlement(_) => ItemKey::Settlement(id),
                ProjectEntry::OutdoorCell(_) if self.insides.contains(&id) => ItemKey::Inside(id, 0),
                ProjectEntry::OutdoorCell(_) => ItemKey::OutdoorCell(id),
                ProjectEntry::Folder(_) => continue,
            };
            if keys.contains(&key) {
                ids.insert(id, project.new_id());
                incoming.entries.push(entry.clone());
            }
        }
        // The number of a model that did not come in would show whichever of the user's has it.
        let missing: BTreeSet<u32> =
            listing.chosen(&chosen).flat_map(|item| item.missing_models.iter().copied()).collect();
        let not_kept = model_ids.iter().filter(|(_, new)| new.is_none()).map(|(id, _)| id);
        let removed: usize = missing.iter().chain(not_kept).map(|&id| incoming.remove_model(id)).sum();
        if removed > 0 {
            report.notes.push(format!(
                "{} left out: the custom models they show did not come in",
                count(removed, "object was", "objects were")
            ));
        }

        let folder = project.add_folder(&self.title(), None);
        for mut entry in incoming.entries {
            let name = unique_name(project, entry.name());
            *entry.name_mut() = name.clone();
            let notes = match &mut entry {
                ProjectEntry::Room(room) => {
                    room.id = ids[&room.id];
                    for object in &mut room.objects {
                        if let SceneObjectKind::Model { model_id, .. } = &mut object.kind {
                            *model_id = new_model(&model_ids, *model_id);
                        }
                    }
                    report.dungeon_cells += 1;
                    Vec::new()
                }
                ProjectEntry::OutdoorCell(cell) => {
                    let is_inside = self.insides.contains(&cell.id);
                    cell.id = ids[&cell.id];
                    remap_rmb_models(&mut cell.data, &|id| new_model(&model_ids, id));
                    if is_inside {
                        cell.data.automap = cell.data.town_map(library);
                        report.insides += 1;
                    } else {
                        report.outdoor_cells += 1;
                    }
                    Vec::new()
                }
                ProjectEntry::Dungeon(dungeon) => {
                    dungeon.id = ids[&dungeon.id];
                    for placed in &mut dungeon.rooms {
                        placed.room = placed.room.and_then(|id| ids.get(&id).copied());
                    }
                    report.dungeons += 1;
                    settle_dungeon(dungeon, project, library)
                }
                ProjectEntry::Settlement(settlement) => {
                    settlement.id = ids[&settlement.id];
                    for square in &mut settlement.cells {
                        square.cell = square.cell.and_then(|id| ids.get(&id).copied());
                        if let Some(id) = square.cell {
                            square.block_name = outdoor_block_name(id);
                        }
                    }
                    report.settlements += 1;
                    settle_settlement(settlement, project, library)
                }
                ProjectEntry::Folder(_) => continue,
            };
            report.notes.extend(notes.into_iter().map(|note| format!("{name}: {note}")));
            project.add(entry, Some(folder));
        }
        // Models alone need no folder.
        match ids.is_empty() {
            true => drop(project.remove(folder)),
            false => report.folder = Some(folder),
        }
        let unseen: Vec<String> = archives
            .into_iter()
            .filter(|&archive| {
                !library.has_daggerfall_image(TextureKey::new(archive, 0))
                    && !images.images().keys().any(|key| key.archive == archive)
            })
            .map(|archive| archive.to_string())
            .collect();
        if !unseen.is_empty() {
            report.notes.push(format!(
                "Some flats show images of a mod that are not in the file (texture archive {}): import them from \
                 that mod to see them",
                unseen.join(", ")
            ));
        }
        report
    }

    /// Brings in the file's images of `archives`. One there is already stays as it is.
    fn import_images(
        &self,
        archives: &BTreeSet<u16>,
        library: &mut Arena2Library,
        images: &mut ImportedImages,
        report: &mut ImportReport,
    ) {
        for item in self.images.iter().filter(|item| archives.contains(&item.archive)) {
            let key = item.texture();
            if images.images().contains_key(&key) || library.has_daggerfall_image(key) {
                continue;
            }
            let added = check::decode_image(&item.png).and_then(|image| {
                let scale = Vec2::from_array(item.scale);
                let imported = ImportedImage { image, scale, source: item.source.clone() };
                images.add(key, imported.clone())?;
                library.add_extra_image(key, imported.image.clone(), imported.billboard_size());
                Ok(())
            });
            match added {
                Ok(()) => report.images += 1,
                Err(error) => report.problems.push(format!("Image {key}: {error}")),
            }
        }
    }

    /// Brings in the file's models among `keys`, and returns the id each has
    /// now, or `None` for one that could not be kept. One just like a model
    /// there is already is that model.
    fn import_models(
        &self,
        keys: &HashSet<ItemKey>,
        library: &mut Arena2Library,
        models: &mut CustomModelLibrary,
        report: &mut ImportReport,
    ) -> HashMap<u32, Option<u32>> {
        let source = self.path.display().to_string();
        let mut ids = HashMap::new();
        for item in self.models.iter().filter(|item| keys.contains(&ItemKey::Model(item.id))) {
            let images: Result<Vec<RgbaImage>, String> =
                item.parts.iter().map(|part| check::decode_image(&part.image)).collect();
            let added = images.and_then(|images| {
                if let Some(known) = same_model(item, &images, models) {
                    report.reused_models += 1;
                    return Ok(known);
                }
                let geometry = item.parts.iter().map(|part| part.geometry.clone()).collect();
                let model = models.add_model(&item.name, &source, false, geometry, images)?;
                // The town maps of cells brought in are drawn with it.
                library.add_custom_model(model.mesh.clone(), model.textures.clone(), model.files.clone());
                let id = model.id;
                report.models.push(model);
                Ok(id)
            });
            if let Err(error) = &added {
                report.problems.push(format!("Model {}: {error}", item.name));
            }
            ids.insert(item.id, added.ok());
        }
        ids
    }
}

/// The id the model the file calls `id` has now.
fn new_model(ids: &HashMap<u32, Option<u32>>, id: u32) -> u32 {
    ids.get(&id).copied().flatten().unwrap_or(id)
}

fn check_header(line: &[u8]) -> Result<(), String> {
    let header: Header =
        serde_json::from_slice(line).map_err(|_| "it does not hold exported project files".to_string())?;
    if header.format != FORMAT_NAME {
        return Err("it does not hold exported project files".to_string());
    }
    if header.version > FORMAT_VERSION {
        return Err("it was exported by a newer version of Daggerfall Dungeon Maker".to_string());
    }
    Ok(())
}

/// The model of `models` that is just like `item`, whose parts show `images`, if there is one.
fn same_model(item: &ModelItem, images: &[RgbaImage], models: &CustomModelLibrary) -> Option<u32> {
    // What is at hand first; the rest is in its saved file.
    let is_alike = |model: &CustomModel| {
        let submeshes = &model.mesh.submeshes;
        submeshes.len() == item.parts.len()
            && submeshes.iter().zip(&item.parts).all(|(own, part)| {
                own.vertices.len() * 3 == part.geometry.positions.len()
                    && own.indices == part.geometry.indices
            })
            && model.textures.iter().zip(images).all(|((_, own), image)| {
                (own.width, own.height) == (image.width, image.height) && own.pixels == image.pixels
            })
    };
    let is_same = |model: &CustomModel| {
        models.geometry(model.id).is_ok_and(|own| {
            own.iter().zip(&item.parts).all(|(own, part)| {
                own.positions == part.geometry.positions
                    && own.normals == part.geometry.normals
                    && own.uvs == part.geometry.uvs
            })
        })
    };
    models.models().iter().find(|&model| is_alike(model) && is_same(model)).map(|model| model.id)
}

/// Fits where the imported `dungeon` goes in the world to `project` and the
/// user's own Daggerfall. Returns what had to change.
fn settle_dungeon(
    dungeon: &mut ProjectDungeon,
    project: &Project,
    library: &mut Arena2Library,
) -> Vec<String> {
    let mut notes = Vec::new();
    let dungeons = library.dungeons();
    let unknown = |reference: &mut DungeonReference| !dungeons.iter().any(|dungeon| reference.is(dungeon));
    let location = &mut dungeon.location;
    if location.entrance.take_if(unknown).is_some() {
        notes.push("your Daggerfall does not have its entrance: choose one in its properties".to_string());
    }
    if location.replaces.take_if(unknown).is_some() {
        notes.push("your Daggerfall does not have the dungeon it takes the place of".to_string());
    }
    if let Some(other) = spot_taken(location.map_pixel, project) {
        (location.map_pixel, location.replaces) = (None, None);
        notes.push(format!("{other} is at its spot on the world map already, so it is not placed"));
    }
    for (used, what) in [(&mut location.custom_music, "music file"), (&mut location.skybox, "sky image")] {
        if std::mem::take(used) {
            notes.push(format!("its {what} does not come with it: choose one in its properties"));
        }
    }
    notes
}

/// Fits where the imported `settlement` goes in the world, as [`settle_dungeon`] does.
fn settle_settlement(
    settlement: &mut ProjectSettlement,
    project: &Project,
    library: &mut Arena2Library,
) -> Vec<String> {
    let mut notes = Vec::new();
    let (dungeons, locations) = (library.dungeons(), library.locations());
    let unknown =
        |reference: &mut DungeonReference| !locations.iter().any(|known| reference.is_location(known));
    settlement.based_on.take_if(unknown);
    let location = &mut settlement.location;
    if location.replaces.take_if(unknown).is_some() {
        notes.push("your Daggerfall does not have the location it takes the place of".to_string());
    }
    if location.dungeon.take_if(|under| !dungeons.iter().any(|dungeon| under.is(dungeon))).is_some() {
        notes.push("your Daggerfall does not have the dungeon under it".to_string());
    }
    if let Some(other) = spot_taken(location.map_pixel, project) {
        (location.map_pixel, location.replaces) = (None, None);
        notes.push(format!("{other} is at its spot on the world map already, so it is not placed"));
    }
    notes
}

/// The name of what `project` has at `pixel`, if it has anything there.
fn spot_taken(pixel: Option<MapPixel>, project: &Project) -> Option<String> {
    let pixel = pixel?;
    let placed = project.placed_locations(None);
    placed.iter().find(|(_, taken)| *taken == pixel).map(|(name, _)| name.to_string())
}

#[cfg(test)]
mod tests;
