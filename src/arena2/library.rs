//! Owns the loaded Daggerfall archives and caches decoded assets.

use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use glam::Vec2;

use super::blocks::{parse_rdb_block, read_model_tags, RdbBlock};
use super::bsa::BsaArchive;
use super::error::{read_file, Arena2Error, Arena2Result};
use super::factions::{read_factions, Faction};
use super::flats_cfg::FlatsConfig;
use super::maps::{
    read_all_dungeons, read_all_location_ids, read_all_locations, DungeonDefinition, LocationDefinition,
};
use super::mesh::{parse_model, ModelMesh};
use super::rmb::{parse_rmb_block, parse_rmb_data, RmbBlock, RmbData};
use super::sounds::SoundEffects;
use super::spells::read_spell_names;
use super::text::TextRecords;
use super::texture::{read_archive_name, Palette, RgbaImage, TextureArchive, ARCHIVE_HEADER_SIZE};
use super::world::WorldMap;
use super::{TextureKey, WORLD_SCALE};

/// Archive holding every 3D model.
const MODELS_FILE: &str = "ARCH3D.BSA";
/// Id of the first model the program makes itself (such as the ground of an
/// outdoor cell), above Daggerfall's and the user's imported models.
pub const FIRST_GENERATED_MODEL_ID: u32 = 9_000_000;
/// Archive holding every city (RMB) and dungeon (RDB) block.
const BLOCKS_FILE: &str = "BLOCKS.BSA";
/// Archive holding region, location and dungeon layout data. Optional: only needed to open dungeons.
const MAPS_FILE: &str = "MAPS.BSA";
/// Region of every world map pixel. Optional: without it, regions are not shown on the map.
const POLITIC_FILE: &str = "POLITIC.PAK";
/// Daggerfall's music, as HMI songs. Optional: only needed to preview music.
const MIDI_FILE: &str = "MIDI.BSA";
/// Climate of every world map pixel. Optional: only needed to export new locations.
const CLIMATE_FILE: &str = "CLIMATE.PAK";
/// Palette used by all `TEXTURE.###` files.
const TEXTURE_PALETTE_FILE: &str = "ART_PAL.COL";
/// Daggerfall's sound effects. Optional, like the next three files: they
/// only name what an action plays, shows or casts, and who a person is.
const SOUNDS_FILE: &str = "DAGGER.SND";
/// Daggerfall's text records, which some actions show.
const TEXT_FILE: &str = "TEXT.RSC";
/// Daggerfall's standard spells, which "Cast spell" actions cast.
const SPELLS_FILE: &str = "SPELLS.STD";
/// Daggerfall's factions, which flats of people can name.
const FACTIONS_FILE: &str = "FACTION.TXT";
/// What each image of a person shows, and their gender outdoors.
const FLATS_FILE: &str = "FLATS.CFG";

/// Files that must be present for a folder to be accepted as `ARENA2`.
pub const REQUIRED_FILES: [&str; 3] = [MODELS_FILE, BLOCKS_FILE, TEXTURE_PALETTE_FILE];

/// What cells' actions and flats refer to by number: the sounds an action
/// plays, the text records and spells some actions show or cast, and the
/// factions flats of people belong to. Cheap to clone.
#[derive(Clone, Default)]
pub struct GameReferences {
    /// `DAGGER.SND`, if it was found.
    pub sounds: Option<Arc<SoundEffects>>,
    /// `TEXT.RSC`, if it was found.
    pub texts: Option<Arc<TextRecords>>,
    /// The name of every spell of `SPELLS.STD`, by its number.
    pub spells: Arc<std::collections::BTreeMap<u8, String>>,
    /// The factions of `FACTION.TXT`, by id.
    pub factions: Arc<std::collections::BTreeMap<u16, Faction>>,
    /// `FLATS.CFG`: what each image of a person shows (empty if it was not found).
    pub flats: Arc<FlatsConfig>,
}

