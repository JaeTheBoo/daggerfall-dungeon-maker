//! Combining models placed in a cell, or inside a building, into one custom model.
//!
//! **Combine Objects**, in the cell editor and the inside editor, makes the
//! selected models (a placed prefab, or any several objects) one model of the user's own, kept with the
//! imported ones (see [`crate::custom_models`]). Its geometry is theirs as
//! they stand: each one's place, turn and size is worked into it, around a
//! *base* near the middle of the bottom of the box around them all. Placed
//! with that base where [`CombinedModel::base`] says, it looks as they did.
//!
//! A custom model carries its own images, so the textures the models are drawn
//! with when they are combined are copied into it; it no longer takes the
//! textures of each dungeon or climate it is in (see [`crate::dungeon_textures`]
//! and [`crate::exterior::ClimateTextures`]).
//!
//! Some objects cannot be part of it and stay as they are: flats, markers and
//! lights, which are not models, and models the game does something with, which
//! would stop working as part of another ([`can_combine`] in a dungeon cell,
//! [`can_combine_inside`] inside a building).

use std::collections::HashMap;

use glam::Vec3;

use crate::arena2::{Arena2Library, DoorKind, RgbaImage, TextureKey};
use crate::custom_models::{colour_image, CustomModelLibrary, SubmeshFile, DEFAULT_COLOUR};
use crate::custom_names::CustomNames;
use crate::scene::{Scene, SceneObject, SceneObjectKind};

/// What a combined model is noted as coming from, in place of the file an
/// imported one came from; what it was made of follows.
pub const COMBINED_SOURCE: &str = "Combined in the editor";

/// The base of a combined model is at a multiple of this (world units): the
/// finest step of the editor's grid lock. Models on the grid then stay on it
/// when the combined one is moved, and the cell's file, which counts in whole
/// 1/40 m, holds its place exactly.
const BASE_STEP: f32 = 0.4;

/// The most images a model can have: its parts are numbered in a byte.
const MAX_PARTS: usize = 256;

/// Several models made into one.
pub struct CombinedModel {
    /// Where to place it for it to stand as they did, in the coordinates they are in.
    pub base: Vec3,
    /// Its parts, one for each texture, and the image of each.
    pub submeshes: Vec<SubmeshFile>,
    pub images: Vec<RgbaImage>,
}

/// Whether object `index` of `scene` can be part of a combined model: a model
/// that only stands there. Doors that open, the dungeon's exit, and models
/// with an action or triggered by another's are found by the game one by one.
pub fn can_combine(
    scene: &Scene,
    index: usize,
    model_tags: &HashMap<u32, String>,
    library: &mut Arena2Library,
) -> bool {
    let Some(object) = scene.objects.get(index) else { return false };
    let SceneObjectKind::Model { model_id, .. } = object.kind else { return false };
    !object.has_action()
        && object.next.is_none()
        && scene.objects_triggering(object.id).is_empty()
        && !crate::doors::is_action_door(object, model_tags)
        && library.model(model_id).is_some_and(|mesh| mesh.door_kind() != Some(DoorKind::DungeonExit))
}

/// Whether model `model_id` inside a building can be part of a combined model.
/// The game finds the ways out by the door textures of Daggerfall's models,
/// and shelves, containers and ladders by their own models, so those cannot.
/// (Inside doors are not among an inside's models.)
pub fn can_combine_inside(model_id: u32, library: &mut Arena2Library) -> bool {
    // What a shelf holds depends on the building's type, not whether it is one.
    crate::buildings::furniture_use(model_id, 0).is_none()
        && library.model(model_id).is_some_and(|mesh| mesh.door_kind().is_none())
}

