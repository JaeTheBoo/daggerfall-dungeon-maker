//! A mod's world data: the JSON files Daggerfall Unity reads in place of (or
//! besides) Daggerfall's own blocks and locations, read back into the
//! editor's structures.
//!
//! * `<NAME>.RDB.json`: a dungeon block (a cell), read as an [`RdbBlock`].
//! * `<NAME>.RMB.json`: an outdoor block, read as an [`RmbData`].
//! * `<NAME>.RMB-<index>-building<record>.json`: a building of one of
//!   Daggerfall's outdoor blocks replaced (see [`apply_building_replacement`]).
//! * `location-<region>-<index>.json` and `locationnew-<name>-<region>.json`:
//!   a location taking the place of one of Daggerfall's, or a new one (see [`ModLocation`]).
//!
//! The files are FullSerializer's JSON, which is laxer than JSON proper:
//! [`parse_json`] reads them as it does (commas between items may be left
//! out, and comments are allowed). Enums are written by name or by number.

use glam::IVec3;
use serde_json::Value;

use crate::arena2::{
    GroundTile, LocationBuilding, RdbAction, RdbBlock, RdbFlat, RdbLight, RdbModel, RdbObject, RdbObjectKind,
    RmbBuildingRecord, RmbData, RmbDoorRecord, RmbFlatRecord, RmbModelRecord, RmbObjects, TextureKey,
    AUTOMAP_SIDE,
};

/// Parses `text` as Daggerfall Unity's JSON reader (FullSerializer) does.
pub fn parse_json(text: &str) -> Result<Value, String> {
    let text = text.trim_start_matches('\u{feff}');
    if text.trim().is_empty() {
        return Err("the mod's file for it is empty".to_string());
    }
    let mut parser = Parser { bytes: text.as_bytes(), position: 0 };
    let value = parser.value(0)?;
    parser.space()?;
    match parser.position == parser.bytes.len() {
        true => Ok(value),
        false => Err(parser.error("text after the end")),
    }
}

/// Reads lax JSON.
struct Parser<'text> {
    bytes: &'text [u8],
    position: usize,
}