/// Provides access to the game data in an `ARENA2` folder.
///
/// Nothing is pre-computed or bundled with the program: the archives are read
/// from the user's folder when the library is opened, and models and textures
/// are decoded the first time they are requested and cached in memory for the
/// rest of the session. Failed lookups are cached too, so missing data is only
/// reported once.
pub struct Arena2Library {
    root: PathBuf,
    /// Every file in `root`, keyed by upper-case name, so lookups work whatever
    /// case the files were installed with (Linux file systems are case sensitive).
    files_by_name: HashMap<String, PathBuf>,
    models_archive: BsaArchive,
    blocks_archive: BsaArchive,
    /// `None` if the folder has no `MAPS.BSA`; rooms still work but dungeons cannot be opened.
    maps_archive: Option<BsaArchive>,
    texture_palette: Palette,
    model_cache: HashMap<u32, Option<Arc<ModelMesh>>>,
    texture_archive_cache: HashMap<u16, Option<TextureArchive>>,
    /// Names from texture archive headers; read separately so naming does not load whole archives.
    texture_archive_name_cache: HashMap<u16, Option<String>>,
    dungeon_cache: Option<Arc<[DungeonDefinition]>>,
    location_cache: Option<Arc<[LocationDefinition]>>,
    world_map_cache: Option<Arc<WorldMap>>,
    model_tag_cache: Option<Arc<HashMap<u32, String>>>,
    location_id_cache: std::sync::OnceLock<Arc<HashSet<u16>>>,
    /// Sounds, text records, spells and factions, read the first time they are needed.
    references: std::sync::OnceLock<GameReferences>,
    /// Models the user imported (see [`crate::custom_models`]), shown as if they were Daggerfall's.
    custom_models: HashMap<u32, Arc<ModelMesh>>,
    /// The images of the imported models' materials.
    custom_textures: HashMap<TextureKey, RgbaImage>,
    /// The saved files of each imported model, which a `.dfmod` carries.
    custom_model_files: HashMap<u32, Vec<PathBuf>>,
    /// Ids of the models the program made (see [`Self::generated_model`]), by what they show.
    generated_model_ids: HashMap<String, u32>,
    /// The project's own outdoor cells, by block name (see [`Self::set_project_rmb_block`]).
    project_rmb_blocks: HashMap<String, Arc<RmbData>>,
    /// The land under those of them that have land of their own, by block name.
    project_rmb_lands: HashMap<String, crate::land::LandShape>,
    /// The sizes as flats of the images imported from mods (see [`Self::add_extra_image`]).
    extra_image_sizes: HashMap<TextureKey, Vec2>,
}

