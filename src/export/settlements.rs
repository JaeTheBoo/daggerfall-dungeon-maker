//! Exporting the project's settlements as Daggerfall Unity locations.
//!
//! A settlement becomes a location file in `WorldData`: a new location of
//! its own (`locationnew-<name>-<region>.json`), or one taking the place of
//! one of Daggerfall's (`location-<region>-<index>.json`, keeping what the
//! game's own map table knows it by: its index, ids, map id, position, type
//! and travel map setting). Its cells are Daggerfall's outdoor cells, which
//! the game already has, or the project's own, written beside it as block
//! files (see [`super::outdoor_cell_files`]). A dungeon under it is written with it.
//!
//! The location's list of buildings is written as Daggerfall's own are:
//! every building of its cells in order (cell by cell from the south-west,
//! each cell's buildings in order), each named one with the name, faction
//! and quality the game hands it from the settlement's list, and each with
//! its cell as its sector. So the game hands each named building exactly
//! its own entry.
//!
//! Daggerfall Unity finds locations by their name and map id in a region,
//! and fails to load a region where two share one, so a settlement's name
//! must be its own in its region.

use std::collections::HashMap;

use super::json;
use crate::arena2::{
    region_name, Arena2Library, ClassicLocation, DungeonDefinition, LocationBuilding, LocationDefinition,
    LocationExterior, RmbBlock, WorldMap,
};
use crate::buildings::is_named_building;
use crate::project::{ItemId, Project, ProjectOutdoorCell, ProjectSettlement};

/// Whether a project settlement can be exported, and why not.
#[derive(Debug, Clone)]
pub struct SettlementCheck {
    pub id: ItemId,
    pub name: String,
    /// Whether it is placed on the world map (at a spot, or replacing a location).
    pub placed: bool,
    /// What stops it being exported.
    pub problems: Vec<String>,
    /// What the game does with it that the user may not expect.
    pub notes: Vec<String>,
    /// Whether its land (or its cells') is shaped, which only a `.dfmod`'s script does in the game.
    pub shaped_land: bool,
}

impl SettlementCheck {
    /// Whether it can be exported.
    pub fn is_ready(&self) -> bool {
        self.placed && self.problems.is_empty()
    }
}

/// Checks every settlement of the project for export.
pub fn check_settlements(project: &Project, library: &mut Arena2Library) -> Vec<SettlementCheck> {
    // The project's own outdoor cells are read as Daggerfall's are.
    crate::outdoor_cell::register_project_cells(project, library);
    let world = library.world_map();
    let locations = library.locations();
    let dungeons = library.dungeons();
    project
        .settlements()
        .into_iter()
        .map(|settlement| {
            let placement = &settlement.location;
            let placed = placement.map_pixel.is_some() || placement.replaces.is_some();
            let (mut problems, mut notes) = (Vec::new(), Vec::new());
            if placed {
                problems = settlement_problems(project, settlement, world.as_deref(), &locations, &dungeons);
                problems.extend(cell_problems(project, settlement, library));
                notes = settlement_notes(settlement, &locations);
            }
            SettlementCheck {
                id: settlement.id,
                name: settlement.name.clone(),
                placed,
                problems,
                notes,
                shaped_land: !crate::settlement::land_of(settlement, library).is_flat(),
            }
        })
        .collect()
}

