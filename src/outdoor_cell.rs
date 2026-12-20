//! Changing a project's outdoor cell: its data as the game stores it
//! ([`RmbData`]), moved, turned, added to and painted in world terms (world
//! units from the cell's south-west corner, Y up), the way the editor shows
//! it (see [`RmbData::layout_with_parts`]).
//!
//! * A building moves and turns as one: its outside models turn with it, and
//!   its outside flats (which the game moves with a building but never turns)
//!   are put where the turn takes them. Its inside goes with it.
//! * Loose models and flats move on their own; models turn round the vertical.
//!   They can be made a new building, or added to one's outside
//!   ([`RmbData::make_building`]); a building's inside is changed through
//!   [`crate::building_inside`].
//! * Trees stand one to a ground tile, at the tile's north-west corner.
//! * Each flat, person and door has a number unique in its cell (its record
//!   offset), which the game knows it by in saved games and makes a person's
//!   name from; copies get new ones.
//!
//! The game stores some counts in a byte, so a cell holds at most
//! [`MAX_BUILDINGS`] buildings and [`MAX_RECORDS`] loose models and loose
//! flats; changes past those are refused.
//!
//! [`RmbData::town_map`] draws the town map again from the buildings'
//! outside models, for a cell whose buildings changed.

use std::collections::HashSet;

use glam::{IVec3, Quat, Vec3};

use crate::arena2::{
    tree_position, Arena2Library, GroundTile, RmbBuildingRecord, RmbData, RmbFlatRecord, RmbModelRecord,
    RmbPart, TextureKey, AUTOMAP_SIDE, NATIVE_ROTATION_UNITS_PER_DEGREE, WORLD_SCALE,
};
use crate::building_inside::InsidePart;

/// Most buildings a cell can have (Daggerfall's blocks have room for 32).
pub const MAX_BUILDINGS: usize = 32;
/// Most loose models, and most loose flats, a cell can have (the game counts them in a byte).
pub const MAX_RECORDS: usize = 255;
/// Ground tiles along each side of a cell.
pub const GROUND_TILES: usize = 16;
/// The ground record a new cell is covered with: the climate's plain ground.
pub const PLAIN_GROUND_RECORD: u8 = 2;
/// Ground records from this one on are left to the land around (the "blend
/// space" round walled cities), as Daggerfall Unity reads them.
pub const FIRST_BLEND_RECORD: u8 = 56;
/// Highest tree record a cell can store (the game stores (record + 1) × 4 in a byte).
pub const MAX_TREE_RECORD: i32 = 62;
/// Side of a cell, in native units.
const SIDE_NATIVE: f32 = 4096.0;
/// Side of a ground tile, in native units.
const TILE_NATIVE: f32 = 256.0;
/// How far below its stored height the game draws a loose model, in native units.
const MODEL_OFFSET_Y: f32 = -4.0;
/// How far below its stored height the game stands a flat, in native units.
const FLAT_OFFSET_Y: f32 = -6.0;
/// Size of a flat record, which spaces the record offsets given to new flats.
pub(crate) const RECORD_SPACING: u32 = 17;
/// The record offset given to a cell's first flat when it has none.
const FIRST_RECORD_OFFSET: u32 = 1000;
/// Native rotation units in a full turn.
const FULL_TURN: i32 = 2048;
/// The object type Daggerfall's cells give their buildings' outside models.
const BUILDING_MODEL_OBJECT_TYPE: u8 = 4;
/// The quality (1 to 20) a new building starts with.
const NEW_BUILDING_QUALITY: u8 = 10;

impl RmbData {
    /// An empty cell: plain ground, without buildings, models, flats or trees.
    pub fn empty() -> Self {
        Self {
            buildings: Vec::new(),
            models: Vec::new(),
            flats: Vec::new(),
            ground: vec![
                GroundTile { record: PLAIN_GROUND_RECORD, rotated: false, flipped: false };
                GROUND_TILES * GROUND_TILES
            ],
            scenery: vec![-1; GROUND_TILES * GROUND_TILES],
            automap: vec![0; AUTOMAP_SIDE * AUTOMAP_SIDE],
        }
    }

    /// Whether `part` is in the cell.
    pub fn has_part(&self, part: RmbPart) -> bool {
        match part {
            RmbPart::Building(index) => index < self.buildings.len(),
            RmbPart::Model(index) => index < self.models.len(),
            RmbPart::Flat(index) => index < self.flats.len(),
            RmbPart::Tree(index) => self.scenery.get(index).is_some_and(|&record| record >= 1),
        }
    }

    /// Where `part` is in the world: a building's own point (the corner it
    /// turns from in the game), a model's origin, the point a flat stands on.
    pub fn part_position(&self, part: RmbPart) -> Option<Vec3> {
        match part {
            RmbPart::Building(index) => self.buildings.get(index).map(RmbBuildingRecord::origin),
            RmbPart::Model(index) => self.models.get(index).map(loose_model_world),
            RmbPart::Flat(index) => self.flats.get(index).map(loose_flat_world),
            RmbPart::Tree(index) => {
                let (column, row) = tile_place(index);
                Some(tree_position(column, row) * WORLD_SCALE)
            }
        }
    }

