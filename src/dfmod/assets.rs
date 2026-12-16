//! A mod's images and models, read from its objects: textures decoded to
//! RGBA images, and prefabs (a model's objects, each with a mesh and
//! materials) put together into one model in the prefab's own space.
//!
//! Unity keeps a texture's rows from the bottom up; the images here are top
//! down, as PNG files are. Meshes are Unity's own: metres, left-handed, Y
//! up, front faces wound as Unity draws them, as the editor's imported
//! models keep them (see [`crate::custom_models`]).

use glam::{Mat4, Quat, Vec2, Vec3, Vec4};

use super::bundle::BundleFile;
use super::serialized::{
    SerializedFile, Value, MATERIAL, MESH, MESH_FILTER, MESH_RENDERER, MONO_BEHAVIOUR, TEXTURE_2D, TRANSFORM,
};
use crate::arena2::{RgbaImage, TextureKey};
use crate::custom_models::SubmeshFile;

/// Unity's texture formats read here.
const ALPHA8: i64 = 1;
const RGB24: i64 = 3;
const RGBA32: i64 = 4;
const ARGB32: i64 = 5;
const RGB565: i64 = 7;
const RGBA4444: i64 = 13;
const BGRA32: i64 = 14;
const DXT1: i64 = 10;
const DXT5: i64 = 12;

/// A texture's name and image.
pub struct Texture {
    pub name: String,
    pub image: RgbaImage,
}

/// Reads the texture object `value` of `file`, with `resources` the bundle's
/// other files (where its image may be kept).
pub fn texture(
    file: &SerializedFile,
    value: &Value,
    resources: &[super::bundle::BundleFile],
) -> Result<Texture, String> {
    let name = value.get("m_Name").and_then(Value::as_str).unwrap_or_default().to_string();
    let (width, height) = (value.int("m_Width").max(0) as usize, value.int("m_Height").max(0) as usize);
    let format = value.int("m_TextureFormat");
    let inline = value.get("image data").and_then(Value::as_bytes).unwrap_or(0..0);
    let bytes: &[u8] = match inline.is_empty() {
        false => &file.data[inline],
        true => {
            let stream = value.get("m_StreamData").ok_or_else(|| format!("{name} has no image"))?;
            let path = stream.get("path").and_then(Value::as_str).unwrap_or_default();
            let resource_name = path.rsplit('/').next().unwrap_or(path);
            let resource = resources
                .iter()
                .find(|resource| resource.name == resource_name)
                .ok_or_else(|| format!("{name}'s image is in {resource_name}, which is missing"))?;
            let offset = stream.int("offset").max(0) as usize;
            let size = stream.int("size").max(0) as usize;
            resource.data.get(offset..offset + size).ok_or_else(|| format!("{name}'s image is cut short"))?
        }
    };
    let pixels = decode(bytes, width, height, format)
        .ok_or_else(|| format!("{name} is stored in a texture format ({format}) this editor cannot read"))?;
    // Rows from the top, as images are kept here.
    let row = width * 4;
    let mut flipped = Vec::with_capacity(pixels.len());
    for line in pixels.chunks_exact(row.max(1)).rev() {
        flipped.extend_from_slice(line);
    }
    Ok(Texture { name, image: RgbaImage { width: width as u32, height: height as u32, pixels: flipped } })
}

/// The bytes a `m_StreamData` field `stream` points to in the bundle's
/// resource files `resources`, if it points to any.
fn streamed<'resources>(
    stream: Option<&Value>,
    resources: &'resources [BundleFile],
) -> Option<&'resources [u8]> {
    let stream = stream?;
    let path = stream.get("path").and_then(Value::as_str)?;
    let resource_name = path.rsplit('/').next().unwrap_or(path);
    let resource = resources.iter().find(|resource| resource.name == resource_name)?;
    let offset = stream.int("offset").max(0) as usize;
    let size = stream.int("size").max(0) as usize;
    resource.data.get(offset..offset + size).filter(|bytes| !bytes.is_empty())
}