/// What stops `settlement` being exported where it is placed: its name, its
/// spot, and other locations of the project that would take the same place.
fn settlement_problems(
    project: &Project,
    settlement: &ProjectSettlement,
    world: Option<&WorldMap>,
    locations: &[LocationDefinition],
    dungeons: &[DungeonDefinition],
) -> Vec<String> {
    let mut problems = Vec::new();
    let placement = &settlement.location;
    let name = settlement.name.trim();
    if name.is_empty() {
        problems.push("It has no name".to_string());
    }
    let replaced = match &placement.replaces {
        Some(reference) => match locations.iter().find(|location| reference.is_location(location)) {
            Some(location) => Some(location),
            None => {
                problems.push(format!("{} is not in the game data", reference.label()));
                return problems;
            }
        },
        None => None,
    };
    let pixel = match (replaced, placement.map_pixel) {
        (Some(location), _) => location.map_pixel,
        (None, Some(pixel)) => pixel,
        (None, None) => return problems,
    };
    let region_index = match replaced {
        Some(location) => Some(location.region_index),
        None => world.and_then(|world| world.region_at(pixel)),
    };
    if replaced.is_none() {
        if !pixel.is_on_map() {
            problems.push(format!("{pixel} is off the world map"));
        } else if world.is_some_and(|world| world.has_regions()) && region_index.is_none() {
            problems.push("Its spot is in the sea, outside every region".to_string());
        }
        if let Some(world) = world {
            for location in world.locations_at(pixel) {
                problems.push(format!(
                    "Daggerfall's {} ({}) is already at its spot",
                    location.name,
                    region_name(location.region_index)
                ));
            }
        }
    }
    for (other, _) in
        project.placed_locations(Some(settlement.id)).into_iter().filter(|(_, other)| *other == pixel)
    {
        problems.push(format!("{other}, in this project, is already at its spot"));
    }
    // A location can be replaced once: by one settlement, or for its dungeon by one dungeon.
    if let Some(replaced) = replaced {
        for other in project.settlements().into_iter().filter(|other| other.id != settlement.id) {
            if other.location.replaces.as_ref().is_some_and(|reference| reference.is_location(replaced)) {
                problems.push(format!("{}, in this project, replaces {} too", other.name, replaced.name));
            }
        }
        for dungeon in project.dungeons() {
            let replaces_its_dungeon = dungeon.location.replaces.as_ref().is_some_and(|reference| {
                reference.region_index == replaced.region_index && reference.name == replaced.name
            });
            if replaces_its_dungeon {
                problems.push(format!(
                    "{}, in this project, replaces the dungeon under {}: a location can only be replaced once",
                    dungeon.name, replaced.name
                ));
            }
        }
    }
    // The game finds locations by name in their region.
    if let Some(region_index) = region_index.filter(|_| !name.is_empty()) {
        let taken_in_daggerfall = locations.iter().any(|location| {
            location.region_index == region_index
                && location.name.eq_ignore_ascii_case(name)
                && replaced.is_none_or(|replaced| !std::ptr::eq(replaced, location))
        });
        if taken_in_daggerfall {
            problems.push(format!(
                "{} already has a location called {name}: the game needs each name once in a region",
                region_name(region_index)
            ));
        }
        let others = project
            .settlements()
            .into_iter()
            .filter(|other| other.id != settlement.id && other.name.trim().eq_ignore_ascii_case(name))
            .filter_map(|other| Some(super::settlements::region_of(other, world, locations)? == region_index))
            .any(|same_region| same_region);
        let other_dungeons = project.dungeons().into_iter().any(|dungeon| {
            dungeon.name.trim().eq_ignore_ascii_case(name)
                && dungeon.location.map_pixel.and_then(|pixel| world?.region_at(pixel)) == Some(region_index)
        });
        if others || other_dungeons {
            problems.push(format!(
                "Something else of this project in {} is called {name}",
                region_name(region_index)
            ));
        }
    }
    if let Some(reference) = &placement.dungeon {
        if !dungeons.iter().any(|dungeon| reference.is(dungeon)) {
            problems.push(format!("Its dungeon, {}, is not in the game data", reference.label()));
        }
    }
    problems
}

/// The region `settlement` is placed in, if it is placed.
pub(crate) fn region_of(
    settlement: &ProjectSettlement,
    world: Option<&WorldMap>,
    locations: &[LocationDefinition],
) -> Option<usize> {
    match &settlement.location.replaces {
        Some(reference) => locations
            .iter()
            .find(|location| reference.is_location(location))
            .map(|location| location.region_index),
        None => world?.region_at(settlement.location.map_pixel?),
    }
}

/// What stops `settlement`'s cells being exported: squares without a cell,
/// cells the game data does not have, and outdoor cells of the project the
/// game could not read.
fn cell_problems(
    project: &Project,
    settlement: &ProjectSettlement,
    library: &mut Arena2Library,
) -> Vec<String> {
    let mut problems = Vec::new();
    let empty = settlement.cells.iter().filter(|cell| cell.is_empty()).count();
    if empty > 0 {
        problems.push(format!("{empty} of its squares have no cell"));
    }
    let mut checked = Vec::new();
    for cell in settlement.cells.iter().filter(|cell| !cell.is_empty()) {
        match cell.cell {
            Some(id) if checked.contains(&id) => {}
            Some(id) => {
                checked.push(id);
                match project.outdoor_cell(id) {
                    Some(own) => problems.extend(own_cell_problems(own, library)),
                    None => problems.push(format!("{} is no longer in the project", cell.block_name)),
                }
            }
            None if library.rmb_block(&cell.block_name).is_err() => {
                problems.push(format!("{} is not in the game data", cell.block_name));
            }
            None => {}
        }
    }
    problems
}

