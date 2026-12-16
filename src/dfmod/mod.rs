//! Reading Daggerfall Unity mods (`.dfmod` files) to bring what they hold
//! into a project: their dungeon and outdoor blocks, locations (dungeons and
//! settlements), replaced buildings, models and images.
//!
//! A `.dfmod` is a Unity asset bundle ([`bundle`]) holding one serialized
//! file of objects ([`serialized`]): text assets (the mod's world data JSON,
//! see [`world_data`]), textures, meshes, materials and the objects of
//! prefabs (its models, see [`assets`]). The bundle's own object lists every
//! asset by the path it had in the mod's Unity project, for example
//! `assets/game/mods/x/worlddata/arenablank.rmb.json`; Daggerfall Unity finds
//! them by their file names, as [`ModArchive::read`] sorts them here.
//!
//! [`import`] turns what the user chose into project items, with the models
//! its blocks use from other mods ([`borrowed`]).

pub mod assets;
pub mod borrowed;
pub mod bundle;
pub mod import;
pub mod serialized;
pub mod world_data;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serialized::{SerializedFile, Value, ASSET_BUNDLE, TEXTURE_2D, TEXT_ASSET};

use crate::arena2::TextureKey;

/// A mod's file, read: its objects and the resources they keep outside them.
pub struct ModArchive {
    pub path: PathBuf,
    /// The mod's title, from its manifest, or its file's name.
    pub title: String,
    pub file: SerializedFile,
    /// The bundle's other files (texture images and sounds).
    pub resources: Vec<bundle::BundleFile>,
    /// Every asset the mod lists: its path in the mod's project, and its object.
    pub assets: Vec<(String, i64)>,
}

/// A block (a dungeon cell or an outdoor cell) a mod defines.
#[derive(Debug, Clone)]
pub struct ModBlock {
    /// The name the game knows it by, for example `ARENABLANK.RMB`.
    pub name: String,
    /// Its text asset.
    pub asset: i64,
}

/// A building of one of Daggerfall's outdoor blocks a mod replaces.
#[derive(Debug, Clone)]
pub struct ModBuilding {
    /// The block, for example `TVRNAL01.RMB`.
    pub block: String,
    /// The building's place in the block.
    pub record: usize,
    pub asset: i64,
}

/// A location a mod adds or replaces.
#[derive(Debug, Clone)]
pub struct ModLocationFile {
    /// Its file's name, without `.json`.
    pub file_name: String,
    pub location: world_data::ModLocation,
}

/// A model a mod has: a prefab named after a model id.
#[derive(Debug, Clone)]
pub struct ModModel {
    pub id: u32,
    /// Its prefab's root object.
    pub root: i64,
    /// Where it was in the mod's project.
    pub path: String,
}

/// An image a mod has for an image of a texture archive (named
/// `<archive>_<record>-<frame>`): a flat, or a model's texture.
#[derive(Debug, Clone)]
pub struct ModImage {
    pub texture: TextureKey,
    /// Its texture object.
    pub asset: i64,
    /// How much the game scales it as a flat (from the mod's XML beside it), across and up.
    pub scale: glam::Vec2,
}

/// What a mod holds that a project can use.
#[derive(Debug, Default)]
pub struct ModContents {
    pub dungeon_cells: Vec<ModBlock>,
    pub outdoor_cells: Vec<ModBlock>,
    pub buildings: Vec<ModBuilding>,
    pub locations: Vec<ModLocationFile>,
    pub models: Vec<ModModel>,
    pub images: Vec<ModImage>,
    /// Each model's materials chosen by the game at run time (by model id):
    /// the texture of each of its parts, by archive, record and frame.
    pub runtime_materials: BTreeMap<u32, Vec<(u16, u8)>>,
    /// The mod's files that could not be read, and why.
    pub problems: Vec<String>,
}