    /// Moves `part` by `offset` (world units). A tree moves to the tile it
    /// lands on, if that has no tree. Returns the part as it is now known.
    pub fn move_part(&mut self, part: RmbPart, offset: Vec3) -> RmbPart {
        let native = offset / WORLD_SCALE;
        let step = IVec3::new(native.x.round() as i32, -native.y.round() as i32, native.z.round() as i32);
        match part {
            RmbPart::Building(index) => {
                let Some(building) = self.buildings.get_mut(index) else { return part };
                building.x += step.x;
                building.z -= step.z;
                // Buildings stand at ground height; raising one raises what stands outside it.
                for model in &mut building.exterior.models {
                    model.position.y += step.y;
                }
                for flat in &mut building.exterior.flats {
                    flat.position.y += step.y;
                }
            }
            RmbPart::Model(index) => {
                if let Some(model) = self.models.get_mut(index) {
                    model.position += step;
                }
            }
            RmbPart::Flat(index) => {
                if let Some(flat) = self.flats.get_mut(index) {
                    flat.position += step;
                }
            }
            RmbPart::Tree(index) => {
                let (column, row) = tile_place(index);
                let target = tile_at(
                    (column as f32 + 0.5) * TILE_NATIVE * WORLD_SCALE + offset.x,
                    (row as f32 + 0.5) * TILE_NATIVE * WORLD_SCALE + offset.z,
                );
                match target {
                    Some(target) if target != index && self.scenery[target] < 1 => {
                        self.scenery[target] = self.scenery[index];
                        self.scenery[index] = -1;
                        return RmbPart::Tree(target);
                    }
                    _ => {}
                }
            }
        }
        part
    }

    /// Turns `part` by `degrees` round the vertical line through `pivot`
    /// (world units). Flats and trees face the camera, so only their place changes.
    pub fn turn_part(&mut self, part: RmbPart, degrees: f32, pivot: Vec3) {
        let turn = Quat::from_rotation_y(degrees.to_radians());
        let around = |point: Vec3| pivot + turn * (point - pivot);
        let units = (degrees * NATIVE_ROTATION_UNITS_PER_DEGREE).round() as i32;
        match part {
            RmbPart::Building(index) => {
                let Some(building) = self.buildings.get_mut(index) else { return };
                // Its outside flats stay where the turn takes them.
                let flats: Vec<Vec3> = building
                    .exterior
                    .flats
                    .iter()
                    .map(|flat| around(building_flat_world(building, flat)))
                    .collect();
                let origin = around(building.origin()) / WORLD_SCALE;
                building.x = origin.x.round() as i32;
                building.z = (SIDE_NATIVE - origin.z).round() as i32;
                // World turns go the opposite way to native ones.
                building.rotation = (building.rotation - units).rem_euclid(FULL_TURN);
                let flats_origin = building.flats_origin() / WORLD_SCALE;
                for (flat, world) in building.exterior.flats.iter_mut().zip(flats) {
                    let native = world / WORLD_SCALE - flats_origin;
                    flat.position.x = native.x.round() as i32;
                    flat.position.z = (native.z - SIDE_NATIVE).round() as i32;
                }
            }
            RmbPart::Model(index) => {
                let Some(model) = self.models.get_mut(index) else { return };
                let world = around(loose_model_world(model));
                set_loose_model_world(model, world);
                model.rotation.y = (model.rotation.y - units).rem_euclid(FULL_TURN);
            }
            RmbPart::Flat(index) => {
                let Some(flat) = self.flats.get_mut(index) else { return };
                let world = around(loose_flat_world(flat));
                set_loose_flat_world(flat, world);
            }
            RmbPart::Tree(_) => {}
        }
    }

    /// Takes `part` out of the cell. The parts after it in its list move up one.
    pub fn remove_part(&mut self, part: RmbPart) {
        match part {
            RmbPart::Building(index) if index < self.buildings.len() => {
                self.buildings.remove(index);
            }
            RmbPart::Model(index) if index < self.models.len() => {
                self.models.remove(index);
            }
            RmbPart::Flat(index) if index < self.flats.len() => {
                self.flats.remove(index);
            }
            RmbPart::Tree(index) => {
                if let Some(record) = self.scenery.get_mut(index) {
                    *record = -1;
                }
            }
            _ => {}
        }
    }

    /// Takes the parts `parts` out of the cell together.
    pub fn remove_parts(&mut self, parts: &[RmbPart]) {
        // From the last of each list, so the others keep their places.
        let mut sorted = parts.to_vec();
        sorted.sort_by_key(|part| std::cmp::Reverse(part_order(*part)));
        sorted.dedup();
        for part in sorted {
            self.remove_part(part);
        }
    }

    /// Adds a copy of `part`, moved by `offset` (world units), and returns it.
    /// Its flats, people and doors get record offsets of their own. Trees are not copied.
    pub fn duplicate_part(&mut self, part: RmbPart, offset: Vec3) -> Result<RmbPart, String> {
        let copy = match part {
            RmbPart::Building(index) => {
                let building = self.buildings.get(index).cloned().ok_or("That building is gone")?;
                self.add_building(building)?
            }
            RmbPart::Model(index) => {
                let model = *self.models.get(index).ok_or("That model is gone")?;
                self.add_loose_model(model)?
            }
            RmbPart::Flat(index) => {
                let flat = *self.flats.get(index).ok_or("That flat is gone")?;
                self.add_loose_flat(flat)?
            }
            RmbPart::Tree(_) => return Err("Trees stand one to a ground tile: paint another".to_string()),
        };
        Ok(self.move_part(copy, offset))
    }

