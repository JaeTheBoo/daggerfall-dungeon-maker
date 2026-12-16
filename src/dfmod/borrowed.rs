//! Models a mod's blocks use that neither the mod nor Daggerfall has: models
//! of other mods it counts on being installed beside it. "Dungeons of
//! Daggerfall", for one, builds its ruins on the hills and cliffs of "RMB
//! Resource Pack" (models 52106, 52339 and others) without carrying them;
//! without them its towers stand in the air.
//!
//! They are brought in only from mods the user imported before
//! ([`imported_mods`]). [`find_models`] looks for them in those, and in the
//! other mods of the mod's folder (where Daggerfall Unity keeps its mods) to
//! say which mod has the rest; [`super::import`] brings in those chosen.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use super::ModArchive;
use crate::custom_models::CustomModel;

/// A model a mod's blocks use, found in another mod.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BorrowedModel {
    pub id: u32,
    /// The mod that has it.
    pub mod_path: PathBuf,
    /// That mod's title.
    pub mod_title: String,
}

/// What [`find_models`] found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BorrowedModels {
    /// The models found in mods imported before, by id: these can come in.
    pub found: Vec<BorrowedModel>,
    /// The models found only in mods not imported, by id: these stay out.
    pub not_imported: Vec<BorrowedModel>,
    /// The ids no mod has.
    pub missing: Vec<u32>,
    /// The mods that could not be read, and why.
    pub problems: Vec<String>,
}

/// The mods (`.dfmod` files) the user imported models of before, oldest
/// first: those of `models` that came in with an import of their own mod.
/// Models brought in for another mod's blocks do not count.
pub fn imported_mods(models: &[CustomModel]) -> Vec<PathBuf> {
    let mut mods: Vec<PathBuf> = Vec::new();
    for model in models.iter().filter(|model| model.from_mod_import) {
        let path = PathBuf::from(&model.source);
        if !mods.contains(&path) {
            mods.push(path);
        }
    }
    mods
}

/// Looks for the models `ids` of the mod `own`: first in the mods
/// `imported` before, in their order, then in the other mods of `folder`, in
/// the order of their file names. Each comes from the first that has it (a
/// prefab named after its id).
pub fn find_models(folder: &Path, own: &Path, imported: &[PathBuf], ids: &BTreeSet<u32>) -> BorrowedModels {
    let mut result = BorrowedModels::default();
    let mut wanted = ids.clone();
    let imported: Vec<PathBuf> = imported.iter().filter(|path| !same_file(path, own)).cloned().collect();
    let mut others: Vec<PathBuf> = std::fs::read_dir(folder)
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| {
                    path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("dfmod"))
                })
                .filter(|path| !same_file(path, own) && !imported.iter().any(|known| same_file(path, known)))
                .collect()
        })
        .unwrap_or_default();
    others.sort();
    for (paths, were_imported) in [(imported, true), (others, false)] {
        for path in paths {
            if wanted.is_empty() {
                break;
            }
            let archive = match ModArchive::open(&path) {
                Ok(archive) => archive,
                Err(error) => {
                    result.problems.push(error);
                    continue;
                }
            };
            for id in model_ids(&archive) {
                if wanted.remove(&id) {
                    let model =
                        BorrowedModel { id, mod_path: path.clone(), mod_title: archive.title.clone() };
                    match were_imported {
                        true => result.found.push(model),
                        false => result.not_imported.push(model),
                    }
                }
            }
        }
    }
    result.found.sort_by_key(|model| model.id);
    result.not_imported.sort_by_key(|model| model.id);
    result.missing = wanted.into_iter().collect();
    result
}

/// The ids of the models (prefabs named after a model id) `archive` has.
pub fn model_ids(archive: &ModArchive) -> BTreeSet<u32> {
    archive
        .assets
        .iter()
        .filter_map(|(asset, _)| {
            let lower = asset.to_ascii_lowercase();
            let file_name = lower.rsplit('/').next()?;
            file_name.strip_suffix(".prefab")?.parse().ok()
        })
        .collect()
}

/// Whether `first` and `second` are the same file.
fn same_file(first: &Path, second: &Path) -> bool {
    match (first.canonicalize(), second.canonicalize()) {
        (Ok(first), Ok(second)) => first == second,
        _ => first == second,
    }
}
