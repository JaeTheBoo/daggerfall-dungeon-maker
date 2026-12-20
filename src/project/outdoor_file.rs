//! How a project's outdoor cell (see [`super::ProjectOutdoorCell`]) is kept in
//! its project file. A cell copied from a town holds thousands of records
//! (each building's inside among them), so each record is one line of text
//! rather than a JSON object, and the ground, trees and town map are rows of
//! numbers:
//!
//! * a model: `id type x,y,z rx,ry,rz`, then `sx,sy,sz` if it is scaled;
//! * a flat or person: `offset archive.record x,y,z faction flags`;
//! * a door: `offset x,y,z rotation open-rotation model`;
//! * a point where enemies can appear: `x,y,z`.
//!
//! Positions and rotations are in native units, as the game data stores them.
//! The names, prefabs and object lists of an inside's parts, which the game
//! data has no room for, are listed beside them (see [`PartNote`]).

use glam::{IVec3, Vec3};
use serde::{Deserialize, Serialize};

use crate::arena2::{
    GroundTile, LocationBuilding, RmbBuildingRecord, RmbData, RmbDoorRecord, RmbFlatRecord, RmbModelRecord,
    RmbObjects, TextureKey, AUTOMAP_SIDE,
};
use crate::building_inside::{has_part, InsidePart, PartNote};
use crate::scene::{ObjectFolder, PrefabMember};

/// Ground tiles (and trees) along each side of a cell.
const TILES: usize = 16;

#[derive(Serialize, Deserialize)]
pub(super) struct OutdoorCellFile {
    /// Its ground tiles as the game stores them (record, plus 40 if rotated
    /// and 80 if flipped), in hex: 16 rows from the north, each from the west.
    ground: Vec<String>,
    /// Each ground tile's tree: its record in the climate's nature archive,
    /// or -1 for none, in the same rows.
    trees: Vec<String>,
    /// Its town map: 64 rows from the north of 64 bytes in hex.
    town_map: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    buildings: Vec<BuildingFile>,
    /// Its loose models.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    models: Vec<String>,
    /// Its loose flats.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    flats: Vec<String>,
}

#[derive(Serialize, Deserialize)]
struct BuildingFile {
    /// Building type number (Daggerfall Unity's `BuildingTypes`).
    #[serde(rename = "type")]
    building_type: u8,
    name_seed: u16,
    #[serde(default)]
    faction: u16,
    #[serde(default)]
    sector: i16,
    #[serde(default)]
    location_id: u16,
    quality: u8,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    other_name: String,
    /// Where it stands: `x z rotation`, `z` from the cell's north edge.
    at: String,
    outside: ObjectsFile,
    #[serde(default)]
    inside: ObjectsFile,
}

#[derive(Serialize, Deserialize, Default)]
struct ObjectsFile {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    models: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    flats: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    spawn_points: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    people: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    doors: Vec<String>,
    /// What the editor keeps of these for the user.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    notes: Vec<NoteFile>,
}

#[derive(Serialize, Deserialize)]
struct NoteFile {
    /// The part it is of: `model`, `door`, `flat` or `person`, and its place in that list, from 0.
    part: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    /// The placed prefab it is part of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    prefab: Option<GroupFile>,
    /// The object list it is in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    list: Option<GroupFile>,
}

/// A placed prefab or an object list.
#[derive(Serialize, Deserialize)]
struct GroupFile {
    /// Tells it from the inside's others.
    id: u32,
    name: String,
}

impl OutdoorCellFile {
    pub(super) fn of(data: &RmbData) -> Self {
        let ground: Vec<u8> = data.ground.iter().map(|tile| tile.to_byte()).collect();
        Self {
            ground: ground
                .chunks(TILES)
                .map(|row| row.iter().map(|byte| format!("{byte:02x}")).collect::<Vec<_>>().join(" "))
                .collect(),
            trees: data
                .scenery
                .chunks(TILES)
                .map(|row| row.iter().map(i32::to_string).collect::<Vec<_>>().join(" "))
                .collect(),
            town_map: data
                .automap
                .chunks(AUTOMAP_SIDE)
                .map(|row| row.iter().map(|byte| format!("{byte:02x}")).collect())
                .collect(),
            buildings: data.buildings.iter().map(BuildingFile::of).collect(),
            models: data.models.iter().map(model_line).collect(),
            flats: data.flats.iter().map(flat_line).collect(),
        }
    }