impl ModArchive {
    /// Opens the mod at `path`.
    pub fn open(path: &Path) -> Result<Self, String> {
        let bytes =
            std::fs::read(path).map_err(|error| format!("Could not read '{}': {error}", path.display()))?;
        let mut files =
            bundle::read_bundle(&bytes).map_err(|error| format!("'{}': {error}", path.display()))?;
        let main = files
            .iter()
            .position(|file| !file.name.contains('.'))
            .ok_or_else(|| format!("'{}' holds no objects", path.display()))?;
        let file = SerializedFile::parse(files.remove(main).data)
            .map_err(|error| format!("'{}': {error}", path.display()))?;
        let bundle_object = file
            .objects
            .iter()
            .find(|object| object.class_id == ASSET_BUNDLE)
            .ok_or_else(|| format!("'{}' has no list of its assets", path.display()))?;
        let listing = file.read(bundle_object).map_err(|error| format!("'{}': {error}", path.display()))?;
        let assets = listing
            .get("m_Container")
            .map(Value::as_array)
            .unwrap_or_default()
            .iter()
            .filter_map(|entry| {
                let asset_path = entry.get("first")?.as_str()?.to_string();
                let id = entry.get("second")?.pointer("asset")?;
                Some((asset_path, id))
            })
            .collect();
        let mut archive = Self {
            path: path.to_path_buf(),
            title: path.file_stem().map_or_else(String::new, |stem| stem.to_string_lossy().into_owned()),
            file,
            resources: files,
            assets,
        };
        // The manifest names the mod.
        if let Some(title) = archive
            .assets
            .iter()
            .find(|(asset, _)| asset.ends_with(".dfmod.json"))
            .and_then(|(_, id)| archive.text(*id).ok())
            .and_then(|text| world_data::parse_json(&text).ok())
            .and_then(|manifest| {
                manifest.get("ModTitle").and_then(serde_json::Value::as_str).map(str::to_string)
            })
            .filter(|title| !title.trim().is_empty())
        {
            archive.title = title.trim().to_string();
        }
        Ok(archive)
    }

    /// The text of the text asset `id`.
    pub fn text(&self, id: i64) -> Result<String, String> {
        let object = self.file.object(id).ok_or("the asset is missing")?;
        if object.class_id != TEXT_ASSET {
            return Err("the asset is not a text".to_string());
        }
        let value = self.file.read(object)?;
        Ok(value.get("m_Script").map(|script| self.file.text(script)).unwrap_or_default())
    }

    /// The name of the text asset `id` (its file's name without its last extension).
    fn name(&self, id: i64) -> Option<String> {
        let value = self.file.read_id(id).ok()?;
        value.get("m_Name")?.as_str().map(str::to_string)
    }

    /// The texture `id`, decoded.
    pub fn texture(&self, id: i64) -> Result<assets::Texture, String> {
        let value = self.file.read_id(id)?;
        assets::texture(&self.file, &value, &self.resources)
    }

    /// Sorts what the mod holds (see [`ModContents`]).
    pub fn read(&self) -> ModContents {
        let mut contents = ModContents::default();
        // Images' scales, from the XML files beside them.
        let mut scales: BTreeMap<String, glam::Vec2> = BTreeMap::new();
        for (asset, id) in &self.assets {
            let file_name = asset.rsplit('/').next().unwrap_or(asset);
            if let Some(stem) = file_name.strip_suffix(".xml") {
                if let Ok(text) = self.text(*id) {
                    let number = |tag: &str| -> Option<f32> {
                        let start = text.find(&format!("<{tag}>"))? + tag.len() + 2;
                        let end = text[start..].find('<')? + start;
                        text[start..end].trim().parse().ok()
                    };
                    let scale =
                        glam::Vec2::new(number("scaleX").unwrap_or(1.0), number("scaleY").unwrap_or(1.0));
                    scales.insert(stem.to_string(), scale);
                }
            }
        }
        for (asset, id) in &self.assets {
            let lower = asset.to_ascii_lowercase();
            let file_name = lower.rsplit('/').next().unwrap_or(&lower).to_string();
            let Some(object) = self.file.object(*id) else { continue };
            match object.class_id {
                TEXT_ASSET => self.sort_text(&lower, &file_name, *id, &mut contents),
                TEXTURE_2D => {
                    let stem = file_name.split('.').next().unwrap_or_default();
                    if let Some(texture) = image_key(stem) {
                        if !contents.images.iter().any(|image| image.texture == texture) {
                            let scale = scales.get(stem).copied().unwrap_or(glam::Vec2::ONE);
                            contents.images.push(ModImage { texture, asset: *id, scale });
                        }
                    }
                }
                _ if file_name.ends_with(".prefab") => {
                    let stem = file_name.trim_end_matches(".prefab");
                    if let Ok(model_id) = stem.parse::<u32>() {
                        if !contents.models.iter().any(|model| model.id == model_id) {
                            contents.models.push(ModModel { id: model_id, root: *id, path: asset.clone() });
                        }
                    }
                }
                _ => {}
            }
        }
        contents.dungeon_cells.sort_by(|a, b| a.name.cmp(&b.name));
        contents.outdoor_cells.sort_by(|a, b| a.name.cmp(&b.name));
        contents.buildings.sort_by(|a, b| (&a.block, a.record).cmp(&(&b.block, b.record)));
        contents.locations.sort_by(|a, b| {
            (a.location.region_index, &a.location.name).cmp(&(b.location.region_index, &b.location.name))
        });
        contents.models.sort_by_key(|model| model.id);
        contents.images.sort_by_key(|image| image.texture);
        contents
    }

