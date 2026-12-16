//! The shape of the land a settlement stands on, and of the land under an
//! outdoor cell of the project.
//!
//! Daggerfall Unity makes the land of each map pixel from the world map's
//! heights, then levels the area of the location there: flat, at the land's
//! average height, sloping out to the land round it
//! (`TerrainHelper.BlendLocationTerrainJob`), and the town stands on that
//! floor. The land is a grid of heights, one at each corner of the game's
//! ground tiles: 6.4 m apart, 16 tiles along a cell and 128 along a map pixel.
//!
//! A settlement's [`LandShape`] raises (or lowers) the land at the corners
//! the user shaped, in metres above the town's floor, wherever they are in its
//! map pixel: under its cells or round them. Its cells keep their own heights:
//! buildings stand where they stand, so land raised under one buries it and land
//! lowered leaves it in the air. Outside the town, the game's own hills are
//! there as well, under the shape. An exported `.dfmod` carries a script that
//! shapes the land in the game ([`crate::export::land_script`]), and so do tests.
//!
//! An outdoor cell of the project has a shape of its own, over its 17 × 17
//! corners, which goes wherever the cell goes: a settlement stands on its
//! cells' land ([`cells_land`]; where cells meet, on the average of theirs),
//! with its own shape on top.
//!
//! The editor works on a [`LandGrid`]: for a settlement every corner of the
//! map pixel, round the settlement as the game places it there
//! ([`LandArea::of`]), and for a cell its own corners ([`LandArea::cell`]).
//! The corners on the map pixel's edge stay as the game makes them, so the
//! land still meets the next map pixel's.

use std::collections::BTreeMap;
use std::f32::consts::PI;

use glam::{Vec2, Vec3};

use crate::arena2::RMB_BLOCK_SIDE;
use crate::picking::Ray;

/// Ground tiles along a cell's side (`RMBLayout.RMBTilesPerBlock`).
pub const CELL_TILES: i32 = 16;
/// Ground tiles along a map pixel's side (`RMBLayout.RMBTilesPerTerrain`).
pub const MAP_PIXEL_TILES: i32 = 128;
/// Side of a ground tile, in world units (metres in the game): 6.4.
pub const TILE_SIDE: f32 = RMB_BLOCK_SIDE / CELL_TILES as f32;
/// The most the land is raised or lowered, in metres.
pub const MAX_LAND_HEIGHT: f32 = 1000.0;
/// Heights nearer 0 than this are flat (half a centimetre).
const FLAT: f32 = 0.005;

/// How fast the brushes work at full strength, under the brush's middle: in
/// metres a second for raising, lowering and roughening, and as the share of
/// the way to their height a second for smoothing, flattening and setting.
const RAISE_SPEED: f32 = 10.0;
const ROUGHEN_SPEED: f32 = 4.0;
const SETTLE_RATE: f32 = 6.0;

/// How a settlement's land is raised and lowered: a height in metres (above
/// the town's floor) at each shaped corner of the game's ground tiles, by its
/// column from the settlement's west edge and its row from its south edge
/// (negative outside the town, to the west and south). Corners not listed are
/// at the town's floor.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LandShape {
    heights: BTreeMap<(i32, i32), f32>,
}

impl LandShape {
    /// Whether nothing is raised or lowered.
    pub fn is_flat(&self) -> bool {
        self.heights.is_empty()
    }

    /// How many corners are raised or lowered.
    pub fn shaped_corners(&self) -> usize {
        self.heights.len()
    }

    /// The height at the corner `column`, `row`.
    pub fn height(&self, column: i32, row: i32) -> f32 {
        self.heights.get(&(column, row)).copied().unwrap_or(0.0)
    }

    /// Puts the corner `column`, `row` at `height` (within [`MAX_LAND_HEIGHT`]).
    pub fn set(&mut self, column: i32, row: i32, height: f32) {
        let height = height.clamp(-MAX_LAND_HEIGHT, MAX_LAND_HEIGHT);
        if height.abs() < FLAT || !height.is_finite() {
            self.heights.remove(&(column, row));
        } else {
            self.heights.insert((column, row), height);
        }
    }

