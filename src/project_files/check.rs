//! Whether what a file of exported project files holds can be used safely.
//!
//! Such a file may come from anyone, so everything the editor goes on to use
//! as a size, an index, a place or a name is checked here first. Text is
//! cleaned (a name may hold anything its sender typed); anything else that no
//! export writes makes the whole file refused, rather than guessed at.

use glam::{IVec3, Vec3};

use super::{ImageItem, ModelItem};
use crate::arena2::{RgbaImage, RmbData, RmbFlatRecord, RmbModelRecord, RmbObjects, REGION_NAMES};
use crate::custom_models::{
    is_custom_model, SubmeshFile, FIRST_CUSTOM_MODEL_ID, MAX_CUSTOM_TEXTURE_ARCHIVES,
};
use crate::land::LandShape;
use crate::project::{
    DungeonReference, ProjectDungeon, ProjectEntry, ProjectOutdoorCell, ProjectRoom, ProjectSettlement,
    MAX_SETTLEMENT_SIDE, OUTDOOR_BLOCK_PREFIX,
};
use crate::scene::{SceneObject, SceneObjectKind};

/// The most items, models and images together.
pub(super) const MAX_ITEMS: usize = 20_000;
/// The longest a name may be, in characters; longer ones are cut.
const MAX_NAME_LENGTH: usize = 120;
/// The largest number an object, prefab or object list within a cell can have.
const MAX_NUMBER: u32 = 1 << 30;
const MAX_OBJECTS: usize = 50_000;
/// How far from a cell's corner anything in it can be, in world units, and in native units.
const MAX_DISTANCE: f32 = 100_000.0;
const MAX_NATIVE_DISTANCE: i32 = 4_000_000;
/// The largest turn, in degrees, and in native units.
const MAX_TURN: f32 = 1_000_000.0;
const MAX_NATIVE_TURN: i32 = 1_000_000;
/// The scales an object can have (wider than the editor gives).
const SCALES: std::ops::RangeInclusive<f32> = 0.001..=1000.0;
/// How far from the first a dungeon's cells can be, each way.
const MAX_DUNGEON_SIDE: i32 = 127;
const MAX_DUNGEON_CELLS: usize = 4096;
/// The most buildings in a settlement's list, and an outdoor cell.
const MAX_LISTED_BUILDINGS: usize = 10_000;
const MAX_CELL_BUILDINGS: usize = 255;
/// How far from a settlement's corner its land can be shaped, in corners.
const MAX_LAND_CORNER: i32 = 1024;
/// The most parts of a model: its images are the records of one texture archive.
const MAX_PARTS: usize = 256;
/// The largest an image can be, in pixels a side (what graphics cards take).
const MAX_IMAGE_SIDE: u32 = 8192;
/// The most memory reading an image may take, in bytes.
const MAX_IMAGE_MEMORY: u64 = 400 << 20;
/// Daggerfall's own texture archives are below this.
const FIRST_MOD_ARCHIVE: u16 = 512;
/// The archives from here up show the user's imported models.
const FIRST_RESERVED_ARCHIVE: u16 = 0xF000;

/// `text` as a name to show (see [`clean_text`]), not longer than names are.
fn clean_name(text: &str) -> String {
    clean_text(text, MAX_NAME_LENGTH)
}

/// `text` as something to show: one line, without characters that do not show
/// or that turn the text around them round, and at most `longest` characters of it.
pub(super) fn clean_text(text: &str, longest: usize) -> String {
    let hidden = |character: char| {
        character.is_control()
            || matches!(character, '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{206F}'
                | '\u{FEFF}' | '\u{FFF9}'..='\u{FFFB}')
    };
    let shown: String = text
        .chars()
        .map(|character| if character.is_whitespace() { ' ' } else { character })
        .filter(|&character| !hidden(character))
        .collect();
    shown.trim().chars().take(longest).collect::<String>().trim_end().to_string()
}

/// `text` as the name of `what`, which cannot go without one.
pub(super) fn item_name(text: &str, what: &str) -> String {
    let name = clean_name(text);
    match name.is_empty() {
        true => format!("Unnamed {what}"),
        false => name,
    }
}

/// Whether `name` is written as the names of Daggerfall's blocks with `extension` are, in 8.3 form.
fn is_block_name(name: &str, extension: &str) -> bool {
    name.strip_suffix(extension).and_then(|stem| stem.strip_suffix('.')).is_some_and(|stem| {
        (1..=8).contains(&stem.len())
            && stem
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'&' | b'$'))
    })
}

fn within(point: Vec3, limit: f32) -> bool {
    // Not a number is not within anything.
    point.to_array().iter().all(|value| value.abs() <= limit)
}

fn native_within(point: IVec3, limit: i32) -> bool {
    point.to_array().iter().all(|value| (-limit..=limit).contains(value))
}

