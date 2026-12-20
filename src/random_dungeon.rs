//! Random dungeons, laid out by the rules Daggerfall's own follow.
//!
//! Every interior and border cell has the same doorways on its edge (see
//! [`crate::doorways`]), so any interior cells placed side by side join, and a
//! border cell on every side left free closes the dungeon. As in Daggerfall's
//! dungeons, a third of the interior cells have water, an interior cell is
//! used once (a border cell may be used again), and the player arrives in one
//! of the interior cells: one with an exit door and a start marker, which all
//! of Daggerfall's have.

use std::collections::BTreeSet;

use crate::arena2::Arena2Library;
use crate::doorways::{CellDoorways, DoorwaySet, Side};
use crate::project::{CellCategory, ItemId, Project, ProjectDungeonRoom, ProjectRoom};
use crate::scene::SceneObject;

/// How many interior cells a random dungeon can have. Daggerfall's own have up
/// to four, and those of the main story up to nine.
pub const INTERIOR_CELLS: std::ops::RangeInclusive<usize> = 1..=16;
/// One in this many interior cells has water, as in Daggerfall's dungeons.
const WATER_SHARE: u64 = 3;

/// What to make.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RandomDungeonOptions {
    /// Number of interior cells, with or without water; the border cells come on top.
    pub interior_cells: usize,
    /// Whether cells with water may be used.
    pub water: bool,
}

impl Default for RandomDungeonOptions {
    fn default() -> Self {
        Self { interior_cells: 3, water: true }
    }
}

/// A cell a random dungeon can use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CellChoice {
    /// The block it is (for a project cell, the one it was made from).
    pub block_name: String,
    /// The project cell, or `None` for one of Daggerfall's.
    pub room: Option<ItemId>,
    pub category: CellCategory,
    /// Whether the player can arrive in it: it has an exit door and a start marker.
    pub can_start: bool,
}

/// Daggerfall's cells a random dungeon can use: every interior, water and
/// border cell, all of which have the standard doorways.
pub fn daggerfall_cells(library: &Arena2Library) -> Vec<CellChoice> {
    library
        .rdb_block_names()
        .into_iter()
        .filter_map(|block_name| {
            let category = CellCategory::of_block(&block_name)?;
            let is_interior = matches!(category, CellCategory::Interior | CellCategory::Water);
            (is_interior || category == CellCategory::Border).then_some(CellChoice {
                block_name,
                room: None,
                category,
                can_start: is_interior,
            })
        })
        .collect()
}

/// The cells of `project` a random dungeon can use, and why the others of its
/// interior, water and border cells cannot be used (each with its name).
pub fn project_cells(project: &Project, library: &mut Arena2Library) -> (Vec<CellChoice>, Vec<String>) {
    let (mut cells, mut unfit) = (Vec::new(), Vec::new());
    for room in project.rooms() {
        if matches!(room.category, CellCategory::Variant | CellCategory::Special) {
            continue;
        }
        let doorways = CellDoorways::find(room.category, false, &room.objects, library);
        if doorways.open != DoorwaySet::ALL {
            unfit.push(format!("{}: has {} of the 8 doorways", room.name, doorways.open.len()));
        } else if room.category == CellCategory::Border && !doorways.is_sealed() {
            unfit.push(format!("{}: a border cell whose sides lead to each other", room.name));
        } else {
            cells.push(CellChoice {
                block_name: room.placed_block_name(),
                room: Some(room.id),
                category: room.category,
                can_start: can_start(room),
            });
        }
    }
    (cells, unfit)
}

/// Whether the player can arrive in the interior cell `room` and leave the dungeon from it.
fn can_start(room: &ProjectRoom) -> bool {
    room.category != CellCategory::Border
        && room.objects.iter().any(SceneObject::is_exit_door)
        && room.objects.iter().any(|object| object.is_marker_record(crate::scene::START_MARKER_RECORD))
}

/// Lays out a random dungeon, the start cell first. The same `options`, cells
/// and `seed` give the same dungeon. The cells `own` are used before
/// `daggerfall`'s. `None` if there are not enough cells to choose from, or no
/// border cell, or none the player can arrive in.
pub fn generate(
    options: RandomDungeonOptions,
    own: &[CellChoice],
    daggerfall: &[CellChoice],
    seed: u64,
) -> Option<Vec<ProjectDungeonRoom>> {
    let mut random = Random(seed);
    let interiors = pick_interiors(options, own, daggerfall, &mut random)?;
    let spots = interior_spots(interiors.len(), &mut random);
    let taken: BTreeSet<(i32, i32)> = spots.iter().copied().collect();

    let mut rooms: Vec<ProjectDungeonRoom> = interiors
        .into_iter()
        .zip(&spots)
        .enumerate()
        .map(|(index, (cell, &spot))| placed(cell, spot, index == 0))
        .collect();

    // A border cell on every side left free.
    let free: BTreeSet<(i32, i32)> =
        spots.iter().flat_map(|&spot| neighbours(spot)).filter(|spot| !taken.contains(spot)).collect();
    let is_border = |cell: &&CellChoice| cell.category == CellCategory::Border;
    let mut own_borders: Vec<&CellChoice> = own.iter().filter(is_border).collect();
    random.shuffle(&mut own_borders);
    let borders: Vec<&CellChoice> = own.iter().chain(daggerfall).filter(is_border).collect();
    for spot in free {
        let cell = match own_borders.pop() {
            Some(cell) => cell,
            None => *borders.get(random.below(borders.len()))?,
        };
        rooms.push(placed(cell, spot, false));
    }
    Some(rooms)
}