/// The RGBA pixels (rows from the bottom) of an image of `format`, if it can be read.
fn decode(bytes: &[u8], width: usize, height: usize, format: i64) -> Option<Vec<u8>> {
    let count = width * height;
    let mut out = Vec::with_capacity(count * 4);
    let pixel_bytes = |size: usize| (bytes.len() >= count * size).then_some(());
    match format {
        ALPHA8 => {
            pixel_bytes(1)?;
            out.extend(bytes[..count].iter().flat_map(|&alpha| [255, 255, 255, alpha]));
        }
        RGB24 => {
            pixel_bytes(3)?;
            out.extend(bytes[..count * 3].as_chunks::<3>().0.iter().flat_map(|p| [p[0], p[1], p[2], 255]));
        }
        RGBA32 => {
            pixel_bytes(4)?;
            out.extend_from_slice(&bytes[..count * 4]);
        }
        ARGB32 => {
            pixel_bytes(4)?;
            out.extend(bytes[..count * 4].as_chunks::<4>().0.iter().flat_map(|p| [p[1], p[2], p[3], p[0]]));
        }
        BGRA32 => {
            pixel_bytes(4)?;
            out.extend(bytes[..count * 4].as_chunks::<4>().0.iter().flat_map(|p| [p[2], p[1], p[0], p[3]]));
        }
        RGB565 => {
            pixel_bytes(2)?;
            out.extend(bytes[..count * 2].as_chunks::<2>().0.iter().flat_map(|p| {
                let [r, g, b] = rgb565(u16::from_le_bytes([p[0], p[1]]));
                [r, g, b, 255]
            }));
        }
        RGBA4444 => {
            pixel_bytes(2)?;
            out.extend(bytes[..count * 2].as_chunks::<2>().0.iter().flat_map(|p| {
                let value = u16::from_le_bytes([p[0], p[1]]);
                let nibble = |shift: u16| ((value >> shift) & 15) as u8 * 17;
                [nibble(12), nibble(8), nibble(4), nibble(0)]
            }));
        }
        DXT1 | DXT5 => return decode_dxt(bytes, width, height, format == DXT5),
        _ => return None,
    }
    Some(out)
}

/// An RGB565 colour as eight bits a channel.
fn rgb565(value: u16) -> [u8; 3] {
    let r = ((value >> 11) & 31) as u32;
    let g = ((value >> 5) & 63) as u32;
    let b = (value & 31) as u32;
    [(r * 255 / 31) as u8, (g * 255 / 63) as u8, (b * 255 / 31) as u8]
}

/// Decodes DXT1 (BC1), or DXT5 (BC3) with `alpha`, blocks of 4 × 4 pixels.
fn decode_dxt(bytes: &[u8], width: usize, height: usize, alpha: bool) -> Option<Vec<u8>> {
    let block_size = if alpha { 16 } else { 8 };
    let (blocks_x, blocks_y) = (width.div_ceil(4), height.div_ceil(4));
    if bytes.len() < blocks_x * blocks_y * block_size {
        return None;
    }
    let mut out = vec![0u8; width * height * 4];
    for block_y in 0..blocks_y {
        for block_x in 0..blocks_x {
            let block = &bytes[(block_y * blocks_x + block_x) * block_size..][..block_size];
            let (alphas, colours) = match alpha {
                true => (Some(&block[..8]), &block[8..]),
                false => (None, block),
            };
            let c0 = u16::from_le_bytes([colours[0], colours[1]]);
            let c1 = u16::from_le_bytes([colours[2], colours[3]]);
            let (a, b) = (rgb565(c0).map(u32::from), rgb565(c1).map(u32::from));
            let mix = |wa: u32, wb: u32, total: u32| -> [u8; 3] {
                [0, 1, 2].map(|channel| ((a[channel] * wa + b[channel] * wb) / total) as u8)
            };
            let palette: [[u8; 4]; 4] = match c0 > c1 || alpha {
                true => {
                    let [r2, g2, b2] = mix(2, 1, 3);
                    let [r3, g3, b3] = mix(1, 2, 3);
                    [
                        [a[0] as u8, a[1] as u8, a[2] as u8, 255],
                        [b[0] as u8, b[1] as u8, b[2] as u8, 255],
                        [r2, g2, b2, 255],
                        [r3, g3, b3, 255],
                    ]
                }
                false => {
                    let [r2, g2, b2] = mix(1, 1, 2);
                    [
                        [a[0] as u8, a[1] as u8, a[2] as u8, 255],
                        [b[0] as u8, b[1] as u8, b[2] as u8, 255],
                        [r2, g2, b2, 255],
                        [0, 0, 0, 0],
                    ]
                }
            };
            let indices = u32::from_le_bytes([colours[4], colours[5], colours[6], colours[7]]);
            let alpha_values = alphas.map(|alphas| {
                let (a0, a1) = (u32::from(alphas[0]), u32::from(alphas[1]));
                let values: [u32; 8] = std::array::from_fn(|index| {
                    let step = index as u32;
                    match (index, a0 > a1) {
                        (0, _) => a0,
                        (1, _) => a1,
                        (_, true) => (a0 * (8 - step) + a1 * (step - 1)) / 7,
                        (2..=5, false) => (a0 * (6 - step) + a1 * (step - 1)) / 5,
                        (6, false) => 0,
                        (_, false) => 255,
                    }
                });
                let bits = alphas[2..8].iter().rev().fold(0u64, |bits, &byte| (bits << 8) | u64::from(byte));
                (values, bits)
            });
            for pixel in 0..16 {
                let (x, y) = (block_x * 4 + pixel % 4, block_y * 4 + pixel / 4);
                if x >= width || y >= height {
                    continue;
                }
                let mut colour = palette[((indices >> (pixel * 2)) & 3) as usize];
                if let Some((values, bits)) = alpha_values {
                    colour[3] = values[((bits >> (pixel * 3)) & 7) as usize] as u8;
                }
                out[(y * width + x) * 4..][..4].copy_from_slice(&colour);
            }
        }
    }
    Some(out)
}