/// What stops the project outdoor cell `cell` being written as the game reads it.
fn own_cell_problems(cell: &ProjectOutdoorCell, library: &Arena2Library) -> Vec<String> {
    let mut problems = Vec::new();
    let name = cell.name.trim();
    if let Err(problem) = json::RmbBlockFile::of(&cell.block_name(), 0, &cell.data) {
        problems.push(format!("Its cell {name}: {problem}"));
    }
    if cell.data.has_shared_record_offsets() {
        problems.push(format!(
            "Its cell {name} has flats, people or doors sharing a record number, which the game tells them apart by"
        ));
    }
    for model_id in cell.data.model_ids() {
        if crate::custom_models::is_custom_model(model_id) && library.custom_model_files(model_id).is_none() {
            problems.push(format!(
                "Its cell {name} uses the custom model {model_id}, which is not imported on this computer"
            ));
        }
    }
    problems
}

/// What the game does with `settlement` that the user may not expect.
fn settlement_notes(settlement: &ProjectSettlement, locations: &[LocationDefinition]) -> Vec<String> {
    let mut notes = Vec::new();
    let replaced = settlement
        .location
        .replaces
        .as_ref()
        .and_then(|reference| locations.iter().find(|location| reference.is_location(location)));
    if let Some(replaced) = replaced {
        // The game's own map table keeps saying what the location is.
        if replaced.location_type.is_some_and(|kind| kind != settlement.location.location_type) {
            notes.push(format!(
                "It stays a {} on the travel map, as {} is in the game's map table",
                replaced.location_type.map_or("location", |kind| kind.name()),
                replaced.name
            ));
        }
        if replaced.discovered != settlement.location.discovered {
            notes.push(format!(
                "The travel map shows it as it shows {} ({})",
                replaced.name,
                if replaced.discovered { "from the start" } else { "once found" }
            ));
        }
        if replaced.name != settlement.name.trim() {
            notes.push(format!(
                "Quests and the game's map table still know it as {}; it shows as {} where the game reads its \
                 location file",
                replaced.name,
                settlement.name.trim()
            ));
        }
    }
    notes
}

/// The location ids an export gives the project's new settlements (placed,
/// replacing none), by settlement, after those of its new dungeons: see
/// [`super::new_location_ids`].
pub(crate) fn new_settlement_ids(
    project: &Project,
    used: &mut std::collections::HashSet<u16>,
) -> HashMap<ItemId, u16> {
    project
        .settlements()
        .into_iter()
        .filter(|settlement| settlement.location.replaces.is_none())
        .filter_map(|settlement| {
            Some((settlement.id, super::new_location_id(settlement.location.map_pixel?, used)?))
        })
        .collect()
}

/// The location's list of buildings as an export writes it: every building
/// of `blocks` (the settlement's cells, in its order) in order, a named one
/// with the entry of `pool` (the settlement's list) the game hands it, each
/// with its cell as its sector.
pub fn exported_buildings(pool: &[LocationBuilding], blocks: &[&RmbBlock]) -> Vec<LocationBuilding> {
    let mut used = vec![false; pool.len()];
    let mut buildings = Vec::new();
    for (cell, block) in blocks.iter().enumerate() {
        for building in &block.buildings {
            let mut data = building.data;
            if is_named_building(data.building_type) {
                let found = (0..pool.len())
                    .find(|&index| !used[index] && pool[index].building_type == data.building_type);
                if let Some(index) = found {
                    used[index] = true;
                    data = LocationBuilding { building_type: data.building_type, ..pool[index] };
                }
            }
            data.sector = cell as i16;
            buildings.push(data);
        }
    }
    buildings
}