    /// Adds the loose model `model_id` with its origin at `world` (world
    /// units), turned by `rotation_degrees` (the editor's), at `scale`.
    pub fn add_model(
        &mut self,
        model_id: u32,
        world: Vec3,
        rotation_degrees: Vec3,
        scale: Option<Vec3>,
    ) -> Result<RmbPart, String> {
        // World rotations turn the opposite way to native ones.
        let native = -rotation_degrees * NATIVE_ROTATION_UNITS_PER_DEGREE;
        let wrap = |value: f32| (value.round() as i32).rem_euclid(FULL_TURN);
        let mut model = RmbModelRecord::new(
            model_id,
            IVec3::ZERO,
            IVec3::new(wrap(native.x), wrap(native.y), wrap(native.z)),
        );
        model.scale = scale.filter(|&scale| scale != Vec3::ONE);
        set_loose_model_world(&mut model, world);
        self.add_loose_model(model)
    }

    /// Adds a loose flat showing `texture`, standing on `world` (world units),
    /// with `faction_id` (a person to talk to, if not 0) and `flags`.
    pub fn add_flat(
        &mut self,
        texture: TextureKey,
        world: Vec3,
        faction_id: u16,
        flags: u8,
    ) -> Result<RmbPart, String> {
        let mut flat = RmbFlatRecord { record_offset: 0, position: IVec3::ZERO, texture, faction_id, flags };
        set_loose_flat_world(&mut flat, world);
        self.add_loose_flat(flat)
    }

    /// Adds `building` (from this cell or another) where it stands in its
    /// record, with record offsets of its own for its flats, people and doors.
    pub fn add_building(&mut self, mut building: RmbBuildingRecord) -> Result<RmbPart, String> {
        if self.buildings.len() >= MAX_BUILDINGS {
            return Err(format!("A cell can have at most {MAX_BUILDINGS} buildings"));
        }
        let mut next = self.next_record_offset();
        let mut renumber = |offset: &mut u32| {
            *offset = next;
            next += RECORD_SPACING;
        };
        for side in [&mut building.exterior, &mut building.interior] {
            side.flats.iter_mut().for_each(|flat| renumber(&mut flat.record_offset));
            side.people.iter_mut().for_each(|person| renumber(&mut person.record_offset));
            side.doors.iter_mut().for_each(|door| renumber(&mut door.record_offset));
        }
        self.buildings.push(building);
        Ok(RmbPart::Building(self.buildings.len() - 1))
    }

    /// Puts `building` with its own point at `world` (world units, on the
    /// ground) and turned by `yaw_degrees` (the editor's), then adds it (see
    /// [`Self::add_building`]).
    pub fn add_building_at(
        &mut self,
        mut building: RmbBuildingRecord,
        world: Vec3,
        yaw_degrees: f32,
    ) -> Result<RmbPart, String> {
        let native = world / WORLD_SCALE;
        building.x = native.x.round() as i32;
        building.z = (SIDE_NATIVE - native.z).round() as i32;
        let wrap = (-yaw_degrees * NATIVE_ROTATION_UNITS_PER_DEGREE).round() as i32;
        building.rotation = wrap.rem_euclid(FULL_TURN);
        self.add_building(building)
    }