/// A model read from a prefab: its parts, each with what it is drawn with.
pub struct PrefabModel {
    pub submeshes: Vec<SubmeshFile>,
    /// Each part's material.
    pub materials: Vec<PartMaterial>,
}

/// What a part of a prefab is drawn with.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PartMaterial {
    /// Its material's texture object, if it has one.
    pub texture: Option<i64>,
    /// Its material's colour.
    pub colour: [f32; 4],
    /// The image of a texture archive a script of the prefab gives the part
    /// when the game places it (as some mods texture their models with
    /// Daggerfall's images, or images of their own named after an archive).
    pub archive_image: Option<TextureKey>,
}

/// Reads the prefab whose root game object is `root` (a path id of `file`):
/// every mesh of its objects, placed by their transforms below the root
/// (the game puts the root where the model goes, keeping only its scale).
pub fn prefab_model(
    file: &SerializedFile,
    resources: &[BundleFile],
    root: i64,
) -> Result<PrefabModel, String> {
    let mut model = PrefabModel { submeshes: Vec::new(), materials: Vec::new() };
    let root_object = file.read_id(root)?;
    let transform = component_of(file, &root_object, TRANSFORM).ok_or("the prefab has no transform")?;
    let transform_value = file.read_id(transform)?;
    let scale = transform_value.vec3("m_LocalScale");
    let scale = if scale == Vec3::ZERO { Vec3::ONE } else { scale };
    add_object(file, resources, &root_object, Mat4::from_scale(scale), &mut model, 0)?;
    for child in transform_value.get("m_Children").map(Value::as_array).unwrap_or_default() {
        if let Some(child) = (child.int("m_FileID") == 0).then(|| child.int("m_PathID")) {
            add_transform(file, resources, child, Mat4::from_scale(scale), &mut model, 1)?;
        }
    }
    if model.submeshes.is_empty() {
        return Err("the prefab has no mesh".to_string());
    }
    Ok(model)
}

/// The path id of the component of class `class_id` of `game_object`, if it has one.
fn component_of(file: &SerializedFile, game_object: &Value, class_id: i32) -> Option<i64> {
    game_object.get("m_Component")?.as_array().iter().find_map(|entry| {
        let id = entry.pointer("component")?;
        (file.object(id)?.class_id == class_id).then_some(id)
    })
}

/// Adds the object of the transform `transform` and its children, placed by `parent`.
fn add_transform(
    file: &SerializedFile,
    resources: &[BundleFile],
    transform: i64,
    parent: Mat4,
    model: &mut PrefabModel,
    depth: usize,
) -> Result<(), String> {
    if depth > 64 {
        return Err("the prefab's objects nest too deep".to_string());
    }
    let value = file.read_id(transform)?;
    let rotation = value.get("m_LocalRotation").map_or(Quat::IDENTITY, |rotation| {
        Quat::from_xyzw(rotation.float("x"), rotation.float("y"), rotation.float("z"), rotation.float("w"))
    });
    let matrix = parent
        * Mat4::from_scale_rotation_translation(
            value.vec3("m_LocalScale"),
            rotation.normalize(),
            value.vec3("m_LocalPosition"),
        );
    if let Some(game_object) = value.pointer("m_GameObject") {
        let object = file.read_id(game_object)?;
        add_object(file, resources, &object, matrix, model, depth)?;
    }
    for child in value.get("m_Children").map(Value::as_array).unwrap_or_default() {
        if let Some(child) = (child.int("m_FileID") == 0).then(|| child.int("m_PathID")) {
            add_transform(file, resources, child, matrix, model, depth + 1)?;
        }
    }
    Ok(())
}

