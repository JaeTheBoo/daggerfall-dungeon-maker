//! Changing the inside of a building of a project's outdoor cell: its
//! models, inside doors, flats (markers among them) and people, kept as the
//! game stores them ([`RmbObjects`]: native units in the inside's own space,
//! Y down), moved, turned and added to in world terms, the way
//! [`inside_scene`] lays them out (as Daggerfall Unity's `DaggerfallInterior` does).
//!
//! * Props (furniture and clutter, stored as [`PROP_OBJECT_TYPE`]) are stored
//!   by their bottom, other models by their origin: where a model stands
//!   needs the height of its mesh's lowest point (`bottom_of`).
//! * Models turn round the vertical only, as the game turns them inside.
//! * A model placed from the five inside door models becomes an inside door,
//!   which the game opens and closes; a flat of a people archive becomes a
//!   person, whom the game names and lets the player talk to.
//! * Each flat, person and door has a record offset unique in its cell (see
//!   [`RmbData::next_record_offset`]); copies and new ones get their own.
//!
//! How the inside meets the outside: walking in by a door (faces of the
//! building's outside models drawn with door textures), Daggerfall Unity lays
//! the inside out in the space of that door's model, and stands the player on
//! the enter (or rest) marker nearest to the door. Leaving by an exit (faces of
//! the inside's models drawn with door textures) puts the player outside the
//! building's door nearest to it. [`outside_in_inside_space`] draws the
//! building's outside in the inside's space, to line the two up.
//! Daggerfall's insides stand an exit just inside each door, facing it:
//! [`exit_placement`] stands a model with an exit that way.
//!
//! What the user calls a part, the placed prefab it belongs to and the object
//! list it is in are the editor's only: the records have no room for them, so
//! they are kept beside them ([`PartNote`]), saved in the project and left
//! out of what is exported.
//!
//! The game counts each list of an inside in a byte, so it holds at most
//! [`MAX_INSIDE_RECORDS`] of each; changes past that are refused.

use std::collections::HashMap;

use glam::{IVec3, Quat, Vec3};

use crate::arena2::{
    native_to_world, world_to_native, Arena2Library, DoorKind, ModelMesh, RmbBlock, RmbData, RmbDoorRecord,
    RmbFlatRecord, RmbModel, RmbModelRecord, RmbObjects, TextureKey, NATIVE_ROTATION_UNITS_PER_DEGREE,
    PROP_OBJECT_TYPE, WORLD_SCALE,
};
use crate::buildings::{
    door_boxes, door_facing, outside_doors, stored_interior_scene, OutsideDoor, INTERIOR_DOOR_MODELS,
};
use crate::catalog::PEOPLE_FLAT_ARCHIVES;
use crate::scene::{
    default_model_object_name, ModelData, ObjectFolder, PrefabMember, Scene, SceneObject, SceneObjectKind,
};

/// Most models, flats, people and inside doors an inside can have each (the game counts them in a byte).
pub const MAX_INSIDE_RECORDS: usize = 255;
/// The object type Daggerfall's insides give their models that are not props: rooms, walls, stairs.
pub const ROOM_OBJECT_TYPE: u8 = 13;
/// Models of furniture and clutter, which Daggerfall's insides store as props.
const PROP_MODEL_IDS: std::ops::Range<u32> = 41_000..52_000;
/// How far a new inside door opens, as most of Daggerfall's do.
const DOOR_OPEN_ROTATION: i16 = 90;
/// The flags Daggerfall's insides give their flats and markers.
const FLAT_FLAGS: u8 = 17;
/// The flags Daggerfall's insides give a man; a woman has [`FEMALE_FLAG`] as well.
pub const PERSON_FLAGS: u8 = 1;
/// The flag that makes a person a woman.
pub const FEMALE_FLAG: u8 = 32;
/// Native rotation units in a full turn.
const FULL_TURN: i32 = 2048;
/// How far inside a building's door the exit of its inside stands, in
/// metres, as in Daggerfall's own insides: the thickness of the wall.
pub const EXIT_SET_BACK: f32 = 0.15;

/// A door's face: a door into a building, in the inside's space, or an exit
/// of a model, in the model's own space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DoorFace {
    /// The middle of its box (see [`door_boxes`]), and the height of its bottom.
    pub center: Vec3,
    pub bottom: f32,
    /// Which way it looks, level: out of the building for a door into it,
    /// into the room for an exit.
    pub facing: Vec3,
}

/// The exits of `mesh` (faces drawn with building door textures), in its own space.
pub fn model_exits(mesh: &ModelMesh) -> Vec<DoorFace> {
    door_boxes(mesh, DoorKind::Building)
        .into_iter()
        .filter_map(|(minimum, maximum)| {
            let facing = door_facing(mesh, DoorKind::Building, minimum, maximum)?;
            Some(DoorFace { center: (minimum + maximum) * 0.5, bottom: minimum.y, facing })
        })
        .collect()
}