impl Parser<'_> {
    fn error(&self, what: &str) -> String {
        let line =
            self.bytes[..self.position.min(self.bytes.len())].iter().filter(|&&byte| byte == b'\n').count()
                + 1;
        format!("{what} on line {line}")
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.position).copied()
    }

    /// Skips white space and comments.
    fn space(&mut self) -> Result<(), String> {
        loop {
            match (self.peek(), self.bytes.get(self.position + 1)) {
                (Some(byte), _) if byte.is_ascii_whitespace() => self.position += 1,
                (Some(b'/'), Some(b'/')) => {
                    while self.peek().is_some_and(|byte| byte != b'\n') {
                        self.position += 1;
                    }
                }
                (Some(b'/'), Some(b'*')) => {
                    let rest = &self.bytes[self.position + 2..];
                    let end = rest
                        .windows(2)
                        .position(|pair| pair == b"*/")
                        .ok_or_else(|| self.error("an unended comment"))?;
                    self.position += end + 4;
                }
                _ => return Ok(()),
            }
        }
    }

    fn value(&mut self, depth: usize) -> Result<Value, String> {
        if depth > 128 {
            return Err(self.error("values nested too deep"));
        }
        self.space()?;
        match self.peek().ok_or_else(|| self.error("a missing value"))? {
            b'{' => {
                self.position += 1;
                let mut object = serde_json::Map::new();
                loop {
                    self.space()?;
                    match self.peek() {
                        Some(b'}') => {
                            self.position += 1;
                            return Ok(Value::Object(object));
                        }
                        Some(b',') => self.position += 1,
                        Some(b'"') => {
                            let key = self.string()?;
                            self.space()?;
                            if self.peek() != Some(b':') {
                                return Err(self.error("a missing ':'"));
                            }
                            self.position += 1;
                            let value = self.value(depth + 1)?;
                            object.insert(key, value);
                        }
                        _ => return Err(self.error("a broken object")),
                    }
                }
            }
            b'[' => {
                self.position += 1;
                let mut items = Vec::new();
                loop {
                    self.space()?;
                    match self.peek() {
                        Some(b']') => {
                            self.position += 1;
                            return Ok(Value::Array(items));
                        }
                        Some(b',') => self.position += 1,
                        Some(_) => items.push(self.value(depth + 1)?),
                        None => return Err(self.error("an unended list")),
                    }
                }
            }
            b'"' => Ok(Value::String(self.string()?)),
            _ => {
                let start = self.position;
                while self.peek().is_some_and(|byte| {
                    !matches!(byte, b',' | b']' | b'}' | b':') && !byte.is_ascii_whitespace()
                }) {
                    self.position += 1;
                }
                let word = std::str::from_utf8(&self.bytes[start..self.position]).unwrap_or_default();
                match word {
                    "true" => Ok(Value::Bool(true)),
                    "false" => Ok(Value::Bool(false)),
                    "null" => Ok(Value::Null),
                    _ => {
                        if let Ok(integer) = word.parse::<i64>() {
                            return Ok(Value::from(integer));
                        }
                        word.parse::<f64>()
                            .ok()
                            .and_then(serde_json::Number::from_f64)
                            .map(Value::Number)
                            .ok_or_else(|| self.error(&format!("'{word}', which is not a value")))
                    }
                }
            }
        }
    }

    fn string(&mut self) -> Result<String, String> {
        self.position += 1;
        let mut text = Vec::new();
        loop {
            let byte = self.peek().ok_or_else(|| self.error("an unended string"))?;
            self.position += 1;
            match byte {
                b'"' => return Ok(String::from_utf8_lossy(&text).into_owned()),
                b'\\' => {
                    let escaped = self.peek().ok_or_else(|| self.error("an unended string"))?;
                    self.position += 1;
                    match escaped {
                        b'n' => text.push(b'\n'),
                        b't' => text.push(b'\t'),
                        b'r' => text.push(b'\r'),
                        b'b' => text.push(8),
                        b'f' => text.push(12),
                        b'u' => {
                            let digits = self
                                .bytes
                                .get(self.position..self.position + 4)
                                .ok_or_else(|| self.error("a broken escape"))?;
                            let code = u32::from_str_radix(std::str::from_utf8(digits).unwrap_or(""), 16)
                                .map_err(|_| self.error("a broken escape"))?;
                            self.position += 4;
                            let character = char::from_u32(code).unwrap_or('\u{fffd}');
                            text.extend_from_slice(character.to_string().as_bytes());
                        }
                        other => text.push(other),
                    }
                }
                other => text.push(other),
            }
        }
    }
}

/// The field `name` of `value` as a number (also written as a numeric string), or 0.
fn int(value: &Value, name: &str) -> i64 {
    match value.get(name) {
        Some(Value::Number(number)) => {
            number.as_i64().or_else(|| number.as_f64().map(|float| float as i64)).unwrap_or(0)
        }
        Some(Value::String(text)) => text.trim().parse().unwrap_or(0),
        Some(Value::Bool(flag)) => i64::from(*flag),
        _ => 0,
    }
}

/// The field `name` of `value` as a list (empty when missing or null).
fn list<'value>(value: &'value Value, name: &str) -> &'value [Value] {
    value.get(name).and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

/// The field `name` of `value` as a string.
fn text<'value>(value: &'value Value, name: &str) -> &'value str {
    value.get(name).and_then(Value::as_str).unwrap_or_default()
}

/// The field `name`, an enum written by name or number: its number, looking names up in `names`.
fn enum_value(value: &Value, name: &str, names: &[(&str, i64)]) -> Option<i64> {
    match value.get(name)? {
        Value::String(text) => {
            // Flags enums can be several names joined by commas; the first is enough here.
            let first = text.split(',').next().unwrap_or_default().trim();
            names
                .iter()
                .find(|(known, _)| known.eq_ignore_ascii_case(first))
                .map(|&(_, number)| number)
                .or_else(|| first.parse().ok())
        }
        Value::Number(number) => number.as_i64(),
        _ => None,
    }
}