fn placed(cell: &CellChoice, (grid_x, grid_z): (i32, i32), is_starting_block: bool) -> ProjectDungeonRoom {
    ProjectDungeonRoom {
        block_name: cell.block_name.clone(),
        grid_x,
        grid_z,
        is_starting_block,
        room: cell.room,
    }
}

/// Chooses the interior cells, each once: the user's own first. The first one can be the start.
fn pick_interiors<'cells>(
    options: RandomDungeonOptions,
    own: &'cells [CellChoice],
    daggerfall: &'cells [CellChoice],
    random: &mut Random,
) -> Option<Vec<&'cells CellChoice>> {
    let of = |cells: &'cells [CellChoice], category: CellCategory| -> Vec<&'cells CellChoice> {
        cells.iter().filter(|cell| cell.category == category).collect()
    };
    let mut own_interiors = of(own, CellCategory::Interior);
    if options.water {
        own_interiors.extend(of(own, CellCategory::Water));
    }
    let mut dry = of(daggerfall, CellCategory::Interior);
    let mut wet = if options.water { of(daggerfall, CellCategory::Water) } else { Vec::new() };
    for cells in [&mut own_interiors, &mut dry, &mut wet] {
        random.shuffle(cells);
    }

    let mut chosen = own_interiors;
    chosen.truncate(options.interior_cells);
    while chosen.len() < options.interior_cells {
        let wants_water = random.below(WATER_SHARE as usize) == 0;
        let (first, second) = if wants_water { (&mut wet, &mut dry) } else { (&mut dry, &mut wet) };
        chosen.push(first.pop().or_else(|| second.pop())?);
    }
    // The player arrives in the first that can be the start. If none can, one of Daggerfall's takes a place.
    match chosen.iter().position(|cell| cell.can_start) {
        Some(start) => chosen.swap(0, start),
        None => {
            let start = dry.into_iter().chain(wet).find(|cell| cell.can_start)?;
            *chosen.first_mut()? = start;
        }
    }
    Some(chosen)
}

/// `count` grid spots that hang together side by side, in a random shape; the
/// first, the start cell's, is at (0, 0) and may be anywhere in the shape.
fn interior_spots(count: usize, random: &mut Random) -> Vec<(i32, i32)> {
    let mut spots = vec![(0, 0)];
    while spots.len() < count {
        let free: BTreeSet<(i32, i32)> =
            spots.iter().flat_map(|&spot| neighbours(spot)).filter(|spot| !spots.contains(spot)).collect();
        let free: Vec<(i32, i32)> = free.into_iter().collect();
        spots.push(free[random.below(free.len())]);
    }
    random.shuffle(&mut spots);
    let (start_x, start_z) = spots[0];
    spots.into_iter().map(|(x, z)| (x - start_x, z - start_z)).collect()
}

/// The grid spots next to `spot`, on its four sides.
fn neighbours((x, z): (i32, i32)) -> [(i32, i32); 4] {
    Side::ALL.map(|side| {
        let (step_x, step_z) = side.step();
        (x + step_x, z + step_z)
    })
}

/// A number that differs each time, to make a different dungeon with.
pub fn new_seed() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    std::collections::hash_map::RandomState::new().build_hasher().finish()
}

/// One of `choices`, always the same one for `seed`.
pub fn pick<Choice: Copy>(choices: &[Choice], seed: u64) -> Option<Choice> {
    (!choices.is_empty()).then(|| choices[Random(seed).below(choices.len())])
}