    /// Sorts the text asset `id` at `lower` (its path, lower case).
    fn sort_text(&self, lower: &str, file_name: &str, id: i64, contents: &mut ModContents) {
        let Some(stem) = file_name.strip_suffix(".json") else { return };
        // Its own name keeps the case it was written in.
        let name = || self.name(id).unwrap_or_else(|| stem.to_string());
        if stem.ends_with(".rdb") {
            contents.dungeon_cells.push(ModBlock { name: name().to_ascii_uppercase(), asset: id });
        } else if stem.ends_with(".rmb") {
            contents.outdoor_cells.push(ModBlock { name: name().to_ascii_uppercase(), asset: id });
        } else if let Some((block, record)) = building_file(stem) {
            contents.buildings.push(ModBuilding { block, record, asset: id });
        } else if stem.starts_with("location-") || stem.starts_with("locationnew-") {
            let file_name = name();
            let read = self
                .text(id)
                .and_then(|text| world_data::parse_json(&text))
                .and_then(|json| world_data::location(&file_name, &json));
            match read {
                Ok(location) => contents.locations.push(ModLocationFile { file_name, location }),
                Err(error) => contents.problems.push(format!("{file_name}: {error}")),
            }
        } else if lower.contains("customruntimematerials/") {
            if let (Ok(model_id), Ok(json)) =
                (stem.parse::<u32>(), self.text(id).and_then(|text| world_data::parse_json(&text)))
            {
                // The temperate climate's (or else the first) materials, in summer.
                let climate = json
                    .get("temperate")
                    .or_else(|| json.as_object().and_then(|climates| climates.values().next()));
                let materials = climate
                    .and_then(|climate| climate.get("defaultMaterials"))
                    .and_then(serde_json::Value::as_array)
                    .map(|materials| {
                        materials
                            .iter()
                            .map(|material| {
                                let number = |field: &str| {
                                    material.get(field).and_then(serde_json::Value::as_i64).unwrap_or(0)
                                };
                                (number("archive") as u16, number("record") as u8)
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                contents.runtime_materials.insert(model_id, materials);
            }
        }
    }
}

/// The block and building of a building replacement's file name (without
/// `.json`), for example `tvrnal01.rmb-123-building2`.
fn building_file(stem: &str) -> Option<(String, usize)> {
    let (block, rest) = stem.split_once(".rmb-")?;
    let (_, record) = rest.split_once("-building")?;
    // A variant may follow the record's number.
    let digits: String = record.chars().take_while(char::is_ascii_digit).collect();
    Some((format!("{}.RMB", block.to_ascii_uppercase()), digits.parse().ok()?))
}

/// The texture image a file name names: `<archive>_<record>-0` (only the first frame is used).
fn image_key(stem: &str) -> Option<TextureKey> {
    let (archive, rest) = stem.split_once('_')?;
    let (record, frame) = rest.split_once('-')?;
    if frame != "0" {
        return None;
    }
    Some(TextureKey::new(archive.parse().ok()?, record.parse().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names_say_what_they_hold() {
        assert_eq!(building_file("alchal01.rmb-1221-building17"), Some(("ALCHAL01.RMB".to_string(), 17)));
        assert_eq!(building_file("alchal01.rmb.json"), None);
        assert_eq!(image_key("1200_10-0"), Some(TextureKey::new(1200, 10)));
        assert_eq!(image_key("1200_10-1"), None);
        assert_eq!(image_key("roadson"), None);
    }
}
