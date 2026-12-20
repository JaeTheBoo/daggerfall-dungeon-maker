//! Editable scene representation of one RDB room block.
//!
//! A [`Scene`] is a flat list of [`SceneObject`]s in world space, built from
//! a single RDB block placed at the world origin. Each object remembers which
//! of the block's object lists it came from so the outliner can group them.

use glam::{EulerRot, Mat4, Quat, Vec3};

use crate::arena2::{
    native_to_world, Arena2Library, RdbBlock, RdbObjectKind, TextureKey, NATIVE_ROTATION_UNITS_PER_DEGREE,
    RDB_BLOCK_SIDE, WORLD_SCALE,
};
use crate::encounters::Enemy;

/// Texture archive containing editor markers (enemy spawns, start points, quest markers).
pub const MARKER_TEXTURE_ARCHIVE: u16 = 199;

/// Record of the start marker. Every cell has one; it also holds the cell's water level.
pub const START_MARKER_RECORD: u8 = 10;
/// Native units of water depth per step of the start marker's water byte.
const WATER_LEVEL_STEP: i32 = 8;

/// Record of the enter marker, where Daggerfall Unity puts the player who
/// comes in through the entrance (the start marker when there is none).
pub const ENTER_MARKER_RECORD: u8 = 8;
/// Records of the quest marker and the quest item marker, where quests put
/// the people, enemies and items they place in a dungeon.
pub const QUEST_MARKER_RECORD: u8 = 11;
pub const QUEST_ITEM_MARKER_RECORD: u8 = 18;

/// Record of the editor marker that the game replaces with a random enemy.
pub const RANDOM_ENEMY_MARKER_RECORD: u8 = 15;

/// Texture archive of fixed treasure piles, which the game fills with loot.
pub const FIXED_TREASURE_TEXTURE_ARCHIVE: u16 = 216;

/// Model tags of the doors Daggerfall Unity lays out as action doors.
pub const ACTION_DOOR_TAGS: [&str; 4] = ["DOR", "DDR", "NEW", "CAV"];
/// The red brick door, which Daggerfall Unity never makes an action door,
/// although Daggerfall's cells tag it as one.
pub const RED_BRICK_DOOR_MODEL_ID: u32 = 72100;
/// Tapestries and banners, which Daggerfall Unity gives no collision so the
/// player cannot get stuck behind them.
pub const TAPESTRY_MODEL_IDS: std::ops::RangeInclusive<u32> = 42500..=42571;

/// Smallest and largest scale an object can have, along each axis.
pub const SCALE_RANGE: std::ops::RangeInclusive<f32> = 0.05..=20.0;

/// Record of the editor marker that the game replaces with the enemy stored in it.
pub const FIXED_ENEMY_MARKER_RECORD: u8 = 16;
/// Enemy id that switches a fixed enemy marker off.
pub const NO_ENEMY_ID: u8 = 99;
/// Action value that makes a fixed enemy passive.
const PASSIVE_ACTION: u8 = 99;
/// Flag bits giving a human enemy's gender.
const FEMALE_FLAG: u16 = 1;
const MALE_FLAG: u16 = 2;

/// Extra data stored with a flat in an RDB block. Kept as read so it is not
/// lost when a cell is copied and saved; for fixed enemy markers it says which
/// enemy appears (see [`FixedEnemy`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FlatData {
    /// Raw flag bits; the gender of a human enemy.
    pub flags: u16,
    /// For fixed enemy markers, the enemy id (low byte); for other flats, a faction id.
    pub faction_or_mobile_id: u16,
    /// Action byte; 99 makes a fixed enemy passive.
    pub action: u8,
}

/// The gender of a human enemy, as stored in a fixed enemy marker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnemyGender {
    /// The game picks one.
    Either,
    Female,
    Male,
}

impl EnemyGender {
    pub const ALL: [Self; 3] = [Self::Either, Self::Female, Self::Male];

    pub fn name(self) -> &'static str {
        match self {
            Self::Either => "Either",
            Self::Female => "Female",
            Self::Male => "Male",
        }
    }

    /// The gender stored in a flat's flag bits.
    fn from_flags(flags: u16) -> Self {
        if flags & FEMALE_FLAG != 0 {
            Self::Female
        } else if flags & MALE_FLAG != 0 {
            Self::Male
        } else {
            Self::Either
        }
    }

    /// The flag bits for this gender.
    fn flags(self) -> u16 {
        match self {
            Self::Either => 0,
            Self::Female => FEMALE_FLAG,
            Self::Male => MALE_FLAG,
        }
    }
}

/// What a fixed enemy marker spawns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FixedEnemy {
    /// Enemy id; only the low byte is used, the game ignores the rest. 99 spawns nothing.
    pub mobile_id: u8,
    /// Passive enemies only attack when provoked.
    pub passive: bool,
    /// Gender of a human enemy; ignored for monsters.
    pub gender: EnemyGender,
}

impl FixedEnemy {
    /// The enemy, or `None` if the marker is switched off or names an unknown enemy.
    pub fn enemy(self) -> Option<Enemy> {
        (!self.is_switched_off()).then(|| Enemy::from_mobile_id(u16::from(self.mobile_id))).flatten()
    }

    /// Whether the marker spawns nothing (enemy id 99).
    pub fn is_switched_off(self) -> bool {
        self.mobile_id == NO_ENEMY_ID
    }

    /// What appears, for example "Orc Sergeant".
    pub fn description(self) -> String {
        match self.enemy() {
            Some(enemy) => enemy.name().to_string(),
            None if self.is_switched_off() => "Nothing (marker switched off)".to_string(),
            None => format!("Unknown enemy {}", self.mobile_id),
        }
    }

    /// Gender of a human enemy; `None` for monsters, which have none.
    pub fn human_gender(self) -> Option<EnemyGender> {
        self.enemy().filter(|enemy| enemy.is_human()).map(|_| self.gender)
    }
}

/// Model of the door that leads out of a dungeon.
///
/// Many RDB blocks contain this door, but the game only keeps it in a dungeon's
/// starting block and removes it from every other block (as Daggerfall Unity does).
pub const EXIT_DOOR_MODEL_ID: u32 = 70300;

/// Group index of objects outside the cell's quarters: those placed before
/// placed objects joined the quarter they are in. New objects never get it.
pub const ADDED_OBJECTS_GROUP: usize = usize::MAX;

/// Side of the squares Daggerfall lists a cell's objects by, in native units:
/// a quarter of the cell.
const QUARTER_SIDE_NATIVE: i32 = 1024;
/// Squares along each side of the grid of object lists. A cell covers the
/// first two; objects past its north or east edge fall in the others.
const QUARTER_GRID_WIDTH: usize = 4;

/// The object list (group index) Daggerfall puts an object at `position` in:
/// the 25.6 m square of the cell it is in, counted west to east, then south
/// to north, in a grid four squares wide. A cell's own squares are 0 and 1
/// (south) and 4 and 5 (north); an object on or past its north or east edge
/// is in a square beyond them. Positions past the grid count as its last square.
pub fn quarter_of(position: Vec3) -> usize {
    let square = |world: f32| {
        let native = (world / WORLD_SCALE).round() as i32;
        native.div_euclid(QUARTER_SIDE_NATIVE).clamp(0, QUARTER_GRID_WIDTH as i32 - 1) as usize
    };
    square(position.x) + QUARTER_GRID_WIDTH * square(position.z)
}

/// Human readable name of an object group: the quarter of the cell it holds,
/// for example "North-west quarter".
pub fn group_label(group_index: usize) -> String {
    if group_index == ADDED_OBJECTS_GROUP {
        return "Added objects".to_string();
    }
    let (column, row) = (group_index % QUARTER_GRID_WIDTH, group_index / QUARTER_GRID_WIDTH);
    let west_east = if column == 0 { "west" } else { "east" };
    match (column, row) {
        (0 | 1, 0) => format!("South-{west_east} quarter"),
        (0 | 1, 1) => format!("North-{west_east} quarter"),
        (0 | 1, _) => format!("Past the north edge, {west_east} (list {group_index})"),
        (_, 0) => format!("Past the east edge, south (list {group_index})"),
        (_, 1) => format!("Past the east edge, north (list {group_index})"),
        _ => format!("Past the north-east corner (list {group_index})"),
    }
}