/// The door `door` into a building of `block`, in the inside's space as
/// walking in by it lays the inside out. `None` if which way it looks cannot be told.
pub fn entrance_face(block: &RmbBlock, door: &OutsideDoor, library: &mut Arena2Library) -> Option<DoorFace> {
    let mesh = library.model(block.models.get(door.model)?.model_id)?;
    let facing = door_facing(&mesh, door.kind, door.minimum, door.maximum)?;
    Some(DoorFace { center: door.center(), bottom: door.minimum.y, facing })
}

/// Where a model goes (its origin, in the inside's space) and how it is
/// turned (the editor's degrees round the vertical) for its exit `exit` to
/// stand just inside the building's door `entrance` as Daggerfall's own
/// insides have them: facing the door, [`EXIT_SET_BACK`] inside it, their
/// bottoms level.
pub fn exit_placement(exit: &DoorFace, entrance: &DoorFace) -> (Vec3, f32) {
    let angle = |direction: Vec3| direction.x.atan2(direction.z);
    let degrees = (angle(-entrance.facing) - angle(exit.facing)).to_degrees();
    let yaw = ((degrees * 100.0).round() / 100.0).rem_euclid(360.0);
    let turned = Quat::from_rotation_y(yaw.to_radians()) * exit.center;
    let target = entrance.center - entrance.facing * EXIT_SET_BACK;
    (Vec3::new(target.x - turned.x, entrance.bottom - exit.bottom, target.z - turned.z), yaw)
}

/// Whether model `model_id` is furniture or clutter, which insides store as props.
pub fn is_prop_model(model_id: u32) -> bool {
    PROP_MODEL_IDS.contains(&model_id)
}

/// What an object of an inside laid out by [`inside_scene`] comes from: a
/// place in one of the lists of the inside's [`RmbObjects`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InsidePart {
    Model(usize),
    /// An inside door, which opens and closes.
    Door(usize),
    /// A flat: furniture, a light, or a marker.
    Flat(usize),
    Person(usize),
}

impl InsidePart {
    /// The order the lists are kept in, for taking several parts out together.
    fn order(self) -> (u8, usize) {
        match self {
            Self::Model(index) => (0, index),
            Self::Door(index) => (1, index),
            Self::Flat(index) => (2, index),
            Self::Person(index) => (3, index),
        }
    }

    /// The part `places` before it in its list.
    fn moved_up(self, places: usize) -> Self {
        match self {
            Self::Model(index) => Self::Model(index - places),
            Self::Door(index) => Self::Door(index - places),
            Self::Flat(index) => Self::Flat(index - places),
            Self::Person(index) => Self::Person(index - places),
        }
    }
}

/// What the editor keeps of a part of an inside for the user, as it does of
/// the objects of a dungeon cell (see [`SceneObject`]). The game never sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartNote {
    pub part: InsidePart,
    /// The name the user gave it.
    pub name: Option<String>,
    /// The placed prefab it is part of, whose parts are selected, moved and
    /// deleted together until it is broken up.
    pub prefab: Option<PrefabMember>,
    /// The object list the user put it in.
    pub folder: Option<ObjectFolder>,
}

impl PartNote {
    fn is_empty(&self) -> bool {
        self.name.is_none() && self.prefab.is_none() && self.folder.is_none()
    }
}

impl RmbObjects {
    /// What the editor keeps of `part`, if anything.
    pub fn note(&self, part: InsidePart) -> Option<&PartNote> {
        self.notes.iter().find(|note| note.part == part)
    }

    /// Changes what the editor keeps of `part` with `change`.
    pub fn change_note(&mut self, part: InsidePart, change: impl FnOnce(&mut PartNote)) {
        let place = self.notes.iter().position(|note| note.part == part);
        let mut note = match place {
            Some(place) => self.notes.remove(place),
            None => PartNote { part, name: None, prefab: None, folder: None },
        };
        change(&mut note);
        if !note.is_empty() {
            // Kept in the order of the parts, so the same notes always compare equal.
            let place = self.notes.partition_point(|other| other.part.order() < part.order());
            self.notes.insert(place, note);
        }
    }

    /// A number no prefab placed in the inside uses yet.
    pub fn new_prefab_instance(&self) -> u32 {
        let instances = self.notes.iter().filter_map(|note| note.prefab.as_ref());
        instances.map(|member| member.instance).max().unwrap_or(0) + 1
    }
}

/// The inside `inside` laid out as Daggerfall Unity lays it out (see
/// [`stored_interior_scene`]), with what each of its objects comes from. The
/// objects have the names, prefabs and object lists the user gave them.
pub fn inside_scene(inside: &RmbObjects, library: &mut Arena2Library) -> (Scene, Vec<InsidePart>) {
    let mut scene = stored_interior_scene(&inside.to_interior(), library);
    let parts = inside_parts(inside);
    for (object, part) in scene.objects.iter_mut().zip(&parts) {
        let Some(note) = inside.note(*part) else { continue };
        if let Some(name) = &note.name {
            object.name = name.clone();
        }
        object.prefab = note.prefab.clone();
        object.folder = note.folder.clone();
    }
    (scene, parts)
}