/// Adds the mesh of `game_object` (if it has one), placed by `matrix`.
fn add_object(
    file: &SerializedFile,
    resources: &[BundleFile],
    game_object: &Value,
    matrix: Mat4,
    model: &mut PrefabModel,
    _depth: usize,
) -> Result<(), String> {
    let active = game_object.get("m_IsActive").and_then(Value::as_i64).unwrap_or(1) != 0;
    let (Some(filter), Some(renderer), true) = (
        component_of(file, game_object, MESH_FILTER),
        component_of(file, game_object, MESH_RENDERER),
        active,
    ) else {
        return Ok(());
    };
    let Some(mesh_id) = file.read_id(filter)?.pointer("m_Mesh") else { return Ok(()) };
    let renderer = file.read_id(renderer)?;
    let materials: Vec<Option<i64>> = renderer
        .get("m_Materials")
        .map(Value::as_array)
        .unwrap_or_default()
        .iter()
        .map(|pointer| (pointer.int("m_FileID") == 0).then(|| pointer.int("m_PathID")).filter(|&id| id != 0))
        .collect();
    let mesh_object = file.object(mesh_id).ok_or("a mesh of the prefab is missing")?;
    if mesh_object.class_id != MESH {
        return Ok(());
    }
    let archive_images = script_archive_images(file, game_object);
    let parts = mesh(file, resources, &file.read(mesh_object)?, matrix)?;
    for (index, part) in parts.into_iter().enumerate() {
        let material = materials.get(index).or(materials.last()).copied().flatten();
        let (texture, colour) =
            material.map_or((None, [0.8, 0.8, 0.8, 1.0]), |material| material_of(file, material));
        let archive_image = archive_images.iter().find(|(part, _)| *part == index).map(|&(_, key)| key);
        model.materials.push(PartMaterial { texture, colour, archive_image });
        model.submeshes.push(part);
    }
    Ok(())
}

/// The images of texture archives a script of `game_object` gives its parts
/// in the game: a `Materials` list of `Index`, `Archive` and `Record`, by part.
fn script_archive_images(file: &SerializedFile, game_object: &Value) -> Vec<(usize, TextureKey)> {
    let mut images = Vec::new();
    for entry in game_object.get("m_Component").map(Value::as_array).unwrap_or_default() {
        let Some(id) = entry.pointer("component") else { continue };
        if file.object(id).is_none_or(|object| object.class_id != MONO_BEHAVIOUR) {
            continue;
        }
        let Ok(script) = file.read_id(id) else { continue };
        for material in script.get("Materials").map(Value::as_array).unwrap_or_default() {
            let (Some(index), Some(archive), Some(record)) = (
                material.get("Index").and_then(Value::as_i64),
                material.get("Archive").and_then(Value::as_i64),
                material.get("Record").and_then(Value::as_i64),
            ) else {
                continue;
            };
            if let (Ok(index), Ok(archive), Ok(record)) =
                (usize::try_from(index), u16::try_from(archive), u8::try_from(record))
            {
                images.push((index, TextureKey::new(archive, record)));
            }
        }
    }
    images
}