/// Name given to model objects until the user renames them, for example "Model 70300".
///
/// Objects that still have this name are listed under the model's
/// [display name](crate::custom_names::CustomNames::model_label) instead.
pub fn default_model_object_name(model_id: u32) -> String {
    format!("Model {model_id}")
}

/// Identifies an object within its cell. It stays the same while the cell is
/// edited, so actions can link objects together.
pub type ObjectId = u32;

/// An action attached to a model or flat: what it does when triggered.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ObjectAction {
    /// What the action does; see [`action_type_name`].
    pub action_type: u8,
    /// Direction of movement (1-6, see [`axis_name`]), or an amount for some action types.
    pub axis: u8,
    pub duration: u16,
    pub magnitude: u16,
}

/// Settings a model placement can have besides its position and rotation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ModelData {
    /// Trigger type (low 4 bits) and, for doors, starting lock index (bits 4 and up).
    pub trigger_and_lock: u32,
    /// Sound played by the action.
    pub sound: u8,
    /// The model's action, if it has one.
    pub action: Option<ObjectAction>,
}

impl ModelData {
    /// What sets the action off; see [`trigger_name`].
    pub fn trigger(&self) -> u32 {
        self.trigger_and_lock & 0x0f
    }

    /// Index into [`STARTING_LOCKS`].
    pub fn lock_index(&self) -> u32 {
        self.trigger_and_lock >> 4
    }

    pub fn set_trigger(&mut self, trigger: u32) {
        self.trigger_and_lock = (self.trigger_and_lock & !0x0f) | (trigger & 0x0f);
    }

    pub fn set_lock_index(&mut self, lock_index: u32) {
        self.trigger_and_lock = (self.trigger_and_lock & 0x0f) | (lock_index << 4);
    }
}

/// Settings a light can have besides its position and radius.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LightData {
    /// Two values of unknown meaning, kept as read.
    pub unknown_1: u32,
    pub unknown_2: u32,
}

/// Lock strengths a door can start with, indexed by [`ModelData::lock_index`].
pub const STARTING_LOCKS: [u8; 16] = [0, 2, 4, 6, 8, 10, 12, 14, 16, 18, 20, 25, 30, 50, 128, 255];

/// Trigger types: what sets an action off. From Daggerfall Unity's notes.
pub const TRIGGER_TYPES: [(u32, &str); 9] = [
    (0x00, "None"),
    (0x01, "Walk on it"),
    (0x02, "Click it"),
    (0x03, "Bump into it"),
    (0x05, "Attack it"),
    (0x06, "Click it (door)"),
    (0x08, "Click, attack or bump"),
    (0x09, "Walk on it (2)"),
    (0x0A, "Door opens or closes"),
];

/// Action types: what an action does. From Daggerfall Unity, which leaves several unknown.
pub const ACTION_TYPES: [(u8, &str); 31] = [
    (0x00, "None"),
    (0x01, "Move"),
    (0x02, "Slide −X"),
    (0x03, "Slide +X"),
    (0x04, "Slide up"),
    (0x05, "Slide down"),
    (0x06, "Slide −Z"),
    (0x07, "Slide +Z"),
    (0x08, "Rotate"),
    (0x09, "Cast spell"),
    (0x0B, "Show text"),
    (0x0C, "Show text and ask"),
    (0x0E, "Teleport to linked object"),
    (0x10, "Lock door"),
    (0x11, "Unlock door"),
    (0x12, "Unlock and open door"),
    (0x14, "Close door"),
    (0x15, "Hurt (random)"),
    (0x16, "Hurt (level × magnitude)"),
    (0x17, "Hurt (level × magnitude) 23"),
    (0x18, "Hurt (level × magnitude) 24"),
    (0x19, "Hurt (level × magnitude) 25"),
    (0x1A, "Poison"),
    (0x1B, "Unknown 27"),
    (0x1C, "Drain magicka"),
    (0x1D, "Dialogue"),
    (0x1E, "Activate linked object"),
    (0x1F, "Set quest variable"),
    (0x20, "Unknown 32"),
    (0x32, "Unknown 50"),
    (0x63, "Door text / passive enemy"),
];

/// Axis values of movement actions.
pub const AXES: [(u8, &str); 7] =
    [(0, "None"), (1, "−X"), (2, "+X"), (3, "−Y"), (4, "+Y"), (5, "−Z"), (6, "+Z")];

/// Action type that opens (and unlocks) a door, which then swings open.
pub const OPEN_DOOR_ACTION: u8 = 0x12;
/// Action types that move their object along an axis, and that turn it.
const MOVE_ACTION: u8 = 0x01;
const ROTATE_ACTION: u8 = 0x08;
/// How a door swings open: degrees around its own vertical axis, over this many seconds.
pub const DOOR_OPEN_DEGREES: f32 = -90.0;
pub const DOOR_OPEN_SECONDS: f32 = 1.5;
/// Action durations are stored in 1/20 s.
const ACTION_TICKS_PER_SECOND: f32 = 20.0;
/// The slide action types (2-7) always take 50 ticks, and move `axis × 8` game units.
const SLIDE_TICKS: f32 = 50.0;
const SLIDE_UNITS_PER_AXIS_STEP: f32 = 8.0;

/// How an action moves its object when triggered, as Daggerfall Unity plays it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ActionMotion {
    /// Movement in world units.
    pub translation: Vec3,
    /// Turn in degrees around the object's own X, Y and Z axes.
    pub rotation_degrees: Vec3,
    /// How long the movement takes, at a steady speed.
    pub seconds: f32,
}

impl ActionMotion {
    /// A door swinging open.
    pub fn door_swing() -> Self {
        Self {
            translation: Vec3::ZERO,
            rotation_degrees: Vec3::new(0.0, DOOR_OPEN_DEGREES, 0.0),
            seconds: DOOR_OPEN_SECONDS,
        }
    }
}

impl ObjectAction {
    /// How the action moves its object, or `None` for actions that do not move
    /// it (doors opened by an action swing open separately; see [`ActionMotion::door_swing`]).
    ///
    /// Follows Daggerfall Unity: Move goes `magnitude` game units along the axis,
    /// the slide types go `axis × 8` units in their own direction over 2.5 s, and
    /// Rotate turns by `magnitude` rotation units (2048 per turn) around the axis.
    pub fn motion(&self) -> Option<ActionMotion> {
        // Direction of movement for axis codes 1-6 (−X, +X, −Y, +Y, −Z, +Z), as Daggerfall Unity moves them.
        let move_direction = |axis: u8| match axis {
            1 => Some(Vec3::X),
            2 => Some(-Vec3::X),
            3 => Some(-Vec3::Y),
            4 => Some(Vec3::Y),
            5 => Some(Vec3::Z),
            6 => Some(-Vec3::Z),
            _ => None,
        };
        let seconds = f32::from(self.duration) / ACTION_TICKS_PER_SECOND;
        let magnitude = f32::from(self.magnitude);
        match self.action_type {
            0x01 => Some(ActionMotion {
                translation: move_direction(self.axis)? * magnitude * WORLD_SCALE,
                rotation_degrees: Vec3::ZERO,
                seconds,
            }),
            0x02..=0x07 => {
                // Each slide type has a fixed direction; its axis value is the distance.
                let axis = [2, 1, 4, 3, 6, 5][usize::from(self.action_type - 2)];
                let distance = f32::from(self.axis) * SLIDE_UNITS_PER_AXIS_STEP;
                Some(ActionMotion {
                    translation: move_direction(axis)? * distance * WORLD_SCALE,
                    rotation_degrees: Vec3::ZERO,
                    seconds: SLIDE_TICKS / ACTION_TICKS_PER_SECOND,
                })
            }
            0x08 => {
                let turn = magnitude / NATIVE_ROTATION_UNITS_PER_DEGREE;
                let rotation_degrees = match self.axis {
                    1 => Vec3::new(-turn, 0.0, 0.0),
                    2 => Vec3::new(turn, 0.0, 0.0),
                    3 => Vec3::new(0.0, -turn, 0.0),
                    4 => Vec3::new(0.0, turn, 0.0),
                    5 => Vec3::new(0.0, 0.0, -turn),
                    6 => Vec3::new(0.0, 0.0, turn),
                    _ => return None,
                };
                Some(ActionMotion { translation: Vec3::ZERO, rotation_degrees, seconds })
            }
            _ => None,
        }
    }