    /// Makes a building of the loose models and flats among `parts`, which
    /// keep where they stand: they join the one building among `parts`, or
    /// else become the outside of a new building standing where the first
    /// loose model stands, turned as it is. A new building is a house of the
    /// most common kind (House 2), its first model the building itself, without
    /// an inside yet. Returns the building.
    pub fn make_building(&mut self, parts: &[RmbPart]) -> Result<RmbPart, String> {
        let buildings: Vec<usize> = parts
            .iter()
            .filter_map(|part| if let RmbPart::Building(index) = part { Some(*index) } else { None })
            .collect();
        let mut models: Vec<usize> = parts
            .iter()
            .filter_map(|part| if let RmbPart::Model(index) = part { Some(*index) } else { None })
            .collect();
        let mut flats: Vec<usize> = parts
            .iter()
            .filter_map(|part| if let RmbPart::Flat(index) = part { Some(*index) } else { None })
            .collect();
        models.dedup();
        flats.dedup();
        if buildings.len() > 1 {
            return Err("Select one building, with the loose models and flats to add to it".to_string());
        }
        if models.is_empty() && flats.is_empty() {
            return Err("Select loose models (and flats) to make a building of".to_string());
        }
        if models.iter().any(|&index| index >= self.models.len())
            || flats.iter().any(|&index| index >= self.flats.len())
        {
            return Err("Some of those parts are gone".to_string());
        }
        let index = match buildings.first() {
            Some(&index) if index < self.buildings.len() => index,
            Some(_) => return Err("That building is gone".to_string()),
            None => {
                let &first =
                    models.first().ok_or("A new building needs a loose model: the building itself")?;
                if self.buildings.len() >= MAX_BUILDINGS {
                    return Err(format!("A cell can have at most {MAX_BUILDINGS} buildings"));
                }
                let model = self.models[first];
                let native = loose_model_world(&model) / WORLD_SCALE;
                self.buildings.push(RmbBuildingRecord {
                    data: crate::arena2::LocationBuilding {
                        building_type: crate::buildings::HOUSE_2,
                        quality: NEW_BUILDING_QUALITY,
                        ..Default::default()
                    },
                    x: native.x.round() as i32,
                    z: (SIDE_NATIVE - native.z).round() as i32,
                    // Native turns of a building and of a loose model go the same way.
                    rotation: model.rotation.y.rem_euclid(FULL_TURN),
                    ..RmbBuildingRecord::default()
                });
                self.buildings.len() - 1
            }
        };
        let building = &self.buildings[index];
        let new_models: Vec<RmbModelRecord> =
            models.iter().map(|&model| building_model_record(building, &self.models[model])).collect();
        let new_flats: Vec<RmbFlatRecord> = flats
            .iter()
            .map(|&flat| {
                let mut record = self.flats[flat];
                let world = loose_flat_world(&record) - building.flats_origin();
                set_loose_flat_world(&mut record, world);
                record
            })
            .collect();
        let exterior = &building.exterior;
        if exterior.models.len() + new_models.len() > MAX_RECORDS
            || exterior.flats.len() + new_flats.len() > MAX_RECORDS
        {
            if buildings.is_empty() {
                self.buildings.pop();
            }
            return Err(format!(
                "A building's outside can have at most {MAX_RECORDS} models and {MAX_RECORDS} flats"
            ));
        }
        let exterior = &mut self.buildings[index].exterior;
        exterior.models.extend(new_models);
        exterior.flats.extend(new_flats);
        let loose: Vec<RmbPart> = models
            .iter()
            .map(|&model| RmbPart::Model(model))
            .chain(flats.iter().map(|&flat| RmbPart::Flat(flat)))
            .collect();
        self.remove_parts(&loose);
        Ok(RmbPart::Building(index))
    }

    /// Paints the ground tile `index` (rows from the north, each from the west).
    pub fn paint_ground(&mut self, index: usize, tile: GroundTile) {
        if let Some(existing) = self.ground.get_mut(index) {
            *existing = tile;
        }
    }

    /// Plants the tree `record` of the climate's nature archive on the
    /// ground tile `index`, or takes its tree away with `None`.
    pub fn set_tree(&mut self, index: usize, record: Option<i32>) {
        if let Some(existing) = self.scenery.get_mut(index) {
            *existing = record.map_or(-1, |record| record.clamp(1, MAX_TREE_RECORD));
        }
    }

    /// Every model the cell holds: outside, inside its buildings and loose.
    pub fn model_ids(&self) -> std::collections::BTreeSet<u32> {
        let mut ids: std::collections::BTreeSet<u32> =
            self.models.iter().map(|model| model.model_id).collect();
        for building in &self.buildings {
            for side in [&building.exterior, &building.interior] {
                ids.extend(side.models.iter().map(|model| model.model_id));
            }
        }
        ids
    }

    /// How many copies of model `model_id` the cell holds.
    pub fn model_count(&self, model_id: u32) -> usize {
        let mut count = self.models.iter().filter(|model| model.model_id == model_id).count();
        for building in &self.buildings {
            for side in [&building.exterior, &building.interior] {
                count += side.models.iter().filter(|model| model.model_id == model_id).count();
            }
        }
        count
    }

    /// Takes every copy of model `model_id` out of the cell. Returns how many there were.
    pub fn remove_model(&mut self, model_id: u32) -> usize {
        let count = self.model_count(model_id);
        self.models.retain(|model| model.model_id != model_id);
        for building in &mut self.buildings {
            for side in [&mut building.exterior, &mut building.interior] {
                let copies: Vec<InsidePart> = (0..side.models.len())
                    .filter(|&index| side.models[index].model_id == model_id)
                    .map(InsidePart::Model)
                    .collect();
                crate::building_inside::remove_parts(side, &copies);
            }
        }
        count
    }

    /// A record offset no flat, person or door of the cell has yet.
    pub fn next_record_offset(&self) -> u32 {
        self.record_offsets()
            .into_iter()
            .max()
            .map_or(FIRST_RECORD_OFFSET, |largest| largest + RECORD_SPACING)
    }

    /// The record offset of every flat, person and door of the cell.
    fn record_offsets(&self) -> Vec<u32> {
        let mut offsets: Vec<u32> = self.flats.iter().map(|flat| flat.record_offset).collect();
        for building in &self.buildings {
            for side in [&building.exterior, &building.interior] {
                offsets.extend(side.flats.iter().map(|flat| flat.record_offset));
                offsets.extend(side.people.iter().map(|person| person.record_offset));
                offsets.extend(side.doors.iter().map(|door| door.record_offset));
            }
        }
        offsets
    }