/// Daggerfall Unity's names of the kinds of objects in a dungeon block.
const RDB_TYPES: [(&str, i64); 3] = [("Model", 1), ("Light", 2), ("Flat", 3)];

/// Reads the dungeon block `json`, called `name` (its file's name: the game
/// knows it by that, whatever the name inside says).
pub fn rdb_block(name: &str, json: &Value) -> Result<RdbBlock, String> {
    let block = json.get("RdbBlock").filter(|block| !block.is_null()).ok_or("it holds no dungeon block")?;
    let models: Vec<u32> = list(block, "ModelReferenceList")
        .iter()
        .map(|reference| int(reference, "ModelIdNum").max(0) as u32)
        .collect();
    let mut objects = Vec::new();
    for (group_index, root) in list(block, "ObjectRootList").iter().enumerate() {
        for object in list(root, "RdbObjects") {
            let resources = object.get("Resources").unwrap_or(&Value::Null);
            let kind = match enum_value(object, "Type", &RDB_TYPES) {
                Some(1) => {
                    let model = resources.get("ModelResource").unwrap_or(&Value::Null);
                    let Some(&model_id) = models.get(int(model, "ModelIndex").max(0) as usize) else {
                        continue;
                    };
                    let action = model.get("ActionResource").unwrap_or(&Value::Null);
                    let has_action = int(action, "Position") > 0 || int(action, "Flags") != 0;
                    RdbObjectKind::Model(RdbModel {
                        model_id,
                        rotation: IVec3::new(
                            int(model, "XRotation") as i32,
                            int(model, "YRotation") as i32,
                            int(model, "ZRotation") as i32,
                        ),
                        trigger_and_lock: int(model, "TriggerFlag_StartingLock") as u32,
                        sound: int(model, "SoundIndex") as u8,
                        action: has_action.then(|| RdbAction {
                            axis: int(action, "Axis") as u8,
                            duration: int(action, "Duration") as u16,
                            magnitude: int(action, "Magnitude") as u16,
                            next_offset: int(action, "NextObjectOffset") as i32,
                            action_type: int(action, "Flags") as u8,
                        }),
                    })
                }
                Some(2) => {
                    let light = resources.get("LightResource").unwrap_or(&Value::Null);
                    RdbObjectKind::Light(RdbLight {
                        radius: int(light, "Radius") as u16,
                        unknown_1: int(light, "Unknown1") as u32,
                        unknown_2: int(light, "Unknown2") as u32,
                    })
                }
                Some(3) => {
                    let flat = resources.get("FlatResource").unwrap_or(&Value::Null);
                    RdbObjectKind::Flat(RdbFlat {
                        texture: TextureKey::new(
                            int(flat, "TextureArchive") as u16,
                            int(flat, "TextureRecord") as u8,
                        ),
                        flags: int(flat, "Flags") as u16,
                        faction_or_mobile_id: int(flat, "FactionOrMobileId") as u16,
                        action: int(flat, "Action") as u8,
                        resource_offset: int(flat, "Position") as u32,
                        next_offset: int(flat, "NextObjectOffset") as i32,
                    })
                }
                _ => continue,
            };
            objects.push(RdbObject {
                offset: int(object, "Position") as i32,
                group_index,
                position: IVec3::new(
                    int(object, "XPos") as i32,
                    int(object, "YPos") as i32,
                    int(object, "ZPos") as i32,
                ),
                kind,
            });
        }
    }
    Ok(RdbBlock { name: name.to_string(), objects })
}

/// Daggerfall Unity's names of building types (`DFLocation.BuildingTypes`).
pub const BUILDING_TYPES: [(&str, i64); 29] = [
    ("Alchemist", 0),
    ("HouseForSale", 1),
    ("Armorer", 2),
    ("Bank", 3),
    ("Town4", 4),
    ("Bookseller", 5),
    ("ClothingStore", 6),
    ("FurnitureStore", 7),
    ("GemStore", 8),
    ("GeneralStore", 9),
    ("Library", 10),
    ("GuildHall", 11),
    ("PawnShop", 12),
    ("WeaponSmith", 13),
    ("Temple", 14),
    ("Tavern", 15),
    ("Palace", 16),
    ("House1", 17),
    ("House2", 18),
    ("House3", 19),
    ("House4", 20),
    ("House5", 21),
    ("House6", 22),
    ("Town23", 23),
    ("Ship", 24),
    ("Special1", 0x74),
    ("Special2", 0xdf),
    ("Special3", 0xf9),
    ("Special4", 0xfa),
];