/// What each object of `inside` laid out comes from, in the order of [`inside_scene`]'s objects.
pub fn inside_parts(inside: &RmbObjects) -> Vec<InsidePart> {
    (0..inside.models.len())
        .map(InsidePart::Model)
        .chain((0..inside.doors.len()).map(InsidePart::Door))
        .chain((0..inside.flats.len()).map(InsidePart::Flat))
        .chain((0..inside.people.len()).map(InsidePart::Person))
        .collect()
}

/// Whether `model` is stored by its bottom (a prop) rather than its origin.
fn is_prop(model: &RmbModelRecord) -> bool {
    model.object_type == PROP_OBJECT_TYPE
}

/// Where `model` stands inside, as laid out: its origin, in world units.
/// `bottom` is the height of the lowest point of its mesh.
pub fn model_world(model: &RmbModelRecord, bottom: f32) -> Vec3 {
    match is_prop(model) {
        // A prop's stored height is its bottom's, upwards.
        true => model.position.as_vec3() * WORLD_SCALE - Vec3::Y * bottom,
        false => native_to_world(model.position),
    }
}

/// Stands `model` with its origin at `world` (see [`model_world`]).
fn set_model_world(model: &mut RmbModelRecord, world: Vec3, bottom: f32) {
    model.position = match is_prop(model) {
        true => ((world + Vec3::Y * bottom) / WORLD_SCALE).round().as_ivec3(),
        false => world_to_native(world),
    };
}

/// A turn of `degrees` (the editor's, round the vertical) in native units.
fn native_turn(degrees: f32) -> i32 {
    // World turns go the opposite way to native ones.
    (-degrees * NATIVE_ROTATION_UNITS_PER_DEGREE).round() as i32
}

/// Whether `part` is in `inside`.
pub fn has_part(inside: &RmbObjects, part: InsidePart) -> bool {
    match part {
        InsidePart::Model(index) => index < inside.models.len(),
        InsidePart::Door(index) => index < inside.doors.len(),
        InsidePart::Flat(index) => index < inside.flats.len(),
        InsidePart::Person(index) => index < inside.people.len(),
    }
}

/// Where `part` is, in world units: a model's or door's origin, the point a
/// flat or person stands on. `bottom_of` gives the lowest point of a model's mesh.
pub fn part_position(
    inside: &RmbObjects,
    part: InsidePart,
    bottom_of: &mut dyn FnMut(u32) -> f32,
) -> Option<Vec3> {
    match part {
        InsidePart::Model(index) => {
            inside.models.get(index).map(|model| model_world(model, bottom_of(model.model_id)))
        }
        InsidePart::Door(index) => inside.doors.get(index).map(|door| native_to_world(door.position)),
        InsidePart::Flat(index) => inside.flats.get(index).map(|flat| native_to_world(flat.position)),
        InsidePart::Person(index) => inside.people.get(index).map(|person| native_to_world(person.position)),
    }
}

/// The turn of `part` round the vertical, in the editor's degrees, for a model or door.
pub fn part_yaw(inside: &RmbObjects, part: InsidePart) -> Option<f32> {
    let degrees = |native: i32| -(native as f32) / NATIVE_ROTATION_UNITS_PER_DEGREE;
    match part {
        InsidePart::Model(index) => inside.models.get(index).map(|model| degrees(model.rotation.y)),
        InsidePart::Door(index) => inside.doors.get(index).map(|door| degrees(i32::from(door.rotation))),
        InsidePart::Flat(_) | InsidePart::Person(_) => None,
    }
}

/// Moves `part` by `offset` (world units).
pub fn move_part(inside: &mut RmbObjects, part: InsidePart, offset: Vec3) {
    let native = (offset / WORLD_SCALE).round();
    let (x, up, z) = (native.x as i32, native.y as i32, native.z as i32);
    // Native heights grow downwards, but for props'.
    let down = IVec3::new(x, -up, z);
    match part {
        InsidePart::Model(index) => {
            if let Some(model) = inside.models.get_mut(index) {
                model.position += if is_prop(model) { IVec3::new(x, up, z) } else { down };
            }
        }
        InsidePart::Door(index) => {
            if let Some(door) = inside.doors.get_mut(index) {
                door.position += down;
            }
        }
        InsidePart::Flat(index) => {
            if let Some(flat) = inside.flats.get_mut(index) {
                flat.position += down;
            }
        }
        InsidePart::Person(index) => {
            if let Some(person) = inside.people.get_mut(index) {
                person.position += down;
            }
        }
    }
}