    pub(super) fn into_data(self) -> Result<RmbData, String> {
        let ground = rows(&self.ground, TILES, "ground", |word| {
            u8::from_str_radix(word, 16).map(GroundTile::from_byte).map_err(|_| ())
        })?;
        let scenery = rows(&self.trees, TILES, "trees", |word| word.parse::<i32>().map_err(|_| ()))?;
        let automap = self
            .town_map
            .iter()
            .flat_map(|row| {
                // (By bytes: a character of a damaged row may take more than one.)
                row.as_bytes().chunks(2).map(|pair| {
                    std::str::from_utf8(pair).ok().and_then(|pair| u8::from_str_radix(pair, 16).ok())
                })
            })
            .collect::<Option<Vec<u8>>>()
            .ok_or("a row of its town map is not in hex")?;
        if automap.len() != AUTOMAP_SIDE * AUTOMAP_SIDE {
            return Err(format!(
                "its town map has {} of {} bytes",
                automap.len(),
                AUTOMAP_SIDE * AUTOMAP_SIDE
            ));
        }
        Ok(RmbData {
            buildings: self.buildings.into_iter().map(BuildingFile::into_record).collect::<Result<_, _>>()?,
            models: self.models.iter().map(|line| read_model(line)).collect::<Result<_, _>>()?,
            flats: self.flats.iter().map(|line| read_flat(line)).collect::<Result<_, _>>()?,
            ground,
            scenery,
            automap,
        })
    }
}

impl BuildingFile {
    fn of(building: &RmbBuildingRecord) -> Self {
        Self {
            building_type: building.data.building_type,
            name_seed: building.data.name_seed,
            faction: building.data.faction_id,
            sector: building.data.sector,
            location_id: building.location_id,
            quality: building.data.quality,
            other_name: building.other_name.clone(),
            at: format!("{} {} {}", building.x, building.z, building.rotation),
            outside: ObjectsFile::of(&building.exterior),
            inside: ObjectsFile::of(&building.interior),
        }
    }

    fn into_record(self) -> Result<RmbBuildingRecord, String> {
        let at: Vec<i32> = words(&self.at)
            .map(|word| word.parse::<i32>())
            .collect::<Result<_, _>>()
            .map_err(|_| format!("a building's place '{}' is not three numbers", self.at))?;
        let [x, z, rotation] = at[..] else {
            return Err(format!("a building's place '{}' is not three numbers", self.at));
        };
        Ok(RmbBuildingRecord {
            data: LocationBuilding {
                name_seed: self.name_seed,
                faction_id: self.faction,
                sector: self.sector,
                building_type: self.building_type,
                quality: self.quality,
            },
            location_id: self.location_id,
            other_name: self.other_name,
            x,
            z,
            rotation,
            exterior: self.outside.into_objects()?,
            interior: self.inside.into_objects()?,
        })
    }
}

impl ObjectsFile {
    fn of(objects: &RmbObjects) -> Self {
        Self {
            models: objects.models.iter().map(model_line).collect(),
            flats: objects.flats.iter().map(flat_line).collect(),
            spawn_points: objects.spawn_points.iter().map(|&point| triple(point)).collect(),
            people: objects.people.iter().map(flat_line).collect(),
            doors: objects
                .doors
                .iter()
                .map(|door| {
                    format!(
                        "{} {} {} {} {}",
                        door.record_offset,
                        triple(door.position),
                        door.rotation,
                        door.open_rotation,
                        door.model_index
                    )
                })
                .collect(),
            notes: objects.notes.iter().map(NoteFile::of).collect(),
        }
    }

    fn into_objects(self) -> Result<RmbObjects, String> {
        let mut objects = RmbObjects {
            models: self.models.iter().map(|line| read_model(line)).collect::<Result<_, _>>()?,
            flats: self.flats.iter().map(|line| read_flat(line)).collect::<Result<_, _>>()?,
            spawn_points: self
                .spawn_points
                .iter()
                .map(|line| read_triple(line).ok_or_else(|| format!("'{line}' is not a point")))
                .collect::<Result<_, _>>()?,
            people: self.people.iter().map(|line| read_flat(line)).collect::<Result<_, _>>()?,
            doors: self.doors.iter().map(|line| read_door(line)).collect::<Result<_, _>>()?,
            notes: Vec::new(),
        };
        for note in self.notes {
            let part = read_part(&note.part).ok_or_else(|| format!("'{}' is not a part", note.part))?;
            // A part taken out of the file by hand takes its note with it.
            if has_part(&objects, part) {
                objects.change_note(part, |kept| *kept = note.into_note(part));
            }
        }
        Ok(objects)
    }
}