/// The building data `value` (a `BuildingData`), with the location id it names.
pub fn building_data(value: &Value) -> (LocationBuilding, u16) {
    (
        LocationBuilding {
            name_seed: int(value, "NameSeed") as u16,
            faction_id: int(value, "FactionId") as u16,
            sector: int(value, "Sector") as i16,
            building_type: enum_value(value, "BuildingType", &BUILDING_TYPES).unwrap_or(17) as u8,
            quality: int(value, "Quality") as u8,
        },
        int(value, "LocationId") as u16,
    )
}

fn model_record(value: &Value) -> RmbModelRecord {
    let scale = ["XScale", "YScale", "ZScale"]
        .map(|axis| value.get(axis).and_then(Value::as_f64).unwrap_or(0.0) as f32);
    let scaled = scale.iter().any(|&axis| axis != 0.0 && axis != 1.0);
    RmbModelRecord {
        model_id: int(value, "ModelIdNum").max(0) as u32,
        object_type: int(value, "ObjectType") as u8,
        position: IVec3::new(int(value, "XPos") as i32, int(value, "YPos") as i32, int(value, "ZPos") as i32),
        rotation: IVec3::new(
            int(value, "XRotation") as i32,
            int(value, "YRotation") as i32,
            int(value, "ZRotation") as i32,
        ),
        scale: scaled.then(|| glam::Vec3::from_array(scale.map(|axis| if axis == 0.0 { 1.0 } else { axis }))),
    }
}

fn flat_record(value: &Value) -> RmbFlatRecord {
    RmbFlatRecord {
        record_offset: int(value, "Position") as u32,
        position: IVec3::new(int(value, "XPos") as i32, int(value, "YPos") as i32, int(value, "ZPos") as i32),
        texture: TextureKey::new(int(value, "TextureArchive") as u16, int(value, "TextureRecord") as u8),
        faction_id: int(value, "FactionID") as u16,
        flags: int(value, "Flags") as u8,
    }
}

fn objects(value: &Value) -> RmbObjects {
    RmbObjects {
        models: list(value, "Block3dObjectRecords").iter().map(model_record).collect(),
        flats: list(value, "BlockFlatObjectRecords").iter().map(flat_record).collect(),
        spawn_points: list(value, "BlockSection3Records")
            .iter()
            .map(|point| {
                IVec3::new(int(point, "XPos") as i32, int(point, "YPos") as i32, int(point, "ZPos") as i32)
            })
            .collect(),
        people: list(value, "BlockPeopleRecords").iter().map(flat_record).collect(),
        doors: list(value, "BlockDoorRecords")
            .iter()
            .map(|door| RmbDoorRecord {
                record_offset: int(door, "Position") as u32,
                position: IVec3::new(
                    int(door, "XPos") as i32,
                    int(door, "YPos") as i32,
                    int(door, "ZPos") as i32,
                ),
                rotation: int(door, "YRotation") as i16,
                open_rotation: int(door, "OpenRotation") as i16,
                model_index: int(door, "DoorModelIndex") as u8,
            })
            .collect(),
        notes: Vec::new(),
    }
}

/// A building of an outdoor block: the sub-record `record` with its data.
fn building(record: &Value, data: Option<&Value>, other_name: &str) -> RmbBuildingRecord {
    let (data, location_id) = data.map(building_data).unwrap_or_default();
    RmbBuildingRecord {
        data,
        location_id,
        other_name: other_name.to_string(),
        x: int(record, "XPos") as i32,
        z: int(record, "ZPos") as i32,
        rotation: int(record, "YRotation") as i32,
        exterior: record.get("Exterior").map(objects).unwrap_or_default(),
        interior: record.get("Interior").map(objects).unwrap_or_default(),
    }
}