fn scale_is_usable(scale: Option<Vec3>) -> bool {
    scale.is_none_or(|scale| scale.to_array().iter().all(|value| SCALES.contains(value)))
}

/// Whether `id` can be a model's: one of the game's (or a mod's), or an imported one.
fn is_model_id(id: u32) -> bool {
    !is_custom_model(id) || id - FIRST_CUSTOM_MODEL_ID < MAX_CUSTOM_TEXTURE_ARCHIVES
}

/// Checks and cleans `entry`, read from a file. The error says what is wrong with it.
pub(super) fn check_entry(entry: &mut ProjectEntry) -> Result<(), String> {
    let (what, checked) = match entry {
        ProjectEntry::Room(room) => ("cell", check_room(room)),
        ProjectEntry::Dungeon(dungeon) => ("dungeon", check_dungeon(dungeon)),
        ProjectEntry::Settlement(settlement) => ("settlement", check_settlement(settlement)),
        ProjectEntry::OutdoorCell(cell) => ("outdoor cell", check_outdoor_cell(cell)),
        ProjectEntry::Folder(_) => return Err("it holds a folder, which no export does".to_string()),
    };
    let name = item_name(entry.name(), what);
    checked.map_err(|error| format!("the {what} {name}: {error}"))?;
    *entry.name_mut() = name;
    Ok(())
}

fn check_room(room: &mut ProjectRoom) -> Result<(), String> {
    room.based_on = room.based_on.take().filter(|name| is_block_name(name, "RDB"));
    if room.objects.len() > MAX_OBJECTS {
        return Err(format!("it has {} objects", room.objects.len()));
    }
    let ids: std::collections::HashSet<_> = room.objects.iter().map(|object| object.id).collect();
    for (index, object) in room.objects.iter_mut().enumerate() {
        check_object(object).map_err(|error| format!("object {}: {error}", index + 1))?;
        object.next = object.next.filter(|next| ids.contains(next));
    }
    Ok(())
}

fn check_object(object: &mut SceneObject) -> Result<(), String> {
    object.name = item_name(&object.name, "object");
    if !within(object.position, MAX_DISTANCE) {
        return Err("it is nowhere near its cell".to_string());
    }
    if !within(object.rotation_degrees, MAX_TURN) || !scale_is_usable(object.scale) {
        return Err("its turn or scale cannot be used".to_string());
    }
    let numbers = [
        Some(object.id),
        object.prefab.as_ref().map(|prefab| prefab.instance),
        object.folder.as_ref().map(|folder| folder.id),
    ];
    if numbers.into_iter().flatten().any(|number| number > MAX_NUMBER) {
        return Err("its number, prefab or object list cannot be used".to_string());
    }
    if let Some(prefab) = &mut object.prefab {
        prefab.name = item_name(&prefab.name, "prefab");
    }
    if let Some(folder) = &mut object.folder {
        folder.name = item_name(&folder.name, "list");
    }
    match object.kind {
        SceneObjectKind::Model { model_id, .. } if !is_model_id(model_id) => {
            Err(format!("{model_id} is not a model's number"))
        }
        SceneObjectKind::Light { radius, .. } if !(0.0..=MAX_DISTANCE).contains(&radius) => {
            Err("its light cannot be used".to_string())
        }
        _ => Ok(()),
    }
}

fn check_dungeon(dungeon: &mut ProjectDungeon) -> Result<(), String> {
    if !REGION_NAMES.contains(&dungeon.region_name.as_str()) {
        dungeon.region_name = String::new();
    }
    dungeon.based_on = dungeon.based_on.take().map(|name| clean_name(&name)).filter(|name| !name.is_empty());
    if dungeon.rooms.len() > MAX_DUNGEON_CELLS {
        return Err(format!("it has {} cells", dungeon.rooms.len()));
    }
    for placed in &mut dungeon.rooms {
        let side = -MAX_DUNGEON_SIDE..=MAX_DUNGEON_SIDE;
        if !side.contains(&placed.grid_x) || !side.contains(&placed.grid_z) {
            return Err("one of its cells is far outside it".to_string());
        }
        match placed.room {
            // The name only stands in for that of the cell.
            Some(_) => placed.block_name = item_name(&placed.block_name, "cell"),
            None if is_block_name(&placed.block_name, "RDB") => {}
            None => return Err(format!("{} is not a cell's name", item_name(&placed.block_name, "cell"))),
        }
    }
    let location = &mut dungeon.location;
    // A file never says which files to open: one could name any on this computer, or on another.
    location.custom_music_file = String::new();
    location.skybox_file = String::new();
    check_pixel(location.map_pixel)?;
    for reference in [&mut location.entrance, &mut location.replaces].into_iter().flatten() {
        check_reference(reference)?;
    }
    Ok(())
}

