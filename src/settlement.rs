//! The project's settlements as the game sees them.
//!
//! A project settlement ([`ProjectSettlement`]) is drawn, exported and
//! tested as the location the game would make of it ([`location_of`]): a
//! [`LocationDefinition`] like those Daggerfall's own locations are read
//! into, so everything that shows or uses Daggerfall's settlements works
//! for the project's too.
//!
//! Named buildings (shops, taverns, temples, guild halls, the palace…) take
//! their name, faction and quality from the location's list of buildings,
//! each the next unused one of its type (see
//! [`crate::buildings::settlement_buildings`]); one the list has none for
//! gets nothing, and goes unnamed in the game. So whenever the cells change,
//! [`fit_buildings`] adds what the list lacks.

use std::collections::HashMap;

use crate::arena2::{
    region_name, Arena2Library, DungeonDefinition, LocationDefinition, LocationExterior, MapPixel, RmbBlock,
    WorldMap,
};
use crate::buildings::is_named_building;
use crate::export::json::new_map_id;
use crate::project::ProjectSettlement;

/// The region a settlement not placed yet is drawn in (for its buildings'
/// and people's names): the one it was copied from, else Daggerfall's.
const UNPLACED_REGION: usize = 17;

/// The land under a project settlement's cells: its project cells' own land
/// (see [`crate::land::cells_land`]), as `library` has them registered.
pub fn cells_land_of(settlement: &ProjectSettlement, library: &Arena2Library) -> crate::land::LandShape {
    let cells = settlement
        .cells
        .iter()
        .enumerate()
        .filter(|(_, cell)| !cell.is_empty())
        .map(|(square, cell)| (square, library.project_rmb_land(&cell.block_name)));
    crate::land::cells_land(settlement.width, cells)
}

/// The land a project settlement stands on: its cells' land with its own
/// shape on top.
pub fn land_of(settlement: &ProjectSettlement, library: &Arena2Library) -> crate::land::LandShape {
    cells_land_of(settlement, library).plus(&settlement.land)
}

/// The location the game would make of `settlement`, where it is placed:
/// at the spot and with the region and ids of the location it replaces, or
/// at its own spot, in that spot's region (`world`), with the ids an export
/// gives it decided on export (shown as 0). `locations` are Daggerfall's.
pub fn location_of(
    settlement: &ProjectSettlement,
    world: Option<&WorldMap>,
    locations: &[LocationDefinition],
) -> LocationDefinition {
    let placement = &settlement.location;
    let replaced = placement
        .replaces
        .as_ref()
        .and_then(|reference| locations.iter().find(|location| reference.is_location(location)));
    let pixel = replaced.map(|location| location.map_pixel).or(placement.map_pixel);
    let region_index = replaced
        .map(|location| location.region_index)
        .or_else(|| pixel.and_then(|pixel| world?.region_at(pixel)))
        .or_else(|| settlement.based_on.as_ref().map(|original| original.region_index))
        .unwrap_or(UNPLACED_REGION);
    LocationDefinition {
        region_index,
        region_name: region_name(region_index),
        name: settlement.name.trim().to_string(),
        location_type: Some(placement.location_type),
        map_pixel: pixel.unwrap_or(MapPixel::new(0, 0)),
        location_id: replaced.map_or(0, |location| location.location_id),
        index_in_region: replaced.map_or(0, |location| location.index_in_region),
        map_id: replaced.map_or_else(|| pixel.map_or(0, new_map_id), |location| location.map_id),
        exterior: LocationExterior {
            width: settlement.width,
            height: settlement.height,
            block_names: settlement.block_names(),
            buildings: settlement.buildings.clone(),
            port_town: placement.port_town,
        },
        has_dungeon: placement.dungeon.is_some(),
        stored: replaced.map(|location| location.stored).unwrap_or_default(),
        discovered: placement.discovered,
    }
}

/// The Daggerfall dungeon under `settlement`, if it has one.
pub fn dungeon_of<'dungeons>(
    settlement: &ProjectSettlement,
    dungeons: &'dungeons [DungeonDefinition],
) -> Option<&'dungeons DungeonDefinition> {
    let reference = settlement.location.dungeon.as_ref()?;
    dungeons.iter().find(|dungeon| reference.is(dungeon))
}