/// Reads the outdoor block `json`.
pub fn rmb_data(json: &Value) -> Result<RmbData, String> {
    let block = json.get("RmbBlock").filter(|block| !block.is_null()).ok_or("it holds no outdoor block")?;
    let header = block.get("FldHeader").unwrap_or(&Value::Null);
    let data_list = list(header, "BuildingDataList");
    let other_names = list(header, "OtherNames");
    let buildings = list(block, "SubRecords")
        .iter()
        .enumerate()
        .map(|(index, record)| {
            let other_name = other_names.get(index).and_then(Value::as_str).unwrap_or_default();
            building(record, data_list.get(index), other_name)
        })
        .collect();
    let ground_data = header.get("GroundData").unwrap_or(&Value::Null);
    let tiles = list(ground_data, "GroundTiles");
    let ground = match tiles.len() == 256 {
        true => tiles
            .iter()
            .map(|tile| {
                let bits = int(tile, "TileBitfield");
                match bits {
                    // Some writers leave the bit field out: the record and the two flags then say it.
                    0 => GroundTile {
                        record: int(tile, "TextureRecord") as u8 & 0x3f,
                        rotated: tile.get("IsRotated").and_then(Value::as_bool).unwrap_or(false),
                        flipped: tile.get("IsFlipped").and_then(Value::as_bool).unwrap_or(false),
                    },
                    bits => GroundTile::from_byte(bits as u8),
                }
            })
            .collect(),
        false => RmbData::empty().ground,
    };
    let scenery_list = list(ground_data, "GroundScenery");
    let scenery = match scenery_list.len() == 256 {
        true => scenery_list
            .iter()
            .map(|tile| tile.get("TextureRecord").map_or(-1, |_| int(tile, "TextureRecord") as i32))
            .collect(),
        false => vec![-1; 256],
    };
    let automap: Vec<u8> = match header.get("AutoMapData") {
        Some(Value::Array(bytes)) if bytes.len() == AUTOMAP_SIDE * AUTOMAP_SIDE => {
            bytes.iter().map(|byte| byte.as_u64().unwrap_or(0) as u8).collect()
        }
        _ => vec![0; AUTOMAP_SIDE * AUTOMAP_SIDE],
    };
    Ok(RmbData {
        buildings,
        models: list(block, "Misc3dObjectRecords").iter().map(model_record).collect(),
        flats: list(block, "MiscFlatObjectRecords").iter().map(flat_record).collect(),
        ground,
        scenery,
        automap,
    })
}

/// Puts the building replacement `json` (a `BuildingReplacementData`) in
/// place of building `record` of `data`, as Daggerfall Unity does when it
/// reads the block: the building's whole record (where it stands, outside
/// and inside), its type, and its faction, quality, name seed and the
/// block's town map where the replacement gives them.
pub fn apply_building_replacement(data: &mut RmbData, record: usize, json: &Value) -> Result<(), String> {
    let building_count = data.buildings.len();
    let existing = data
        .buildings
        .get_mut(record)
        .ok_or_else(|| format!("it replaces building {} of a block of {building_count}", record + 1))?;
    let sub_record =
        json.get("RmbSubRecord").filter(|value| !value.is_null()).ok_or("it holds no building")?;
    let replaced = building(sub_record, None, &existing.other_name);
    existing.x = replaced.x;
    existing.z = replaced.z;
    existing.rotation = replaced.rotation;
    existing.exterior = replaced.exterior;
    existing.interior = replaced.interior;
    if let Some(building_type) = enum_value(json, "BuildingType", &BUILDING_TYPES) {
        existing.data.building_type = building_type as u8;
    }
    let faction = int(json, "FactionId");
    if faction > 0 {
        existing.data.faction_id = faction as u16;
    }
    let quality = int(json, "Quality");
    if quality > 0 {
        existing.data.quality = quality as u8;
    }
    let name_seed = int(json, "NameSeed");
    if name_seed > 0 {
        existing.data.name_seed = name_seed as u16;
    }
    if let Some(Value::Array(bytes)) = json.get("AutoMapData") {
        if bytes.len() == AUTOMAP_SIDE * AUTOMAP_SIDE {
            data.automap = bytes.iter().map(|byte| byte.as_u64().unwrap_or(0) as u8).collect();
        }
    }
    Ok(())
}

