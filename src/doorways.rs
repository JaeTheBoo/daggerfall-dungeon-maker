//! The standard doorways dungeon cells join by.
//!
//! Every interior (`N`), water (`W`) and border (`B`) cell of Daggerfall has
//! the same eight doorways on its edge, two on each side: an upper one 16.0 m
//! along with its floor at 32.0 m, and a lower one 35.2 m along with its floor
//! at 12.8 m. Cells are never turned, so any of them fits beside any other.
//! `M` cells have none, and the special (`S`) cells of the main story may join
//! at places of their own.
//!
//! What keeps a dungeon closed are the border cells, put on every free side of
//! its interior cells. Inside a border cell no side leads to another side, so
//! the doorways on its outer sides, which open onto nothing, cannot be reached.
//!
//! [`open_doorways`] finds which of the doorways a cell has,
//! [`connected_doorways`] which of them lead to each other inside it, and
//! [`doorways_to_nowhere`] those of a dungeon that the player can reach and
//! that open onto nothing.

use std::sync::Arc;

use glam::{Vec2, Vec3};

use crate::arena2::{Arena2Library, ModelMesh, RDB_BLOCK_SIDE};
use crate::connectors::OpenFace;
use crate::doors::is_action_door;
use crate::picking::{intersect_mesh, Ray};
use crate::project::CellCategory;
use crate::scene::{box_corners, SceneObject, SceneObjectKind};

/// Width and height of a doorway, in metres.
pub const DOORWAY_SIZE: Vec2 = Vec2::new(1.2, 2.2);
/// How far along its side the middle of the upper and lower doorway is, from
/// the west corner (north and south sides) or the south corner (east and west).
const UPPER_ALONG: f32 = 16.0;
const LOWER_ALONG: f32 = 35.2;
/// Height of the upper and lower doorway's floor.
const UPPER_FLOOR: f32 = 32.0;
const LOWER_FLOOR: f32 = 12.8;
/// Depth of the box drawn round a doorway, half of it on each side of the edge.
const BOX_DEPTH: f32 = 0.4;

/// A side of a cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Side {
    North,
    East,
    South,
    West,
}

impl Side {
    pub const ALL: [Self; 4] = [Self::North, Self::East, Self::South, Self::West];

    /// The grid step to the cell next to this side (north is along Z).
    pub fn step(self) -> (i32, i32) {
        match self {
            Self::North => (0, 1),
            Self::East => (1, 0),
            Self::South => (0, -1),
            Self::West => (-1, 0),
        }
    }

    /// The side of the cell next to this one that it meets.
    pub fn opposite(self) -> Self {
        match self {
            Self::North => Self::South,
            Self::East => Self::West,
            Self::South => Self::North,
            Self::West => Self::East,
        }
    }

    /// Unit vector out of the cell through this side.
    fn outward(self) -> Vec3 {
        let (x, z) = self.step();
        Vec3::new(x as f32, 0.0, z as f32)
    }
}

/// One of a cell's eight standard doorways.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Doorway {
    pub side: Side,
    /// Whether it is the side's upper doorway rather than its lower one.
    pub upper: bool,
}

impl Doorway {
    /// Every standard doorway, side by side, the upper one first.
    pub fn all() -> impl Iterator<Item = Self> {
        Side::ALL.into_iter().flat_map(|side| [true, false].map(|upper| Self { side, upper }))
    }

    /// The doorway of the next cell that this one meets.
    pub fn opposite(self) -> Self {
        Self { side: self.side.opposite(), ..self }
    }

    /// The middle of its floor, on the cell's edge, in the cell's space.
    pub fn threshold(self) -> Vec3 {
        let (along, floor) = if self.upper { (UPPER_ALONG, UPPER_FLOOR) } else { (LOWER_ALONG, LOWER_FLOOR) };
        match self.side {
            Side::North => Vec3::new(along, floor, RDB_BLOCK_SIDE),
            Side::East => Vec3::new(RDB_BLOCK_SIDE, floor, along),
            Side::South => Vec3::new(along, floor, 0.0),
            Side::West => Vec3::new(0.0, floor, along),
        }
    }