impl Arena2Library {
    /// Returns a list of required files missing from `folder`. An empty list means the folder is usable.
    pub fn missing_files(folder: &Path) -> Vec<&'static str> {
        REQUIRED_FILES
            .into_iter()
            .filter(|file_name| !find_path(folder, file_name).is_some_and(|path| path.is_file()))
            .collect()
    }

    /// Resolves a user supplied folder to an `ARENA2` folder.
    ///
    /// Users often pick the game install folder instead of `ARENA2` itself, so
    /// a few well known sub-folders are also checked.
    pub fn resolve_folder(folder: &Path) -> Option<PathBuf> {
        const SUBFOLDER_CANDIDATES: [&str; 4] = ["", "ARENA2", "DAGGER/ARENA2", "DF/DAGGER/ARENA2"];
        SUBFOLDER_CANDIDATES
            .iter()
            .filter_map(|subfolder| find_path(folder, subfolder))
            .find(|candidate| Self::missing_files(candidate).is_empty())
    }

    /// Loads the archives in the `ARENA2` folder at `root`.
    pub fn open(root: &Path) -> Arena2Result<Self> {
        let missing = Self::missing_files(root);
        if !missing.is_empty() {
            return Err(Arena2Error::not_found(format!(
                "'{}' is missing {}",
                root.display(),
                missing.join(", ")
            )));
        }

        let files_by_name = index_files(root);
        let file_path = |name: &str| files_by_name.get(name).cloned().unwrap_or_else(|| root.join(name));

        let texture_palette = Palette::from_bytes(&read_file(&file_path(TEXTURE_PALETTE_FILE))?)?;
        let maps_path = file_path(MAPS_FILE);
        let maps_archive = match maps_path.is_file() {
            true => Some(BsaArchive::open(&maps_path)?),
            false => None,
        };
        let models_archive = BsaArchive::open(&file_path(MODELS_FILE))?;
        let blocks_archive = BsaArchive::open(&file_path(BLOCKS_FILE))?;

        Ok(Self {
            root: root.to_path_buf(),
            files_by_name,
            models_archive,
            blocks_archive,
            maps_archive,
            texture_palette,
            model_cache: HashMap::new(),
            texture_archive_cache: HashMap::new(),
            texture_archive_name_cache: HashMap::new(),
            dungeon_cache: None,
            location_cache: None,
            world_map_cache: None,
            model_tag_cache: None,
            location_id_cache: std::sync::OnceLock::new(),
            references: std::sync::OnceLock::new(),
            custom_models: HashMap::new(),
            custom_textures: HashMap::new(),
            custom_model_files: HashMap::new(),
            generated_model_ids: HashMap::new(),
            project_rmb_blocks: HashMap::new(),
            project_rmb_lands: HashMap::new(),
            extra_image_sizes: HashMap::new(),
        })
    }

    /// Whether `MAPS.BSA` was found, so dungeons can be listed and opened.
    pub fn has_dungeons(&self) -> bool {
        self.maps_archive.is_some()
    }

    /// Returns every dungeon defined in `MAPS.BSA`, sorted by region then name.
    ///
    /// The list is read on first use and cached. It is empty if `MAPS.BSA` is missing.
    pub fn dungeons(&mut self) -> Arc<[DungeonDefinition]> {
        let maps_archive = &self.maps_archive;
        self.dungeon_cache
            .get_or_insert_with(|| maps_archive.as_ref().map(read_all_dungeons).unwrap_or_default().into())
            .clone()
    }

    /// Returns every location defined in `MAPS.BSA` (towns, homes, temples,
    /// dungeon entrances…), sorted by region then name.
    ///
    /// The list is read on first use and cached. It is empty if `MAPS.BSA` is missing.
    pub fn locations(&mut self) -> Arc<[LocationDefinition]> {
        let maps_archive = &self.maps_archive;
        self.location_cache
            .get_or_insert_with(|| maps_archive.as_ref().map(read_all_locations).unwrap_or_default().into())
            .clone()
    }

    /// The locations as [`Self::locations`] last read them; empty until it has.
    pub fn cached_locations(&self) -> Arc<[LocationDefinition]> {
        self.location_cache.clone().unwrap_or_else(|| Arc::new([]))
    }

    /// The id of a model the program makes itself, such as the ground of an
    /// outdoor cell, drawn like any model. `key` names what it shows; the
    /// first time, `build` makes the model with the id it is given.
    pub fn generated_model(&mut self, key: &str, build: impl FnOnce(&mut Self, u32) -> ModelMesh) -> u32 {
        if let Some(&id) = self.generated_model_ids.get(key) {
            return id;
        }
        let id = FIRST_GENERATED_MODEL_ID + self.generated_model_ids.len() as u32;
        let mesh = build(self, id);
        self.custom_models.insert(id, Arc::new(mesh));
        self.generated_model_ids.insert(key.to_string(), id);
        id
    }

    /// Like [`Self::generated_model`], but makes the model again with `build`
    /// even when `key` was made before, keeping its id: for a model that
    /// changes as it is edited, such as a settlement's land. Whatever drew the
    /// old one must drop its copy (see `SceneRenderer::forget_model`).
    pub fn replace_generated_model(
        &mut self,
        key: &str,
        build: impl FnOnce(&mut Self, u32) -> ModelMesh,
    ) -> u32 {
        let next = FIRST_GENERATED_MODEL_ID + self.generated_model_ids.len() as u32;
        let id = *self.generated_model_ids.entry(key.to_string()).or_insert(next);
        let mesh = build(self, id);
        self.custom_models.insert(id, Arc::new(mesh));
        id
    }

    /// Returns the world map: every location and the region of each map pixel.
    ///
    /// Read on first use and cached. `None` if `MAPS.BSA` is missing.
    pub fn world_map(&mut self) -> Option<Arc<WorldMap>> {
        if self.world_map_cache.is_none() {
            let maps_archive = self.maps_archive.as_ref()?;
            let politic = self.files_by_name.get(POLITIC_FILE).and_then(|path| read_file(path).ok());
            let climate = self.files_by_name.get(CLIMATE_FILE).and_then(|path| read_file(path).ok());
            self.world_map_cache =
                Some(Arc::new(WorldMap::read(maps_archive, politic.as_deref(), climate.as_deref())));
        }
        self.world_map_cache.clone()
    }

    /// The `ARENA2` folder this library was loaded from.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Shows the model the user imported, `mesh`, as if it were one of
    /// Daggerfall's: with the images `textures`, and its saved `files`.
    pub fn add_custom_model(
        &mut self,
        mesh: Arc<ModelMesh>,
        textures: Vec<(TextureKey, RgbaImage)>,
        files: Vec<PathBuf>,
    ) {
        self.custom_model_files.insert(mesh.model_id, files);
        self.custom_textures.extend(textures);
        self.custom_models.insert(mesh.model_id, mesh);
    }

    /// Shows `image` for `texture`, an image of an archive Daggerfall does not
    /// have (imported from a mod, see [`crate::imported_images`]), drawn as a
    /// flat `size` (world units) across and up.
    pub fn add_extra_image(&mut self, texture: TextureKey, image: RgbaImage, size: Vec2) {
        self.custom_textures.insert(texture, image);
        self.extra_image_sizes.insert(texture, size);
    }

    /// Whether `texture` is one of Daggerfall's own images (its archive has that record).
    pub fn has_daggerfall_image(&self, texture: TextureKey) -> bool {
        usize::from(texture.record) < self.texture_record_count_in_header(texture.archive)
    }

    /// Stops showing the imported model `model_id`, which was deleted, and its images `textures`.
    pub fn remove_custom_model(&mut self, model_id: u32, textures: &[TextureKey]) {
        self.custom_models.remove(&model_id);
        self.custom_model_files.remove(&model_id);
        for texture in textures {
            self.custom_textures.remove(texture);
        }
    }

    /// The saved files of the imported model `model_id` (its geometry, then
    /// its images), or `None` if no such model was imported.
    pub fn custom_model_files(&self, model_id: u32) -> Option<&[PathBuf]> {
        self.custom_model_files.get(&model_id).map(Vec::as_slice)
    }

    /// Whether Daggerfall has the model `model_id` (in `ARCH3D.BSA`).
    pub fn has_daggerfall_model(&self, model_id: u32) -> bool {
        self.models_archive.record_by_id(model_id).is_some()
    }

    /// Returns the decoded model with id `model_id`, or `None` if it is missing or invalid.
    pub fn model(&mut self, model_id: u32) -> Option<Arc<ModelMesh>> {
        if let Some(mesh) = self.custom_models.get(&model_id) {
            return Some(mesh.clone());
        }
        let models_archive = &self.models_archive;
        self.model_cache
            .entry(model_id)
            .or_insert_with(|| {
                let data = models_archive.record_by_id(model_id)?;
                match parse_model(model_id, data) {
                    Ok(mesh) => Some(Arc::new(mesh)),
                    Err(error) => {
                        log::warn!("could not decode model {model_id}: {error}");
                        None
                    }
                }
            })
            .clone()
    }

    /// Decodes the model with id `model_id` without adding it to the cache.
    ///
    /// Used when every model is inspected once, so that the whole of
    /// `ARCH3D.BSA` is not kept in memory afterwards.
    pub fn read_model_uncached(&self, model_id: u32) -> Option<ModelMesh> {
        if let Some(mesh) = self.custom_models.get(&model_id) {
            return Some(ModelMesh::clone(mesh));
        }
        if let Some(cached) = self.model_cache.get(&model_id) {
            return cached.as_deref().cloned();
        }
        let data = self.models_archive.record_by_id(model_id)?;
        parse_model(model_id, data).ok()
    }

    /// Returns the name stored in the header of `TEXTURE.{archive}`, for
    /// example "Door Set", or `None` if the file is missing or has no name.
    pub fn texture_archive_name(&mut self, archive: u16) -> Option<&str> {
        let files_by_name = &self.files_by_name;
        self.texture_archive_name_cache
            .entry(archive)
            .or_insert_with(|| {
                let mut header = [0u8; ARCHIVE_HEADER_SIZE];
                let path = files_by_name.get(&texture_file_name(archive))?;
                std::fs::File::open(path).and_then(|mut file| file.read_exact(&mut header)).ok()?;
                read_archive_name(&header).ok().flatten()
            })
            .as_deref()
    }

    /// Decodes the image for `texture`, or returns `None` if it is missing or invalid.
    pub fn texture_image(&mut self, texture: TextureKey) -> Option<RgbaImage> {
        if let Some(image) = self.custom_textures.get(&texture) {
            return Some(image.clone());
        }
        let palette = self.texture_palette.clone();
        let archive = self.texture_archive(texture.archive)?;
        match archive.decode(texture.record, &palette) {
            Ok(image) => Some(image),
            Err(error) => {
                log::warn!("could not decode {texture}: {error}");
                None
            }
        }
    }

    /// Returns the size of `texture` when drawn as a billboard, in world units.
    pub fn billboard_world_size(&mut self, texture: TextureKey) -> Option<Vec2> {
        if let Some(&size) = self.extra_image_sizes.get(&texture) {
            return Some(size);
        }
        let info = self.texture_archive(texture.archive)?.record_info(texture.record)?;
        let (width, height) = info.billboard_size();
        Some(Vec2::new(width as f32, height as f32) * WORLD_SCALE)
    }

    /// Returns the number of image records in `TEXTURE.{archive}`, or zero if it cannot be read.
    pub fn texture_record_count(&mut self, archive: u16) -> usize {
        let extra = self
            .extra_image_sizes
            .keys()
            .filter(|key| key.archive == archive)
            .map(|key| usize::from(key.record) + 1)
            .max()
            .unwrap_or(0);
        self.texture_archive(archive).map_or(0, TextureArchive::record_count).max(extra)
    }

    /// Like [`Self::texture_record_count`], but reads only the archive's
    /// header, without loading the archive.
    pub fn texture_record_count_in_header(&self, archive: u16) -> usize {
        let mut count = [0u8; 2];
        let read = self
            .files_by_name
            .get(&texture_file_name(archive))
            .and_then(|path| std::fs::File::open(path).and_then(|mut file| file.read_exact(&mut count)).ok());
        match read {
            Some(()) => usize::try_from(i16::from_le_bytes(count)).unwrap_or(0),
            None => 0,
        }
    }

    /// Returns the identifier of every model in `ARCH3D.BSA`, sorted ascending.
    pub fn model_ids(&self) -> Vec<u32> {
        let mut model_ids: Vec<u32> =
            self.models_archive.entries().iter().filter_map(|entry| entry.id).collect();
        model_ids.sort_unstable();
        model_ids
    }

    /// Returns the names of every RDB dungeon block (room), sorted alphabetically.
    pub fn rdb_block_names(&self) -> Vec<String> {
        self.block_names_ending(".RDB")
    }

    /// Returns the names of every RMB block (the outside of towns, castles,
    /// ruins and dungeon entrances), sorted alphabetically.
    pub fn rmb_block_names(&self) -> Vec<String> {
        self.block_names_ending(".RMB")
    }

    /// The names of the blocks in `BLOCKS.BSA` that end with `extension`, sorted.
    fn block_names_ending(&self, extension: &str) -> Vec<String> {
        let mut names: Vec<String> = self
            .blocks_archive
            .entries()
            .iter()
            .filter(|entry| entry.name.to_ascii_uppercase().ends_with(extension))
            .map(|entry| entry.name.clone())
            .collect();
        names.sort();
        names
    }

    /// The three letter tag Daggerfall's own cells give each model (for
    /// example `DOR` for doors that open), the most common one where cells
    /// differ. Read from every RDB block on first use and cached.
    pub fn model_tags(&mut self) -> Arc<HashMap<u32, String>> {
        if let Some(tags) = &self.model_tag_cache {
            return tags.clone();
        }
        let mut counts: HashMap<u32, HashMap<String, usize>> = HashMap::new();
        for name in self.rdb_block_names() {
            let Some(data) = self.blocks_archive.record_by_name(&name) else { continue };
            match read_model_tags(data) {
                Ok(tags) => {
                    for (model_id, tag) in tags {
                        *counts.entry(model_id).or_default().entry(tag).or_default() += 1;
                    }
                }
                Err(error) => log::warn!("could not read the model table of {name}: {error}"),
            }
        }
        let tags: HashMap<u32, String> = counts
            .into_iter()
            .filter_map(|(model_id, tags)| {
                let (tag, _) = tags
                    .into_iter()
                    .max_by(|first, second| first.1.cmp(&second.1).then_with(|| second.0.cmp(&first.0)))?;
                Some((model_id, tag))
            })
            .collect();
        let tags = Arc::new(tags);
        self.model_tag_cache = Some(tags.clone());
        tags
    }

    /// The id of every location and dungeon record in `MAPS.BSA` (empty without it).
    pub fn location_ids(&self) -> Arc<HashSet<u16>> {
        self.location_id_cache
            .get_or_init(|| {
                Arc::new(self.maps_archive.as_ref().map(read_all_location_ids).unwrap_or_default())
            })
            .clone()
    }

    /// Daggerfall's sounds, text records, spells and factions, which cells'
    /// actions and flats refer to by number. Read from the folder the first
    /// time; a file that is missing or does not read is left empty.
    pub fn references(&self) -> GameReferences {
        self.references
            .get_or_init(|| {
                let read = |name: &str| {
                    let path = self.files_by_name.get(name)?;
                    read_file(path).map_err(|error| log::warn!("could not read {name}: {error}")).ok()
                };
                let sounds = read(SOUNDS_FILE).and_then(|data| {
                    SoundEffects::from_bytes(data)
                        .map_err(|error| log::warn!("could not read {SOUNDS_FILE}: {error}"))
                        .ok()
                });
                let texts = read(TEXT_FILE).and_then(|data| {
                    TextRecords::from_bytes(&data)
                        .map_err(|error| log::warn!("could not read {TEXT_FILE}: {error}"))
                        .ok()
                });
                let spells = read(SPELLS_FILE).map(|data| read_spell_names(&data)).unwrap_or_default();
                let factions = read(FACTIONS_FILE)
                    .map(|data| read_factions(&String::from_utf8_lossy(&data)))
                    .unwrap_or_default();
                let flats = read(FLATS_FILE)
                    .map(|data| FlatsConfig::parse(&String::from_utf8_lossy(&data)))
                    .unwrap_or_default();
                GameReferences {
                    sounds: sounds.map(Arc::new),
                    texts: texts.map(Arc::new),
                    spells: Arc::new(spells),
                    factions: Arc::new(factions),
                    flats: Arc::new(flats),
                }
            })
            .clone()
    }

    /// The HMI song called `name` in `MIDI.BSA` (for example `DUNGEON5.HMI`),
    /// read from the file each time (songs are only needed for previews).
    pub fn midi_song(&self, name: &str) -> Arena2Result<Vec<u8>> {
        let path = self
            .files_by_name
            .get(MIDI_FILE)
            .ok_or_else(|| Arena2Error::not_found(format!("{MIDI_FILE} in the ARENA2 folder")))?;
        let archive = BsaArchive::open(path)?;
        archive
            .record_by_name(name)
            .map(<[u8]>::to_vec)
            .ok_or_else(|| Arena2Error::not_found(format!("{name} in {MIDI_FILE}")))
    }

    /// Whether `BLOCKS.BSA` has a block called `name`.
    pub fn has_block(&self, name: &str) -> bool {
        self.blocks_archive.record_by_name(name).is_some()
    }

    /// The number Daggerfall Unity gives the block called `name`: where its
    /// record starts in `BLOCKS.BSA`. Added to an object's offset in the block
    /// it makes the id the game knows the object by in saved games.
    pub fn block_position(&self, name: &str) -> Option<i64> {
        self.blocks_archive.record_offset_by_name(name).map(|offset| offset as i64)
    }

    /// The size in bytes of the block called `name`'s record in `BLOCKS.BSA`;
    /// its objects' offsets are below it.
    pub fn block_record_size(&self, name: &str) -> Option<usize> {
        self.blocks_archive.record_by_name(name).map(<[u8]>::len)
    }

    /// Parses the RDB block called `name`.
    pub fn rdb_block(&self, name: &str) -> Arena2Result<RdbBlock> {
        let data = self
            .blocks_archive
            .record_by_name(name)
            .ok_or_else(|| Arena2Error::not_found(format!("block '{name}' in {BLOCKS_FILE}")))?;
        parse_rdb_block(name, data)
    }

    /// Parses the RMB block called `name`.
    ///
    /// A few names that locations give do not exist; like Daggerfall Unity,
    /// these fall back to a block with the same first four and last six
    /// characters (for example `RUINAA12.RMB` for `RUINBA12.RMB`). The
    /// project's own outdoor cells (see [`Self::set_project_rmb_block`]) are
    /// found by their block names too.
    pub fn rmb_block(&self, name: &str) -> Arena2Result<RmbBlock> {
        if let Some(data) = self.project_rmb_blocks.get(name) {
            return Ok(data.layout(name));
        }
        let found_name = self
            .rmb_block_found_name(name)
            .ok_or_else(|| Arena2Error::not_found(format!("block '{name}' in {BLOCKS_FILE}")))?;
        let data = self
            .blocks_archive
            .record_by_name(&found_name)
            .ok_or_else(|| Arena2Error::not_found(format!("block '{found_name}' in {BLOCKS_FILE}")))?;
        parse_rmb_block(&found_name, data)
    }

    /// The RMB block called `name` as stored (see [`RmbData`]), from
    /// `BLOCKS.BSA` or the project's own outdoor cells, found as
    /// [`Self::rmb_block`] finds it.
    pub fn rmb_data(&self, name: &str) -> Arena2Result<RmbData> {
        if let Some(data) = self.project_rmb_blocks.get(name) {
            return Ok(data.as_ref().clone());
        }
        let found_name = self
            .rmb_block_found_name(name)
            .ok_or_else(|| Arena2Error::not_found(format!("block '{name}' in {BLOCKS_FILE}")))?;
        let data = self
            .blocks_archive
            .record_by_name(&found_name)
            .ok_or_else(|| Arena2Error::not_found(format!("block '{found_name}' in {BLOCKS_FILE}")))?;
        parse_rmb_data(&found_name, data)
    }

    /// The project's own outdoor cell `name`, as registered with [`Self::set_project_rmb_block`].
    pub fn project_rmb_block(&self, name: &str) -> Option<&RmbData> {
        self.project_rmb_blocks.get(name).map(Arc::as_ref)
    }

    /// Makes the project's own outdoor cell `data` readable by its block
    /// name `name`, as Daggerfall's are (see [`Self::rmb_block`]).
    pub fn set_project_rmb_block(&mut self, name: &str, data: RmbData) {
        self.project_rmb_blocks.insert(name.to_string(), Arc::new(data));
    }

    /// Forgets the project's own outdoor cells whose block names `keep` refuses.
    pub fn retain_project_rmb_blocks(&mut self, mut keep: impl FnMut(&str) -> bool) {
        self.project_rmb_blocks.retain(|name, _| keep(name));
        let blocks = &self.project_rmb_blocks;
        self.project_rmb_lands.retain(|name, _| blocks.contains_key(name));
    }

    /// The land under the project's own outdoor cell `name`, if it has land of its own.
    pub fn project_rmb_land(&self, name: &str) -> Option<&crate::land::LandShape> {
        self.project_rmb_lands.get(name)
    }

    /// Keeps `land` as the land under the project's own outdoor cell `name` (nothing for flat land).
    pub fn set_project_rmb_land(&mut self, name: &str, land: &crate::land::LandShape) {
        match land.is_flat() {
            true => {
                self.project_rmb_lands.remove(name);
            }
            false => {
                if self.project_rmb_lands.get(name) != Some(land) {
                    self.project_rmb_lands.insert(name.to_string(), land.clone());
                }
            }
        }
    }

    /// Whether `name` is the block name of one of the project's own outdoor cells.
    pub fn is_project_rmb_block(&self, name: &str) -> bool {
        self.project_rmb_blocks.contains_key(name)
    }

    /// The name of the RMB block a location's block name `name` stands for:
    /// `name` itself, or for the few names that do not exist, the block
    /// Daggerfall Unity uses instead (see [`Self::rmb_block`]).
    pub fn rmb_block_found_name(&self, name: &str) -> Option<String> {
        if self.blocks_archive.record_by_name(name).is_some() || self.project_rmb_blocks.contains_key(name) {
            return Some(name.to_string());
        }
        let (prefix, suffix) = (name.get(..4)?, name.get(name.len().checked_sub(6)?..)?);
        self.blocks_archive
            .entries()
            .iter()
            .rev()
            .find(|entry| entry.name.starts_with(prefix) && entry.name.ends_with(suffix))
            .map(|entry| entry.name.clone())
    }

    /// Loads (or fetches from cache) the texture archive with number `archive_index`.
    fn texture_archive(&mut self, archive_index: u16) -> Option<&TextureArchive> {
        let files_by_name = &self.files_by_name;
        self.texture_archive_cache
            .entry(archive_index)
            .or_insert_with(|| {
                let path = files_by_name.get(&texture_file_name(archive_index))?;
                let data = read_file(path).ok()?;
                match TextureArchive::parse(archive_index, data) {
                    Ok(archive) => Some(archive),
                    Err(error) => {
                        log::warn!("could not read {}: {error}", path.display());
                        None
                    }
                }
            })
            .as_ref()
    }
}