/// A small random number generator (SplitMix64), so a seed always gives the same dungeon.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut value = self.0;
        value = (value ^ (value >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        value ^ (value >> 31)
    }

    /// A number from 0 up to but not including `end` (0 if `end` is 0).
    fn below(&mut self, end: usize) -> usize {
        (self.next() % (end.max(1) as u64)) as usize
    }

    fn shuffle<Item>(&mut self, items: &mut [Item]) {
        for last in (1..items.len()).rev() {
            items.swap(last, self.below(last + 1));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cells(letter: char, count: usize) -> Vec<CellChoice> {
        let category = CellCategory::from_letter(letter).unwrap();
        (0..count)
            .map(|number| CellChoice {
                block_name: format!("{letter}{number:07}.RDB"),
                room: None,
                category,
                can_start: category != CellCategory::Border,
            })
            .collect()
    }

    fn daggerfalls() -> Vec<CellChoice> {
        [cells('N', 93), cells('W', 30), cells('B', 15)].concat()
    }

    #[test]
    fn interiors_hang_together_with_a_border_cell_on_every_free_side() {
        let daggerfall = daggerfalls();
        for seed in 0..300 {
            let interior_cells = 1 + seed as usize % INTERIOR_CELLS.end();
            let options = RandomDungeonOptions { interior_cells, water: true };
            let rooms = generate(options, &[], &daggerfall, seed).unwrap();
            assert_eq!(generate(options, &[], &daggerfall, seed).unwrap(), rooms);

            let spot = |room: &ProjectDungeonRoom| (room.grid_x, room.grid_z);
            let is_border = |room: &&ProjectDungeonRoom| room.block_name.starts_with('B');
            let all: BTreeSet<(i32, i32)> = rooms.iter().map(spot).collect();
            assert_eq!(all.len(), rooms.len(), "two cells share a spot");
            let interiors: Vec<&ProjectDungeonRoom> = rooms.iter().filter(|room| !is_border(room)).collect();
            assert_eq!(interiors.len(), interior_cells);
            let names: BTreeSet<&str> = interiors.iter().map(|room| room.block_name.as_str()).collect();
            assert_eq!(names.len(), interior_cells, "an interior cell is used twice");

            // One start cell, an interior one, and every side of every interior cell taken.
            assert!(rooms[0].is_starting_block && spot(&rooms[0]) == (0, 0));
            assert_eq!(rooms.iter().filter(|room| room.is_starting_block).count(), 1);
            let interior_spots: BTreeSet<(i32, i32)> = interiors.iter().map(|room| spot(room)).collect();
            for &at in &interior_spots {
                assert!(neighbours(at).iter().all(|next| all.contains(next)));
            }
            // No border cell stands where none is needed.
            for border in rooms.iter().filter(is_border) {
                assert!(neighbours(spot(border)).iter().any(|next| interior_spots.contains(next)));
            }
            // The interior cells can all be reached from the start.
            let mut reached = BTreeSet::from([(0, 0)]);
            while let Some(next) = reached
                .iter()
                .flat_map(|&at| neighbours(at))
                .find(|next| interior_spots.contains(next) && !reached.contains(next))
            {
                reached.insert(next);
            }
            assert_eq!(reached, interior_spots);
        }
    }

    #[test]
    fn water_is_left_out_when_not_wanted_and_seeds_differ() {
        let daggerfall = daggerfalls();
        let count_wet = |water: bool| -> usize {
            (0..200)
                .filter_map(|seed| {
                    generate(RandomDungeonOptions { interior_cells: 4, water }, &[], &daggerfall, seed)
                })
                .flatten()
                .filter(|room| room.block_name.starts_with('W'))
                .count()
        };
        assert_eq!(count_wet(false), 0);
        // About a third of 800 interior cells.
        assert!((200..340).contains(&count_wet(true)), "{}", count_wet(true));

        let options = RandomDungeonOptions::default();
        let layouts: Vec<_> = (0..20).map(|seed| generate(options, &[], &daggerfall, seed)).collect();
        assert!(layouts.iter().skip(1).all(|layout| *layout != layouts[0]));
    }

    #[test]
    fn own_cells_are_used_first() {
        let own_cell = |id: ItemId, category: CellCategory, can_start: bool| CellChoice {
            block_name: format!("Mine {id}"),
            room: Some(id),
            category,
            can_start,
        };
        let own = [
            own_cell(1, CellCategory::Interior, false),
            own_cell(2, CellCategory::Interior, true),
            own_cell(3, CellCategory::Border, false),
        ];
        let options = RandomDungeonOptions { interior_cells: 4, water: true };
        for seed in 0..50 {
            let rooms = generate(options, &own, &daggerfalls(), seed).unwrap();
            let uses = |id| rooms.iter().filter(|room| room.room == Some(id)).count();
            assert!(uses(1) == 1 && uses(2) == 1 && uses(3) >= 1);
            assert_eq!(rooms[0].room, Some(2), "the start needs an exit and a start marker");
        }

        // A lone cell of the user's that the player cannot arrive in gives way to one of Daggerfall's.
        let one = RandomDungeonOptions { interior_cells: 1, water: false };
        let rooms = generate(one, &own[..1], &daggerfalls(), 7).unwrap();
        assert!(rooms[0].is_starting_block && rooms[0].room.is_none());

        // Without any border cell there is no closing it.
        assert_eq!(generate(one, &[], &cells('N', 5), 7), None);
        assert_eq!(generate(options, &[], &[], 7), None);
    }
}