    /// Unit vector along the side.
    fn along(self) -> Vec3 {
        match self.side {
            Side::North | Side::South => Vec3::X,
            Side::East | Side::West => Vec3::Z,
        }
    }

    /// Its opening, in the cell's space, facing out of the cell.
    pub fn face(self) -> OpenFace {
        OpenFace {
            center: self.threshold() + Vec3::Y * DOORWAY_SIZE.y * 0.5,
            normal: self.side.outward(),
            axes: [self.along(), Vec3::Y],
            half_size: DOORWAY_SIZE * 0.5,
            is_plug: false,
        }
    }

    /// The corners of the box drawn round it, in the cell's space, as
    /// [`box_corners`] orders them.
    pub fn box_corners(self) -> [Vec3; 8] {
        let half = self.along() * DOORWAY_SIZE.x * 0.5 + self.side.outward().abs() * BOX_DEPTH * 0.5;
        let threshold = self.threshold();
        box_corners(threshold - half, threshold + half + Vec3::Y * DOORWAY_SIZE.y)
    }

    /// Its place among [`Self::all`].
    fn index(self) -> usize {
        self.side as usize * 2 + usize::from(!self.upper)
    }
}

/// Some of a cell's eight standard doorways.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DoorwaySet(u8);

impl DoorwaySet {
    /// All eight.
    pub const ALL: Self = Self(u8::MAX);

    pub fn insert(&mut self, doorway: Doorway) {
        self.0 |= 1 << doorway.index();
    }

    pub fn contains(self, doorway: Doorway) -> bool {
        self.0 & (1 << doorway.index()) != 0
    }

    pub fn len(self) -> usize {
        self.0.count_ones() as usize
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub fn iter(self) -> impl Iterator<Item = Doorway> {
        Doorway::all().filter(move |&doorway| self.contains(doorway))
    }

    /// Whether the doorways are all on one side of the cell.
    fn is_on_one_side(self) -> bool {
        Side::ALL.into_iter().filter(|&side| self.iter().any(|doorway| doorway.side == side)).count() <= 1
    }
}

impl FromIterator<Doorway> for DoorwaySet {
    fn from_iter<Doorways: IntoIterator<Item = Doorway>>(doorways: Doorways) -> Self {
        let mut set = Self::default();
        doorways.into_iter().for_each(|doorway| set.insert(doorway));
        set
    }
}

/// Whether cells of `category` have the standard doorways. Only `M` cells do
/// not; special cells may have others instead.
pub fn expects_doorways(category: CellCategory) -> bool {
    category != CellCategory::Variant
}

/// The models of a cell that can stand in the way: the visible ones but for
/// doors that open.
struct Walls<'cell> {
    models: Vec<(&'cell SceneObject, Arc<ModelMesh>)>,
}

impl<'cell> Walls<'cell> {
    fn of(objects: &'cell [SceneObject], library: &mut Arena2Library) -> Self {
        let model_tags = library.model_tags();
        let models = objects
            .iter()
            .filter(|object| object.visible && !is_action_door(object, &model_tags))
            .filter_map(|object| match object.kind {
                SceneObjectKind::Model { model_id, .. } => Some((object, library.model(model_id)?)),
                _ => None,
            })
            .collect();
        Self { models }
    }

    /// Whether a look from `origin` along `direction` (a unit vector) meets a
    /// model within `reach`.
    fn blocks(&self, origin: Vec3, direction: Vec3, reach: f32) -> bool {
        let ray = Ray { origin, direction };
        self.models.iter().any(|(object, mesh)| {
            intersect_mesh(object, mesh, &ray, false).is_some_and(|distance| distance <= reach)
        })
    }