    /// Whether two flats, people or doors of the cell share a record offset.
    pub fn has_shared_record_offsets(&self) -> bool {
        let offsets = self.record_offsets();
        offsets.iter().collect::<HashSet<_>>().len() != offsets.len()
    }

    fn add_loose_model(&mut self, model: RmbModelRecord) -> Result<RmbPart, String> {
        if self.models.len() >= MAX_RECORDS {
            return Err(format!("A cell can have at most {MAX_RECORDS} loose models"));
        }
        self.models.push(model);
        Ok(RmbPart::Model(self.models.len() - 1))
    }

    fn add_loose_flat(&mut self, mut flat: RmbFlatRecord) -> Result<RmbPart, String> {
        if self.flats.len() >= MAX_RECORDS {
            return Err(format!("A cell can have at most {MAX_RECORDS} loose flats"));
        }
        flat.record_offset = self.next_record_offset();
        self.flats.push(flat);
        Ok(RmbPart::Flat(self.flats.len() - 1))
    }

    /// The cell's town map drawn again (64 native units to a pixel), as
    /// Daggerfall's own maps mark things: what its loose models cover holds
    /// [`TOWN_MAP_MODEL`], each tree a small cross of [`TOWN_MAP_TREE`], and
    /// what a building's outside models cover its type plus one (wandering
    /// people keep off every marked pixel). Daggerfall's maps were drawn by its
    /// own tools and cannot be matched exactly; this marks a pixel when its
    /// middle area is covered from above. Models that cannot be read are left out.
    pub fn town_map(&self, library: &mut Arena2Library) -> Vec<u8> {
        let mut map = vec![0u8; AUTOMAP_SIDE * AUTOMAP_SIDE];
        let pixel = SIDE_NATIVE / AUTOMAP_SIDE as f32 * WORLD_SCALE;
        let (block, parts) = self.layout_with_parts("");
        let mut draw = |map: &mut Vec<u8>, model: &crate::arena2::RmbModel, value: u8| {
            let Some(mesh) = library.model(model.model_id) else { return };
            let rotation = {
                let radians = model.rotation_degrees * (std::f32::consts::PI / 180.0);
                Quat::from_euler(glam::EulerRot::ZXY, radians.z, radians.x, radians.y)
            };
            let matrix = glam::Mat4::from_scale_rotation_translation(
                model.scale.unwrap_or(Vec3::ONE),
                rotation,
                model.position,
            );
            for submesh in &mesh.submeshes {
                for triangle in submesh.indices.as_chunks::<3>().0 {
                    let corners = triangle.map(|index| {
                        let point = matrix.transform_point3(submesh.vertices[index as usize].position);
                        glam::Vec2::new(point.x / pixel, point.z / pixel)
                    });
                    fill_triangle(map, corners, value);
                }
            }
        };
        // Loose models first, so buildings win where they meet.
        for (model, part) in block.models.iter().zip(&parts.models) {
            if matches!(part, RmbPart::Model(_)) {
                draw(&mut map, model, TOWN_MAP_MODEL);
            }
        }
        for (index, &record) in self.scenery.iter().enumerate() {
            if record < 1 {
                continue;
            }
            let (column, row) = tile_place(index);
            let (x, y) = (column * 4, AUTOMAP_SIDE - (row + 1) * 4);
            for (dx, dy) in [(0, 0), (-1, 0), (1, 0), (0, -1), (0, 1)] {
                let (x, y) = (x as i32 + dx, y as i32 + dy);
                if (0..AUTOMAP_SIDE as i32).contains(&x) && (0..AUTOMAP_SIDE as i32).contains(&y) {
                    map[y as usize * AUTOMAP_SIDE + x as usize] = TOWN_MAP_TREE;
                }
            }
        }
        for building in &block.buildings {
            let value = building.data.building_type.saturating_add(1);
            for model in &block.models[building.models.clone()] {
                draw(&mut map, model, value);
            }
        }
        map
    }
}

/// What a town map marks loose models with.
pub const TOWN_MAP_MODEL: u8 = 250;
/// What a town map marks trees with.
pub const TOWN_MAP_TREE: u8 = 251;
/// Points sampled across each town map pixel, along each side.
const TOWN_MAP_SAMPLES: usize = 3;

/// Marks with `value` every town map pixel the triangle `corners` (in
/// pixels, x from the west, y from the south) covers at one of its sample points.
fn fill_triangle(map: &mut [u8], corners: [glam::Vec2; 3], value: u8) {
    let side = AUTOMAP_SIDE as f32;
    let minimum = corners[0].min(corners[1]).min(corners[2]);
    let maximum = corners[0].max(corners[1]).max(corners[2]);
    if maximum.x < 0.0 || maximum.y < 0.0 || minimum.x >= side || minimum.y >= side {
        return;
    }
    let edge = |a: glam::Vec2, b: glam::Vec2, point: glam::Vec2| (b - a).perp_dot(point - a);
    let area = edge(corners[0], corners[1], corners[2]);
    if area.abs() < 1e-6 {
        return;
    }
    let (first_x, last_x) = (minimum.x.floor().max(0.0) as usize, maximum.x.floor().min(side - 1.0) as usize);
    let (first_y, last_y) = (minimum.y.floor().max(0.0) as usize, maximum.y.floor().min(side - 1.0) as usize);
    let step = 1.0 / TOWN_MAP_SAMPLES as f32;
    for y in first_y..=last_y {
        for x in first_x..=last_x {
            let covered = (0..TOWN_MAP_SAMPLES * TOWN_MAP_SAMPLES).any(|sample| {
                let point = glam::Vec2::new(
                    x as f32 + (sample % TOWN_MAP_SAMPLES) as f32 * step + step / 2.0,
                    y as f32 + (sample / TOWN_MAP_SAMPLES) as f32 * step + step / 2.0,
                );
                [
                    edge(corners[1], corners[2], point),
                    edge(corners[2], corners[0], point),
                    edge(corners[0], corners[1], point),
                ]
                .iter()
                .all(|&weight| weight * area >= 0.0)
            });
            if covered {
                // Rows are stored from the north.
                map[(AUTOMAP_SIDE - 1 - y) * AUTOMAP_SIDE + x] = value;
            }
        }
    }
}