/// The texture (path id) and colour of the material `material`.
fn material_of(file: &SerializedFile, material: i64) -> (Option<i64>, [f32; 4]) {
    let Some(value) = file
        .object(material)
        .filter(|object| object.class_id == MATERIAL)
        .and_then(|object| file.read(object).ok())
    else {
        return (None, [0.8, 0.8, 0.8, 1.0]);
    };
    let properties = value.get("m_SavedProperties");
    let texture = properties
        .and_then(|properties| properties.get("m_TexEnvs"))
        .map(Value::as_array)
        .unwrap_or_default()
        .iter()
        .find(|entry| matches!(entry.get("first").and_then(Value::as_str), Some("_MainTex" | "_BaseMap")))
        .and_then(|entry| entry.get("second")?.pointer("m_Texture"))
        .filter(|&id| file.object(id).is_some_and(|object| object.class_id == TEXTURE_2D));
    let colour = properties
        .and_then(|properties| properties.get("m_Colors"))
        .map(Value::as_array)
        .unwrap_or_default()
        .iter()
        .find(|entry| matches!(entry.get("first").and_then(Value::as_str), Some("_Color" | "_BaseColor")))
        .and_then(|entry| entry.get("second"))
        .map_or([1.0; 4], |colour| {
            [colour.float("r"), colour.float("g"), colour.float("b"), colour.float("a")]
        });
    (texture, colour)
}

/// Vertex formats of Unity 2019's meshes, by number, with their sizes in bytes.
fn format_size(format: i64) -> usize {
    match format {
        0 | 10 | 11 => 4,
        1 | 4 | 5 | 8 | 9 => 2,
        _ => 1,
    }
}

/// Reads one component of a vertex attribute of `format` at `bytes`.
fn read_component(bytes: &[u8], format: i64) -> f32 {
    match format {
        0 => f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
        1 => half_to_f32(u16::from_le_bytes([bytes[0], bytes[1]])),
        2 => f32::from(bytes[0]) / 255.0,
        3 => (f32::from(bytes[0] as i8) / 127.0).max(-1.0),
        4 => f32::from(u16::from_le_bytes([bytes[0], bytes[1]])) / 65535.0,
        5 => (f32::from(i16::from_le_bytes([bytes[0], bytes[1]])) / 32767.0).max(-1.0),
        _ => 0.0,
    }
}

/// A 16-bit float as an `f32`.
fn half_to_f32(half: u16) -> f32 {
    let sign = if half & 0x8000 != 0 { -1.0 } else { 1.0 };
    let exponent = i32::from((half >> 10) & 31);
    let mantissa = f32::from(half & 1023);
    sign * match exponent {
        0 => mantissa * 2f32.powi(-24),
        31 => f32::INFINITY,
        _ => (1.0 + mantissa / 1024.0) * 2f32.powi(exponent - 15),
    }
}