impl NoteFile {
    fn of(note: &PartNote) -> Self {
        Self {
            part: match note.part {
                InsidePart::Model(index) => format!("model {index}"),
                InsidePart::Door(index) => format!("door {index}"),
                InsidePart::Flat(index) => format!("flat {index}"),
                InsidePart::Person(index) => format!("person {index}"),
            },
            name: note.name.clone(),
            prefab: note
                .prefab
                .as_ref()
                .map(|member| GroupFile { id: member.instance, name: member.name.clone() }),
            list: note.folder.as_ref().map(|folder| GroupFile { id: folder.id, name: folder.name.clone() }),
        }
    }

    fn into_note(self, part: InsidePart) -> PartNote {
        PartNote {
            part,
            name: self.name,
            prefab: self.prefab.map(|prefab| PrefabMember { instance: prefab.id, name: prefab.name }),
            folder: self.list.map(|list| ObjectFolder { id: list.id, name: list.name }),
        }
    }
}

/// The part written as [`NoteFile::part`] says.
fn read_part(text: &str) -> Option<InsidePart> {
    let (list, index) = text.split_once(' ')?;
    let index = index.trim().parse().ok()?;
    match list {
        "model" => Some(InsidePart::Model(index)),
        "door" => Some(InsidePart::Door(index)),
        "flat" => Some(InsidePart::Flat(index)),
        "person" => Some(InsidePart::Person(index)),
        _ => None,
    }
}

/// The words of `line`, split at spaces.
fn words(line: &str) -> impl Iterator<Item = &str> {
    line.split_whitespace()
}

/// `point` as `x,y,z`.
fn triple(point: IVec3) -> String {
    format!("{},{},{}", point.x, point.y, point.z)
}

/// The point written `x,y,z`.
fn read_triple(text: &str) -> Option<IVec3> {
    let values: Vec<i32> = text.split(',').map(|value| value.trim().parse().ok()).collect::<Option<_>>()?;
    let [x, y, z] = values[..] else { return None };
    Some(IVec3::new(x, y, z))
}

fn model_line(model: &RmbModelRecord) -> String {
    let mut line = format!(
        "{} {} {} {}",
        model.model_id,
        model.object_type,
        triple(model.position),
        triple(model.rotation)
    );
    if let Some(scale) = model.scale {
        line.push_str(&format!(" {},{},{}", scale.x, scale.y, scale.z));
    }
    line
}

fn read_model(line: &str) -> Result<RmbModelRecord, String> {
    let bad = || format!("'{line}' is not a model");
    let parts: Vec<&str> = words(line).collect();
    let (id, object_type, position, rotation) = match parts[..] {
        [id, object_type, position, rotation] | [id, object_type, position, rotation, _] => {
            (id, object_type, position, rotation)
        }
        _ => return Err(bad()),
    };
    let scale = match parts.get(4) {
        Some(scale) => {
            let values: Vec<f32> =
                scale.split(',').map(|value| value.parse().ok()).collect::<Option<_>>().ok_or_else(bad)?;
            let [x, y, z] = values[..] else { return Err(bad()) };
            Some(Vec3::new(x, y, z))
        }
        None => None,
    };
    Ok(RmbModelRecord {
        model_id: id.parse().map_err(|_| bad())?,
        object_type: object_type.parse().map_err(|_| bad())?,
        position: read_triple(position).ok_or_else(bad)?,
        rotation: read_triple(rotation).ok_or_else(bad)?,
        scale,
    })
}

fn flat_line(flat: &RmbFlatRecord) -> String {
    format!(
        "{} {}.{} {} {} {}",
        flat.record_offset,
        flat.texture.archive,
        flat.texture.record,
        triple(flat.position),
        flat.faction_id,
        flat.flags
    )
}

fn read_flat(line: &str) -> Result<RmbFlatRecord, String> {
    let bad = || format!("'{line}' is not a flat");
    let parts: Vec<&str> = words(line).collect();
    let [offset, texture, position, faction, flags] = parts[..] else { return Err(bad()) };
    let (archive, record) = texture.split_once('.').ok_or_else(bad)?;
    Ok(RmbFlatRecord {
        record_offset: offset.parse().map_err(|_| bad())?,
        texture: TextureKey::new(archive.parse().map_err(|_| bad())?, record.parse().map_err(|_| bad())?),
        position: read_triple(position).ok_or_else(bad)?,
        faction_id: faction.parse().map_err(|_| bad())?,
        flags: flags.parse().map_err(|_| bad())?,
    })
}