    /// The shaped corners, by column and row (row by row from the south, each from the west).
    pub fn corners(&self) -> impl Iterator<Item = ((i32, i32), f32)> + '_ {
        let mut corners: Vec<((i32, i32), f32)> =
            self.heights.iter().map(|(&corner, &height)| (corner, height)).collect();
        corners.sort_by_key(|&((column, row), _)| (row, column));
        corners.into_iter()
    }

    /// The shape as the game's script reads it: for each corner, its column,
    /// its row and its height in whole centimetres, all separated by spaces.
    pub fn script_text(&self) -> String {
        let mut words = Vec::with_capacity(self.heights.len() * 3);
        for ((column, row), height) in self.corners() {
            let centimetres = (height * 100.0).round() as i32;
            if centimetres != 0 {
                words.extend([column.to_string(), row.to_string(), centimetres.to_string()]);
            }
        }
        words.join(" ")
    }

    /// This shape with `other` laid on top: the heights of both added.
    pub fn plus(&self, other: &LandShape) -> LandShape {
        let mut sum = self.clone();
        for (&(column, row), &height) in &other.heights {
            sum.set(column, row, sum.height(column, row) + height);
        }
        sum
    }
}

/// The land a town's cells bring with them: each cell's own shape where it
/// stands, and where cells meet, the average of theirs (a cell with flat
/// land counting as 0). `cells` gives each filled square (its place in the
/// town's list, row by row from the south, `width` to a row) and its cell's
/// land, if it has any; the corners are counted from the town's south-west
/// corner.
pub fn cells_land<'shape>(
    width: usize,
    cells: impl IntoIterator<Item = (usize, Option<&'shape LandShape>)>,
) -> LandShape {
    let width = width.max(1);
    let mut sums: BTreeMap<(i32, i32), (f32, u32)> = BTreeMap::new();
    let mut any = false;
    for (square, land) in cells {
        let (west, south) = ((square % width) as i32 * CELL_TILES, (square / width) as i32 * CELL_TILES);
        any |= land.is_some_and(|land| !land.is_flat());
        for row in 0..=CELL_TILES {
            for column in 0..=CELL_TILES {
                let height = land.map_or(0.0, |land| land.height(column, row));
                let sum = sums.entry((west + column, south + row)).or_insert((0.0, 0));
                *sum = (sum.0 + height, sum.1 + 1);
            }
        }
    }
    let mut shape = LandShape::default();
    if any {
        for ((column, row), (sum, count)) in sums {
            shape.set(column, row, sum / count as f32);
        }
    }
    shape
}

/// The land shaped: a settlement's map pixel round it, as the game places
/// the settlement there, or an outdoor cell on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LandArea {
    /// Its south-west corner, in tile corners from the settlement's own (so
    /// both are negative, or 0 for a settlement filling its map pixel).
    pub west: i32,
    pub south: i32,
    /// Tiles along its side.
    pub size: i32,
    /// Whether the corners on its edge stay as the game makes them (a map pixel's do).
    fixed_edge: bool,
}

impl LandArea {
    /// The map pixel round a settlement of `width` × `height` cells whose
    /// first cell is `first_block`, as Daggerfall Unity lays it out
    /// (`TerrainHelper.GetLocationTerrainTileOrigin`): in the middle, except a
    /// settlement of one cell whose name begins `CUST` (such as Privateer's
    /// Hold), which the game puts 72 tiles from the west and 55 from the south.
    pub fn of(width: usize, height: usize, first_block: &str) -> Self {
        let (width, height) = (width.max(1) as i32, height.max(1) as i32);
        let (east, north) = match width == 1 && height == 1 && first_block.starts_with("CUST") {
            true => (72, 55),
            false => {
                ((MAP_PIXEL_TILES - width * CELL_TILES) / 2, (MAP_PIXEL_TILES - height * CELL_TILES) / 2)
            }
        };
        Self { west: -east, south: -north, size: MAP_PIXEL_TILES, fixed_edge: true }
    }

    /// An outdoor cell on its own: all its corners, its edge too.
    pub fn cell() -> Self {
        Self { west: 0, south: 0, size: CELL_TILES, fixed_edge: false }
    }

    /// Whether the corner `column`, `row` can be shaped: in the area, and
    /// for a map pixel not on its edge.
    pub fn can_shape(&self, column: i32, row: i32) -> bool {
        let (x, y) = (column - self.west, row - self.south);
        match self.fixed_edge {
            true => x > 0 && x < self.size && y > 0 && y < self.size,
            false => (0..=self.size).contains(&x) && (0..=self.size).contains(&y),
        }
    }