    /// Whether the first surface a look from `origin` along `direction` meets
    /// faces it. Pieces' surfaces face into their rooms, so from a point inside
    /// a room it does, and from the empty space around the rooms it does not.
    fn faces(&self, origin: Vec3, direction: Vec3) -> bool {
        let ray = Ray { origin, direction };
        let nearest = |ignore_back_faces: bool| {
            self.models
                .iter()
                .filter_map(|(object, mesh)| intersect_mesh(object, mesh, &ray, ignore_back_faces))
                .min_by(f32::total_cmp)
        };
        nearest(true).zip(nearest(false)).is_some_and(|(facing, any)| facing <= any + 0.01)
    }
}

/// How far inside the cell's edge the look out through a doorway starts, and
/// how far past the edge it goes: walls stand on the edge, just inside it, or
/// (some large pieces') a little past it.
const LOOK_INSIDE: f32 = 0.5;
const LOOK_OUTSIDE: f32 = 2.0;
/// Which of the standard doorways the cell made of `objects` has: places a
/// person can go out through, inside a room (not in the empty space around the
/// rooms). The floor need not be at the standard height: in some of
/// Daggerfall's caves a doorway is high up in a wall.
pub fn open_doorways(objects: &[SceneObject], library: &mut Arena2Library) -> DoorwaySet {
    let walls = Walls::of(objects, library);
    Doorway::all()
        .filter(|doorway| {
            let face = doorway.face();
            let inside = face.center - face.normal * LOOK_INSIDE;
            let [across, up] = [face.axes[0] * face.half_size.x * 0.5, face.axes[1] * face.half_size.y * 0.5];
            let is_clear = |offset| !walls.blocks(inside + offset, face.normal, LOOK_INSIDE + LOOK_OUTSIDE);
            // Through its middle, and most of the way round it: a pillar may stand at its side.
            is_clear(Vec3::ZERO)
                && [across, -across, up, -up].into_iter().filter(|&offset| is_clear(offset)).count() > 2
                && walls.faces(inside, -Vec3::Y)
                && walls.faces(inside, Vec3::Y)
        })
        .collect()
}

/// Distance between the points of the grid a cell's space is walked on, in
/// metres, and how far the points are from the corners of the pieces, which
/// stand on multiples of it.
const STEP: f32 = 0.4;
const OFFSET: f32 = 0.125;
/// Points along each side of a cell, with one more past the edge on either side.
const ACROSS: usize = (RDB_BLOCK_SIDE / STEP) as usize + 2;

/// The grid a cell's space is walked on: for each point, which of the steps to
/// the next point along X, Y and Z a model is in the way of (a bit each).
struct WalkGrid {
    height: usize,
    /// Position of the grid's first point.
    base: Vec3,
    blocked: Vec<u8>,
}

impl WalkGrid {
    fn of(walls: &Walls<'_>) -> Self {
        let triangles: Vec<[Vec3; 3]> = walls
            .models
            .iter()
            .flat_map(|(object, mesh)| {
                let matrix = object.model_matrix();
                mesh.submeshes.iter().flat_map(move |submesh| {
                    submesh.indices.as_chunks::<3>().0.iter().map(move |triangle| {
                        triangle
                            .map(|vertex| matrix.transform_point3(submesh.vertices[vertex as usize].position))
                    })
                })
            })
            .collect();
        let heights = triangles.iter().flatten().map(|point| point.y);
        let (low, high) =
            heights.fold((UPPER_FLOOR, UPPER_FLOOR), |(low, high), y| (low.min(y), high.max(y)));
        // Room for a body below and above everything.
        let first_layer = (low / STEP).floor() - 2.0;
        let height = ((high / STEP).ceil() - first_layer) as usize + 3;
        let base = Vec3::new(-STEP, first_layer * STEP, -STEP) + OFFSET;
        let mut grid = Self { height, base, blocked: vec![0; ACROSS * ACROSS * height] };
        for triangle in &triangles {
            for axis in 0..3 {
                grid.block_steps(triangle, axis);
            }
        }
        grid
    }