/// Turns `part` by `degrees` round the vertical line through `pivot` (world
/// units). Flats and people face the camera, so only their place changes.
pub fn turn_part(
    inside: &mut RmbObjects,
    part: InsidePart,
    degrees: f32,
    pivot: Vec3,
    bottom_of: &mut dyn FnMut(u32) -> f32,
) {
    let Some(position) = part_position(inside, part, bottom_of) else { return };
    let turned = pivot + Quat::from_rotation_y(degrees.to_radians()) * (position - pivot);
    move_part(inside, part, turned - position);
    let units = native_turn(degrees);
    match part {
        InsidePart::Model(index) => {
            if let Some(model) = inside.models.get_mut(index) {
                model.rotation.y = (model.rotation.y + units).rem_euclid(FULL_TURN);
            }
        }
        InsidePart::Door(index) => {
            if let Some(door) = inside.doors.get_mut(index) {
                door.rotation = (i32::from(door.rotation) + units).rem_euclid(FULL_TURN) as i16;
            }
        }
        InsidePart::Flat(_) | InsidePart::Person(_) => {}
    }
}

/// Sets the turn of model or door `part` to `degrees` (the editor's), where it stands.
pub fn set_part_yaw(inside: &mut RmbObjects, part: InsidePart, degrees: f32) {
    let units = native_turn(degrees).rem_euclid(FULL_TURN);
    match part {
        InsidePart::Model(index) => {
            if let Some(model) = inside.models.get_mut(index) {
                model.rotation.y = units;
            }
        }
        InsidePart::Door(index) => {
            if let Some(door) = inside.doors.get_mut(index) {
                door.rotation = units as i16;
            }
        }
        InsidePart::Flat(_) | InsidePart::Person(_) => {}
    }
}

/// Takes `parts` out of `inside` together. The parts after each in its list
/// move up, and what the editor keeps of them with them.
pub fn remove_parts(inside: &mut RmbObjects, parts: &[InsidePart]) {
    let mut sorted = parts.to_vec();
    sorted.sort_by_key(|part| std::cmp::Reverse(part.order()));
    sorted.dedup();
    inside.notes.retain(|note| !sorted.contains(&note.part));
    for note in &mut inside.notes {
        let (list, index) = note.part.order();
        let before = sorted.iter().map(|part| part.order()).filter(|&(of, at)| of == list && at < index);
        note.part = note.part.moved_up(before.count());
    }
    for part in sorted {
        match part {
            InsidePart::Model(index) if index < inside.models.len() => {
                inside.models.remove(index);
            }
            InsidePart::Door(index) if index < inside.doors.len() => {
                inside.doors.remove(index);
            }
            InsidePart::Flat(index) if index < inside.flats.len() => {
                inside.flats.remove(index);
            }
            InsidePart::Person(index) if index < inside.people.len() => {
                inside.people.remove(index);
            }
            _ => {}
        }
    }
}

/// The flat or person record of `part`, if it is one.
pub fn flat_record(inside: &RmbObjects, part: InsidePart) -> Option<&RmbFlatRecord> {
    match part {
        InsidePart::Flat(index) => inside.flats.get(index),
        InsidePart::Person(index) => inside.people.get(index),
        _ => None,
    }
}

/// The flat or person record of `part` to change, if it is one.
pub fn flat_record_mut(inside: &mut RmbObjects, part: InsidePart) -> Option<&mut RmbFlatRecord> {
    match part {
        InsidePart::Flat(index) => inside.flats.get_mut(index),
        InsidePart::Person(index) => inside.people.get_mut(index),
        _ => None,
    }
}

/// Whether flats showing `texture` are people.
pub fn is_person_texture(texture: TextureKey) -> bool {
    PEOPLE_FLAT_ARCHIVES.contains(&texture.archive)
}

/// "No room for more …" when a list of an inside is full.
fn check_room(count: usize, what: &str) -> Result<(), String> {
    match count < MAX_INSIDE_RECORDS {
        true => Ok(()),
        false => Err(format!("An inside can have at most {MAX_INSIDE_RECORDS} {what}")),
    }
}

impl RmbData {
    /// The inside of building `building`, to change.
    fn inside_mut(&mut self, building: usize) -> Result<&mut RmbObjects, String> {
        self.buildings
            .get_mut(building)
            .map(|record| &mut record.interior)
            .ok_or_else(|| "That building is gone".to_string())
    }