    /// Its south-west and north-east corners, in world units (x to the east, y to the north).
    pub fn bounds(&self) -> (Vec2, Vec2) {
        let south_west = Vec2::new(self.west as f32, self.south as f32) * TILE_SIDE;
        (south_west, south_west + Vec2::splat(self.size as f32 * TILE_SIDE))
    }

    /// Corners along its side.
    fn side(&self) -> usize {
        self.size as usize + 1
    }

    /// The place of the corner `column`, `row` in a grid of its corners.
    fn index(&self, column: i32, row: i32) -> Option<usize> {
        let (x, y) = (column - self.west, row - self.south);
        let side = self.side() as i32;
        ((0..side).contains(&x) && (0..side).contains(&y)).then(|| y as usize * self.side() + x as usize)
    }
}

/// What a land brush does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LandTool {
    Raise,
    Lower,
    /// Evens out bumps, each corner towards those round it.
    Smooth,
    /// Brings the land towards the height where the stroke began.
    Flatten,
    /// Brings the land towards a height of the user's choosing.
    SetHeight,
    /// Makes the land bumpy.
    Roughen,
}

impl LandTool {
    pub const ALL: [LandTool; 6] = [
        LandTool::Raise,
        LandTool::Lower,
        LandTool::Smooth,
        LandTool::Flatten,
        LandTool::SetHeight,
        LandTool::Roughen,
    ];

    pub fn name(self) -> &'static str {
        match self {
            LandTool::Raise => "Raise",
            LandTool::Lower => "Lower",
            LandTool::Smooth => "Smooth",
            LandTool::Flatten => "Flatten",
            LandTool::SetHeight => "Set height",
            LandTool::Roughen => "Roughen",
        }
    }

    pub fn explanation(self) -> &'static str {
        match self {
            LandTool::Raise => "Raises the land under the brush, most in its middle (hold Shift to lower)",
            LandTool::Lower => "Lowers the land under the brush, most in its middle (hold Shift to raise)",
            LandTool::Smooth => "Evens out bumps and dips under the brush",
            LandTool::Flatten => "Brings the land under the brush to the height where you began the stroke",
            LandTool::SetHeight => {
                "Brings the land under the brush to the height chosen below (0 is the town's floor)"
            }
            LandTool::Roughen => "Makes the land under the brush bumpy",
        }
    }
}

/// A land brush: its tool, how far it reaches and how hard it works.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Brush {
    pub tool: LandTool,
    /// How far from its middle it reaches, in world units.
    pub radius: f32,
    /// How hard it works, from 0 to 1.
    pub strength: f32,
    /// The height [`LandTool::Flatten`] and [`LandTool::SetHeight`] bring the land to.
    pub target: f32,
}

/// The land of a settlement's whole map pixel, or of a cell: the height of
/// every corner, for editing and drawing it.
#[derive(Debug, Clone, PartialEq)]
pub struct LandGrid {
    area: LandArea,
    /// Row by row from the south, each from the west.
    heights: Vec<f32>,
}

impl LandGrid {
    /// The land of `area`, shaped as `shape` is.
    pub fn new(area: LandArea, shape: &LandShape) -> Self {
        Self::on(area, &LandShape::default(), shape)
    }

    /// The land of `area`, shaped as `base` (a settlement's cells' land) with
    /// `shape` on top.
    pub fn on(area: LandArea, base: &LandShape, shape: &LandShape) -> Self {
        let mut grid = Self { area, heights: vec![0.0; area.side() * area.side()] };
        for ((column, row), height) in base.corners().chain(shape.corners()) {
            if area.can_shape(column, row) {
                if let Some(index) = area.index(column, row) {
                    grid.heights[index] += height;
                }
            }
        }
        grid
    }

    pub fn area(&self) -> LandArea {
        self.area
    }

    /// Whether nothing is raised or lowered.
    pub fn is_flat(&self) -> bool {
        self.heights.iter().all(|height| height.abs() < FLAT)
    }