    /// How the action moves a model tagged `model_tag` (its tag in
    /// Daggerfall's cells, such as `WHE`), as Daggerfall Unity plays it.
    ///
    /// Daggerfall Unity does not always follow the stored axis. Wheels
    /// (`WHE`, for example in Direnni Tower) always spin a full turn around
    /// their own Y axis, their axle, and coffin lids (`LID`) always turn 90°
    /// around their own −Z axis, whatever their action says. And it reads a
    /// few single objects' unusual axis values its own way: a trap (`TRP`)
    /// with axis 13, and the turning crossing (`C0E`, axis 12) and portcullis
    /// (`C0X`, axis 11) in Orsinium's traps corridor.
    pub fn model_motion(&self, model_tag: Option<&str>) -> Option<ActionMotion> {
        let mut action = *self;
        match (action.action_type, action.axis, model_tag) {
            (ROTATE_ACTION, 13, Some("TRP")) => {
                action.axis = 2;
                action.magnitude = 400;
            }
            (ROTATE_ACTION, 12, Some("C0E")) => {
                action.axis = 3;
                action.duration = 0;
            }
            (MOVE_ACTION, 11, Some("C0X")) => action.axis = 3,
            _ => {}
        }
        let mut motion = action.motion()?;
        match model_tag {
            Some("WHE") => motion.rotation_degrees = Vec3::new(0.0, -360.0, 0.0),
            Some("LID") => motion.rotation_degrees = Vec3::new(0.0, 0.0, -90.0),
            _ => {}
        }
        Some(motion)
    }
}

impl SceneObject {
    /// The object moved `fraction` (0 to 1) of the way through `motion`.
    pub fn moved_by(&self, motion: &ActionMotion, fraction: f32) -> SceneObject {
        let mut moved = self.clone();
        moved.position += motion.translation * fraction;
        if motion.rotation_degrees != Vec3::ZERO {
            let turn = motion.rotation_degrees * fraction * (std::f32::consts::PI / 180.0);
            // Actions turn objects around their own axes.
            let rotation = self.rotation() * Quat::from_euler(EulerRot::ZXY, turn.z, turn.x, turn.y);
            let (z, x, y) = rotation.to_euler(EulerRot::ZXY);
            moved.rotation_degrees = Vec3::new(x, y, z) * (180.0 / std::f32::consts::PI);
        }
        moved
    }
}

/// How far, in world units, an object may reach past its cell's square before
/// it counts as outside it (allowing for rounding in Daggerfall's own cells).
pub const OUTSIDE_CELL_TOLERANCE: f32 = 0.05;

impl SceneObject {
    /// How far the object reaches outside its cell's square (the
    /// [`RDB_BLOCK_SIDE`] square from the origin), sideways, in world units; 0
    /// when it is inside. `bounds` is the model's own bounding box (minimum and
    /// maximum corner); without it only the object's position counts.
    pub fn distance_outside_cell(&self, bounds: Option<(Vec3, Vec3)>) -> f32 {
        let points: Vec<Vec3> = match bounds {
            Some((minimum, maximum)) => {
                let matrix = self.model_matrix();
                (0..8)
                    .map(|corner| {
                        let pick =
                            |bit: usize, low: f32, high: f32| if corner & bit == 0 { low } else { high };
                        matrix.transform_point3(Vec3::new(
                            pick(1, minimum.x, maximum.x),
                            pick(2, minimum.y, maximum.y),
                            pick(4, minimum.z, maximum.z),
                        ))
                    })
                    .collect()
            }
            None => vec![self.position],
        };
        points
            .iter()
            .flat_map(|point| [-point.x, point.x - RDB_BLOCK_SIDE, -point.z, point.z - RDB_BLOCK_SIDE])
            .fold(0.0, f32::max)
    }
}

/// Name of trigger type `trigger`, or "Unknown n".
pub fn trigger_name(trigger: u32) -> String {
    TRIGGER_TYPES
        .iter()
        .find(|(value, _)| *value == trigger)
        .map_or_else(|| format!("Unknown {trigger}"), |(_, name)| (*name).to_string())
}

/// Name of action type `action_type`, or "Unknown n".
pub fn action_type_name(action_type: u8) -> String {
    ACTION_TYPES
        .iter()
        .find(|(value, _)| *value == action_type)
        .map_or_else(|| format!("Unknown {action_type}"), |(_, name)| (*name).to_string())
}

/// Name of axis value `axis`; other values are amounts used by some action types.
pub fn axis_name(axis: u8) -> String {
    AXES.iter()
        .find(|(value, _)| *value == axis)
        .map_or_else(|| format!("Value {axis}"), |(_, name)| (*name).to_string())
}

/// What an action reads its object's sound number as, besides the sound it
/// plays (Daggerfall Unity's `DaggerfallAction` takes both from the same byte).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionNumberUse {
    /// "Cast spell": the spell of `SPELLS.STD` with this number.
    Spell,
    /// "Show text": text record 8600 + the number, shown in a box.
    Message,
    /// "Show text and ask": text record 5400 + the number, a question the
    /// player must answer to set the next object off.
    Question,
    /// Door text: text record 7700 + the number, shown the first time the
    /// door is clicked; 0 for none.
    DoorMessage,
    /// "Hurt (random)": the damage is at least the magnitude and less than
    /// this number, times the player's level.
    MostDamage,
}

impl ActionNumberUse {
    /// What `action_type` reads the sound number as, if anything.
    pub fn of(action_type: u8) -> Option<Self> {
        match action_type {
            0x09 => Some(Self::Spell),
            0x0B => Some(Self::Message),
            0x0C => Some(Self::Question),
            0x63 => Some(Self::DoorMessage),
            0x15 => Some(Self::MostDamage),
            _ => None,
        }
    }

    /// The first text record of the action's messages, for those that show one.
    pub fn first_text_record(self) -> Option<u16> {
        match self {
            Self::Message => Some(8600),
            Self::Question => Some(5400),
            Self::DoorMessage => Some(7700),
            Self::Spell | Self::MostDamage => None,
        }
    }

    /// The text record the action shows for `number`, as Daggerfall Unity
    /// picks it, or `None` if it shows none. Door texts 1 to 4 all show
    /// record 7705 (the only one spelt right), and the door texts whose
    /// records are missing or misplaced show nothing.
    pub fn text_record(self, number: u8) -> Option<u16> {
        let record = self.first_text_record()? + u16::from(number);
        match (self, record) {
            (Self::DoorMessage, 7700 | 7706 | 7711 | 7712 | 7715 | 7717 | 7719) => None,
            (Self::DoorMessage, 7701..=7704) => Some(7705),
            _ => Some(record),
        }
    }
}

/// The answers Daggerfall Unity accepts to the questions of "Show text and
/// ask" actions, by text record. Questions not listed have no answer.
pub const QUESTION_ANSWERS: [(u16, &[&str]); 5] = [
    (5404, &["bow", "bow arrow", "crossbow", "bows", "crossbows"]),
    (5406, &["one", "1"]),
    (5423, &["benefactor", "the benefactor"]),
    (5424, &["shut up", "shutup", "shaddup"]),
    (5464, &["yes", "ok", "i agree", "y", "agreed", "done", "fine", "okay", "sure", "yep"]),
];

/// The least and most damage a "Hurt (random)" action does, before it is
/// multiplied by the player's level: Daggerfall Unity picks a whole number
/// from the magnitude up to, but not including, the sound number.
pub fn random_hurt_range(magnitude: u16, number: u8) -> (u16, u16) {
    let least = magnitude.max(1);
    let most = u16::from(number).max(1).saturating_sub(1).max(least);
    (least, most)
}