fn check_settlement(settlement: &mut ProjectSettlement) -> Result<(), String> {
    let sides = 1..=MAX_SETTLEMENT_SIDE;
    if !sides.contains(&settlement.width)
        || !sides.contains(&settlement.height)
        || settlement.cells.len() != settlement.width * settlement.height
    {
        return Err("its size is not that of a settlement".to_string());
    }
    for square in settlement.cells.iter().filter(|square| square.cell.is_none() && !square.is_empty()) {
        let is_own = square.block_name.starts_with(OUTDOOR_BLOCK_PREFIX);
        if is_own || !is_block_name(&square.block_name, "RMB") {
            return Err(format!("{} is not a cell's name", item_name(&square.block_name, "cell")));
        }
    }
    if settlement.buildings.len() > MAX_LISTED_BUILDINGS {
        return Err(format!("it lists {} buildings", settlement.buildings.len()));
    }
    let location = &mut settlement.location;
    check_pixel(location.map_pixel)?;
    for reference in
        [&mut settlement.based_on, &mut location.replaces, &mut location.dungeon].into_iter().flatten()
    {
        check_reference(reference)?;
    }
    check_land(&settlement.land)
}

fn check_outdoor_cell(cell: &mut ProjectOutdoorCell) -> Result<(), String> {
    cell.based_on = cell.based_on.take().filter(|name| is_block_name(name, "RMB"));
    check_rmb(&mut cell.data)?;
    check_land(&cell.land)
}

fn check_rmb(data: &mut RmbData) -> Result<(), String> {
    if data.buildings.len() > MAX_CELL_BUILDINGS {
        return Err(format!("it has {} buildings", data.buildings.len()));
    }
    check_models(&data.models)?;
    check_flats(&data.flats)?;
    if data.scenery.iter().any(|record| !(-1..=255).contains(record)) {
        return Err("one of its trees cannot be used".to_string());
    }
    for (index, building) in data.buildings.iter_mut().enumerate() {
        let place = IVec3::new(building.x, 0, building.z);
        building.other_name = clean_name(&building.other_name);
        let checked = match native_within(place, MAX_NATIVE_DISTANCE)
            && (-MAX_NATIVE_TURN..=MAX_NATIVE_TURN).contains(&building.rotation)
        {
            true => check_side(&mut building.exterior).and_then(|()| check_side(&mut building.interior)),
            false => Err("it is nowhere near its cell".to_string()),
        };
        checked.map_err(|error| format!("building {}: {error}", index + 1))?;
    }
    Ok(())
}

/// Checks one side (outside or inside) of a building.
fn check_side(side: &mut RmbObjects) -> Result<(), String> {
    check_models(&side.models)?;
    check_flats(&side.flats)?;
    check_flats(&side.people)?;
    if side.doors.len() > MAX_OBJECTS
        || side.spawn_points.len() > MAX_OBJECTS
        || side
            .doors
            .iter()
            .any(|door| !native_within(door.position, MAX_NATIVE_DISTANCE) || door.record_offset > MAX_NUMBER)
        || side.spawn_points.iter().any(|&point| !native_within(point, MAX_NATIVE_DISTANCE))
    {
        return Err("one of its doors or enemy points cannot be used".to_string());
    }
    for note in &mut side.notes {
        note.name = note.name.take().map(|name| item_name(&name, "object"));
        if let Some(prefab) = &mut note.prefab {
            prefab.name = item_name(&prefab.name, "prefab");
        }
        if let Some(folder) = &mut note.folder {
            folder.name = item_name(&folder.name, "list");
        }
        let numbers = [
            note.prefab.as_ref().map(|prefab| prefab.instance),
            note.folder.as_ref().map(|folder| folder.id),
        ];
        if numbers.into_iter().flatten().any(|number| number > MAX_NUMBER) {
            return Err("one of its prefabs or object lists cannot be used".to_string());
        }
    }
    Ok(())
}

fn check_models(models: &[RmbModelRecord]) -> Result<(), String> {
    let usable = |model: &RmbModelRecord| {
        native_within(model.position, MAX_NATIVE_DISTANCE)
            && native_within(model.rotation, MAX_NATIVE_TURN)
            && scale_is_usable(model.scale)
            && is_model_id(model.model_id)
    };
    match models.len() <= MAX_OBJECTS && models.iter().all(usable) {
        true => Ok(()),
        false => Err("one of its models cannot be used".to_string()),
    }
}

fn check_flats(flats: &[RmbFlatRecord]) -> Result<(), String> {
    let usable = |flat: &RmbFlatRecord| {
        native_within(flat.position, MAX_NATIVE_DISTANCE) && flat.record_offset <= MAX_NUMBER
    };
    match flats.len() <= MAX_OBJECTS && flats.iter().all(usable) {
        true => Ok(()),
        false => Err("one of its flats or people cannot be used".to_string()),
    }
}