    /// The height at the corner `column`, `row` (0 outside the map pixel).
    pub fn height(&self, column: i32, row: i32) -> f32 {
        self.area.index(column, row).map_or(0.0, |index| self.heights[index])
    }

    fn set(&mut self, column: i32, row: i32, height: f32) -> bool {
        if !self.area.can_shape(column, row) {
            return false;
        }
        let Some(index) = self.area.index(column, row) else { return false };
        let height = height.clamp(-MAX_LAND_HEIGHT, MAX_LAND_HEIGHT);
        let changed = (self.heights[index] - height).abs() > 1e-6;
        self.heights[index] = height;
        changed
    }

    /// The lowest and highest heights, counting the flat edge.
    pub fn height_range(&self) -> (f32, f32) {
        self.heights
            .iter()
            .fold((0.0_f32, 0.0_f32), |(low, high), &height| (low.min(height), high.max(height)))
    }

    /// The height of the land at `point` (x to the east, y to the north, in
    /// world units), between the corners round it as Unity's terrain is drawn
    /// and sampled: each tile is two triangles, split from its south-west
    /// corner to its north-east one (`TerrainData.GetInterpolatedHeight`).
    pub fn height_at(&self, point: Vec2) -> f32 {
        let tiles = point / TILE_SIDE;
        let (column, row) = (tiles.x.floor() as i32, tiles.y.floor() as i32);
        let (across, up) = (tiles.x - column as f32, tiles.y - row as f32);
        let south_west = self.height(column, row);
        let north_east = self.height(column + 1, row + 1);
        match across > up {
            true => {
                let south_east = self.height(column + 1, row);
                south_west + (south_east - south_west) * across + (north_east - south_east) * up
            }
            false => {
                let north_west = self.height(column, row + 1);
                south_west + (north_east - north_west) * across + (north_west - south_west) * up
            }
        }
    }

    /// Which way the land faces at the corner `column`, `row`.
    pub fn normal(&self, column: i32, row: i32) -> Vec3 {
        let east = self.height(column + 1, row) - self.height(column - 1, row);
        let north = self.height(column, row + 1) - self.height(column, row - 1);
        Vec3::new(-east / (2.0 * TILE_SIDE), 1.0, -north / (2.0 * TILE_SIDE)).normalize()
    }

    /// Writes the grid's heights into `shape`, less those of `base` (what
    /// it was made [`on`](Self::on)), for every corner of the area; corners
    /// of `shape` outside it (left there by an earlier size of the
    /// settlement) are kept.
    pub fn store_in(&self, shape: &mut LandShape, base: &LandShape) {
        for row in self.area.south..=self.area.south + self.area.size {
            for column in self.area.west..=self.area.west + self.area.size {
                let height = match self.area.can_shape(column, row) {
                    true => self.height(column, row) - base.height(column, row),
                    false => 0.0,
                };
                shape.set(column, row, height);
            }
        }
    }

    /// Works `brush` on the land round `centre` (x to the east, y to the
    /// north) for `seconds`. Returns whether the land changed.
    pub fn paint(&mut self, brush: &Brush, centre: Vec2, seconds: f32) -> bool {
        let radius = brush.radius.max(TILE_SIDE * 0.5);
        let amount = brush.strength.clamp(0.0, 1.0) * seconds.max(0.0);
        let first = ((centre - Vec2::splat(radius)) / TILE_SIDE).floor();
        let last = ((centre + Vec2::splat(radius)) / TILE_SIDE).ceil();
        // Smoothing evens out the land as it was before this step.
        let before = (brush.tool == LandTool::Smooth).then(|| self.clone());
        let mut changed = false;
        for row in first.y as i32..=last.y as i32 {
            for column in first.x as i32..=last.x as i32 {
                if !self.area.can_shape(column, row) {
                    continue;
                }
                let distance = (Vec2::new(column as f32, row as f32) * TILE_SIDE).distance(centre);
                if distance >= radius {
                    continue;
                }
                // Most in the middle, fading smoothly to nothing at the edge.
                let weight = 0.5 * (1.0 + (PI * distance / radius).cos());
                let share = |rate: f32| (rate * amount * weight).min(1.0);
                let height = self.height(column, row);
                let new_height = match brush.tool {
                    LandTool::Raise => height + RAISE_SPEED * amount * weight,
                    LandTool::Lower => height - RAISE_SPEED * amount * weight,
                    LandTool::Smooth => {
                        let before = before.as_ref().unwrap_or(self);
                        let mut sum = 0.0;
                        for (east, north) in NEIGHBOURHOOD {
                            sum += before.height(column + east, row + north);
                        }
                        let average = sum / NEIGHBOURHOOD.len() as f32;
                        height + (average - height) * share(SETTLE_RATE)
                    }
                    LandTool::Flatten | LandTool::SetHeight => {
                        height + (brush.target - height) * share(SETTLE_RATE)
                    }
                    LandTool::Roughen => height + bump(column, row) * ROUGHEN_SPEED * amount * weight,
                };
                changed |= self.set(column, row, new_height);
            }
        }
        changed
    }