/// The location file of `settlement`: its path inside the mod's folder and
/// its contents. `location_id` is its id when it is a new location (see
/// [`new_settlement_ids`]).
pub(crate) fn settlement_file(
    settlement: &ProjectSettlement,
    location_id: u16,
    library: &mut Arena2Library,
) -> Result<super::ExportedFile, String> {
    let world = library.world_map().ok_or("MAPS.BSA was not found, so the world map cannot be read")?;
    let locations = library.locations();
    let dungeons = library.dungeons();
    let name = settlement.name.trim();
    let replaced = match &settlement.location.replaces {
        Some(reference) => Some(
            locations
                .iter()
                .find(|location| reference.is_location(location))
                .ok_or_else(|| format!("{} is not in the game data", reference.label()))?,
        ),
        None => None,
    };
    let pixel = match (replaced, settlement.location.map_pixel) {
        (Some(location), _) => location.map_pixel,
        (None, Some(pixel)) => pixel,
        (None, None) => return Err(format!("{name} is not placed on the world map")),
    };
    let region_index = match replaced {
        Some(location) => location.region_index,
        None => world.region_at(pixel).ok_or_else(|| format!("{name} is in the sea"))?,
    };
    let mut blocks = Vec::new();
    for cell in &settlement.cells {
        if cell.is_empty() {
            return Err(format!("A square of {name} has no cell"));
        }
        blocks.push(
            library.rmb_block(&cell.block_name).map_err(|error| format!("{}: {error}", cell.block_name))?,
        );
    }
    let block_refs: Vec<&RmbBlock> = blocks.iter().collect();
    let exterior = LocationExterior {
        width: settlement.width,
        height: settlement.height,
        block_names: settlement.block_names(),
        buildings: exported_buildings(&settlement.buildings, &block_refs),
        port_town: settlement.location.port_town,
    };
    // The dungeon under it, and what a replacement keeps of the location it replaces.
    let dungeon = crate::settlement::dungeon_of(settlement, &dungeons);
    let replaced_dungeon = replaced.and_then(|location| {
        dungeons
            .iter()
            .find(|dungeon| dungeon.region_index == location.region_index && dungeon.name == location.name)
    });
    let classic: Option<ClassicLocation> = replaced.map(|location| {
        replaced_dungeon.and_then(|dungeon| dungeon.classic).unwrap_or_else(|| location.classic())
    });
    let blocks: Vec<json::DungeonBlock> = dungeon
        .map(|dungeon| {
            dungeon
                .blocks
                .iter()
                .map(|block| json::DungeonBlock {
                    x: block.grid_x as i8,
                    z: block.grid_z as i8,
                    is_starting_block: block.is_starting_block,
                    block_name: block.block_name.clone(),
                    water_level: 0,
                    castle_block: false,
                })
                .collect()
        })
        .unwrap_or_default();
    // A replacement keeps what the game's own map table says of it.
    let (location_type, discovered) = match replaced {
        Some(location) => {
            (location.location_type.unwrap_or(settlement.location.location_type), location.discovered)
        }
        None => (settlement.location.location_type, settlement.location.discovered),
    };
    let music_seed = match (classic.as_ref(), dungeon.and_then(|dungeon| dungeon.classic)) {
        (Some(classic), _) if classic.dungeon_music_seed != 0 => classic.dungeon_music_seed,
        (_, Some(original)) => original.dungeon_music_seed,
        _ => u32::from(location_id),
    };
    let location = json::Location::new_dungeon(json::NewDungeon {
        name,
        region_index,
        pixel,
        location_type,
        dungeon_type: dungeon.and_then(|dungeon| dungeon.dungeon_type).map_or(u8::MAX, |kind| kind.raw()),
        discovered,
        location_id,
        replaces: classic.as_ref(),
        music_seed,
        // A replaced location keeps the climate the game gave it.
        climate: match replaced {
            Some(_) => world.location_climate_at(pixel),
            None => world.climate_at(pixel),
        },
        exterior: &exterior,
        blocks,
    });
    let file_stem = match classic {
        Some(classic) => format!("location-{region_index}-{}", classic.location_index),
        None => format!("locationnew-{}-{region_index}", super::file_safe_name(name, "Settlement")),
    };
    Ok(super::ExportedFile {
        path: format!("{}/{file_stem}.json", super::WORLD_DATA_FOLDER),
        contents: super::to_json(&location),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arena2::RmbBuilding;
    use crate::buildings::{TAVERN, TEMPLE};

    #[test]
    fn the_list_has_every_building_in_order_each_named_one_with_its_own_entry() {
        let building = |building_type, quality| RmbBuilding {
            data: LocationBuilding { building_type, quality, ..LocationBuilding::default() },
            ..RmbBuilding::default()
        };
        let first = RmbBlock { buildings: vec![building(TAVERN, 1), building(18, 2)], ..RmbBlock::default() };
        let second =
            RmbBlock { buildings: vec![building(TEMPLE, 3), building(TAVERN, 4)], ..RmbBlock::default() };
        let pool = [
            LocationBuilding { building_type: TEMPLE, name_seed: 7, faction_id: 82, ..Default::default() },
            LocationBuilding { building_type: TAVERN, name_seed: 5, quality: 15, ..Default::default() },
            LocationBuilding { building_type: TAVERN, name_seed: 6, quality: 16, ..Default::default() },
        ];
        let list = exported_buildings(&pool, &[&first, &second]);
        let summary: Vec<(u8, u16, u8, i16)> =
            list.iter().map(|b| (b.building_type, b.name_seed, b.quality, b.sector)).collect();
        assert_eq!(summary, [(TAVERN, 5, 15, 0), (18, 0, 2, 0), (TEMPLE, 7, 0, 1), (TAVERN, 6, 16, 1)]);
        assert_eq!(list[2].faction_id, 82);
    }
}