/// Makes the outdoor cells of `project` readable from `library` by their
/// block names, as Daggerfall's are (see [`Arena2Library::rmb_block`]): what
/// settlements, insides, exports and tests read them with, with their land
/// ([`Arena2Library::project_rmb_land`]). Only cells that changed are copied;
/// cells no longer in the project are forgotten.
pub fn register_project_cells(project: &crate::project::Project, library: &mut Arena2Library) {
    let cells = project.outdoor_cells();
    let names: HashSet<String> = cells.iter().map(|cell| cell.block_name()).collect();
    library.retain_project_rmb_blocks(|name| names.contains(name));
    for cell in cells {
        let name = cell.block_name();
        if library.project_rmb_block(&name) != Some(&cell.data) {
            library.set_project_rmb_block(&name, cell.data.clone());
        }
        library.set_project_rmb_land(&name, &cell.land);
    }
}

/// The order parts are removed in: a later place in its list first.
fn part_order(part: RmbPart) -> (u8, usize) {
    match part {
        RmbPart::Building(index) => (0, index),
        RmbPart::Model(index) => (1, index),
        RmbPart::Flat(index) => (2, index),
        RmbPart::Tree(index) => (3, index),
    }
}

/// The column (from the west) and row (from the south) of ground tile `index`.
pub fn tile_place(index: usize) -> (usize, usize) {
    (index % GROUND_TILES, GROUND_TILES - 1 - index / GROUND_TILES)
}

/// The ground tile (rows from the north, each from the west) under the world
/// point `x`, `z` (world units from the cell's south-west corner), if in the cell.
pub fn tile_at(x: f32, z: f32) -> Option<usize> {
    let tile = TILE_NATIVE * WORLD_SCALE;
    let (column, row) = ((x / tile).floor(), (z / tile).floor());
    let range = 0.0..GROUND_TILES as f32;
    (range.contains(&column) && range.contains(&row))
        .then(|| (GROUND_TILES - 1 - row as usize) * GROUND_TILES + column as usize)
}

/// Where a loose model's origin is drawn, in world units.
fn loose_model_world(model: &RmbModelRecord) -> Vec3 {
    Vec3::new(
        model.position.x as f32,
        -(model.position.y as f32) + MODEL_OFFSET_Y,
        model.position.z as f32 + SIDE_NATIVE,
    ) * WORLD_SCALE
}

fn set_loose_model_world(model: &mut RmbModelRecord, world: Vec3) {
    let native = world / WORLD_SCALE;
    model.position = IVec3::new(
        native.x.round() as i32,
        (MODEL_OFFSET_Y - native.y).round() as i32,
        (native.z - SIDE_NATIVE).round() as i32,
    );
}

/// The point a loose flat stands on, in world units.
fn loose_flat_world(flat: &RmbFlatRecord) -> Vec3 {
    Vec3::new(
        flat.position.x as f32,
        -(flat.position.y as f32) + FLAT_OFFSET_Y,
        flat.position.z as f32 + SIDE_NATIVE,
    ) * WORLD_SCALE
}

fn set_loose_flat_world(flat: &mut RmbFlatRecord, world: Vec3) {
    let native = world / WORLD_SCALE;
    flat.position = IVec3::new(
        native.x.round() as i32,
        (FLAT_OFFSET_Y - native.y).round() as i32,
        (native.z - SIDE_NATIVE).round() as i32,
    );
}

/// The point a flat outside `building` stands on, in world units.
fn building_flat_world(building: &RmbBuildingRecord, flat: &RmbFlatRecord) -> Vec3 {
    building.flats_origin() + loose_flat_world(flat)
}