/// Makes the models `objects` one. `drawn_with` gives the texture an object is
/// drawn with in place of one of its model's own: its dungeon's or climate's.
/// Objects that are not models, or whose model is missing, are skipped.
pub fn combine(
    objects: &[&SceneObject],
    drawn_with: impl Fn(&SceneObject, TextureKey) -> TextureKey,
    custom_models: &CustomModelLibrary,
    library: &mut Arena2Library,
) -> Result<CombinedModel, String> {
    let mut parts = Parts::default();
    for object in objects {
        let SceneObjectKind::Model { model_id, .. } = object.kind else { continue };
        let Some(mesh) = library.model(model_id) else { continue };
        let matrix = object.model_matrix();
        let (rotation, scale) = (object.rotation(), object.scale_or_one());
        for (index, submesh) in mesh.submeshes.iter().enumerate().filter(|(_, part)| !part.indices.is_empty())
        {
            // Texture coordinates are measured on the model's own texture, whatever is drawn in its place.
            let own_image = library.texture_image(submesh.texture);
            let size = own_image.as_ref().map_or(glam::Vec2::ONE, |image| {
                glam::Vec2::new(image.width.max(1) as f32, image.height.max(1) as f32)
            });
            let drawn = drawn_with(object, submesh.texture);
            let swapped = (drawn != submesh.texture).then(|| library.texture_image(drawn)).flatten();
            let (drawn, image) = match swapped {
                Some(image) => (drawn, Some(image)),
                None => (submesh.texture, own_image),
            };
            // A part of a custom model keeps its material's name, and whether that has a texture.
            let of_custom = custom_models.get(model_id).and_then(|model| model.parts.get(index));
            let place = parts.place_of(drawn, || match (of_custom, image) {
                (Some(part), Some(image)) => (part.material.clone(), part.textured, image),
                (None, Some(image)) => (drawn.to_string(), true, image),
                (_, None) => (drawn.to_string(), false, colour_image(DEFAULT_COLOUR)),
            });
            let (part, points) = (&mut parts.submeshes[place], &mut parts.points[place]);
            let first = points.len() as u32;
            for vertex in &submesh.vertices {
                points.push(matrix.transform_point3(vertex.position));
                // A normal turns with the model, and leans against its stretching.
                part.normals.extend((rotation * (vertex.normal / scale)).normalize_or_zero().to_array());
                let uv = vertex.uv_texels / size;
                // Saved going up the image, as Unity has them.
                part.uvs.extend([uv.x, 1.0 - uv.y]);
            }
            part.indices.extend(submesh.indices.iter().map(|&vertex| vertex + first));
        }
    }
    let Parts { mut submeshes, points, images, .. } = parts;
    if submeshes.is_empty() {
        return Err("they have no triangles".to_string());
    }
    if submeshes.len() > MAX_PARTS {
        return Err(format!(
            "together they use {} textures, and a model can have {MAX_PARTS}",
            submeshes.len()
        ));
    }

    let (low, high) = points
        .iter()
        .flatten()
        .fold((Vec3::MAX, Vec3::MIN), |(low, high), &point| (low.min(point), high.max(point)));
    let bottom = Vec3::new((low.x + high.x) * 0.5, low.y, (low.z + high.z) * 0.5);
    let base = (bottom / BASE_STEP).round() * BASE_STEP;
    for (part, points) in submeshes.iter_mut().zip(&points) {
        part.positions = points.iter().flat_map(|&point| (point - base).to_array()).collect();
    }
    Ok(CombinedModel { base, submeshes, images })
}

/// The parts of a combined model as they are gathered, one for each texture.
#[derive(Default)]
struct Parts {
    places: HashMap<TextureKey, usize>,
    /// Their positions are left empty until the base is known…
    submeshes: Vec<SubmeshFile>,
    /// …and kept here, in the cell's coordinates.
    points: Vec<Vec<Vec3>>,
    images: Vec<RgbaImage>,
}

impl Parts {
    /// Where the part drawn with `texture` is; a new one gets its material's
    /// name, whether it has a texture, and its image from `describe`.
    fn place_of(
        &mut self,
        texture: TextureKey,
        describe: impl FnOnce() -> (String, bool, RgbaImage),
    ) -> usize {
        *self.places.entry(texture).or_insert_with(|| {
            let (material, textured, image) = describe();
            self.submeshes.push(SubmeshFile { material, textured, ..SubmeshFile::default() });
            self.points.push(Vec::new());
            self.images.push(image);
            self.submeshes.len() - 1
        })
    }
}

/// A name for a new combined model: "Combined 1", "Combined 2", …, the first
/// no custom model has, as it was made or as the user renamed it.
pub fn new_name(custom_models: &CustomModelLibrary, custom_names: &CustomNames) -> String {
    let taken = |name: &str| {
        custom_models.models().iter().any(|model| {
            model.name.trim().eq_ignore_ascii_case(name)
                || custom_names.model_name(model.id).is_some_and(|known| known.eq_ignore_ascii_case(name))
        })
    };
    (1..)
        .map(|number| format!("Combined {number}"))
        .find(|name| !taken(name))
        .expect("an unused name always exists")
}