/// What a mod's location file says.
#[derive(Debug, Clone)]
pub struct ModLocation {
    pub name: String,
    /// Its region, by index (see [`crate::arena2::REGION_NAMES`]).
    pub region_index: usize,
    /// For a file taking the place of one of Daggerfall's: that location's index in its region.
    pub replaces_index: Option<usize>,
    /// Where it is on the world map.
    pub map_pixel: crate::arena2::MapPixel,
    /// Daggerfall Unity's names of its type and its dungeon's type, as the file gives them.
    pub location_type: String,
    pub dungeon_type: String,
    pub discovered: bool,
    pub port_town: bool,
    /// Its outdoor cells, row by row from the south.
    pub width: usize,
    pub height: usize,
    pub block_names: Vec<String>,
    pub buildings: Vec<LocationBuilding>,
    /// Its dungeon's cells: block name, grid column and row, whether it is the start.
    pub dungeon_blocks: Vec<(String, i32, i32, bool)>,
}

/// Reads the location `json` from the file called `file_name` (without
/// `.json`): `location-<region>-<index>` takes the place of one of
/// Daggerfall's, `locationnew-<name>-<region>` is a new one.
pub fn location(file_name: &str, json: &Value) -> Result<ModLocation, String> {
    let lower = file_name.to_ascii_lowercase();
    let numbers: Vec<&str> = lower.rsplit('-').collect();
    let (region_from_name, replaces_index) = match lower.strip_prefix("location-") {
        Some(rest) => {
            let mut parts = rest.split('-');
            (parts.next().and_then(|part| part.parse().ok()), parts.next().and_then(|part| part.parse().ok()))
        }
        None => (numbers.first().and_then(|part| part.parse().ok()), None),
    };
    let region_index = json
        .get("RegionIndex")
        .and_then(Value::as_i64)
        .map(|region| region as usize)
        .or(region_from_name)
        .or_else(|| crate::arena2::REGION_NAMES.iter().position(|name| *name == text(json, "RegionName")))
        .ok_or("it does not say its region")?;
    let table = json.get("MapTableData").unwrap_or(&Value::Null);
    let exterior = json.get("Exterior").unwrap_or(&Value::Null);
    let exterior_data = exterior.get("ExteriorData").unwrap_or(&Value::Null);
    let header =
        exterior.get("RecordElement").and_then(|record| record.get("Header")).unwrap_or(&Value::Null);
    // The map pixel: from the world position, else from the longitude and latitude.
    let (x, y) = match (int(header, "X"), int(header, "Y")) {
        (0, 0) => (int(table, "Longitude") / 128, int(table, "Latitude") / 128),
        (x, y) => (x / 32_768, y / 32_768),
    };
    let map_pixel = crate::arena2::MapPixel::new(x as i32, crate::arena2::MAP_HEIGHT - 1 - y as i32);
    let has_dungeon = json.get("HasDungeon").and_then(Value::as_bool).unwrap_or(false);
    let dungeon_blocks = match has_dungeon {
        true => list(json.get("Dungeon").unwrap_or(&Value::Null), "Blocks")
            .iter()
            .map(|block| {
                (
                    text(block, "BlockName").to_string(),
                    int(block, "X") as i32,
                    int(block, "Z") as i32,
                    block.get("IsStartingBlock").and_then(Value::as_bool).unwrap_or(false),
                )
            })
            .collect(),
        false => Vec::new(),
    };
    let name = match text(json, "Name") {
        "" => text(header, "LocationName").to_string(),
        name => name.to_string(),
    };
    Ok(ModLocation {
        name,
        region_index,
        replaces_index,
        map_pixel,
        location_type: enum_text(table, "LocationType"),
        dungeon_type: enum_text(table, "DungeonType"),
        discovered: table.get("Discovered").and_then(Value::as_bool).unwrap_or(false),
        port_town: int(exterior_data, "PortTownAndUnknown") != 0,
        width: int(exterior_data, "Width").clamp(1, 8) as usize,
        height: int(exterior_data, "Height").clamp(1, 8) as usize,
        block_names: list(exterior_data, "BlockNames")
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect(),
        buildings: list(exterior, "Buildings").iter().map(|building| building_data(building).0).collect(),
        dungeon_blocks,
    })
}