/// What kind of thing a [`SceneObject`] represents.
#[derive(Debug, Clone, PartialEq)]
pub enum SceneObjectKind {
    /// A 3D model from `ARCH3D.BSA`.
    Model {
        /// Model record identifier.
        model_id: u32,
        /// Trigger, lock, sound and action.
        data: ModelData,
    },
    /// A camera facing billboard sprite.
    Flat {
        /// Texture shown on the billboard.
        texture: TextureKey,
        /// Extra data kept from the game data, such as the enemy of a fixed enemy marker.
        data: FlatData,
    },
    /// A point light.
    Light {
        /// Radius of influence in world units.
        radius: f32,
        /// Values kept from the game data.
        data: LightData,
    },
}

/// A single editable object.
#[derive(Debug, Clone, PartialEq)]
pub struct SceneObject {
    /// Identifies the object within its cell.
    pub id: ObjectId,
    /// Display name used in the outliner.
    pub name: String,
    /// Index of the RDB object list the object was loaded from.
    pub group_index: usize,
    /// Object type and type specific data.
    pub kind: SceneObjectKind,
    /// World space position.
    pub position: Vec3,
    /// Rotation in degrees around the X, Y and Z axes (applied Y, then X, then Z).
    pub rotation_degrees: Vec3,
    /// Hidden objects are not drawn and cannot be picked in the viewport.
    pub visible: bool,
    /// The object this one's action triggers next, if any.
    pub next: Option<ObjectId>,
    /// Its size along its own X, Y and Z axes, if it is scaled (1 is its
    /// usual size). Flats use X for their width and Y for their height. Only a
    /// `.dfmod` can show it in the game; see [`SceneObject::scale_blocker`].
    pub scale: Option<Vec3>,
    /// The placed prefab the object is part of, if it is. The editor only:
    /// the game sees the objects of a prefab as any others.
    pub prefab: Option<PrefabMember>,
    /// The object list the user put it in (a folder in the outliner), if any.
    /// The editor only, like prefabs.
    pub folder: Option<ObjectFolder>,
}

/// An object list the user made: a folder of objects in the outliner, to keep
/// a cell organised. Each object is in at most one. The game never sees them;
/// it lists a cell's objects by quarter (see [`quarter_of`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectFolder {
    /// Tells this list from the cell's others (see [`Scene::new_folder_id`]).
    pub id: u32,
    pub name: String,
}

/// Marks an object as part of a prefab placed in a cell. The objects of one
/// placed prefab are selected, moved and deleted together, and cannot be
/// changed one by one until the prefab is broken up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrefabMember {
    /// Tells this placed prefab from the cell's others (see [`Scene::new_prefab_instance`]).
    pub instance: u32,
    /// The prefab's name, kept with it so it outlives the prefab's place in the menu.
    pub name: String,
}

impl SceneObject {
    /// Its scale: [`SceneObject::scale`], or 1 along each axis when it has none.
    pub fn scale_or_one(&self) -> Vec3 {
        self.scale.unwrap_or(Vec3::ONE)
    }

    /// How much its billboard is stretched, across and up, if it is a flat.
    pub fn billboard_scale(&self) -> glam::Vec2 {
        self.scale_or_one().truncate()
    }

    /// Why the object cannot be scaled in the game, if it cannot. Daggerfall
    /// Unity gives these objects their own behaviour as it lays a cell out,
    /// which a scaled copy (see [`crate::export::scale_script`]) would lose.
    /// `linked` says whether another object's action links to this one, and
    /// `model_tag` is a model's tag in Daggerfall's cells.
    pub fn scale_blocker(&self, linked: bool, model_tag: Option<&str>) -> Option<&'static str> {
        match &self.kind {
            SceneObjectKind::Light { .. } => return Some("Lights cannot be scaled"),
            SceneObjectKind::Model { model_id, .. } => {
                if *model_id == EXIT_DOOR_MODEL_ID {
                    return Some("The exit door cannot be scaled");
                }
                if *model_id != RED_BRICK_DOOR_MODEL_ID
                    && model_tag.is_some_and(|tag| ACTION_DOOR_TAGS.contains(&tag))
                {
                    return Some("Doors cannot be scaled: the game makes them open and close");
                }
            }
            SceneObjectKind::Flat { texture, data } => {
                if texture.archive == MARKER_TEXTURE_ARCHIVE {
                    return Some("Markers cannot be scaled");
                }
                if texture.archive == FIXED_TREASURE_TEXTURE_ARCHIVE {
                    return Some("Treasure cannot be scaled: the game turns it into loot");
                }
                if crate::catalog::PEOPLE_FLAT_ARCHIVES.contains(&texture.archive) {
                    return Some("People cannot be scaled: the game makes them NPCs that quests can use");
                }
                if data.action != 0 {
                    return Some("Flats with an action cannot be scaled");
                }
            }
        }
        if self.has_action() {
            return Some("Objects with an action cannot be scaled");
        }
        if self.next.is_some() || linked {
            return Some("Objects linked to other objects' actions cannot be scaled");
        }
        None
    }

    /// Whether the object can have an action: models and flats, but not lights.
    pub fn can_have_action(&self) -> bool {
        !matches!(self.kind, SceneObjectKind::Light { .. })
    }

    /// Makes the object's action trigger `target`. A model without an action
    /// gets an empty one, for its type to be chosen afterwards.
    pub fn tie_action_to(&mut self, target: ObjectId) {
        if let SceneObjectKind::Model { data, .. } = &mut self.kind {
            data.action.get_or_insert_with(ObjectAction::default);
        }
        self.next = Some(target);
    }

    /// Removes the object's action and its link.
    pub fn remove_action(&mut self) {
        match &mut self.kind {
            SceneObjectKind::Model { data, .. } => data.action = None,
            SceneObjectKind::Flat { data, .. } => data.action = 0,
            SceneObjectKind::Light { .. } => {}
        }
        self.next = None;
    }

    /// Whether the object is a model with an action.
    pub fn has_action(&self) -> bool {
        matches!(self.kind, SceneObjectKind::Model { data: ModelData { action: Some(_), .. }, .. })
    }

    /// Rotation of the object as a quaternion.
    ///
    /// Daggerfall applies yaw first, then pitch, then roll, which matches
    /// the transform order `Rz * Rx * Ry` used by Daggerfall Unity.
    pub fn rotation(&self) -> Quat {
        let radians = self.rotation_degrees * (std::f32::consts::PI / 180.0);
        Quat::from_euler(EulerRot::ZXY, radians.z, radians.x, radians.y)
    }

    /// Sets the rotation from `rotation`, rounding away floating point noise.
    pub fn set_rotation(&mut self, rotation: Quat) {
        let (z, x, y) = rotation.to_euler(EulerRot::ZXY);
        let round = |radians: f32| {
            let degrees = (radians.to_degrees() * 100.0).round() / 100.0;
            // Avoid showing "-0".
            if degrees == 0.0 {
                0.0
            } else {
                degrees
            }
        };
        self.rotation_degrees = Vec3::new(round(x), round(y), round(z));
    }

    /// Local-to-world transform of the object, with its scale.
    pub fn model_matrix(&self) -> Mat4 {
        Mat4::from_scale_rotation_translation(self.scale_or_one(), self.rotation(), self.position)
    }

    /// Whether the object is a copy of model `model_id`.
    pub fn is_model(&self, model_id: u32) -> bool {
        matches!(self.kind, SceneObjectKind::Model { model_id: id, .. } if id == model_id)
    }

    /// Returns `true` for the door model that leads out of a dungeon.
    pub fn is_exit_door(&self) -> bool {
        matches!(self.kind, SceneObjectKind::Model { model_id, .. } if model_id == EXIT_DOOR_MODEL_ID)
    }

    /// Returns `true` for model objects the user has not renamed.
    pub fn has_default_model_name(&self) -> bool {
        matches!(self.kind, SceneObjectKind::Model { model_id, .. } if self.name == default_model_object_name(model_id))
    }

    /// Returns `true` for flats that use the editor marker archive.
    pub fn is_marker(&self) -> bool {
        matches!(self.kind, SceneObjectKind::Flat { texture, .. } if texture.archive == MARKER_TEXTURE_ARCHIVE)
    }

    /// Returns `true` for the editor marker with record `record`, for example
    /// [`START_MARKER_RECORD`].
    pub fn is_marker_record(&self, record: u8) -> bool {
        matches!(self.kind, SceneObjectKind::Flat { texture, .. }
            if texture.archive == MARKER_TEXTURE_ARCHIVE && texture.record == record)
    }

    /// Returns `true` for markers the game replaces with a random enemy chosen by dungeon type.
    pub fn is_random_enemy_marker(&self) -> bool {
        matches!(self.kind, SceneObjectKind::Flat { texture, .. }
            if texture.archive == MARKER_TEXTURE_ARCHIVE && texture.record == RANDOM_ENEMY_MARKER_RECORD)
    }

    /// What a fixed enemy marker spawns; `None` for every other object.
    pub fn fixed_enemy(&self) -> Option<FixedEnemy> {
        match self.kind {
            SceneObjectKind::Flat { texture, data }
                if texture.archive == MARKER_TEXTURE_ARCHIVE
                    && texture.record == FIXED_ENEMY_MARKER_RECORD =>
            {
                Some(FixedEnemy {
                    mobile_id: (data.faction_or_mobile_id & 0xff) as u8,
                    passive: data.action == PASSIVE_ACTION,
                    gender: EnemyGender::from_flags(data.flags),
                })
            }
            _ => None,
        }
    }

    /// Makes a fixed enemy marker spawn `fixed_enemy`. Does nothing for other objects.
    ///
    /// Only the bits that hold the enemy, behaviour and gender change; the rest
    /// of the marker's data is kept as the game data had it.
    pub fn set_fixed_enemy(&mut self, fixed_enemy: FixedEnemy) {
        if self.fixed_enemy().is_none() {
            return;
        }
        let SceneObjectKind::Flat { data, .. } = &mut self.kind else { return };
        data.faction_or_mobile_id = (data.faction_or_mobile_id & 0xff00) | u16::from(fixed_enemy.mobile_id);
        data.action = if fixed_enemy.passive { PASSIVE_ACTION } else { 0 };
        data.flags = (data.flags & !(FEMALE_FLAG | MALE_FLAG)) | fixed_enemy.gender.flags();
    }

    /// Short type label for the user interface.
    pub fn kind_label(&self) -> &'static str {
        match self.kind {
            SceneObjectKind::Model { .. } if self.has_action() => "Action model",
            SceneObjectKind::Model { .. } => "Model",
            SceneObjectKind::Flat { .. } if self.is_marker() => "Marker",
            SceneObjectKind::Flat { .. } => "Flat",
            SceneObjectKind::Light { .. } => "Light",
        }
    }
}

