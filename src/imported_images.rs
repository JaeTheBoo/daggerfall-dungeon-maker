//! Images imported from Daggerfall Unity mods for texture archives
//! Daggerfall does not have, such as the flats of the "RMB resource pack"
//! (archive 1200 and up), which other mods' cells place. Daggerfall Unity
//! finds a mod's image for an archive's record by its name,
//! `<archive>_<record>-<frame>`; here each is kept in the application's data
//! as a PNG, with the scale the mod gives it as a flat, and shown through
//! [`Arena2Library`] like Daggerfall's own images: as flats, and on models
//! whose faces use those archives.
//!
//! The game only shows them while the mod they came from is installed: an
//! exported mod does not carry them.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use glam::Vec2;
use serde::{Deserialize, Serialize};

use crate::arena2::{Arena2Library, RgbaImage, TextureKey, WORLD_SCALE};

/// The file listing the images and their scales.
const INDEX_FILE: &str = "images.json";

/// One imported image, as listed in the folder's index.
#[derive(Serialize, Deserialize)]
struct ImageEntry {
    archive: u16,
    record: u8,
    /// How much the game scales it as a flat, across and up.
    scale: [f32; 2],
    /// The mod it came from.
    #[serde(default)]
    source: String,
}

/// An imported image.
#[derive(Clone)]
pub struct ImportedImage {
    pub image: RgbaImage,
    pub scale: Vec2,
    /// The mod it came from.
    pub source: String,
}

impl ImportedImage {
    /// Its size as a flat, in world units: a native unit a pixel, scaled.
    pub fn billboard_size(&self) -> Vec2 {
        Vec2::new(self.image.width as f32, self.image.height as f32) * self.scale * WORLD_SCALE
    }
}

/// The imported images, kept in a folder of the application's data.
#[derive(Default)]
pub struct ImportedImages {
    folder: Option<PathBuf>,
    images: BTreeMap<TextureKey, ImportedImage>,
}

impl ImportedImages {
    /// Opens the images kept in `folder`, with what could not be read.
    pub fn open(folder: PathBuf) -> (Self, Vec<String>) {
        let mut images = BTreeMap::new();
        let mut problems = Vec::new();
        let index: Vec<ImageEntry> = std::fs::read_to_string(folder.join(INDEX_FILE))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        for entry in index {
            let key = TextureKey::new(entry.archive, entry.record);
            match crate::custom_models::read_image(&folder.join(file_name(key))) {
                Ok(image) => {
                    images.insert(
                        key,
                        ImportedImage { image, scale: Vec2::from_array(entry.scale), source: entry.source },
                    );
                }
                Err(error) => problems.push(format!("The imported image {key}: {error}")),
            }
        }
        (Self { folder: Some(folder), images }, problems)
    }

    /// Every imported image, by its texture.
    pub fn images(&self) -> &BTreeMap<TextureKey, ImportedImage> {
        &self.images
    }

    /// Keeps `image` for `key` (in place of any kept for it before).
    pub fn add(&mut self, key: TextureKey, image: ImportedImage) -> Result<(), String> {
        let folder = self.folder.clone().ok_or("This system has no folder to keep imported images in")?;
        std::fs::create_dir_all(&folder)
            .map_err(|error| format!("Could not create '{}': {error}", folder.display()))?;
        crate::custom_models::save_image(&folder.join(file_name(key)), &image.image)?;
        self.images.insert(key, image);
        self.save_index(&folder)
    }

    fn save_index(&self, folder: &Path) -> Result<(), String> {
        let index: Vec<ImageEntry> = self
            .images
            .iter()
            .map(|(key, image)| ImageEntry {
                archive: key.archive,
                record: key.record,
                scale: image.scale.to_array(),
                source: image.source.clone(),
            })
            .collect();
        let path = folder.join(INDEX_FILE);
        let text = serde_json::to_string_pretty(&index).map_err(|error| error.to_string())?;
        std::fs::write(&path, text).map_err(|error| format!("Could not save '{}': {error}", path.display()))
    }

    /// Shows every imported image through `library`.
    pub fn register(&self, library: &mut Arena2Library) {
        for (&key, image) in &self.images {
            library.add_extra_image(key, image.image.clone(), image.billboard_size());
        }
    }
}

/// Name of the image file of `key`.
fn file_name(key: TextureKey) -> String {
    format!("{}_{}.png", key.archive, key.record)
}