fn check_pixel(pixel: Option<crate::arena2::MapPixel>) -> Result<(), String> {
    match pixel {
        Some(pixel) if !pixel.is_on_map() => Err(format!("{pixel} is off the world map")),
        _ => Ok(()),
    }
}

fn check_reference(reference: &mut DungeonReference) -> Result<(), String> {
    if reference.region_index >= REGION_NAMES.len() {
        return Err("it names a region there is not".to_string());
    }
    reference.name = clean_name(&reference.name);
    Ok(())
}

fn check_land(land: &LandShape) -> Result<(), String> {
    let side = -MAX_LAND_CORNER..=MAX_LAND_CORNER;
    match land.corners().all(|((column, row), _)| side.contains(&column) && side.contains(&row)) {
        true => Ok(()),
        false => Err("its land reaches far outside it".to_string()),
    }
}

/// Checks and cleans `model`, read from a file: its parts' geometry, and that their images can be read.
pub(super) fn check_model(model: &mut ModelItem) -> Result<(), String> {
    model.name = item_name(&model.name, "model");
    let error = |error: &str| format!("the custom model {}: {error}", model.name);
    if !is_custom_model(model.id) || !is_model_id(model.id) {
        return Err(error("its number is not a custom model's"));
    }
    if model.parts.is_empty() || model.parts.len() > MAX_PARTS {
        return Err(error("it has no parts, or too many"));
    }
    for part in &model.parts {
        check_geometry(&part.geometry).map_err(|wrong| error(&wrong))?;
        decode_image(&part.image).map_err(|wrong| error(&wrong))?;
    }
    if model.parts.iter().all(|part| part.geometry.indices.is_empty()) {
        return Err(error("it has no triangles"));
    }
    for part in &mut model.parts {
        part.geometry.material = clean_name(&part.geometry.material);
    }
    Ok(())
}

fn check_geometry(part: &SubmeshFile) -> Result<(), String> {
    let count = part.positions.len() / 3;
    if part.positions.len() != count * 3 || part.normals.len() != count * 3 || part.uvs.len() != count * 2 {
        return Err("its vertices are incomplete".to_string());
    }
    if !part.indices.len().is_multiple_of(3) || part.indices.iter().any(|&vertex| vertex as usize >= count) {
        return Err("one of its triangles uses a vertex it does not have".to_string());
    }
    let usable = |values: &[f32]| values.iter().all(|value| value.abs() <= MAX_DISTANCE);
    if !usable(&part.positions) || !usable(&part.normals) || !usable(&part.uvs) {
        return Err("one of its vertices cannot be used".to_string());
    }
    Ok(())
}

/// Checks and cleans `image`, read from a file.
pub(super) fn check_image(image: &mut ImageItem) -> Result<(), String> {
    image.source = item_name(&image.source, "mod");
    let error = |error: &str| format!("the image {}.{}: {error}", image.archive, image.record);
    // It must not take the place of one of Daggerfall's, or of an imported model's.
    if !(FIRST_MOD_ARCHIVE..FIRST_RESERVED_ARCHIVE).contains(&image.archive) {
        return Err(error("its archive is not a mod's"));
    }
    if !image.scale.iter().all(|value| SCALES.contains(value)) {
        return Err(error("its scale cannot be used"));
    }
    decode_image(&image.png).map(|_| ()).map_err(|wrong| error(&wrong))
}

/// The image `png` holds. Only PNG is read, whatever else it may be, and no
/// larger than an image can be.
pub(super) fn decode_image(png: &[u8]) -> Result<RgbaImage, String> {
    let mut reader = image::ImageReader::with_format(std::io::Cursor::new(png), image::ImageFormat::Png);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_IMAGE_SIDE);
    limits.max_image_height = Some(MAX_IMAGE_SIDE);
    limits.max_alloc = Some(MAX_IMAGE_MEMORY);
    reader.limits(limits);
    let image = reader.decode().map_err(|error| format!("its image cannot be read ({error})"))?.to_rgba8();
    Ok(RgbaImage { width: image.width(), height: image.height(), pixels: image.into_raw() })
}

/// `image` as a PNG file: its pixels, and nothing else the file it came from held.
pub(super) fn encode_image(image: &RgbaImage) -> Result<Vec<u8>, String> {
    let mut png = std::io::Cursor::new(Vec::new());
    image::write_buffer_with_format(
        &mut png,
        &image.pixels,
        image.width,
        image.height,
        image::ColorType::Rgba8,
        image::ImageFormat::Png,
    )
    .map_err(|error| format!("an image could not be packed ({error})"))?;
    Ok(png.into_inner())
}