/// The parts of the mesh `value`, one per sub-mesh, placed by `matrix`.
fn mesh(
    file: &SerializedFile,
    resources: &[BundleFile],
    value: &Value,
    matrix: Mat4,
) -> Result<Vec<SubmeshFile>, String> {
    let name = value.get("m_Name").and_then(Value::as_str).unwrap_or("a mesh");
    if value.int("m_MeshCompression") != 0 {
        return Err(format!("{name} is compressed, which this editor cannot read"));
    }
    let vertex_data = value.get("m_VertexData").ok_or_else(|| format!("{name} has no vertices"))?;
    let count = vertex_data.int("m_VertexCount").max(0) as usize;
    let inline = vertex_data.get("m_DataSize").and_then(Value::as_bytes).map(|range| &file.data[range]);
    let data = match inline.filter(|data| !data.is_empty()) {
        Some(data) => data,
        // Kept in the bundle's resource file instead.
        None => streamed(value.get("m_StreamData"), resources)
            .ok_or_else(|| format!("{name}'s vertices are missing"))?,
    };
    let channels: Vec<(usize, usize, i64, usize)> = vertex_data
        .get("m_Channels")
        .map(Value::as_array)
        .unwrap_or_default()
        .iter()
        .map(|channel| {
            (
                channel.int("stream").max(0) as usize,
                channel.int("offset").max(0) as usize,
                channel.int("format"),
                (channel.int("dimension") & 15).max(0) as usize,
            )
        })
        .collect();
    // Each stream holds its channels for every vertex, streams one after another (aligned to 16 bytes).
    let streams = channels.iter().map(|channel| channel.0 + 1).max().unwrap_or(0);
    let mut stream_starts = Vec::with_capacity(streams);
    let mut stream_strides = Vec::with_capacity(streams);
    let mut offset = 0;
    for stream in 0..streams {
        let stride: usize = channels
            .iter()
            .filter(|channel| channel.0 == stream && channel.3 > 0)
            .map(|channel| channel.3 * format_size(channel.2))
            .sum();
        stream_starts.push(offset);
        stream_strides.push(stride);
        offset = (offset + count * stride).div_ceil(16) * 16;
    }
    let attribute = |channel: usize, vertex: usize| -> Option<Vec4> {
        let &(stream, offset, format, dimension) = channels.get(channel)?;
        if dimension == 0 {
            return None;
        }
        let at = stream_starts[stream] + vertex * stream_strides[stream] + offset;
        let size = format_size(format);
        let mut values = [0.0f32; 4];
        for (component, value) in values.iter_mut().enumerate().take(dimension.min(4)) {
            *value = read_component(data.get(at + component * size..at + (component + 1) * size)?, format);
        }
        Some(Vec4::from_array(values))
    };
    let normal_matrix = matrix.inverse().transpose();
    let positions: Vec<Vec3> = (0..count)
        .map(|vertex| {
            attribute(0, vertex).map_or(Vec3::ZERO, |value| matrix.transform_point3(value.truncate()))
        })
        .collect();
    let normals: Vec<Vec3> = (0..count)
        .map(|vertex| {
            attribute(1, vertex).map_or(Vec3::Y, |value| {
                normal_matrix.transform_vector3(value.truncate()).normalize_or_zero()
            })
        })
        .collect();
    let uvs: Vec<Vec2> = (0..count)
        .map(|vertex| attribute(4, vertex).map_or(Vec2::ZERO, |value| value.truncate().truncate()))
        .collect();

    let index_bytes = value
        .get("m_IndexBuffer")
        .and_then(Value::as_bytes)
        .map(|range| &file.data[range])
        .unwrap_or_default();
    let wide = value.int("m_IndexFormat") == 1;
    let index_at = |position: usize| -> Option<u32> {
        match wide {
            true => index_bytes
                .get(position * 4..position * 4 + 4)
                .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])),
            false => index_bytes
                .get(position * 2..position * 2 + 2)
                .map(|b| u32::from(u16::from_le_bytes([b[0], b[1]]))),
        }
    };
    // A transform that mirrors the mesh turns its faces round.
    let mirrored = matrix.determinant() < 0.0;
    let mut parts = Vec::new();
    for submesh in value.get("m_SubMeshes").map(Value::as_array).unwrap_or_default() {
        if submesh.int("topology") != 0 {
            continue; // Only triangles are drawn.
        }
        let first = submesh.int("firstByte").max(0) as usize / if wide { 4 } else { 2 };
        let index_count = submesh.int("indexCount").max(0) as usize;
        let base = submesh.int("baseVertex");
        let mut part = SubmeshFile::default();
        let mut remap = std::collections::HashMap::new();
        for triangle in 0..index_count / 3 {
            let mut corners = [0u32; 3];
            for (corner, slot) in corners.iter_mut().enumerate() {
                let index = index_at(first + triangle * 3 + corner)
                    .ok_or_else(|| format!("{name}'s triangles are cut short"))?;
                let vertex = (i64::from(index) + base).max(0) as usize;
                if vertex >= count {
                    return Err(format!("{name} names a vertex it does not have"));
                }
                *slot = *remap.entry(vertex).or_insert_with(|| {
                    let new = (part.positions.len() / 3) as u32;
                    part.positions.extend(positions[vertex].to_array());
                    part.normals.extend(normals[vertex].to_array());
                    part.uvs.extend(uvs[vertex].to_array());
                    new
                });
            }
            if mirrored {
                corners.swap(1, 2);
            }
            part.indices.extend(corners);
        }
        if !part.indices.is_empty() {
            parts.push(part);
        }
    }
    Ok(parts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dxt1_blocks_decode_to_their_two_colours() {
        // Red and blue, every pixel the first (index 0) but the last (index 1).
        let mut block = Vec::new();
        block.extend_from_slice(&0xF800u16.to_le_bytes());
        block.extend_from_slice(&0x001Fu16.to_le_bytes());
        block.extend_from_slice(&(1u32 << 30).to_le_bytes());
        let pixels = decode_dxt(&block, 4, 4, false).unwrap();
        assert_eq!(&pixels[..4], &[255, 0, 0, 255]);
        assert_eq!(&pixels[60..64], &[0, 0, 255, 255]);
    }

    #[test]
    fn halves_read_as_floats() {
        assert_eq!(half_to_f32(0x3C00), 1.0);
        assert_eq!(half_to_f32(0xC000), -2.0);
        assert_eq!(half_to_f32(0), 0.0);
    }
}