/// Name of the texture archive file with number `archive`, for example `TEXTURE.210`.
fn texture_file_name(archive: u16) -> String {
    format!("TEXTURE.{archive:03}")
}

/// Lists the files directly inside `folder`, keyed by upper-case file name.
fn index_files(folder: &Path) -> HashMap<String, PathBuf> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return HashMap::new();
    };
    entries
        .flatten()
        .filter_map(|entry| Some((entry.file_name().to_str()?.to_ascii_uppercase(), entry.path())))
        .collect()
}

/// Joins the `/`-separated `relative` path onto `folder`, matching each part
/// without regard to case. Returns `None` if a part does not exist.
///
/// Daggerfall's files are named in upper case, but copies on case-sensitive
/// file systems are often lower case.
fn find_path(folder: &Path, relative: &str) -> Option<PathBuf> {
    let mut path = folder.to_path_buf();
    for part in relative.split('/').filter(|part| !part.is_empty()) {
        let exact = path.join(part);
        path = match exact.exists() {
            true => exact,
            false => std::fs::read_dir(&path)
                .ok()?
                .flatten()
                .find(|entry| entry.file_name().to_str().is_some_and(|name| name.eq_ignore_ascii_case(part)))?
                .path(),
        };
    }
    Some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_path_ignores_case() {
        let folder = std::env::temp_dir().join(format!("ddm-find-path-{}", std::process::id()));
        let arena2 = folder.join("dagger").join("arena2");
        std::fs::create_dir_all(&arena2).unwrap();
        std::fs::write(arena2.join("arch3d.bsa"), b"").unwrap();

        let found = find_path(&folder, "DAGGER/ARENA2/ARCH3D.BSA");
        let found_is_file = found.as_ref().is_some_and(|path| path.is_file());
        let missing = find_path(&folder, "DAGGER/ARENA2/BLOCKS.BSA");
        let indexed = index_files(&arena2);
        std::fs::remove_dir_all(&folder).unwrap();

        // On case-insensitive file systems the typed case is kept, so compare without case.
        let found = found.expect("ARCH3D.BSA should be found");
        assert!(found_is_file);
        assert!(found.to_string_lossy().eq_ignore_ascii_case(&arena2.join("arch3d.bsa").to_string_lossy()));
        assert_eq!(missing, None);
        assert_eq!(indexed.get("ARCH3D.BSA"), Some(&arena2.join("arch3d.bsa")));
    }
}