/// A complete editable room.
#[derive(Debug, Clone, Default)]
pub struct Scene {
    /// RDB file name the room was loaded from, for example `N0000004.RDB`.
    pub block_name: String,
    /// Every object in the room.
    pub objects: Vec<SceneObject>,
}

impl Scene {
    /// Builds a scene from an RDB block, placing the block's corner at the world origin.
    ///
    /// Objects are numbered in block order, and action links (which the game
    /// stores as record offsets) become links between those numbers.
    pub fn from_rdb_block(block: &RdbBlock) -> Self {
        let id_of = |offset: i32| -> Option<ObjectId> {
            block.objects.iter().position(|object| object.offset == offset).map(|index| index as ObjectId + 1)
        };
        let objects = block
            .objects
            .iter()
            .enumerate()
            .map(|(index, object)| {
                let (name, kind, rotation_degrees, next) = match &object.kind {
                    RdbObjectKind::Model(model) => (
                        default_model_object_name(model.model_id),
                        SceneObjectKind::Model {
                            model_id: model.model_id,
                            data: ModelData {
                                trigger_and_lock: model.trigger_and_lock,
                                sound: model.sound,
                                action: model.action.map(|action| ObjectAction {
                                    action_type: action.action_type,
                                    axis: action.axis,
                                    duration: action.duration,
                                    magnitude: action.magnitude,
                                }),
                            },
                        },
                        // Native rotations turn the opposite way to world rotations. Subtracting
                        // from zero (rather than negating) avoids showing "-0" in the UI.
                        Vec3::ZERO - model.rotation.as_vec3() / NATIVE_ROTATION_UNITS_PER_DEGREE,
                        model.action.and_then(|action| id_of(action.next_offset)),
                    ),
                    RdbObjectKind::Flat(flat) => (
                        format!("Flat {}.{}", flat.texture.archive, flat.texture.record),
                        SceneObjectKind::Flat {
                            texture: flat.texture,
                            data: FlatData {
                                flags: flat.flags,
                                faction_or_mobile_id: flat.faction_or_mobile_id,
                                action: flat.action,
                            },
                        },
                        Vec3::ZERO,
                        id_of(flat.next_offset),
                    ),
                    RdbObjectKind::Light(light) => (
                        "Light".to_string(),
                        SceneObjectKind::Light {
                            radius: f32::from(light.radius) * WORLD_SCALE,
                            data: LightData { unknown_1: light.unknown_1, unknown_2: light.unknown_2 },
                        },
                        Vec3::ZERO,
                        None,
                    ),
                };

                // Daggerfall lists a cell's objects by the quarter they are in, in a grid
                // four lists wide (eight in a few cells); the editor numbers every
                // cell's quarters the same way, which keeps the lists' order.
                let position = native_to_world(object.position);
                SceneObject {
                    id: index as ObjectId + 1,
                    name,
                    group_index: quarter_of(position),
                    kind,
                    position,
                    rotation_degrees,
                    visible: true,
                    next,
                    scale: None,
                    prefab: None,
                    folder: None,
                }
            })
            .collect();

        Self { block_name: block.name.clone(), objects }
    }