/// Adds to `settlement`'s list of buildings one for each named building of
/// its cells (`blocks`, in its order; `None` for a square without a cell)
/// that the list has none left for, as the game hands them out: so that
/// each gets a name. A new one takes its type, faction and quality from its
/// cell, and a name seed of its own. Returns how many were added.
pub fn fit_buildings(settlement: &mut ProjectSettlement, blocks: &[Option<&RmbBlock>]) -> usize {
    let mut left: HashMap<u8, usize> = HashMap::new();
    for building in settlement.buildings.iter().filter(|building| is_named_building(building.building_type)) {
        *left.entry(building.building_type).or_default() += 1;
    }
    let mut added = 0;
    for building in blocks.iter().flatten().flat_map(|block| &block.buildings) {
        let data = building.data;
        if !is_named_building(data.building_type) {
            continue;
        }
        match left.get_mut(&data.building_type) {
            Some(count) if *count > 0 => *count -= 1,
            _ => {
                let seed = name_seed(settlement, settlement.buildings.len());
                settlement.buildings.push(crate::arena2::LocationBuilding { name_seed: seed, ..data });
                added += 1;
            }
        }
    }
    added
}

/// A name seed for the building `index` of `settlement`'s list: made from
/// its name and the index, so it stays the same if the list is made again.
fn name_seed(settlement: &ProjectSettlement, index: usize) -> u16 {
    // FNV-1a, folded to 16 bits.
    let mut hash: u32 = 0x811c_9dc5;
    for byte in settlement.name.bytes().chain((index as u32).to_le_bytes()) {
        hash ^= u32::from(byte);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    (hash ^ (hash >> 16)) as u16
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arena2::{LocationBuilding, LocationType, RmbBuilding};
    use crate::project::{SettlementCell, SettlementLocation};

    fn settlement() -> ProjectSettlement {
        ProjectSettlement {
            id: 1,
            name: "Testford".to_string(),
            based_on: None,
            width: 2,
            height: 1,
            cells: vec![SettlementCell::daggerfall("A.RMB"), SettlementCell::default()],
            buildings: Vec::new(),
            location: SettlementLocation::default(),
            land: crate::land::LandShape::default(),
        }
    }

    fn block(types: &[u8]) -> RmbBlock {
        RmbBlock {
            buildings: types
                .iter()
                .map(|&building_type| RmbBuilding {
                    data: LocationBuilding { building_type, quality: 7, ..LocationBuilding::default() },
                    ..RmbBuilding::default()
                })
                .collect(),
            ..RmbBlock::default()
        }
    }

    #[test]
    fn every_named_building_gets_an_entry_and_the_list_keeps_what_it_has() {
        let (tavern, house) = (crate::buildings::TAVERN, 18);
        let mut settlement = settlement();
        settlement.buildings.push(LocationBuilding {
            building_type: tavern,
            name_seed: 99,
            ..Default::default()
        });
        let cell = block(&[tavern, house, tavern]);
        // One tavern finds the entry there; the other gets a new one, and houses none.
        assert_eq!(fit_buildings(&mut settlement, &[Some(&cell), None]), 1);
        assert_eq!(settlement.buildings.len(), 2);
        assert_eq!(settlement.buildings[0].name_seed, 99);
        assert_eq!((settlement.buildings[1].building_type, settlement.buildings[1].quality), (tavern, 7));
        // Fitting again changes nothing.
        assert_eq!(fit_buildings(&mut settlement, &[Some(&cell), None]), 0);
    }

    #[test]
    fn a_placed_settlement_takes_its_spots_region_and_a_replacement_the_replaced_ones_ids() {
        let mut settlement = settlement();
        settlement.location = SettlementLocation {
            map_pixel: Some(MapPixel::new(10, 20)),
            location_type: LocationType::City,
            ..SettlementLocation::default()
        };
        let location = location_of(&settlement, None, &[]);
        assert_eq!(location.map_pixel, MapPixel::new(10, 20));
        assert_eq!(location.map_id, new_map_id(MapPixel::new(10, 20)));
        assert_eq!(location.exterior.block_names, ["A.RMB", ""]);
        assert_eq!(location.location_type, Some(LocationType::City));

        let original = LocationDefinition {
            region_index: 5,
            region_name: region_name(5),
            name: "Old Town".to_string(),
            location_type: Some(LocationType::Village),
            map_pixel: MapPixel::new(300, 200),
            location_id: 1234,
            index_in_region: 42,
            map_id: 777,
            exterior: LocationExterior::default(),
            has_dungeon: false,
            stored: crate::arena2::StoredPlace::default(),
            discovered: false,
        };
        settlement.location.replaces = Some(crate::project::LocationReference::to_location(&original));
        let location = location_of(&settlement, None, std::slice::from_ref(&original));
        assert_eq!((location.region_index, location.location_id, location.index_in_region), (5, 1234, 42));
        assert_eq!((location.map_pixel, location.map_id), (MapPixel::new(300, 200), 777));
        assert_eq!(location.name, "Testford");
    }
}