    /// Adds model `model_id` inside building `building`, with its origin at
    /// `world` (world units), turned by `yaw_degrees` (the editor's); `bottom`
    /// is the lowest point of its mesh. Furniture and clutter are stored as
    /// props, as in Daggerfall's insides; the inside door models become inside
    /// doors, which the game opens and closes.
    pub fn add_inside_model(
        &mut self,
        building: usize,
        model_id: u32,
        world: Vec3,
        yaw_degrees: f32,
        bottom: f32,
    ) -> Result<InsidePart, String> {
        let record_offset = self.next_record_offset();
        let inside = self.inside_mut(building)?;
        let rotation = native_turn(yaw_degrees).rem_euclid(FULL_TURN);
        if INTERIOR_DOOR_MODELS.contains(&model_id) {
            check_room(inside.doors.len(), "inside doors")?;
            inside.doors.push(RmbDoorRecord {
                record_offset,
                position: world_to_native(world),
                rotation: rotation as i16,
                open_rotation: DOOR_OPEN_ROTATION,
                model_index: (model_id - INTERIOR_DOOR_MODELS.start) as u8,
            });
            return Ok(InsidePart::Door(inside.doors.len() - 1));
        }
        check_room(inside.models.len(), "models")?;
        let object_type = match is_prop_model(model_id) {
            true => PROP_OBJECT_TYPE,
            false => ROOM_OBJECT_TYPE,
        };
        let mut model = RmbModelRecord {
            object_type,
            ..RmbModelRecord::new(model_id, IVec3::ZERO, IVec3::new(0, rotation, 0))
        };
        set_model_world(&mut model, world, bottom);
        inside.models.push(model);
        Ok(InsidePart::Model(inside.models.len() - 1))
    }

    /// Adds a flat showing `texture` inside building `building`, standing on
    /// `world` (world units). A flat of a people archive is a person: a man
    /// of no faction, to be changed in his properties.
    pub fn add_inside_flat(
        &mut self,
        building: usize,
        texture: TextureKey,
        world: Vec3,
    ) -> Result<InsidePart, String> {
        let record_offset = self.next_record_offset();
        let inside = self.inside_mut(building)?;
        let person = is_person_texture(texture);
        let flat = RmbFlatRecord {
            record_offset,
            position: world_to_native(world),
            texture,
            faction_id: 0,
            flags: if person { PERSON_FLAGS } else { FLAT_FLAGS },
        };
        match person {
            true => {
                check_room(inside.people.len(), "people")?;
                inside.people.push(flat);
                Ok(InsidePart::Person(inside.people.len() - 1))
            }
            false => {
                check_room(inside.flats.len(), "flats")?;
                inside.flats.push(flat);
                Ok(InsidePart::Flat(inside.flats.len() - 1))
            }
        }
    }

    /// Adds a copy of `part` inside building `building`, moved by `offset`
    /// (world units), with a record offset of its own, and returns it.
    pub fn duplicate_inside_part(
        &mut self,
        building: usize,
        part: InsidePart,
        offset: Vec3,
    ) -> Result<InsidePart, String> {
        let record_offset = self.next_record_offset();
        let inside = self.inside_mut(building)?;
        let gone = || "That part is gone".to_string();
        let copy = match part {
            InsidePart::Model(index) => {
                check_room(inside.models.len(), "models")?;
                let model = *inside.models.get(index).ok_or_else(gone)?;
                inside.models.push(model);
                InsidePart::Model(inside.models.len() - 1)
            }
            InsidePart::Door(index) => {
                check_room(inside.doors.len(), "inside doors")?;
                let door = RmbDoorRecord { record_offset, ..*inside.doors.get(index).ok_or_else(gone)? };
                inside.doors.push(door);
                InsidePart::Door(inside.doors.len() - 1)
            }
            InsidePart::Flat(index) => {
                check_room(inside.flats.len(), "flats")?;
                let flat = RmbFlatRecord { record_offset, ..*inside.flats.get(index).ok_or_else(gone)? };
                inside.flats.push(flat);
                InsidePart::Flat(inside.flats.len() - 1)
            }
            InsidePart::Person(index) => {
                check_room(inside.people.len(), "people")?;
                let person = RmbFlatRecord { record_offset, ..*inside.people.get(index).ok_or_else(gone)? };
                inside.people.push(person);
                InsidePart::Person(inside.people.len() - 1)
            }
        };
        move_part(inside, copy, offset);
        Ok(copy)
    }

    /// Adds copies of `parts` inside building `building`, moved by `offset`
    /// (see [`Self::duplicate_inside_part`]), and returns them. Copies keep
    /// their names and object lists; copied prefabs are placed prefabs of their own.
    pub fn duplicate_inside_parts(
        &mut self,
        building: usize,
        parts: &[InsidePart],
        offset: Vec3,
    ) -> Result<Vec<InsidePart>, String> {
        let mut prefabs: HashMap<u32, u32> = HashMap::new();
        let mut copies = Vec::with_capacity(parts.len());
        for &part in parts {
            let copy = self.duplicate_inside_part(building, part, offset)?;
            copies.push(copy);
            let inside = self.inside_mut(building)?;
            let Some(mut note) = inside.note(part).cloned() else { continue };
            if let Some(member) = note.prefab.as_mut() {
                let unused = inside.new_prefab_instance();
                member.instance = *prefabs.entry(member.instance).or_insert(unused);
            }
            inside.change_note(copy, |copied| *copied = PartNote { part: copy, ..note });
        }
        Ok(copies)
    }