    /// Puts every corner from `first` to `last` (columns and rows, both
    /// included) back at the town's floor. Returns whether the land changed.
    pub fn level(&mut self, first: (i32, i32), last: (i32, i32)) -> bool {
        let mut changed = false;
        for row in first.1..=last.1 {
            for column in first.0..=last.0 {
                changed |= self.set(column, row, 0.0);
            }
        }
        changed
    }

    /// Where `ray` first meets the land of the area, if it does.
    pub fn ray_hit(&self, ray: &Ray) -> Option<Vec3> {
        let (low, high) = self.height_range();
        let (south_west, north_east) = self.area.bounds();
        let minimum = Vec3::new(south_west.x, low - 0.5, south_west.y);
        let maximum = Vec3::new(north_east.x, high + 0.5, north_east.y);
        let (enter, leave) = ray_box(ray, minimum, maximum)?;
        let above = |distance: f32| {
            let point = ray.point_at(distance);
            point.y - self.height_at(Vec2::new(point.x, point.z))
        };
        let step = TILE_SIDE / 8.0;
        let mut distance = enter.max(0.0);
        if above(distance) <= 0.0 {
            return Some(ray.point_at(distance));
        }
        while distance < leave {
            let next = (distance + step).min(leave);
            if above(next) <= 0.0 {
                // Narrowed down between the last point above the land and the first below it.
                let (mut over, mut under) = (distance, next);
                for _ in 0..24 {
                    let middle = 0.5 * (over + under);
                    match above(middle) > 0.0 {
                        true => over = middle,
                        false => under = middle,
                    }
                }
                return Some(ray.point_at(under));
            }
            distance = next;
        }
        None
    }
}

/// A corner and the eight round it, for smoothing.
const NEIGHBOURHOOD: [(i32, i32); 9] =
    [(-1, -1), (0, -1), (1, -1), (-1, 0), (0, 0), (1, 0), (-1, 1), (0, 1), (1, 1)];

/// A bump between -1 and 1 for the corner `column`, `row`, the same every time.
fn bump(column: i32, row: i32) -> f32 {
    let mut hash = (column as u32).wrapping_mul(0x8da6_b343) ^ (row as u32).wrapping_mul(0xd816_3841);
    hash ^= hash >> 13;
    hash = hash.wrapping_mul(0x5bd1_e995);
    hash ^= hash >> 15;
    (hash & 0xffff) as f32 / 32767.5 - 1.0
}