/// An enum field as its name, or its number written out.
fn enum_text(value: &Value, name: &str) -> String {
    match value.get(name) {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lax_json_reads_as_daggerfall_unity_reads_it() {
        let value =
            parse_json("\u{feff}{ \"a\": [1 2, 3,] // a comment\n \"b\": { \"c\": \"x\\\"y\" } /* more */ }")
                .unwrap();
        assert_eq!(value["a"], serde_json::json!([1, 2, 3]));
        assert_eq!(value["b"]["c"], "x\"y");
        assert!(parse_json("{ \"a\": tru }").is_err());
    }

    #[test]
    fn dungeon_blocks_read_their_objects() {
        let json = parse_json(
            r#"{ "Name": "X.RDB", "Type": "Rdb", "RdbBlock": {
                "ModelReferenceList": [ { "ModelIdNum": 50000 } ],
                "ObjectRootList": [ { "RdbObjects": null }, { "RdbObjects": [
                  { "Position": 100, "XPos": 1, "YPos": 2, "ZPos": 3, "Type": "Model", "Resources": {
                    "ModelResource": { "YRotation": 512, "ModelIndex": 0, "ActionResource": { "Position": 101, "Flags": 1, "NextObjectOffset": 200 } } } }
                  { "Position": 200, "Type": 3, "Resources": { "FlatResource": { "TextureArchive": 199, "TextureRecord": 10 } } }
                ] } ] } }"#,
        )
        .unwrap();
        let block = rdb_block("MYCELL.RDB", &json).unwrap();
        assert_eq!(block.name, "MYCELL.RDB");
        assert_eq!(block.objects.len(), 2);
        assert_eq!(block.objects[0].group_index, 1);
        let RdbObjectKind::Model(model) = &block.objects[0].kind else { panic!("a model") };
        assert_eq!((model.model_id, model.rotation.y), (50000, 512));
        assert_eq!(model.action.map(|action| action.next_offset), Some(200));
        assert!(
            matches!(&block.objects[1].kind, RdbObjectKind::Flat(flat) if flat.texture == TextureKey::new(199, 10))
        );
    }

    #[test]
    fn locations_read_their_place_cells_and_dungeon() {
        let json = parse_json(
            r#"{ "Name": "Newfort", "RegionName": "Daggerfall", "HasDungeon": true,
                "MapTableData": { "LocationType": "DungeonRuin", "DungeonType": "Mine", "Discovered": false },
                "Exterior": { "RecordElement": { "Header": { "X": 32768, "Y": 65536 } },
                  "ExteriorData": { "Width": 1, "Height": 1, "BlockNames": [ "DWEMER00.RMB" ] } },
                "Dungeon": { "Blocks": [ { "X": 0, "Z": 0, "IsStartingBlock": true, "BlockName": "A.RDB" } ] } }"#,
        )
        .unwrap();
        let location = location("locationnew-Daggerfall_Newfort-17", &json).unwrap();
        assert_eq!((location.region_index, location.replaces_index), (17, None));
        assert_eq!(location.map_pixel, crate::arena2::MapPixel::new(1, crate::arena2::MAP_HEIGHT - 3));
        assert_eq!(location.dungeon_blocks, [("A.RDB".to_string(), 0, 0, true)]);
        let replaced = location_file_numbers("location-23-104");
        assert_eq!(replaced, (Some(23), Some(104)));
    }

    /// The region and index a replacement location's file name gives.
    fn location_file_numbers(name: &str) -> (Option<usize>, Option<usize>) {
        let json = parse_json("{ \"Name\": \"X\" }").unwrap();
        location(name, &json)
            .map(|location| (Some(location.region_index), location.replaces_index))
            .unwrap_or((None, None))
    }
}