    /// Marks the steps along `axis` that `triangle` is in the way of.
    fn block_steps(&mut self, triangle: &[Vec3; 3], axis: usize) {
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        let [a, b, c] = triangle.map(|point| Vec2::new(point[u], point[v]));
        let area = (b - a).perp_dot(c - a);
        if area.abs() < 1e-5 {
            return;
        }
        let size = [ACROSS, self.height, ACROSS];
        let range = |values: [f32; 3], along: usize| {
            let low = values.into_iter().fold(f32::MAX, f32::min);
            let high = values.into_iter().fold(f32::MIN, f32::max);
            let first = ((low - self.base[along]) / STEP).ceil().max(0.0) as usize;
            let end = ((high - self.base[along]) / STEP).floor() + 1.0;
            first..(end.max(0.0) as usize).min(size[along])
        };
        for row in range([a.y, b.y, c.y], v) {
            for column in range([a.x, b.x, c.x], u) {
                let point = Vec2::new(self.base[u] + column as f32 * STEP, self.base[v] + row as f32 * STEP);
                let weights = [
                    (b - point).perp_dot(c - point) / area,
                    (c - point).perp_dot(a - point) / area,
                    (a - point).perp_dot(b - point) / area,
                ];
                // A little past the edges, so no look slips between two triangles.
                if weights.iter().any(|&weight| weight < -0.002) {
                    continue;
                }
                let depth: f32 =
                    weights.iter().zip(triangle).map(|(weight, corner)| weight * corner[axis]).sum();
                let step = ((depth - self.base[axis]) / STEP).floor();
                if step >= 0.0 && (step as usize) < size[axis] {
                    let mut at = [0; 3];
                    (at[axis], at[u], at[v]) = (step as usize, column, row);
                    let index = self.index(at);
                    self.blocked[index] |= 1 << axis;
                }
            }
        }
    }

    fn index(&self, [x, y, z]: [usize; 3]) -> usize {
        (y * ACROSS + z) * ACROSS + x
    }

    /// Whether a body (two points each way, so that it does not slip through
    /// cracks between pieces) fits with its lowest corner at `at`: nothing
    /// stands between any two of its points.
    fn fits(&self, at: [usize; 3]) -> bool {
        (0..3).all(|axis| {
            (0..4).all(|corner| {
                let mut point = at;
                point[(axis + 1) % 3] += corner & 1;
                point[(axis + 2) % 3] += corner >> 1;
                self.blocked[self.index(point)] & (1 << axis) == 0
            })
        })
    }