    /// Makes `inside` (another building's, say) the inside of building
    /// `building`, its flats, people and doors given record offsets of their own.
    pub fn set_inside(&mut self, building: usize, mut inside: RmbObjects) -> Result<(), String> {
        for (count, what) in [
            (inside.models.len(), "models"),
            (inside.flats.len(), "flats"),
            (inside.people.len(), "people"),
            (inside.doors.len(), "inside doors"),
        ] {
            if count > MAX_INSIDE_RECORDS {
                return Err(format!("An inside can have at most {MAX_INSIDE_RECORDS} {what}"));
            }
        }
        // The old inside's numbers are free once it is gone.
        *self.inside_mut(building)? = RmbObjects::default();
        let mut next = self.next_record_offset();
        let mut renumber = |offset: &mut u32| {
            *offset = next;
            next += crate::outdoor_cell::RECORD_SPACING;
        };
        inside.flats.iter_mut().for_each(|flat| renumber(&mut flat.record_offset));
        inside.people.iter_mut().for_each(|person| renumber(&mut person.record_offset));
        inside.doors.iter_mut().for_each(|door| renumber(&mut door.record_offset));
        *self.inside_mut(building)? = inside;
        Ok(())
    }
}

/// The outside models of building `record` of `block` (laid out), drawn in
/// the space of its inside: that of its first model with a door into the
/// building (or else of its first model), which Daggerfall Unity lays the
/// inside out in when the player walks in by that door.
pub fn outside_in_inside_space(block: &RmbBlock, record: usize, library: &mut Arena2Library) -> Scene {
    let Some(building) = block.buildings.get(record) else { return Scene::default() };
    let frame_model = outside_doors(block, record, library)
        .into_iter()
        .find(|door| door.kind == DoorKind::Building)
        .map_or(building.models.start, |door| door.model);
    let Some(frame) = block.models.get(frame_model) else { return Scene::default() };
    let to_inside = model_object(frame, 0).model_matrix().inverse();
    let objects = building
        .models
        .clone()
        .filter_map(|index| block.models.get(index))
        .enumerate()
        .map(|(number, model)| {
            let mut object = model_object(model, number as u32 + 1);
            let (scale, rotation, position) =
                (to_inside * object.model_matrix()).to_scale_rotation_translation();
            object.position = position;
            object.set_rotation(rotation);
            object.scale = ((scale - Vec3::ONE).abs().max_element() > 1e-4).then_some(scale);
            object
        })
        .collect();
    Scene { block_name: block.name.clone(), objects }
}