fn read_door(line: &str) -> Result<RmbDoorRecord, String> {
    let bad = || format!("'{line}' is not a door");
    let parts: Vec<&str> = words(line).collect();
    let [offset, position, rotation, open_rotation, model_index] = parts[..] else { return Err(bad()) };
    Ok(RmbDoorRecord {
        record_offset: offset.parse().map_err(|_| bad())?,
        position: read_triple(position).ok_or_else(bad)?,
        rotation: rotation.parse().map_err(|_| bad())?,
        open_rotation: open_rotation.parse().map_err(|_| bad())?,
        model_index: model_index.parse().map_err(|_| bad())?,
    })
}

/// The values of `lines`, `per_row` to a row, read with `read`; `what` names them in errors.
fn rows<T>(
    lines: &[String],
    per_row: usize,
    what: &str,
    read: impl Fn(&str) -> Result<T, ()>,
) -> Result<Vec<T>, String> {
    let values = lines
        .iter()
        .flat_map(|line| words(line).map(|word| read(word).map_err(|()| format!("'{word}' in its {what}"))))
        .collect::<Result<Vec<T>, String>>()?;
    match values.len() == per_row * per_row {
        true => Ok(values),
        false => Err(format!("its {what} has {} of {} tiles", values.len(), per_row * per_row)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cells_read_back_as_written() {
        let model = RmbModelRecord {
            model_id: 41011,
            object_type: 3,
            position: IVec3::new(100, -8, -2000),
            rotation: IVec3::new(0, 512, 0),
            scale: Some(Vec3::new(1.5, 1.0, 0.5)),
        };
        let flat = RmbFlatRecord {
            record_offset: 7000,
            position: IVec3::new(5, 0, -6),
            texture: TextureKey::new(182, 3),
            faction_id: 140,
            flags: 32,
        };
        let mut data = RmbData {
            buildings: vec![RmbBuildingRecord {
                data: LocationBuilding {
                    name_seed: 9,
                    faction_id: 2,
                    sector: 3,
                    building_type: 15,
                    quality: 12,
                },
                location_id: 77,
                other_name: "KRAVE01.HS2".to_string(),
                x: 1000,
                z: 1096,
                rotation: -512,
                exterior: RmbObjects {
                    models: vec![RmbModelRecord { scale: None, ..model }],
                    ..RmbObjects::default()
                },
                interior: RmbObjects {
                    models: vec![model],
                    flats: vec![flat],
                    spawn_points: vec![IVec3::new(1, 2, 3)],
                    people: vec![flat],
                    doors: vec![RmbDoorRecord {
                        record_offset: 900,
                        position: IVec3::new(70, 0, 80),
                        rotation: 1024,
                        open_rotation: -3,
                        model_index: 2,
                    }],
                    notes: vec![
                        PartNote {
                            part: InsidePart::Model(0),
                            name: Some("Long table".to_string()),
                            prefab: Some(PrefabMember { instance: 2, name: "Dining".to_string() }),
                            folder: None,
                        },
                        PartNote {
                            part: InsidePart::Person(0),
                            name: None,
                            prefab: Some(PrefabMember { instance: 2, name: "Dining".to_string() }),
                            folder: Some(ObjectFolder { id: 5, name: "Guests".to_string() }),
                        },
                    ],
                },
            }],
            models: vec![model],
            flats: vec![flat],
            ground: (0..256).map(|index| GroundTile::from_byte(index as u8)).collect(),
            scenery: (0..256).map(|index| index % 7 - 1).collect(),
            automap: (0..4096).map(|index| (index % 251) as u8).collect(),
        };
        let text = serde_json::to_string_pretty(&OutdoorCellFile::of(&data)).unwrap();
        let read: OutdoorCellFile = serde_json::from_str(&text).unwrap();
        assert_eq!(read.into_data().unwrap(), data);

        // A note of a part that is gone is left out, and one of no part named.
        let read: OutdoorCellFile =
            serde_json::from_str(&text.replace("\"person 0\"", "\"person 7\"")).unwrap();
        assert_eq!(read.into_data().unwrap().buildings[0].interior.notes.len(), 1);
        let read: OutdoorCellFile =
            serde_json::from_str(&text.replace("\"person 0\"", "\"lamp 0\"")).unwrap();
        assert!(read.into_data().unwrap_err().contains("lamp 0"));

        // Rows of the town map that are not in hex, even cut within a character.
        for row in ["zz", "0é", "é0"] {
            let mut file = OutdoorCellFile::of(&data);
            file.town_map[3] = row.repeat(32);
            assert!(file.into_data().unwrap_err().contains("not in hex"), "{row}");
        }

        // A damaged record is named.
        data.ground.pop();
        let error = OutdoorCellFile::of(&data).into_data().unwrap_err();
        assert!(error.contains("255 of 256"), "{error}");
    }
}