    /// Why `objects[index]` cannot be scaled in the game, if it cannot (see
    /// [`SceneObject::scale_blocker`]). `model_tags` are Daggerfall's tags for models.
    pub fn scale_blocker(
        objects: &[SceneObject],
        index: usize,
        model_tags: &std::collections::HashMap<u32, String>,
    ) -> Option<&'static str> {
        let object = objects.get(index)?;
        let linked = objects
            .iter()
            .enumerate()
            .any(|(other, linking)| other != index && linking.next == Some(object.id));
        let tag = match object.kind {
            SceneObjectKind::Model { model_id, .. } => model_tags.get(&model_id).map(String::as_str),
            _ => None,
        };
        object.scale_blocker(linked, tag)
    }

    /// An id no object in the cell uses yet, for a new object.
    pub fn new_object_id(&self) -> ObjectId {
        self.objects.iter().map(|object| object.id).max().unwrap_or(0) + 1
    }

    /// A number no prefab placed in the cell uses yet, for a newly placed one.
    pub fn new_prefab_instance(&self) -> u32 {
        Self::prefab_instance_after(&self.objects)
    }

    /// A prefab number none of `objects` uses yet.
    pub fn prefab_instance_after(objects: &[SceneObject]) -> u32 {
        objects
            .iter()
            .filter_map(|object| object.prefab.as_ref())
            .map(|member| member.instance)
            .max()
            .unwrap_or(0)
            + 1
    }

    /// Indices of the objects of the placed prefab `instance`.
    pub fn prefab_members(&self, instance: u32) -> Vec<usize> {
        self.objects
            .iter()
            .enumerate()
            .filter(|(_, object)| object.prefab.as_ref().is_some_and(|member| member.instance == instance))
            .map(|(index, _)| index)
            .collect()
    }

    /// Indices of the objects of the placed prefab that object `index` is part
    /// of, `index` among them; just `index` if it is not part of one.
    pub fn prefab_of(&self, index: usize) -> Vec<usize> {
        match self.objects.get(index).and_then(|object| object.prefab.as_ref()) {
            Some(member) => self.prefab_members(member.instance),
            None => vec![index],
        }
    }

    /// `indices` with the rest of each placed prefab among them; the last one stays last.
    pub fn with_whole_prefabs(&self, indices: Vec<usize>) -> Vec<usize> {
        let in_prefab =
            |index: &usize| self.objects.get(*index).is_some_and(|object| object.prefab.is_some());
        if !indices.iter().any(in_prefab) {
            return indices;
        }
        let mut whole = Vec::with_capacity(indices.len());
        for &index in &indices {
            for member in self.prefab_of(index) {
                if !whole.contains(&member) {
                    whole.push(member);
                }
            }
        }
        // The one chosen last leads a move (it lands on the snap grid), so it stays last.
        if let Some(&last) = indices.last() {
            whole.retain(|&index| index != last);
            whole.push(last);
        }
        whole
    }

    /// The placed prefab `indices` are, when they are exactly the objects of
    /// one: its mark and its objects.
    pub fn as_one_prefab(&self, indices: &[usize]) -> Option<(PrefabMember, Vec<usize>)> {
        let member = self.objects.get(*indices.first()?)?.prefab.clone()?;
        let members = self.prefab_members(member.instance);
        (members.len() == indices.len() && indices.iter().all(|index| members.contains(index)))
            .then_some((member, members))
    }

    /// A number no object list of the cell uses yet, for a new one.
    pub fn new_folder_id(&self) -> u32 {
        self.objects
            .iter()
            .filter_map(|object| object.folder.as_ref())
            .map(|folder| folder.id)
            .max()
            .unwrap_or(0)
            + 1
    }

    /// The cell's object lists, oldest first.
    pub fn folders(&self) -> Vec<ObjectFolder> {
        let mut folders: Vec<ObjectFolder> = Vec::new();
        for folder in self.objects.iter().filter_map(|object| object.folder.as_ref()) {
            if !folders.iter().any(|known| known.id == folder.id) {
                folders.push(folder.clone());
            }
        }
        folders.sort_by_key(|folder| folder.id);
        folders
    }

    /// Indices of the objects in the object list `id`.
    pub fn folder_members(&self, id: u32) -> Vec<usize> {
        self.objects
            .iter()
            .enumerate()
            .filter(|(_, object)| object.folder.as_ref().is_some_and(|folder| folder.id == id))
            .map(|(index, _)| index)
            .collect()
    }

    /// A name for a new object list: "Object list 1", "Object list 2", …, the first the cell does not use.
    pub fn new_folder_name(&self) -> String {
        let folders = self.folders();
        (1..)
            .map(|number| format!("Object list {number}"))
            .find(|name| !folders.iter().any(|folder| folder.name.trim().eq_ignore_ascii_case(name)))
            .expect("an unused name always exists")
    }

    /// World space bounds of the objects `indices`, as [`Scene::bounds`] works them out.
    pub fn bounds_of(&self, indices: &[usize], library: &mut Arena2Library) -> Option<(Vec3, Vec3)> {
        let objects = indices.iter().filter_map(|&index| self.objects.get(index)).cloned().collect();
        Scene { block_name: String::new(), objects }.bounds(library)
    }

    /// Numbers `objects` 1, 2, 3, … if any id is missing (0) or repeated, as in
    /// files saved before objects had ids. Links cannot be kept then, so they are cleared.
    pub fn ensure_object_ids(objects: &mut [SceneObject]) {
        let mut seen = std::collections::HashSet::new();
        if objects.iter().all(|object| object.id != 0 && seen.insert(object.id)) {
            return;
        }
        for (index, object) in objects.iter_mut().enumerate() {
            object.id = index as ObjectId + 1;
            object.next = None;
        }
    }

    /// Index of the cell's (first) start marker, which holds the cell's water level and castle flag.
    pub fn start_marker_index(&self) -> Option<usize> {
        self.objects.iter().position(|object| {
            matches!(object.kind, SceneObjectKind::Flat { texture, .. }
                if texture.archive == MARKER_TEXTURE_ARCHIVE && texture.record == START_MARKER_RECORD)
        })
    }

    /// Indices of the objects whose action triggers the object `id`.
    pub fn objects_triggering(&self, id: ObjectId) -> Vec<usize> {
        self.objects
            .iter()
            .enumerate()
            .filter(|(_, object)| object.next == Some(id))
            .map(|(index, _)| index)
            .collect()
    }

    /// Indices of the objects a trigger on object `start` reaches: `start`
    /// itself, then each object its action triggers next, to the end of the
    /// chain. The trigger is passed on along every link, whether or not the
    /// objects in between do anything themselves. A chain that loops back stops
    /// at the first object it would repeat.
    pub fn action_chain(&self, start: usize) -> Vec<usize> {
        let mut chain = Vec::new();
        let mut current = Some(start).filter(|&index| index < self.objects.len());
        while let Some(index) = current.filter(|index| !chain.contains(index)) {
            chain.push(index);
            current = self.objects[index]
                .next
                .and_then(|next| self.objects.iter().position(|object| object.id == next));
        }
        chain
    }

    /// The object with id `id`, if the cell has one.
    pub fn object_by_id(&self, id: ObjectId) -> Option<&SceneObject> {
        self.objects.iter().find(|object| object.id == id)
    }

    /// Height of the cell's water surface in world units, or `None` if it has no water.
    ///
    /// As in the game, it comes from the cell's (first) start marker: a non-zero
    /// high data byte `n` puts the water at `8 * n` native units.
    pub fn water_level(&self) -> Option<f32> {
        let data = self.objects.iter().find_map(|object| match object.kind {
            SceneObjectKind::Flat { texture, data }
                if texture.archive == MARKER_TEXTURE_ARCHIVE && texture.record == START_MARKER_RECORD =>
            {
                Some(data)
            }
            _ => None,
        })?;
        let steps = i32::from(data.faction_or_mobile_id >> 8);
        (steps != 0).then(|| native_to_world(glam::IVec3::new(0, -WATER_LEVEL_STEP * steps, 0)).y)
    }

    /// Whether `object` is below the cell's water surface, where random enemy
    /// markers pick from the underwater table.
    pub fn is_under_water(&self, object: &SceneObject) -> bool {
        self.water_level().is_some_and(|water_level| object.position.y < water_level)
    }

    /// Removes every dungeon exit door, as the game does for blocks that are not
    /// the dungeon's starting block. Returns how many doors were removed.
    pub fn remove_exit_doors(&mut self) -> usize {
        let count_before = self.objects.len();
        self.objects.retain(|object| !object.is_exit_door());
        count_before - self.objects.len()
    }

    /// Sorted, de-duplicated list of the object group indices used in the room.
    pub fn group_indices(&self) -> Vec<usize> {
        let mut groups: Vec<usize> = self.objects.iter().map(|object| object.group_index).collect();
        groups.sort_unstable();
        groups.dedup();
        groups
    }

    /// Computes world space bounds of every visible object.
    ///
    /// Model extents come from their meshes; flats and lights contribute their position.
    pub fn bounds(&self, library: &mut Arena2Library) -> Option<(Vec3, Vec3)> {
        let mut bounds: Option<(Vec3, Vec3)> = None;
        let mut include = |point: Vec3| {
            bounds = Some(match bounds {
                Some((minimum, maximum)) => (minimum.min(point), maximum.max(point)),
                None => (point, point),
            });
        };

        for object in self.objects.iter().filter(|object| object.visible) {
            match object.kind {
                SceneObjectKind::Model { model_id, .. } => match library.model(model_id) {
                    Some(mesh) => {
                        let matrix = object.model_matrix();
                        for corner in box_corners(mesh.bounds_min, mesh.bounds_max) {
                            include(matrix.transform_point3(corner));
                        }
                    }
                    None => include(object.position),
                },
                SceneObjectKind::Flat { .. } | SceneObjectKind::Light { .. } => include(object.position),
            }
        }
        bounds
    }
}