    /// Where a body standing just inside `doorway` has its lowest corner.
    fn inside(&self, doorway: Doorway) -> [usize; 3] {
        let corner = doorway.threshold() - doorway.along() * STEP;
        let mut at = [0, 1, 2].map(|axis| ((corner[axis] - self.base[axis]) / STEP).ceil().max(0.0) as usize);
        match doorway.side {
            Side::North => at[2] = ACROSS - 3,
            Side::East => at[0] = ACROSS - 3,
            Side::South => at[2] = 1,
            Side::West => at[0] = 1,
        }
        at
    }
}

/// The doorways `open` of the cell made of `objects`, in groups that lead to
/// each other inside it, with doors open and everything else as it stands.
///
/// A doorway whose way leaks out of the cell's pieces is in a group of its
/// own, as everything would connect through the empty space around them.
pub fn connected_doorways(
    objects: &[SceneObject],
    open: DoorwaySet,
    library: &mut Arena2Library,
) -> Vec<DoorwaySet> {
    if open.is_empty() {
        return Vec::new();
    }
    let grid = WalkGrid::of(&Walls::of(objects, library));
    let mut walked = vec![false; grid.blocked.len()];
    let mut groups: Vec<DoorwaySet> = Vec::new();
    for doorway in open.iter() {
        if groups.iter().any(|group| group.contains(doorway)) {
            continue;
        }
        let alone = DoorwaySet::from_iter([doorway]);
        let start = grid.inside(doorway);
        if !grid.fits(start) || walked[grid.index(start)] {
            groups.push(alone);
            continue;
        }
        let mut leaks = false;
        let mut here = vec![false; grid.blocked.len()];
        let mut to_walk = vec![start];
        here[grid.index(start)] = true;
        while let Some(at) = to_walk.pop() {
            if at[1] == 0 || at[1] + 2 >= grid.height {
                leaks = true;
                break;
            }
            for axis in 0..3 {
                for forward in [false, true] {
                    let mut next = at;
                    next[axis] = if forward { at[axis] + 1 } else { at[axis] - 1 };
                    // Stay inside the cell's edge.
                    if axis != 1 && !(1..=ACROSS - 3).contains(&next[axis]) {
                        continue;
                    }
                    let index = grid.index(next);
                    if !here[index] && grid.fits(next) {
                        here[index] = true;
                        to_walk.push(next);
                    }
                }
            }
        }
        groups.push(match leaks {
            true => alone,
            false => open.iter().filter(|&other| here[grid.index(grid.inside(other))]).collect(),
        });
        walked.iter_mut().zip(here).for_each(|(walked, here)| *walked |= here);
    }
    groups
}

/// How every border cell of Daggerfall connects its doorways `open`: the two on
/// the north side lead to each other, as do the two on the west side, and each
/// one on the east and south sides leads to a dead end of its own.
fn daggerfall_border_groups(open: DoorwaySet) -> Vec<DoorwaySet> {
    let mut groups: Vec<DoorwaySet> = [Side::North, Side::West]
        .into_iter()
        .map(|side| open.iter().filter(|doorway| doorway.side == side).collect())
        .collect();
    let dead_ends = open.iter().filter(|doorway| matches!(doorway.side, Side::East | Side::South));
    groups.extend(dead_ends.map(|doorway| DoorwaySet::from_iter([doorway])));
    groups
}

/// What a cell's doorways are, for telling whether a dungeon is closed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CellDoorways {
    /// The standard doorways the cell has.
    pub open: DoorwaySet,
    /// Those of a border cell, in groups that lead to each other inside it.
    /// Any other cell's doorways are one group: the player can be anywhere in it.
    groups: Vec<DoorwaySet>,
    is_border: bool,
}

impl CellDoorways {
    /// Finds the doorways of the cell of `category` made of `objects`.
    /// `is_daggerfalls` says it is one of Daggerfall's own, whose border cells
    /// all connect their doorways the same way.
    pub fn find(
        category: CellCategory,
        is_daggerfalls: bool,
        objects: &[SceneObject],
        library: &mut Arena2Library,
    ) -> Self {
        let open = open_doorways(objects, library);
        let is_border = category == CellCategory::Border;
        let groups = match (is_border, is_daggerfalls) {
            (false, _) => vec![open],
            (true, true) => daggerfall_border_groups(open),
            (true, false) => connected_doorways(objects, open, library),
        };
        Self { open, groups, is_border }
    }

    /// Whether no side of the cell leads to another side, as a border cell's must not.
    pub fn is_sealed(&self) -> bool {
        self.groups.iter().all(|group| group.is_on_one_side())
    }
}

/// A cell's doorways, and the grid spot the cell is at in its dungeon.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlacedDoorways {
    pub spot: (i32, i32),
    pub doorways: CellDoorways,
}

/// The cell among `cells` that doorway `doorway` of cell `cell` leads into: the
/// one on that side, if it has a doorway there.
pub fn cell_beyond(cells: &[PlacedDoorways], cell: usize, doorway: Doorway) -> Option<usize> {
    let ((x, z), (step_x, step_z)) = (cells[cell].spot, doorway.side.step());
    let next = cells.iter().position(|next| next.spot == (x + step_x, z + step_z))?;
    cells[next].doorways.open.contains(doorway.opposite()).then_some(next)
}