/// The record of an outside model of `building` standing (and turned) where
/// the loose model `model` is (see [`RmbData::layout`]).
fn building_model_record(building: &RmbBuildingRecord, model: &RmbModelRecord) -> RmbModelRecord {
    let turn = Quat::from_rotation_y(building.yaw_degrees().to_radians());
    let up = turn.inverse() * (loose_model_world(model) - building.origin()) / WORLD_SCALE;
    let rotation = match model.rotation.x == 0 && model.rotation.z == 0 {
        // Turns round the vertical alone take away exactly.
        true => IVec3::new(0, (model.rotation.y - building.rotation).rem_euclid(FULL_TURN), 0),
        false => {
            // The editor's degrees are native turns the other way round.
            let world = Vec3::ZERO - model.rotation.as_vec3() / NATIVE_ROTATION_UNITS_PER_DEGREE;
            let radians = world * (std::f32::consts::PI / 180.0);
            let own = turn.inverse() * Quat::from_euler(glam::EulerRot::ZXY, radians.z, radians.x, radians.y);
            let (z, x, y) = own.to_euler(glam::EulerRot::ZXY);
            let native =
                -Vec3::new(x, y, z) * (180.0 / std::f32::consts::PI) * NATIVE_ROTATION_UNITS_PER_DEGREE;
            let native = native.round().as_ivec3();
            IVec3::new(
                native.x.rem_euclid(FULL_TURN),
                native.y.rem_euclid(FULL_TURN),
                native.z.rem_euclid(FULL_TURN),
            )
        }
    };
    RmbModelRecord {
        model_id: model.model_id,
        object_type: BUILDING_MODEL_OBJECT_TYPE,
        position: IVec3::new(up.x.round() as i32, -up.y.round() as i32, up.z.round() as i32),
        rotation,
        scale: model.scale,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arena2::{LocationBuilding, RmbObjects};

    fn flat(record_offset: u32, x: i32, z: i32) -> RmbFlatRecord {
        RmbFlatRecord {
            record_offset,
            position: IVec3::new(x, 0, z),
            texture: TextureKey::new(210, 1),
            faction_id: 0,
            flags: 0,
        }
    }

    /// A cell with one tavern standing at (1000, 1096 from the north), one
    /// loose model and one loose flat, and a tree on the south-west tile.
    fn sample() -> RmbData {
        let mut data = RmbData::empty();
        data.buildings.push(RmbBuildingRecord {
            data: LocationBuilding { building_type: 15, quality: 10, ..LocationBuilding::default() },
            x: 1000,
            z: 1096,
            rotation: 0,
            exterior: RmbObjects {
                models: vec![RmbModelRecord::new(507, IVec3::new(40, 0, 0), IVec3::ZERO)],
                flats: vec![flat(500, 100, -1000)],
                ..RmbObjects::default()
            },
            interior: RmbObjects { flats: vec![flat(600, 0, 0)], ..RmbObjects::default() },
            ..RmbBuildingRecord::default()
        });
        data.models.push(RmbModelRecord::new(41011, IVec3::new(200, 0, -300), IVec3::ZERO));
        data.flats.push(flat(700, 300, -400));
        data.scenery[15 * 16] = 5;
        data
    }

    /// Every model and flat of the cell as the game places them, in world units.
    fn placed(data: &RmbData) -> (Vec<Vec3>, Vec<Vec3>) {
        let block = data.layout("TEST.RMB");
        (
            block.models.iter().map(|model| model.position).collect(),
            block.flats.iter().map(|flat| flat.base_position).collect(),
        )
    }

    fn near(a: Vec3, b: Vec3) -> bool {
        a.distance(b) < 0.05
    }

    #[test]
    fn parts_move_where_they_are_drawn() {
        let mut data = sample();
        let (models, flats) = placed(&data);
        let offset = Vec3::new(2.0, 0.5, -3.0);
        for part in [RmbPart::Building(0), RmbPart::Model(0), RmbPart::Flat(0)] {
            assert_eq!(data.move_part(part, offset), part);
        }
        let (moved_models, moved_flats) = placed(&data);
        for (before, after) in models.iter().zip(&moved_models) {
            assert!(near(*before + offset, *after), "{before} moved to {after}");
        }
        // The building's flat, the loose flat; the tree stays.
        assert!(near(flats[0] + offset, moved_flats[0]));
        assert!(near(flats[1] + offset, moved_flats[1]));
        assert!(near(flats[2], moved_flats[2]));
        assert_eq!(data.part_position(RmbPart::Flat(0)), Some(moved_flats[1]));

        // A tree moves to the tile it lands on.
        let tile = 6.4;
        assert_eq!(
            data.move_part(RmbPart::Tree(15 * 16), Vec3::new(tile * 2.2, 0.0, tile)),
            RmbPart::Tree(14 * 16 + 2)
        );
        assert_eq!(data.scenery[14 * 16 + 2], 5);
        assert_eq!(data.scenery[15 * 16], -1);
    }

    #[test]
    fn a_turned_building_keeps_its_flats_beside_it() {
        let mut data = sample();
        let pivot = Vec3::new(30.0, 0.0, 70.0);
        let turn = Quat::from_rotation_y(90f32.to_radians());
        let (models, flats) = placed(&data);
        data.turn_part(RmbPart::Building(0), 90.0, pivot);
        data.turn_part(RmbPart::Model(0), 90.0, pivot);
        assert_eq!(data.buildings[0].rotation, 2048 - 512);
        let (turned_models, turned_flats) = placed(&data);
        for (before, after) in models.iter().zip(&turned_models) {
            assert!(near(pivot + turn * (*before - pivot), *after), "{before} turned to {after}");
        }
        assert!(near(pivot + turn * (flats[0] - pivot), turned_flats[0]));
        let block = data.layout("TEST.RMB");
        assert!((block.models[0].rotation_degrees.y.rem_euclid(360.0) - 90.0).abs() < 0.01);
    }

    #[test]
    fn copies_get_record_offsets_of_their_own() {
        let mut data = sample();
        assert!(!data.has_shared_record_offsets());
        assert_eq!(data.duplicate_part(RmbPart::Building(0), Vec3::X), Ok(RmbPart::Building(1)));
        assert_eq!(data.duplicate_part(RmbPart::Flat(0), Vec3::X), Ok(RmbPart::Flat(1)));
        assert!(!data.has_shared_record_offsets());
        assert_eq!(data.buildings[1].x, data.buildings[0].x + 40);
        assert!(data.duplicate_part(RmbPart::Tree(15 * 16), Vec3::X).is_err());

        data.remove_parts(&[RmbPart::Building(0), RmbPart::Flat(1), RmbPart::Tree(15 * 16)]);
        assert_eq!((data.buildings.len(), data.flats.len()), (1, 1));
        assert!(!data.has_part(RmbPart::Tree(15 * 16)));
    }

    #[test]
    fn added_parts_stand_where_asked() {
        let mut data = RmbData::empty();
        let world = Vec3::new(10.0, 0.0, 20.0);
        let model = data.add_model(41011, world, Vec3::new(0.0, 90.0, 0.0), None).unwrap();
        let flat = data.add_flat(TextureKey::new(210, 0), world, 0, 0).unwrap();
        assert_eq!(data.part_position(model), Some(world));
        assert_eq!(data.part_position(flat), Some(world));
        let block = data.layout("TEST.RMB");
        assert!((block.models[0].rotation_degrees.y.rem_euclid(360.0) - 90.0).abs() < 0.01);
        assert!(near(block.flats[0].base_position, world));

        for _ in 1..MAX_RECORDS {
            data.add_model(1, world, Vec3::ZERO, None).unwrap();
        }
        assert!(data.add_model(1, world, Vec3::ZERO, None).is_err());
    }

    #[test]
    fn loose_parts_keep_their_place_in_a_building() {
        let mut data = sample();
        // A turned model and another, tilted, then a flat.
        data.models[0].rotation.y = 300;
        data.models.push(RmbModelRecord::new(41012, IVec3::new(260, -20, -350), IVec3::new(100, 700, 0)));
        let (models, flats) = placed(&data);
        let block = data.layout("TEST.RMB");
        let turns: Vec<Vec3> = block.models.iter().map(|model| model.rotation_degrees).collect();

        let made = data.make_building(&[RmbPart::Model(0), RmbPart::Model(1), RmbPart::Flat(0)]).unwrap();
        assert_eq!(made, RmbPart::Building(1));
        assert_eq!((data.models.len(), data.flats.len()), (0, 0));
        let building = &data.buildings[1];
        assert_eq!(building.data.building_type, crate::buildings::HOUSE_2);
        assert_eq!(building.rotation, 300);
        assert_eq!(building.exterior.models[0].rotation, IVec3::ZERO);
        assert!(building.interior.models.is_empty());
        let (made_models, made_flats) = placed(&data);
        // The tavern's model, then the new building's two.
        for (before, after) in models.iter().zip(&made_models) {
            assert!(near(*before, *after), "{before} became {after}");
        }
        assert!(near(flats[1], made_flats[1]));
        let block = data.layout("TEST.RMB");
        for (before, after) in turns.iter().zip(block.models.iter().map(|model| model.rotation_degrees)) {
            let (before, after) = (
                Quat::from_euler(
                    glam::EulerRot::ZXY,
                    before.z.to_radians(),
                    before.x.to_radians(),
                    before.y.to_radians(),
                ),
                Quat::from_euler(
                    glam::EulerRot::ZXY,
                    after.z.to_radians(),
                    after.x.to_radians(),
                    after.y.to_radians(),
                ),
            );
            assert!(before.angle_between(after) < 0.01, "{before} turned to {after}");
        }

        // A loose model joins the tavern.
        data.add_model(507, Vec3::new(30.0, 0.0, 40.0), Vec3::new(0.0, 45.0, 0.0), None).unwrap();
        let (models, _) = placed(&data);
        assert_eq!(data.make_building(&[RmbPart::Building(0), RmbPart::Model(0)]), Ok(RmbPart::Building(0)));
        assert_eq!(data.buildings[0].exterior.models.len(), 2);
        let (joined, _) = placed(&data);
        assert!(near(models[3], joined[1]), "{} became {}", models[3], joined[1]);

        assert!(data.make_building(&[RmbPart::Building(0), RmbPart::Building(1)]).is_err());
        assert!(data.make_building(&[RmbPart::Building(0)]).is_err());
        assert!(data.make_building(&[RmbPart::Flat(3)]).is_err());
    }

    #[test]
    fn tiles_are_found_by_place() {
        assert_eq!(tile_at(0.1, 0.1), Some(15 * 16));
        assert_eq!(tile_at(102.3, 102.3), Some(15));
        assert_eq!(tile_at(-0.1, 3.0), None);
        assert_eq!(tile_place(15 * 16 + 3), (3, 0));
    }
}