/// Returns the eight corners of an axis aligned box.
pub fn box_corners(minimum: Vec3, maximum: Vec3) -> [Vec3; 8] {
    [
        Vec3::new(minimum.x, minimum.y, minimum.z),
        Vec3::new(maximum.x, minimum.y, minimum.z),
        Vec3::new(minimum.x, maximum.y, minimum.z),
        Vec3::new(maximum.x, maximum.y, minimum.z),
        Vec3::new(minimum.x, minimum.y, maximum.z),
        Vec3::new(maximum.x, minimum.y, maximum.z),
        Vec3::new(minimum.x, maximum.y, maximum.z),
        Vec3::new(maximum.x, maximum.y, maximum.z),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scaling_sizes_the_model_and_skips_objects_the_game_handles() {
        let model = |model_id: u32| SceneObject {
            id: 1,
            name: String::new(),
            group_index: 0,
            kind: SceneObjectKind::Model { model_id, data: ModelData::default() },
            position: Vec3::new(1.0, 2.0, 3.0),
            rotation_degrees: Vec3::new(0.0, 90.0, 0.0),
            visible: true,
            next: None,
            scale: Some(Vec3::new(2.0, 3.0, 4.0)),
            prefab: None,
            folder: None,
        };
        let plain = model(1234);
        // Scaled along its own axes, then turned, then moved.
        let corner = plain.model_matrix().transform_point3(Vec3::new(1.0, 1.0, 1.0));
        let expected = plain.position + plain.rotation() * Vec3::new(2.0, 3.0, 4.0);
        assert!(corner.abs_diff_eq(expected, 1e-5), "{corner:?}");
        assert_eq!(plain.scale_blocker(false, Some("WAL")), None);
        assert!(plain.scale_blocker(true, None).is_some(), "linked to");
        assert!(plain.scale_blocker(false, Some("DOR")).is_some(), "a door");
        assert!(model(EXIT_DOOR_MODEL_ID).scale_blocker(false, None).is_some());
        let mut with_action = model(1234);
        with_action.kind = SceneObjectKind::Model {
            model_id: 1234,
            data: ModelData { action: Some(ObjectAction::default()), ..ModelData::default() },
        };
        assert!(with_action.scale_blocker(false, None).is_some());
        let flat = |archive: u16| SceneObject {
            kind: SceneObjectKind::Flat { texture: TextureKey::new(archive, 0), data: FlatData::default() },
            ..model(0)
        };
        assert_eq!(flat(210).scale_blocker(false, None), None);
        assert_eq!(flat(210).billboard_scale(), glam::Vec2::new(2.0, 3.0));
        assert!(flat(MARKER_TEXTURE_ARCHIVE).scale_blocker(false, None).is_some());
        assert!(flat(FIXED_TREASURE_TEXTURE_ARCHIVE).scale_blocker(false, None).is_some());
        assert!(flat(334).scale_blocker(false, None).is_some(), "a person");
        // The red brick door is tagged as a door but is not one to the game.
        assert_eq!(model(RED_BRICK_DOOR_MODEL_ID).scale_blocker(false, Some("DOR")), None);
        // Scene-wide, another object's link counts.
        let mut linking = model(1234);
        linking.id = 2;
        linking.next = Some(1);
        let objects = [model(1234), linking];
        assert!(Scene::scale_blocker(&objects, 0, &std::collections::HashMap::new()).is_some());
    }

    #[test]
    fn rotation_matches_daggerfall_unity_order() {
        let object = SceneObject {
            name: String::new(),
            group_index: 0,
            kind: SceneObjectKind::Light { radius: 1.0, data: LightData::default() },
            position: Vec3::new(1.0, 2.0, 3.0),
            rotation_degrees: Vec3::new(30.0, 45.0, 60.0),
            visible: true,
            id: 0,
            next: None,
            scale: None,
            prefab: None,
            folder: None,
        };
        let radians = object.rotation_degrees * (std::f32::consts::PI / 180.0);
        let expected = Mat4::from_translation(object.position)
            * Mat4::from_rotation_z(radians.z)
            * Mat4::from_rotation_x(radians.x)
            * Mat4::from_rotation_y(radians.y);
        assert!(object.model_matrix().abs_diff_eq(expected, 1e-5));
    }

    #[test]
    fn fixed_enemy_markers_name_their_enemy() {
        let marker = |faction_or_mobile_id, action, flags| SceneObject {
            name: String::new(),
            group_index: 0,
            kind: SceneObjectKind::Flat {
                texture: TextureKey::new(MARKER_TEXTURE_ARCHIVE, FIXED_ENEMY_MARKER_RECORD),
                data: FlatData { flags, faction_or_mobile_id, action },
            },
            position: Vec3::ZERO,
            rotation_degrees: Vec3::ZERO,
            visible: true,
            id: 0,
            next: None,
            scale: None,
            prefab: None,
            folder: None,
        };
        // The game ignores the high byte.
        let orc = marker(0x3507, 0, 0).fixed_enemy().unwrap();
        assert_eq!((orc.description(), orc.passive, orc.human_gender()), ("Orc".to_string(), false, None));
        let guard = marker(145, PASSIVE_ACTION, MALE_FLAG).fixed_enemy().unwrap();
        assert_eq!(
            (guard.description(), guard.passive, guard.human_gender()),
            ("Knight".to_string(), true, Some(EnemyGender::Male))
        );
        assert!(marker(99, 0, 0).fixed_enemy().unwrap().is_switched_off());
        assert_eq!(marker(80, 0, 0).fixed_enemy().unwrap().description(), "Unknown enemy 80");
    }

    #[test]
    fn setting_a_fixed_enemy_keeps_other_bits() {
        let mut object = SceneObject {
            name: String::new(),
            group_index: 0,
            kind: SceneObjectKind::Flat {
                texture: TextureKey::new(MARKER_TEXTURE_ARCHIVE, FIXED_ENEMY_MARKER_RECORD),
                data: FlatData { flags: 0x0100 | MALE_FLAG, faction_or_mobile_id: 0x3507, action: 0 },
            },
            position: Vec3::ZERO,
            rotation_degrees: Vec3::ZERO,
            visible: true,
            id: 0,
            next: None,
            scale: None,
            prefab: None,
            folder: None,
        };
        let mage = FixedEnemy { mobile_id: 128, passive: true, gender: EnemyGender::Female };
        object.set_fixed_enemy(mage);
        assert_eq!(object.fixed_enemy(), Some(mage));
        assert_eq!(
            object.kind,
            SceneObjectKind::Flat {
                texture: TextureKey::new(MARKER_TEXTURE_ARCHIVE, FIXED_ENEMY_MARKER_RECORD),
                data: FlatData {
                    flags: 0x0100 | FEMALE_FLAG,
                    faction_or_mobile_id: 0x3580,
                    action: PASSIVE_ACTION
                },
            }
        );
    }

    #[test]
    fn water_level_comes_from_the_start_marker() {
        let flat = |record, faction_or_mobile_id, height| SceneObject {
            name: String::new(),
            group_index: 0,
            kind: SceneObjectKind::Flat {
                texture: TextureKey::new(MARKER_TEXTURE_ARCHIVE, record),
                data: FlatData { faction_or_mobile_id, ..FlatData::default() },
            },
            position: Vec3::new(0.0, height, 0.0),
            rotation_degrees: Vec3::ZERO,
            visible: true,
            id: 0,
            next: None,
            scale: None,
            prefab: None,
            folder: None,
        };
        // A water byte of 5 puts the water 40 native units (1 m) up.
        let deep = flat(RANDOM_ENEMY_MARKER_RECORD, 0, 0.5);
        let dry = flat(RANDOM_ENEMY_MARKER_RECORD, 0, 1.5);
        let scene = Scene {
            block_name: String::new(),
            objects: vec![flat(START_MARKER_RECORD, 5 << 8, 0.0), deep.clone(), dry.clone()],
        };
        assert_eq!(scene.water_level(), Some(1.0));
        assert!(scene.is_under_water(&deep) && !scene.is_under_water(&dry));

        let dry_cell =
            Scene { block_name: String::new(), objects: vec![flat(START_MARKER_RECORD, 0, 0.0), deep] };
        assert_eq!(dry_cell.water_level(), None);
    }

    #[test]
    fn missing_ids_are_filled_in() {
        let light = |id| SceneObject {
            id,
            name: String::new(),
            group_index: 0,
            kind: SceneObjectKind::Light { radius: 1.0, data: LightData::default() },
            position: Vec3::ZERO,
            rotation_degrees: Vec3::ZERO,
            visible: true,
            next: Some(7),
            scale: None,
            prefab: None,
            folder: None,
        };
        let mut good = vec![light(4), light(9)];
        Scene::ensure_object_ids(&mut good);
        assert_eq!(
            good.iter().map(|object| (object.id, object.next)).collect::<Vec<_>>(),
            [(4, Some(7)), (9, Some(7))]
        );

        // Files saved before objects had ids load with id 0; they are numbered and lose links.
        let mut old = vec![light(0), light(0), light(0)];
        Scene::ensure_object_ids(&mut old);
        assert_eq!(
            old.iter().map(|object| (object.id, object.next)).collect::<Vec<_>>(),
            [(1, None), (2, None), (3, None)]
        );
        let scene = Scene { block_name: String::new(), objects: old };
        assert_eq!(scene.new_object_id(), 4);
    }

    #[test]
    fn action_motions_follow_daggerfall_unity() {
        let action =
            |action_type, axis, duration, magnitude| ObjectAction { action_type, axis, duration, magnitude };
        // The lever in N0000051: Rotate around −Z by 205 units (36°) in 0.9 s.
        let lever = action(0x08, 5, 18, 205).motion().unwrap();
        assert!((lever.rotation_degrees.z + 36.03).abs() < 0.01);
        assert!((lever.seconds - 0.9).abs() < 1e-6);
        // Move +Y 128 units: 3.2 m up.
        let lift = action(0x01, 4, 40, 128).motion().unwrap();
        assert_eq!(lift.translation, Vec3::new(0.0, 3.2, 0.0));
        // Slide down (type 5) with axis 10: 80 units (2 m) down in 2.5 s, whatever the duration says.
        let slide = action(0x05, 10, 3, 999).motion().unwrap();
        assert_eq!((slide.translation, slide.seconds), (Vec3::new(0.0, -2.0, 0.0), 2.5));
        // Doors, teleports and traps do not move their object.
        assert_eq!(action(OPEN_DOOR_ACTION, 0, 0, 0).motion(), None);
        assert_eq!(action(0x0E, 0, 0, 0).motion(), None);
        // The wheel (61032) in N0000002 says a full turn around −Z, but
        // Daggerfall Unity spins wheels around their own Y axis, their axle.
        let wheel = action(0x08, 5, 40, 2048);
        assert_eq!(wheel.motion().unwrap().rotation_degrees, Vec3::new(0.0, 0.0, -360.0));
        let spin = wheel.model_motion(Some("WHE")).unwrap();
        assert_eq!((spin.rotation_degrees, spin.seconds), (Vec3::new(0.0, -360.0, 0.0), 2.0));
        assert_eq!(wheel.model_motion(Some("C0Z")), wheel.motion(), "other models follow their axis");
        assert_eq!(action(0x08, 1, 20, 512).model_motion(Some("LID")).unwrap().rotation_degrees.z, -90.0);
        // Single objects whose odd axis values Daggerfall Unity reads its own way.
        let trap = action(0x08, 13, 20, 392).model_motion(Some("TRP")).unwrap();
        assert!((trap.rotation_degrees.x - 400.0 / NATIVE_ROTATION_UNITS_PER_DEGREE).abs() < 1e-4);
        assert_eq!(action(0x08, 13, 20, 392).model_motion(Some("C0Z")), None);
        let crossing = action(0x08, 12, 30, 512).model_motion(Some("C0E")).unwrap();
        assert_eq!((crossing.rotation_degrees.y, crossing.seconds), (-90.0, 0.0));
        let portcullis = action(0x01, 11, 30, 160).model_motion(Some("C0X")).unwrap();
        assert_eq!(portcullis.translation, Vec3::new(0.0, -4.0, 0.0));

        let object = SceneObject {
            id: 1,
            name: String::new(),
            group_index: 0,
            kind: SceneObjectKind::Light { radius: 1.0, data: LightData::default() },
            position: Vec3::ZERO,
            rotation_degrees: Vec3::new(0.0, 90.0, 0.0),
            visible: true,
            next: None,
            scale: None,
            prefab: None,
            folder: None,
        };
        let halfway = object.moved_by(&lift, 0.5);
        assert_eq!(halfway.position, Vec3::new(0.0, 1.6, 0.0));
        let turned = object.moved_by(&ActionMotion::door_swing(), 1.0);
        assert!((turned.rotation_degrees.y - 0.0).abs() < 0.01, "{:?}", turned.rotation_degrees);
    }

    #[test]
    fn action_chain_follows_every_link_to_the_end() {
        let model = |id, action: Option<ObjectAction>, next| SceneObject {
            id,
            name: String::new(),
            group_index: 0,
            kind: SceneObjectKind::Model { model_id: 1, data: ModelData { action, ..ModelData::default() } },
            position: Vec3::ZERO,
            rotation_degrees: Vec3::ZERO,
            visible: true,
            next,
            scale: None,
            prefab: None,
            folder: None,
        };
        let rotate = Some(ObjectAction { action_type: 0x08, axis: 4, duration: 20, magnitude: 512 });
        // Lever (10) -> object with no action (20) -> moving wall (30) -> lever again (loop).
        let scene = Scene {
            block_name: String::new(),
            objects: vec![
                model(30, rotate, Some(10)),
                model(10, rotate, Some(20)),
                model(99, None, None),
                model(20, None, Some(30)),
            ],
        };
        assert_eq!(scene.action_chain(1), vec![1, 3, 0]);
        assert_eq!(scene.action_chain(2), vec![2]);
        assert_eq!(scene.action_chain(7), Vec::<usize>::new());
    }

    #[test]
    fn distance_outside_cell_uses_the_model_box() {
        let object = |x: f32, rotation_y: f32| SceneObject {
            id: 1,
            name: String::new(),
            group_index: 0,
            kind: SceneObjectKind::Light { radius: 1.0, data: LightData::default() },
            position: Vec3::new(x, 0.0, 10.0),
            rotation_degrees: Vec3::new(0.0, rotation_y, 0.0),
            visible: true,
            next: None,
            scale: None,
            prefab: None,
            folder: None,
        };
        let box_2m = Some((Vec3::new(-1.0, 0.0, -1.0), Vec3::new(1.0, 2.0, 1.0)));
        assert_eq!(object(10.0, 0.0).distance_outside_cell(None), 0.0);
        assert_eq!(object(10.0, 0.0).distance_outside_cell(box_2m), 0.0);
        // A 2 m box centred 0.5 m from the edge pokes 0.5 m out.
        assert!((object(0.5, 0.0).distance_outside_cell(box_2m) - 0.5).abs() < 1e-5);
        assert!((object(RDB_BLOCK_SIDE + 3.0, 0.0).distance_outside_cell(None) - 3.0).abs() < 1e-4);
        // Turned 45°, its corners reach further: √2 − 0.5.
        let turned = object(0.5, 45.0).distance_outside_cell(box_2m);
        assert!((turned - (2f32.sqrt() - 0.5)).abs() < 1e-4, "{turned}");
    }

    #[test]
    fn remove_exit_doors_keeps_other_models() {
        let model = |model_id| SceneObject {
            name: format!("Model {model_id}"),
            group_index: 0,
            kind: SceneObjectKind::Model { model_id, data: ModelData::default() },
            position: Vec3::ZERO,
            rotation_degrees: Vec3::ZERO,
            visible: true,
            id: 0,
            next: None,
            scale: None,
            prefab: None,
            folder: None,
        };
        let mut scene = Scene {
            block_name: "N0000000.RDB".to_string(),
            objects: vec![model(EXIT_DOOR_MODEL_ID), model(1000), model(EXIT_DOOR_MODEL_ID)],
        };

        assert_eq!(scene.remove_exit_doors(), 2);
        assert_eq!(scene.objects, vec![model(1000)]);
    }
}