/// A scene object of the outside model `model`, numbered `id`.
fn model_object(model: &RmbModel, id: u32) -> SceneObject {
    SceneObject {
        id,
        name: default_model_object_name(model.model_id),
        group_index: 0,
        kind: SceneObjectKind::Model { model_id: model.model_id, data: ModelData::default() },
        position: model.position,
        rotation_degrees: model.rotation_degrees,
        visible: true,
        next: None,
        scale: model.scale,
        prefab: None,
        folder: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arena2::{RmbBuildingRecord, RmbInterior};

    /// A cell with one building whose inside holds a room, a prop, an inside
    /// door, an enter marker and a person.
    fn sample() -> RmbData {
        let mut data = RmbData::empty();
        let flat = |record_offset, x, texture| RmbFlatRecord {
            record_offset,
            position: IVec3::new(x, -20, 300),
            texture,
            faction_id: 0,
            flags: 0,
        };
        data.buildings.push(RmbBuildingRecord {
            interior: RmbObjects {
                models: vec![
                    RmbModelRecord {
                        object_type: ROOM_OBJECT_TYPE,
                        ..RmbModelRecord::new(31006, IVec3::new(100, -60, 200), IVec3::ZERO)
                    },
                    RmbModelRecord {
                        object_type: PROP_OBJECT_TYPE,
                        ..RmbModelRecord::new(41005, IVec3::new(150, 0, 220), IVec3::new(0, 512, 0))
                    },
                ],
                flats: vec![flat(1000, 120, TextureKey::new(199, 8))],
                people: vec![flat(1017, 140, TextureKey::new(184, 2))],
                doors: vec![RmbDoorRecord {
                    record_offset: 1034,
                    position: IVec3::new(90, -60, 250),
                    rotation: 1024,
                    open_rotation: 90,
                    model_index: 2,
                }],
                ..RmbObjects::default()
            },
            ..RmbBuildingRecord::default()
        });
        data
    }

    fn near(a: Vec3, b: Vec3) -> bool {
        a.distance(b) < 0.05
    }

    /// Every model's bottom, made up for the tests.
    fn bottom(model_id: u32) -> f32 {
        if model_id == 41005 {
            -0.5
        } else {
            -1.0
        }
    }

    /// Where each object of the inside is laid out, as [`stored_interior_scene`] places it
    /// (flats standing on their point): models, doors, flats, people.
    fn laid_out(inside: &RmbObjects) -> Vec<Vec3> {
        let interior: RmbInterior = inside.to_interior();
        let models = interior.models.iter().map(|model| match model.is_prop {
            true => model.native_position.as_vec3() * WORLD_SCALE - Vec3::Y * bottom(model.model_id),
            false => native_to_world(model.native_position),
        });
        let doors = interior.doors.iter().map(|door| native_to_world(door.native_position));
        let flats =
            interior.flats.iter().chain(&interior.people).map(|flat| native_to_world(flat.native_position));
        models.chain(doors).chain(flats).collect()
    }

    #[test]
    fn parts_move_and_turn_where_they_are_drawn() {
        let mut data = sample();
        let inside = &mut data.buildings[0].interior;
        let parts = inside_parts(inside);
        assert_eq!(parts.len(), 5);
        let before = laid_out(inside);
        for (part, position) in parts.iter().zip(&before) {
            assert!(near(part_position(inside, *part, &mut bottom).unwrap(), *position), "{part:?}");
        }
        let offset = Vec3::new(1.2, 0.8, -2.0);
        for &part in &parts {
            move_part(inside, part, offset);
        }
        for (after, before) in laid_out(inside).iter().zip(&before) {
            assert!(near(*after, *before + offset), "{before} moved to {after}");
        }

        let pivot = Vec3::new(3.0, 0.0, 6.0);
        let moved = laid_out(inside);
        for &part in &parts {
            turn_part(inside, part, 90.0, pivot, &mut bottom);
        }
        let turn = Quat::from_rotation_y(90f32.to_radians());
        for (after, before) in laid_out(inside).iter().zip(&moved) {
            assert!(near(*after, pivot + turn * (*before - pivot)), "{before} turned to {after}");
        }
        let interior = inside.to_interior();
        assert!((interior.models[0].yaw_degrees.rem_euclid(360.0) - 90.0).abs() < 0.01);
        assert!((interior.models[1].yaw_degrees.rem_euclid(360.0) - 0.0).abs() < 0.01);
        assert!((interior.doors[0].yaw_degrees.rem_euclid(360.0) - 270.0).abs() < 0.01);
        assert_eq!(part_yaw(inside, InsidePart::Door(0)).map(|yaw| yaw.rem_euclid(360.0)), Some(270.0));
        set_part_yaw(inside, InsidePart::Model(0), 180.0);
        assert_eq!(part_yaw(inside, InsidePart::Model(0)).map(|yaw| yaw.rem_euclid(360.0)), Some(180.0));
    }

    #[test]
    fn added_parts_stand_where_asked() {
        let mut data = sample();
        let world = Vec3::new(4.0, 1.0, 7.0);
        let room = data.add_inside_model(0, 31024, world, 90.0, bottom(31024)).unwrap();
        let chair = data.add_inside_model(0, 41100, world, 0.0, -0.4).unwrap();
        let door = data.add_inside_model(0, 9003, world, 0.0, 0.0).unwrap();
        let lamp = data.add_inside_flat(0, TextureKey::new(210, 1), world).unwrap();
        let person = data.add_inside_flat(0, TextureKey::new(182, 5), world).unwrap();
        assert_eq!(
            [room, chair, door, lamp, person],
            [
                InsidePart::Model(2),
                InsidePart::Model(3),
                InsidePart::Door(1),
                InsidePart::Flat(1),
                InsidePart::Person(1)
            ]
        );
        let inside = &data.buildings[0].interior;
        assert_eq!(
            (inside.models[2].object_type, inside.models[3].object_type),
            (ROOM_OBJECT_TYPE, PROP_OBJECT_TYPE)
        );
        assert_eq!(inside.doors[1].model_index, 3);
        assert_eq!(inside.people[1].flags, PERSON_FLAGS);
        let mut bottoms = |model_id: u32| if model_id == 41100 { -0.4 } else { bottom(model_id) };
        for part in [room, chair, door, lamp, person] {
            assert!(near(part_position(inside, part, &mut bottoms).unwrap(), world), "{part:?}");
        }
        assert!((inside.to_interior().models[2].yaw_degrees.rem_euclid(360.0) - 90.0).abs() < 0.01);
        assert!(!data.has_shared_record_offsets());
    }

    #[test]
    fn names_prefabs_and_lists_follow_their_parts() {
        let mut data = sample();
        let prefab = PrefabMember { instance: 3, name: "Corner".to_string() };
        let folder = ObjectFolder { id: 1, name: "By the door".to_string() };
        let inside = &mut data.buildings[0].interior;
        assert_eq!(inside.new_prefab_instance(), 1);
        for part in [InsidePart::Flat(0), InsidePart::Model(1)] {
            inside.change_note(part, |note| note.prefab = Some(prefab.clone()));
        }
        inside.change_note(InsidePart::Person(0), |note| note.name = Some("Innkeeper".to_string()));
        inside.change_note(InsidePart::Model(1), |note| note.folder = Some(folder.clone()));
        // Kept in the order of the parts, however they were added.
        let noted: Vec<InsidePart> = inside.notes.iter().map(|note| note.part).collect();
        assert_eq!(noted, [InsidePart::Model(1), InsidePart::Flat(0), InsidePart::Person(0)]);

        // Copies of the prefab are a prefab of their own, in the same list.
        let copied = [InsidePart::Model(1), InsidePart::Flat(0), InsidePart::Person(0)];
        let copies = data.duplicate_inside_parts(0, &copied, Vec3::X).unwrap();
        assert_eq!(copies, [InsidePart::Model(2), InsidePart::Flat(1), InsidePart::Person(1)]);
        let inside = &mut data.buildings[0].interior;
        let instance = |inside: &RmbObjects, part| inside.note(part)?.prefab.as_ref().map(|it| it.instance);
        assert_eq!(instance(inside, copies[0]), Some(4));
        assert_eq!(instance(inside, copies[1]), Some(4));
        assert_eq!(instance(inside, InsidePart::Model(1)), Some(3));
        assert_eq!(inside.note(copies[0]).unwrap().folder.as_ref(), Some(&folder));
        assert_eq!(inside.note(copies[2]).unwrap().name.as_deref(), Some("Innkeeper"));

        // The parts after one taken out move up, and their notes with them.
        remove_parts(inside, &[InsidePart::Model(0), InsidePart::Flat(0)]);
        assert_eq!(instance(inside, InsidePart::Model(0)), Some(3));
        assert_eq!(instance(inside, InsidePart::Model(1)), Some(4));
        assert_eq!(instance(inside, InsidePart::Flat(0)), Some(4));
        assert_eq!(inside.notes.len(), 5);

        // So they do when every copy of a model is taken out of the cell.
        let room = data.add_inside_model(0, 31006, Vec3::ZERO, 0.0, 0.0).unwrap();
        data.buildings[0].interior.change_note(room, |note| note.name = Some("Hall".to_string()));
        assert_eq!(data.remove_model(41005), 2);
        let inside = &mut data.buildings[0].interior;
        assert_eq!(inside.note(InsidePart::Model(0)).unwrap().name.as_deref(), Some("Hall"));

        // Nothing left to keep of a part leaves no note.
        inside.change_note(InsidePart::Model(0), |note| note.name = None);
        assert!(inside.note(InsidePart::Model(0)).is_none());
    }

    #[test]
    fn an_exit_stands_just_inside_the_door_facing_it() {
        // A room whose exit is on its back wall, looking into the room.
        let exit = DoorFace { center: Vec3::new(0.5, 1.2, -3.0), bottom: 0.1, facing: Vec3::Z };
        for facing in [Vec3::X, Vec3::NEG_X, Vec3::Z, Vec3::NEG_Z] {
            let entrance = DoorFace { center: Vec3::new(10.0, 4.4, 5.0), bottom: 3.2, facing };
            let (position, yaw) = exit_placement(&exit, &entrance);
            let turn = Quat::from_rotation_y(yaw.to_radians());
            let placed = position + turn * exit.center;
            let wanted = entrance.center - facing * EXIT_SET_BACK;
            assert!(near(Vec3::new(placed.x, 0.0, placed.z), Vec3::new(wanted.x, 0.0, wanted.z)), "{facing}");
            assert!((position.y + exit.bottom - entrance.bottom).abs() < 1e-4, "bottoms level");
            assert!((turn * exit.facing).dot(facing) < -0.999, "the exit faces the door");
            // The room lies inside the building.
            assert!((position - placed).dot(facing) < 0.0, "{facing}");
            assert!((0.0..360.0).contains(&yaw));
        }
    }

    #[test]
    fn copies_and_whole_insides_get_record_offsets_of_their_own() {
        let mut data = sample();
        for part in [InsidePart::Model(1), InsidePart::Door(0), InsidePart::Flat(0), InsidePart::Person(0)] {
            let copy = data.duplicate_inside_part(0, part, Vec3::X).unwrap();
            assert_ne!(copy, part);
        }
        assert!(!data.has_shared_record_offsets());
        let inside = &data.buildings[0].interior;
        assert_eq!(
            (inside.models.len(), inside.doors.len(), inside.flats.len(), inside.people.len()),
            (3, 2, 2, 2)
        );
        assert_eq!(inside.flats[1].position.x, inside.flats[0].position.x + 40);

        // A second building gets a copy of the first's inside.
        let copied = data.buildings[0].interior.clone();
        data.buildings.push(RmbBuildingRecord::default());
        data.set_inside(1, copied.clone()).unwrap();
        assert!(!data.has_shared_record_offsets());
        assert_eq!(data.buildings[1].interior.models, copied.models);

        let mut inside = data.buildings[0].interior.clone();
        remove_parts(
            &mut inside,
            &[InsidePart::Model(0), InsidePart::Person(1), InsidePart::Model(2), InsidePart::Model(0)],
        );
        assert_eq!((inside.models.len(), inside.people.len()), (1, 1));
        assert_eq!(inside.models[0].model_id, 41005);
        assert!(data.add_inside_flat(5, TextureKey::new(210, 1), Vec3::ZERO).is_err());
    }
}