/// Where `ray` enters and leaves the box from `minimum` to `maximum`, if it meets it ahead.
fn ray_box(ray: &Ray, minimum: Vec3, maximum: Vec3) -> Option<(f32, f32)> {
    let (mut enter, mut leave) = (f32::NEG_INFINITY, f32::INFINITY);
    for axis in 0..3 {
        let (origin, direction) = (ray.origin[axis], ray.direction[axis]);
        if direction.abs() < 1e-9 {
            if origin < minimum[axis] || origin > maximum[axis] {
                return None;
            }
            continue;
        }
        let (first, second) = ((minimum[axis] - origin) / direction, (maximum[axis] - origin) / direction);
        enter = enter.max(first.min(second));
        leave = leave.min(first.max(second));
    }
    (leave >= enter.max(0.0)).then_some((enter, leave))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn brush(tool: LandTool) -> Brush {
        Brush { tool, radius: 20.0, strength: 1.0, target: 0.0 }
    }

    #[test]
    fn the_game_centres_a_settlement_in_its_map_pixel_except_custom_one_cell_places() {
        let corner = |area: LandArea| (area.west, area.south);
        assert_eq!(corner(LandArea::of(2, 2, "TVRNAL01.RMB")), (-48, -48));
        assert_eq!(corner(LandArea::of(8, 8, "A.RMB")), (0, 0));
        assert_eq!(corner(LandArea::of(3, 1, "A.RMB")), (-40, -56));
        assert_eq!(corner(LandArea::of(1, 1, "CUSTAA05.RMB")), (-72, -55));
        assert_eq!(corner(LandArea::of(1, 1, "TVRNAL01.RMB")), (-56, -56));
        // The map pixel's edge stays as the game makes it.
        let area = LandArea::of(2, 2, "A.RMB");
        assert!(area.can_shape(-47, 79) && !area.can_shape(-48, 0) && !area.can_shape(0, 80));
        // A cell on its own is shaped to its edge.
        let cell = LandArea::cell();
        assert!(
            cell.can_shape(0, 0)
                && cell.can_shape(16, 16)
                && !cell.can_shape(17, 3)
                && !cell.can_shape(-1, 3)
        );
    }

    #[test]
    fn heights_between_corners_follow_the_terrains_triangles() {
        let mut shape = LandShape::default();
        shape.set(1, 0, 4.0);
        shape.set(1, 1, 8.0);
        let grid = LandGrid::new(LandArea::of(2, 2, "A.RMB"), &shape);
        let at = |x: f32, y: f32| grid.height_at(Vec2::new(x, y) * TILE_SIDE);
        assert_eq!(at(0.0, 0.0), 0.0);
        assert!((at(1.0, 1.0) - 8.0).abs() < 1e-5);
        // South-east of the diagonal, the south-east corner counts; north-west of it, the north-west one.
        // (Bilinear would give 3.75.)
        assert!((at(0.75, 0.25) - 4.0).abs() < 1e-5, "{}", at(0.75, 0.25));
        assert!((at(0.25, 0.75) - 2.0).abs() < 1e-5, "{}", at(0.25, 0.75));
    }

    #[test]
    fn brushes_raise_lower_smooth_and_level_within_their_reach() {
        let area = LandArea::of(2, 2, "A.RMB");
        let mut grid = LandGrid::new(area, &LandShape::default());
        let centre = Vec2::splat(10.0 * TILE_SIDE);
        assert!(grid.paint(&brush(LandTool::Raise), centre, 0.5));
        let middle = grid.height(10, 10);
        assert!((middle - 5.0).abs() < 1e-4, "{middle}");
        // Less further out, and nothing beyond the brush's reach.
        assert!(grid.height(12, 10) > 0.0 && grid.height(12, 10) < middle);
        assert_eq!(grid.height(14, 10), 0.0);
        grid.paint(&brush(LandTool::Smooth), centre, 0.1);
        assert!(grid.height(10, 10) < middle && grid.height(12, 10) > 0.0);
        grid.paint(&brush(LandTool::Lower), centre, 2.0);
        assert!(grid.height(10, 10) < 0.0);
        // Set height brings it to the chosen height, given time.
        let level = Brush { target: 3.0, ..brush(LandTool::SetHeight) };
        for _ in 0..30 {
            grid.paint(&level, centre, 0.1);
        }
        assert!((grid.height(10, 10) - 3.0).abs() < 0.01, "{}", grid.height(10, 10));
        assert!(grid.level((0, 0), (32, 32)));
        assert!(grid.is_flat());
    }

    #[test]
    fn the_map_pixels_edge_is_never_shaped_and_the_shape_is_kept_outside_the_grid() {
        let area = LandArea::of(8, 8, "A.RMB");
        let mut grid = LandGrid::new(area, &LandShape::default());
        grid.paint(&brush(LandTool::Raise), Vec2::ZERO, 1.0);
        assert_eq!(grid.height(0, 0), 0.0);
        assert!(grid.height(1, 1) > 0.0);
        // A corner left outside the map pixel by an earlier size is kept.
        let mut shape = LandShape::default();
        shape.set(-20, 5, 2.0);
        grid.store_in(&mut shape, &LandShape::default());
        assert_eq!(shape.height(-20, 5), 2.0);
        assert!(shape.height(1, 1) > 0.0);
        assert_eq!(LandGrid::new(area, &shape).height(-20, 5), 0.0);
    }

    #[test]
    fn a_ray_from_above_meets_the_shaped_land() {
        let mut shape = LandShape::default();
        for row in 0..=4 {
            for column in 0..=4 {
                shape.set(column, row, 10.0);
            }
        }
        let grid = LandGrid::new(LandArea::of(1, 1, "A.RMB"), &shape);
        let down = Ray { origin: Vec3::new(12.8, 100.0, 12.8), direction: Vec3::NEG_Y };
        let hit = grid.ray_hit(&down).unwrap();
        assert!((hit.y - 10.0).abs() < 0.01, "{hit}");
        // A slanting ray over the flat land meets it at the floor.
        let slant =
            Ray { origin: Vec3::new(-200.0, 50.0, -200.0), direction: Vec3::new(1.0, -1.0, 0.0).normalize() };
        let hit = grid.ray_hit(&slant).unwrap();
        assert!(hit.y.abs() < 0.01 && (hit.x + 150.0).abs() < 0.05, "{hit}");
        // Looking up, it meets nothing.
        assert!(grid.ray_hit(&Ray { origin: Vec3::new(-100.0, 5.0, -100.0), direction: Vec3::Y }).is_none());
    }

    #[test]
    fn a_town_stands_on_its_cells_land_averaged_where_they_meet() {
        // A cell raised by 4 m everywhere, east of a flat one, in a town two cells wide.
        let mut hill = LandShape::default();
        for row in 0..=CELL_TILES {
            for column in 0..=CELL_TILES {
                hill.set(column, row, 4.0);
            }
        }
        let flat = LandShape::default();
        let land = cells_land(2, [(0, Some(&flat)), (1, Some(&hill))]);
        assert_eq!(land.height(5, 5), 0.0);
        assert_eq!(land.height(20, 3), 4.0);
        assert_eq!(land.height(32, 16), 4.0);
        // Where they meet, half way.
        assert_eq!(land.height(16, 7), 2.0);
        // The cell above a filled square is counted from the south: square 3 is the second row's east.
        let raised = cells_land(2, [(3, Some(&hill))]);
        assert_eq!((raised.height(20, 20), raised.height(20, 3)), (4.0, 0.0));
        // No cell with land of its own: nothing.
        assert!(cells_land(2, [(0, Some(&flat)), (1, None)]).is_flat());

        // The town's own shape lies on top, and is stored without the cells' land.
        let area = LandArea::of(2, 1, "A.RMB");
        let mut own = LandShape::default();
        own.set(20, 3, 1.0);
        let mut grid = LandGrid::on(area, &land, &own);
        assert_eq!(grid.height(20, 3), 5.0);
        assert!(grid.level((20, 3), (20, 3)));
        let mut stored = own.clone();
        grid.store_in(&mut stored, &land);
        assert_eq!(stored.height(20, 3), -4.0);
        assert_eq!(stored.shaped_corners(), 1);
        assert_eq!(land.plus(&stored).height(20, 3), 0.0);
    }

    #[test]
    fn a_cell_on_its_own_is_shaped_to_its_edges() {
        let mut grid = LandGrid::new(LandArea::cell(), &LandShape::default());
        assert!(grid.paint(&brush(LandTool::Raise), Vec2::ZERO, 1.0));
        assert!(grid.height(0, 0) > 0.0);
        assert_eq!(grid.height(-1, 0), 0.0);
        let mut shape = LandShape::default();
        grid.store_in(&mut shape, &LandShape::default());
        assert!(
            shape.height(0, 0) > 0.0 && shape.corners().all(|((column, row), _)| column >= 0 && row >= 0)
        );
        let (south_west, north_east) = LandArea::cell().bounds();
        assert_eq!((south_west, north_east), (Vec2::ZERO, Vec2::splat(RMB_BLOCK_SIDE)));
    }

    #[test]
    fn the_script_reads_corners_and_centimetres() {
        let mut shape = LandShape::default();
        shape.set(3, -2, 1.234);
        shape.set(-1, 4, -0.5);
        shape.set(0, 0, 0.001);
        assert_eq!(shape.script_text(), "3 -2 123 -1 4 -50");
        assert_eq!(shape.shaped_corners(), 2);
    }
}