/// The doorways of the dungeon made of `cells` that the player can reach and
/// that open onto nothing, as the index of their cell and the doorway: no cell
/// is on that side, or it has no doorway there. The outer doorways of border
/// cells count only where the cell leads to them from inside the dungeon.
pub fn doorways_to_nowhere(cells: &[PlacedDoorways]) -> Vec<(usize, Doorway)> {
    // Walk from the interior cells through every doorway that leads into
    // another cell, a group of connected doorways at a time.
    let mut to_visit: Vec<(usize, DoorwaySet)> = cells
        .iter()
        .enumerate()
        .filter(|(_, cell)| !cell.doorways.is_border)
        .map(|(index, cell)| (index, cell.doorways.open))
        .collect();
    let mut reached: Vec<DoorwaySet> = vec![DoorwaySet::default(); cells.len()];
    for &(cell, group) in &to_visit {
        reached[cell] = group;
    }
    let mut nowhere = Vec::new();
    while let Some((cell, group)) = to_visit.pop() {
        for doorway in group.iter() {
            let Some(next) = cell_beyond(cells, cell, doorway) else {
                nowhere.push((cell, doorway));
                continue;
            };
            let arrival = doorway.opposite();
            if reached[next].contains(arrival) {
                continue;
            }
            let group = cells[next].doorways.groups.iter().find(|group| group.contains(arrival));
            if let Some(&group) = group {
                group.iter().for_each(|doorway| reached[next].insert(doorway));
                to_visit.push((next, group));
            }
        }
    }
    nowhere.sort_by_key(|&(cell, doorway)| (cell, doorway.index()));
    nowhere
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cell(spot: (i32, i32), is_border: bool, groups: Vec<DoorwaySet>) -> PlacedDoorways {
        let open = groups.iter().flat_map(|group| group.iter()).collect();
        PlacedDoorways { spot, doorways: CellDoorways { open, groups, is_border } }
    }

    fn interior(spot: (i32, i32)) -> PlacedDoorways {
        cell(spot, false, vec![DoorwaySet::ALL])
    }

    fn border(spot: (i32, i32)) -> PlacedDoorways {
        let side = |side| Doorway::all().filter(|doorway| doorway.side == side).collect();
        cell(spot, true, Side::ALL.map(side).to_vec())
    }

    #[test]
    fn doorways_meet_those_of_the_next_cell() {
        assert_eq!(Doorway::all().count(), 8);
        for (place, doorway) in Doorway::all().enumerate() {
            assert_eq!(doorway.index(), place);
            let (x, z) = doorway.side.step();
            let next_cell = Vec3::new(x as f32, 0.0, z as f32) * RDB_BLOCK_SIDE;
            let met = doorway.opposite().threshold() + next_cell;
            assert!(met.distance(doorway.threshold()) < 1e-4, "{doorway:?}");
            assert_eq!(doorway.opposite().opposite(), doorway);
        }
    }

    #[test]
    fn border_cells_on_every_side_close_a_dungeon() {
        let around = [(0, 1), (1, 0), (0, -1), (-1, 0)];
        let mut cells = vec![interior((0, 0))];
        cells.extend(around.map(border));
        assert_eq!(doorways_to_nowhere(&cells), []);

        // Without the one to the east, both doorways there open onto nothing.
        cells.remove(2);
        let east = |upper| (0, Doorway { side: Side::East, upper });
        assert_eq!(doorways_to_nowhere(&cells), [east(true), east(false)]);

        // Nor does a cell without doorways close them.
        cells.push(cell((1, 0), false, Vec::new()));
        assert_eq!(doorways_to_nowhere(&cells), [east(true), east(false)]);
    }

    #[test]
    fn a_border_cell_that_can_be_walked_through_closes_nothing() {
        let mut cells = vec![interior((0, 0))];
        cells.extend([(0, 1), (0, -1), (-1, 0)].map(border));
        // Its upper doorways all lead to each other, its lower ones to nothing else.
        let upper: DoorwaySet = Doorway::all().filter(|doorway| doorway.upper).collect();
        let mut groups = vec![upper];
        groups.extend(
            Doorway::all().filter(|doorway| !doorway.upper).map(|doorway| DoorwaySet::from_iter([doorway])),
        );
        cells.push(cell((1, 0), true, groups));
        assert!(!cells[4].doorways.is_sealed() && cells[1].doorways.is_sealed());

        let found = doorways_to_nowhere(&cells);
        let outer = [Side::North, Side::East, Side::South].map(|side| (4, Doorway { side, upper: true }));
        assert_eq!(found, outer);
    }
}
