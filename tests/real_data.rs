//! Tests that parse a real Daggerfall installation.
//!
//! No game data is stored in this repository. Set the `DAGGERFALL_ARENA2`
//! environment variable to an `ARENA2` folder to run these tests; without it
//! every test returns immediately.

use std::path::PathBuf;

use daggerfall_dungeon_maker::arena2::{Arena2Library, RdbObjectKind};
use daggerfall_dungeon_maker::catalog::{AssetCatalog, ModelCategory};

/// Opens the library pointed to by `DAGGERFALL_ARENA2`, if set.
fn open_library() -> Option<Arena2Library> {
    let folder = PathBuf::from(std::env::var_os("DAGGERFALL_ARENA2")?);
    Some(Arena2Library::open(&folder).expect("ARENA2 folder should load"))
}

#[test]
fn lists_rdb_blocks() {
    let Some(library) = open_library() else { return };

    let block_names = library.rdb_block_names();
    println!("{} RDB blocks, first {:?}", block_names.len(), block_names.first());
    assert!(block_names.len() > 100);
    assert!(block_names.iter().all(|name| name.ends_with(".RDB")));
}

#[test]
fn lists_dungeons_whose_blocks_all_exist() {
    let Some(mut library) = open_library() else { return };

    let dungeons = library.dungeons();
    println!("{} dungeons", dungeons.len());
    assert!(dungeons.len() > 1000);
    assert!(dungeons.iter().any(|dungeon| dungeon.name == "Privateer's Hold"));

    let block_names = library.rdb_block_names();
    for dungeon in dungeons.iter() {
        for placement in &dungeon.blocks {
            assert!(
                block_names.contains(&placement.block_name),
                "{} uses missing {}",
                dungeon.name,
                placement.block_name
            );
        }
    }
}

#[test]
fn lists_every_location_with_its_outdoor_cells() {
    let Some(mut library) = open_library() else { return };

    let locations = library.locations();
    let dungeons = library.dungeons();
    let with_dungeon = locations.iter().filter(|location| location.has_dungeon).count();
    println!("{} locations, {with_dungeon} with a dungeon, {} dungeons", locations.len(), dungeons.len());
    assert!(locations.len() > 10_000);
    // Every dungeon lies under a location; a few locations share one dungeon's record.
    assert!(with_dungeon >= dungeons.len() * 99 / 100, "{with_dungeon} of {}", dungeons.len());

    let city = locations
        .iter()
        .find(|location| location.name == "Daggerfall" && location.region_name == "Daggerfall")
        .expect("the city of Daggerfall");
    println!(
        "Daggerfall: {:?}, {} × {} cells",
        city.location_type, city.exterior.width, city.exterior.height
    );
    assert_eq!(city.location_type, Some(daggerfall_dungeon_maker::arena2::LocationType::City));
    assert!(city.exterior.width * city.exterior.height >= 25);
    assert!(city.has_dungeon, "Castle Daggerfall lies under the city");

    // Every outdoor cell a location uses can be found (some through Daggerfall Unity's
    // substitutes) and read, with its 16 × 16 ground tiles.
    let mut unreadable = Vec::new();
    let mut checked = std::collections::HashSet::new();
    for location in locations.iter() {
        assert_eq!(location.exterior.block_names.len(), location.exterior.width * location.exterior.height);
        for name in &location.exterior.block_names {
            if !checked.insert(name.clone()) {
                continue;
            }
            match library.rmb_block(name) {
                Ok(block) => assert_eq!(block.ground.len(), 256, "{name}"),
                Err(error) => unreadable.push(format!("{name} ({}): {error}", location.name)),
            }
        }
    }
    println!("{} different outdoor cells used", checked.len());
    assert!(unreadable.is_empty(), "{unreadable:?}");
}

#[test]
fn outdoor_cells_stand_on_their_climates_ground() {
    use daggerfall_dungeon_maker::arena2::{Climate, Season, RMB_BLOCK_SIDE};
    use daggerfall_dungeon_maker::exterior::cell_scene;
    use daggerfall_dungeon_maker::scene::SceneObjectKind;
    let Some(mut library) = open_library() else { return };

    let block = library.rmb_block("TVRNAL01.RMB").expect("a tavern cell");
    for (climate, season) in [
        (Climate::DEFAULT, Season::Summer),
        (Climate::DEFAULT, Season::Winter),
        (Climate::from_value(224), Season::Winter),
    ] {
        let scene = cell_scene(&block, climate, season, 3, &mut library);
        assert!(scene.objects.iter().all(|object| object.group_index == 3));
        // The ground comes first: 256 tiles of two triangles each, the size of the cell.
        let SceneObjectKind::Model { model_id, .. } = scene.objects[0].kind else { panic!("ground first") };
        let ground = library.model(model_id).expect("the ground model");
        assert_eq!(ground.triangle_count(), 512);
        let ground_archive = climate.ground_archive_in(season);
        assert!(ground.submeshes.iter().all(|submesh| submesh.texture.archive == ground_archive));
        assert!(
            (ground.size().x - RMB_BLOCK_SIDE).abs() < 0.001
                && (ground.size().z - RMB_BLOCK_SIDE).abs() < 0.001
        );
        // Every tile's texture can be drawn.
        for submesh in &ground.submeshes {
            assert!(library.texture_image(submesh.texture).is_some(), "{:?}", submesh.texture);
        }
        // Then the buildings and scenery, and the flats, trees in the climate's own archive.
        assert_eq!(scene.objects.len(), 1 + block.models.len() + block.flats.len());
        let nature = scene.objects.iter().filter(|object| {
            matches!(object.kind, SceneObjectKind::Flat { texture, .. } if (500..=511).contains(&texture.archive))
        });
        assert!(nature.clone().count() > 0);
        let nature_archive = climate.nature_archive_in(season);
        assert!(nature.clone().all(|object| matches!(object.kind,
            SceneObjectKind::Flat { texture, .. } if texture.archive == nature_archive)));
    }

    // Sentinel's cells mark some tiles with a record past the archive's, drawn as plain ground.
    let sentinel = library.rmb_block("SENT1.RMB").expect("a cell of Sentinel");
    assert!(sentinel.ground.iter().any(|tile| tile.record == 63));
    let scene = cell_scene(&sentinel, Climate::from_value(224), Season::Summer, 0, &mut library);
    let SceneObjectKind::Model { model_id, .. } = scene.objects[0].kind else { panic!("ground first") };
    let ground = library.model(model_id).expect("the ground model");
    for submesh in &ground.submeshes {
        assert!(library.texture_image(submesh.texture).is_some(), "{:?}", submesh.texture);
    }
}

#[test]
fn climate_swaps_find_their_textures_in_every_outdoor_cell() {
    use daggerfall_dungeon_maker::arena2::{Climate, Season};
    use daggerfall_dungeon_maker::exterior::ClimateTextures;
    use std::collections::{BTreeMap, BTreeSet};
    let Some(mut library) = open_library() else { return };

    // Every texture of every model in every outdoor cell.
    let mut textures = BTreeSet::new();
    for name in library.rmb_block_names() {
        for model in library.rmb_block(&name).expect("an outdoor cell").models {
            if let Some(mesh) = library.model(model.model_id) {
                textures.extend(mesh.submeshes.iter().map(|submesh| submesh.texture));
            }
        }
    }
    // The textures the climates swap them for, in summer and winter, that the game data lacks (none).
    let mut missing: BTreeMap<String, BTreeSet<(u16, u8)>> = BTreeMap::new();
    let mut swapped = 0;
    for climate in Climate::ALL {
        for season in Season::ALL {
            let swaps = ClimateTextures::new(climate, season);
            for &texture in &textures {
                let new = swaps.apply(texture);
                if new == texture {
                    continue;
                }
                swapped += 1;
                if library.texture_image(new).is_none() {
                    missing
                        .entry(format!("{} {}", climate.name, season.name()))
                        .or_default()
                        .insert((new.archive, new.record));
                }
            }
        }
    }
    println!("{} textures used outdoors, {swapped} swaps", textures.len());
    for (climate, textures) in &missing {
        println!(
            "{climate}: {} missing, e.g. {:?}",
            textures.len(),
            textures.iter().take(8).collect::<Vec<_>>()
        );
    }
    assert!(swapped > 1000);
    // Every swap finds its texture in the game data.
    assert!(missing.is_empty(), "swaps that find no texture: {missing:?}");
}

#[test]
fn dungeons_have_types() {
    let Some(mut library) = open_library() else { return };

    let dungeons = library.dungeons();
    let typed = dungeons.iter().filter(|dungeon| dungeon.dungeon_type.is_some()).count();
    println!("{typed} of {} dungeons have a type", dungeons.len());
    assert!(typed * 100 >= dungeons.len() * 99, "most dungeons should have a type");
    for dungeon_type in daggerfall_dungeon_maker::encounters::DungeonType::all() {
        let examples: Vec<&str> = dungeons
            .iter()
            .filter(|dungeon| dungeon.dungeon_type == Some(dungeon_type))
            .map(|dungeon| dungeon.name.as_str())
            .take(3)
            .collect();
        println!("{}: {}", dungeon_type.name(), examples.join(", "));
        assert!(!examples.is_empty(), "no dungeon is a {}", dungeon_type.name());
    }
}

#[test]
fn fixed_enemy_markers_name_known_enemies() {
    let Some(library) = open_library() else { return };

    let mut markers = Vec::new();
    for name in library.rdb_block_names() {
        let block = library.rdb_block(&name).expect("block should parse");
        let scene = daggerfall_dungeon_maker::scene::Scene::from_rdb_block(&block);
        markers.extend(
            scene.objects.iter().filter_map(|object| object.fixed_enemy()).map(|enemy| (name.clone(), enemy)),
        );
    }
    let unknown: Vec<_> = markers
        .iter()
        .filter(|(_, enemy)| enemy.enemy().is_none() && !enemy.is_switched_off())
        .map(|(name, enemy)| format!("{name}: {}", enemy.mobile_id))
        .collect();
    println!("{} fixed enemy markers, {} name an unknown enemy", markers.len(), unknown.len());
    for (name, enemy) in markers.iter().take(8) {
        println!(
            "  {name}: {} (passive: {}, gender: {:?})",
            enemy.description(),
            enemy.passive,
            enemy.human_gender()
        );
    }
    assert!(!markers.is_empty());
    assert!(unknown.is_empty(), "unknown enemies: {unknown:?}");
}

#[test]
fn water_cells_have_underwater_enemy_markers() {
    let Some(library) = open_library() else { return };

    let mut cells_with_water = Vec::new();
    let mut underwater_markers = 0;
    let mut random_markers = 0;
    for name in library.rdb_block_names() {
        let block = library.rdb_block(&name).expect("block should parse");
        let scene = daggerfall_dungeon_maker::scene::Scene::from_rdb_block(&block);
        let markers: Vec<_> = scene.objects.iter().filter(|object| object.is_random_enemy_marker()).collect();
        random_markers += markers.len();
        if let Some(level) = scene.water_level() {
            let under = markers.iter().filter(|marker| scene.is_under_water(marker)).count();
            underwater_markers += under;
            cells_with_water.push(format!(
                "{name} (water at {level:.1} m, {under} of {} random markers under)",
                markers.len()
            ));
        }
    }
    println!(
        "{} cells have water; {underwater_markers} of {random_markers} random enemy markers are under it",
        cells_with_water.len()
    );
    for cell in cells_with_water.iter().take(6) {
        println!("  {cell}");
    }
    assert!(!cells_with_water.is_empty());
    assert!(underwater_markers > 0);
    // Water cells are the "W" interiors.
    assert!(cells_with_water.iter().any(|cell| cell.starts_with('W')));
}

#[test]
fn lever_action_links_to_a_door() {
    use daggerfall_dungeon_maker::scene::{Scene, SceneObjectKind};
    let Some(mut library) = open_library() else { return };

    let scene = Scene::from_rdb_block(&library.rdb_block("N0000051.RDB").expect("block should parse"));
    let lever = scene
        .objects
        .iter()
        .find(|object| matches!(object.kind, SceneObjectKind::Model { model_id: 61028, .. }))
        .expect("N0000051 has a lever");
    let SceneObjectKind::Model { data, .. } = lever.kind else { unreachable!() };
    let action = data.action.expect("the lever has an action");
    println!("lever action: {action:?}, trigger {}, lock index {}", data.trigger(), data.lock_index());
    let target =
        scene.object_by_id(lever.next.expect("the lever links to an object")).expect("the target exists");
    let SceneObjectKind::Model { model_id, .. } = target.kind else {
        panic!("the lever should link to a model")
    };
    println!("lever opens model {model_id}");
    let door = library.model(model_id).expect("target model loads");
    assert!(door.door_kind().is_some(), "the lever should link to a door");
}

#[test]
fn parses_every_rdb_block_and_its_models() {
    let Some(mut library) = open_library() else { return };

    let mut object_count = 0;
    let mut missing_models = 0;
    for name in library.rdb_block_names() {
        let block = library.rdb_block(&name).unwrap_or_else(|error| panic!("{name}: {error}"));
        object_count += block.objects.len();
        for object in &block.objects {
            if let RdbObjectKind::Model(model) = &object.kind {
                if library.model(model.model_id).is_none() {
                    missing_models += 1;
                }
            }
        }
    }
    println!("{object_count} objects, {missing_models} missing model references");
    assert!(object_count > 10_000);
    assert_eq!(missing_models, 0);
}

#[test]
fn object_lists_are_the_quarters_of_a_cell() {
    use daggerfall_dungeon_maker::arena2::native_to_world;
    use daggerfall_dungeon_maker::scene::{group_label, quarter_of, Scene};
    let Some(library) = open_library() else { return };

    // Each of a cell's own lists holds the objects of one square of it, and the
    // lists come in the order of those squares (west to east, then south to
    // north), whether the cell's grid is four lists wide or, in five cells, eight.
    let mut checked = 0;
    for name in library.rdb_block_names() {
        let block = library.rdb_block(&name).unwrap();
        // Daggerfall Unity's corrections move some objects into other squares
        // (the exit of W0000009, for one) without moving them to other lists.
        if daggerfall_dungeon_maker::arena2::unity_fix_description(&name).is_some() {
            let scene = Scene::from_rdb_block(&block);
            for object in &scene.objects {
                assert_eq!(
                    object.group_index,
                    quarter_of(object.position),
                    "{name}: objects go by their square"
                );
            }
            continue;
        }
        let mut quarter_of_list = std::collections::BTreeMap::new();
        for object in &block.objects {
            let quarter = quarter_of(native_to_world(object.position));
            let known = *quarter_of_list.entry(object.group_index).or_insert(quarter);
            assert_eq!(known, quarter, "{name}: list {} spans several squares", object.group_index);
            checked += 1;
        }
        let quarters: Vec<usize> = quarter_of_list.values().copied().collect();
        assert!(
            quarters.windows(2).all(|pair| pair[0] < pair[1]),
            "{name}: lists out of order: {quarter_of_list:?}"
        );
        // The editor lists the cell's objects by those squares, in the same order.
        let scene = Scene::from_rdb_block(&block);
        for (object, read) in scene.objects.iter().zip(&block.objects) {
            assert_eq!(object.group_index, quarter_of_list[&read.group_index]);
        }
    }
    println!("{checked} objects are in their square's list");
    assert_eq!(group_label(0), "South-west quarter");
    assert_eq!(group_label(5), "North-east quarter");
    assert_eq!(group_label(2), "Past the east edge, south (list 2)");
}

#[test]
fn describes_every_model() {
    let Some(mut library) = open_library() else { return };

    let started = std::time::Instant::now();
    let catalog = AssetCatalog::build(&mut library);
    println!("catalog built in {:?}", started.elapsed());

    assert_eq!(library.texture_archive_name(74), Some("Door Set"));
    let exit_door = catalog.model_description(70300).expect("the exit door model is described");
    println!("70300: {}", exit_door.summary());
    assert_eq!(exit_door.category, ModelCategory::ExitDoor);

    let described = catalog.all_model_ids.iter().filter(|&&id| catalog.model_description(id).is_some());
    assert!(described.count() > catalog.all_model_ids.len() * 9 / 10);
    let mut category_counts = std::collections::BTreeMap::new();
    for (position, model) in catalog.room_models.iter().enumerate() {
        let description = catalog.model_description(model.model_id).expect("room models are described");
        *category_counts.entry(description.category.label()).or_insert(0) += 1;
        if position % 12 == 0 {
            println!("{}: {}", model.model_id, description.summary());
        }
    }
    println!("room model categories: {category_counts:?}");

    // Exterior models come from the outdoor blocks: buildings, walls and scenery
    // that dungeon cells never use, and the dungeon entrances seen from outside.
    println!(
        "{} exterior models, {} dungeon models",
        catalog.exterior_models.len(),
        catalog.room_models.len()
    );
    assert!(catalog.exterior_models.len() > 100);
    let outdoors_only =
        catalog.exterior_models.iter().filter(|model| catalog.room_model(model.model_id).is_none()).count();
    assert!(outdoors_only > catalog.exterior_models.len() / 2, "{outdoors_only}");
    assert!(catalog.exterior_models.iter().any(|model| {
        catalog
            .model_description(model.model_id)
            .is_some_and(|description| description.category == ModelCategory::DungeonEntrance)
    }));
    let ranked = catalog.exterior_models.windows(2).all(|pair| pair[0].room_count >= pair[1].room_count);
    assert!(ranked, "exterior models are listed most widely used first");

    // Inside buildings: rooms, furniture and the five inside doors.
    println!("{} interior models", catalog.interior_models.len());
    assert!(catalog.interior_models.len() > 100);
    for model_id in [31006, 41005] {
        assert!(catalog.interior_models.iter().any(|model| model.model_id == model_id), "{model_id}");
    }
    assert!(catalog.interior_models.iter().any(|model| (9000..9005).contains(&model.model_id)));
}

#[test]
fn decodes_room_textures() {
    let Some(mut library) = open_library() else { return };

    let block = library.rdb_block("N0000000.RDB").expect("block exists");
    let mut decoded = 0;
    for object in &block.objects {
        if let RdbObjectKind::Model(model) = &object.kind {
            let mesh = library.model(model.model_id).expect("model exists");
            for submesh in &mesh.submeshes {
                let image = library
                    .texture_image(submesh.texture)
                    .unwrap_or_else(|| panic!("{} should decode", submesh.texture));
                assert_eq!(image.pixels.len(), (image.width * image.height * 4) as usize);
                decoded += 1;
            }
        }
    }
    println!("decoded {decoded} textures");
    assert!(decoded > 0);
}

#[test]
fn dungeons_sit_on_the_world_map_in_their_region() {
    let Some(mut library) = open_library() else { return };

    let world = library.world_map().expect("MAPS.BSA should give a world map");
    assert!(world.has_regions(), "POLITIC.PAK should be read");
    println!("{} locations", world.locations.len());
    assert!(world.locations.len() > 10_000);

    let dungeons = library.dungeons();
    let mut in_region = 0;
    let mut location_types = std::collections::BTreeMap::new();
    for dungeon in dungeons.iter() {
        let pixel = dungeon.map_pixel.unwrap_or_else(|| panic!("{} has no map position", dungeon.name));
        assert!(pixel.is_on_map(), "{} is off the map at {pixel}", dungeon.name);
        assert!(
            world.locations_at(pixel).any(|location| location.name == dungeon.name),
            "{} is not listed at {pixel}",
            dungeon.name
        );
        if world.region_at(pixel) == Some(dungeon.region_index) {
            in_region += 1;
        }
        let type_name = dungeon.location_type.map_or("unknown", |location_type| location_type.name());
        *location_types.entry(type_name).or_insert(0) += 1;
    }
    println!("{in_region} of {} dungeons are on a pixel of their region", dungeons.len());
    println!("location types of dungeons: {location_types:?}");
    assert!(in_region * 100 >= dungeons.len() * 95);
}

#[test]
fn dungeon_entrances_load_and_have_an_entrance_door() {
    use daggerfall_dungeon_maker::arena2::DoorKind;
    use daggerfall_dungeon_maker::buildings::door_boxes;
    use std::collections::BTreeMap;
    let Some(mut library) = open_library() else { return };

    let dungeons = library.dungeons();
    let mut designs: BTreeMap<_, Vec<&str>> = BTreeMap::new();
    for dungeon in dungeons.iter() {
        let exterior =
            dungeon.exterior.as_ref().unwrap_or_else(|| panic!("{} has no exterior", dungeon.name));
        designs
            .entry((exterior.width, exterior.height, exterior.block_names.clone()))
            .or_default()
            .push(&dungeon.name);
    }
    println!("{} dungeons have {} different entrances", dungeons.len(), designs.len());
    let mut without_door = Vec::new();
    let mut boxed_doors = 0;
    for ((width, height, block_names), users) in &designs {
        let mut has_entrance = false;
        for name in block_names {
            let block = library.rmb_block(name).unwrap_or_else(|error| panic!("{name}: {error}"));
            for model in &block.models {
                let Some(mesh) = library.model(model.model_id) else { continue };
                // The red boxes the views draw round dungeon doors.
                let doors = door_boxes(&mesh, DoorKind::DungeonEntrance).len();
                boxed_doors += doors;
                has_entrance |= doors > 0;
                assert_eq!(
                    doors > 0,
                    mesh.submeshes
                        .iter()
                        .any(|submesh| DoorKind::from_texture(submesh.texture)
                            == Some(DoorKind::DungeonEntrance))
                );
            }
        }
        if !has_entrance {
            without_door.push(format!("{width}x{height} {block_names:?} ({})", users[0]));
        }
    }
    println!(
        "{boxed_doors} dungeon doors; {} entrances without one: {:?}",
        without_door.len(),
        without_door.iter().take(10).collect::<Vec<_>>()
    );
    assert!(without_door.len() * 20 <= designs.len());
}

#[test]
fn doors_and_pieces_join_in_daggerfalls_own_cells() {
    use daggerfall_dungeon_maker::connectors::{fit, open_faces, DoorSlots};
    use daggerfall_dungeon_maker::scene::{Scene, SceneObjectKind};
    let Some(mut library) = open_library() else { return };

    let mut door_slots = DoorSlots::default();
    let (mut joined, mut pieces) = (0, 0);
    for name in library.rdb_block_names() {
        let scene = Scene::from_rdb_block(&library.rdb_block(&name).unwrap());
        door_slots.learn(&scene, &mut library);
        let mut faces = Vec::new();
        for (index, object) in scene.objects.iter().enumerate() {
            let SceneObjectKind::Model { model_id, .. } = object.kind else { continue };
            let Some(mesh) = library.model(model_id) else { continue };
            for face in open_faces(&mesh).iter().filter(|face| !face.is_plug) {
                faces.push((index, face.transformed(object.rotation(), object.position)));
            }
        }
        let mut with_faces = std::collections::HashSet::new();
        let mut matched = std::collections::HashSet::new();
        for (first, face) in &faces {
            with_faces.insert(*first);
            // A face that meets another piece's face of the same size, centre to centre.
            let meets = faces.iter().any(|(second, other)| {
                first != second
                    && face.center.distance(other.center) < 0.1
                    && fit(face, other).is_some_and(|m| m < 0.1)
            });
            if meets {
                matched.insert(*first);
            }
        }
        pieces += with_faces.len();
        joined += matched.len();
    }
    println!(
        "{joined} of {pieces} pieces with openings meet a neighbour exactly; {} pieces have doorways",
        door_slots.piece_count()
    );
    assert!(door_slots.piece_count() > 200);
    assert!(joined * 4 > pieces, "at least a quarter of the pieces should meet a neighbour face to face");
}

#[test]
fn exported_blocks_match_daggerfalls_own() {
    use std::collections::HashMap;

    use daggerfall_dungeon_maker::export::json::Block;
    use daggerfall_dungeon_maker::scene::Scene;
    let Some(mut library) = open_library() else { return };

    let tags = library.model_tags();
    assert_eq!(tags.get(&55004).map(String::as_str), Some("DOR"), "a common door is tagged as one");
    for name in library.rdb_block_names() {
        let block = library.rdb_block(&name).expect("block should parse");
        let scene = Scene::from_rdb_block(&block);
        let value = serde_json::to_value(Block::from_cell(&name, 0, &scene.objects, &tags)).unwrap();
        let models = value["RdbBlock"]["ModelReferenceList"].as_array().unwrap();
        let exported: HashMap<i64, &serde_json::Value> = value["RdbBlock"]["ObjectRootList"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|root| root["RdbObjects"].as_array())
            .flatten()
            .map(|object| (object["Position"].as_i64().unwrap(), object))
            .collect();
        assert_eq!(exported.len(), block.objects.len(), "{name}: every object is exported");
        // Exported objects are numbered 16, 32, … in block order.
        let position_of = |offset: i32| {
            block
                .objects
                .iter()
                .position(|object| object.offset == offset)
                .map_or(-1, |index| (index as i64 + 1) * 16)
        };
        for (index, original) in block.objects.iter().enumerate() {
            let object = exported[&((index as i64 + 1) * 16)];
            let place =
                [&object["XPos"], &object["YPos"], &object["ZPos"]].map(|value| value.as_i64().unwrap());
            let original_place =
                [original.position.x, original.position.y, original.position.z].map(i64::from);
            assert_eq!(place, original_place, "{name}");
            let resources = &object["Resources"];
            match &original.kind {
                RdbObjectKind::Model(model) => {
                    let resource = &resources["ModelResource"];
                    let reference = &models[resource["ModelIndex"].as_u64().unwrap() as usize];
                    assert_eq!(reference["ModelIdNum"], model.model_id, "{name}");
                    let rotation =
                        ["XRotation", "YRotation", "ZRotation"].map(|key| resource[key].as_i64().unwrap());
                    let original_rotation =
                        [model.rotation.x, model.rotation.y, model.rotation.z].map(i64::from);
                    assert_eq!(rotation, original_rotation, "{name}");
                    assert_eq!(resource["TriggerFlag_StartingLock"], model.trigger_and_lock, "{name}");
                    assert_eq!(resource["SoundIndex"], model.sound, "{name}");
                    let action = &resource["ActionResource"];
                    match model.action {
                        Some(original_action) => {
                            assert_eq!(action["Flags"], original_action.action_type, "{name}");
                            assert_eq!(action["Axis"], original_action.axis, "{name}");
                            assert_eq!(action["Duration"], original_action.duration, "{name}");
                            assert_eq!(action["Magnitude"], original_action.magnitude, "{name}");
                            let next = position_of(original_action.next_offset);
                            assert_eq!(action["NextObjectOffset"], next, "{name}");
                        }
                        None => assert_eq!(action["Flags"], 0, "{name}"),
                    }
                }
                RdbObjectKind::Flat(flat) => {
                    let resource = &resources["FlatResource"];
                    assert_eq!(resource["TextureArchive"], flat.texture.archive, "{name}");
                    assert_eq!(resource["TextureRecord"], flat.texture.record, "{name}");
                    assert_eq!(resource["Flags"], flat.flags, "{name}");
                    assert_eq!(resource["FactionOrMobileId"], flat.faction_or_mobile_id, "{name}");
                    assert_eq!(resource["Action"], flat.action, "{name}");
                    assert_eq!(resource["NextObjectOffset"], position_of(flat.next_offset), "{name}");
                }
                RdbObjectKind::Light(light) => {
                    let resource = &resources["LightResource"];
                    assert_eq!(resource["Radius"], light.radius, "{name}");
                    assert_eq!(resource["Unknown1"], light.unknown_1, "{name}");
                    assert_eq!(resource["Unknown2"], light.unknown_2, "{name}");
                }
            }
        }
    }
}

#[test]
fn exports_a_project_dungeon_as_a_new_location() {
    use daggerfall_dungeon_maker::arena2::MapPixel;
    use daggerfall_dungeon_maker::export::{build_mod, check_project};
    use daggerfall_dungeon_maker::project::{
        CellCategory, DungeonLocation, ModDetails, Project, ProjectDungeonRoom, ProjectEntry, ProjectRoom,
    };
    use daggerfall_dungeon_maker::scene::Scene;
    let Some(mut library) = open_library() else { return };

    let dungeons = library.dungeons();
    let original =
        dungeons.iter().find(|dungeon| dungeon.name == "Privateer's Hold").expect("Privateer's Hold");
    let world = library.world_map().unwrap();
    let region = original.region_index;
    // A free spot of the same region near the original.
    let home = original.map_pixel.unwrap();
    let pixel = (-20..=20)
        .flat_map(|dx| (-20..=20).map(move |dy| MapPixel::new(home.x + dx, home.y + dy)))
        .find(|&pixel| world.region_at(pixel) == Some(region) && world.locations_at(pixel).next().is_none())
        .expect("a free spot nearby");

    let mut project = Project::default();
    let room_id = project.new_id();
    let start = original.blocks.iter().find(|block| block.is_starting_block).unwrap();
    let scene = Scene::from_rdb_block(&library.rdb_block(&start.block_name).unwrap());
    project.add(
        ProjectEntry::Room(ProjectRoom {
            id: room_id,
            name: "My start".to_string(),
            based_on: Some(start.block_name.clone()),
            // The cell's category, not the block it was copied from, gives its block name's letter.
            category: CellCategory::Water,
            objects: scene.objects,
        }),
        None,
    );
    let dungeon_id = project.add_empty_dungeon("Test Hold of Export");
    let dungeon = project.dungeon_mut(dungeon_id).unwrap();
    dungeon.dungeon_type = original.dungeon_type;
    dungeon.rooms = ProjectDungeonRoom::layout_of(original);
    for room in &mut dungeon.rooms {
        if room.is_starting_block {
            room.room = Some(room_id);
        }
    }
    dungeon.location = DungeonLocation { map_pixel: Some(pixel), ..DungeonLocation::copied_from(original) };

    let checks = check_project(&project, &mut library);
    assert!(checks[0].is_ready(), "{:?}", checks[0].problems);
    let details = ModDetails { title: "Export Test".to_string(), ..ModDetails::default() };
    let mod_files =
        build_mod(&project, &mut library, &details, "Fallback", &[dungeon_id], true).expect("the mod builds");
    let paths: Vec<&str> = mod_files.files.iter().map(|file| file.path.as_str()).collect();
    println!("{paths:#?}");
    assert_eq!(mod_files.file_name, "Export_Test");
    assert_eq!(mod_files.cells.len(), 1);
    let block_name = &mod_files.cells[0].block_name;
    assert!(block_name.starts_with('W') && block_name.ends_with(".RDB"), "{block_name}");
    assert!(paths.contains(&format!("WorldData/{block_name}.json").as_str()));
    let location_file = format!("WorldData/locationnew-Test_Hold_of_Export-{region}.json");
    let location = mod_files.files.iter().find(|file| file.path == location_file).expect("the location file");
    let location: serde_json::Value = serde_json::from_str(&location.contents).unwrap();
    let blocks = location["Dungeon"]["Blocks"].as_array().unwrap();
    assert_eq!(blocks.len(), original.blocks.len());
    let start_block = blocks.iter().find(|block| block["IsStartingBlock"] == true).unwrap();
    assert_eq!(start_block["BlockName"], block_name.as_str());
    let exterior_blocks = location["Exterior"]["ExteriorData"]["BlockNames"].as_array().unwrap();
    assert_eq!(exterior_blocks.len(), original.exterior.as_ref().unwrap().block_names.len());
    assert_eq!(location["RegionIndex"], region);
    println!("climate {}", location["Climate"]);
    assert!((223..=232).contains(&location["Climate"]["WorldClimate"].as_i64().unwrap()));
    let manifest = mod_files.files.iter().find(|file| file.path == "Export_Test.dfmod.json").unwrap();
    let manifest: serde_json::Value = serde_json::from_str(&manifest.contents).unwrap();
    assert_eq!(manifest["Files"].as_array().unwrap().len(), mod_files.files.len());
    assert!(manifest["Files"][0].as_str().unwrap().starts_with("Assets/DungeonMaker/Export_Test/"));

    // Written to disk: the world data, the manifest and a readme.
    let folder = std::env::temp_dir().join(format!("ddm-export-{}", std::process::id()));
    let mod_folder =
        daggerfall_dungeon_maker::export::write_mod(&mod_files, &folder).expect("the mod is written");
    let written = |path: &str| mod_folder.join(path).is_file();
    let all_written = mod_files.files.iter().all(|file| written(&file.path)) && written("README.txt");
    std::fs::remove_dir_all(&folder).unwrap();
    assert!(all_written);

    // A scaled plain model: a .dfmod export leaves it out of the cell and has a
    // script put it back at its size; loose files keep it in the cell.
    let tags = library.model_tags();
    let model_count = |files: &daggerfall_dungeon_maker::export::ModFiles| {
        let block =
            files.files.iter().find(|file| file.path == format!("WorldData/{block_name}.json")).unwrap();
        let block: serde_json::Value = serde_json::from_str(&block.contents).unwrap();
        block["RdbBlock"]["ObjectRootList"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|root| root["RdbObjects"].as_array())
            .flatten()
            .filter(|object| object["Type"] == "Model")
            .count()
    };
    let unscaled_models = model_count(&mod_files);
    let room = project.room_mut(room_id).expect("the room is there");
    let index = (0..room.objects.len())
        .find(|&index| {
            matches!(room.objects[index].kind, daggerfall_dungeon_maker::scene::SceneObjectKind::Model { .. })
                && Scene::scale_blocker(&room.objects, index, &tags).is_none()
        })
        .expect("a model that can be scaled");
    room.objects[index].scale = Some(glam::Vec3::new(2.0, 0.5, 1.5));
    let checks = check_project(&project, &mut library);
    assert_eq!(checks[0].scaled_objects, 1);
    let scaled =
        build_mod(&project, &mut library, &details, "Fallback", &[dungeon_id], true).expect("the mod builds");
    assert_eq!(model_count(&scaled), unscaled_models - 1);
    assert_eq!(scaled.dungeons[0].scaled_objects, 1);
    let script = scaled
        .files
        .iter()
        .find(|file| file.path == "Export_TestScaledObjects.cs.txt")
        .expect("the scale script");
    assert!(script.contents.contains(&format!("{{ \"{block_name}\" }}")), "{}", script.contents);
    assert!(script.contents.contains("Scales = { 2f, 0.5f, 1.5f }"), "{}", script.contents);
    let loose = build_mod(&project, &mut library, &details, "Fallback", &[dungeon_id], false)
        .expect("the mod builds");
    assert_eq!(model_count(&loose), unscaled_models);
    // Every other object keeps its position (saved games know objects by it).
    let positions = |files: &daggerfall_dungeon_maker::export::ModFiles| {
        let block =
            files.files.iter().find(|file| file.path == format!("WorldData/{block_name}.json")).unwrap();
        let block: serde_json::Value = serde_json::from_str(&block.contents).unwrap();
        block["RdbBlock"]["ObjectRootList"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|root| root["RdbObjects"].as_array())
            .flatten()
            .map(|object| {
                let place = [&object["XPos"], &object["YPos"], &object["ZPos"]].map(|value| value.as_i64());
                (object["Position"].as_i64().unwrap(), place)
            })
            .collect::<std::collections::HashMap<_, _>>()
    };
    let (all, kept) = (positions(&loose), positions(&scaled));
    assert_eq!(kept.len() + 1, all.len());
    assert!(kept.iter().all(|(position, place)| all.get(position) == Some(place)), "positions moved");
    assert!(!loose.files.iter().any(|file| file.path.ends_with("ScaledObjects.cs.txt")));
    let room = project.room_mut(room_id).expect("the room is there");
    room.objects[index].scale = None;

    // A model of the user's own in the cell: a .dfmod carries its files and the
    // cell tags it so the game gives it a collider; loose files cannot carry it.
    {
        use daggerfall_dungeon_maker::custom_models::{CustomModelLibrary, FIRST_CUSTOM_MODEL_ID};
        use daggerfall_dungeon_maker::scene::{ModelData, SceneObjectKind};
        let models_folder = std::env::temp_dir().join(format!("ddm-export-models-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&models_folder);
        std::fs::create_dir_all(&models_folder).unwrap();
        let obj = models_folder.join("pillar.obj");
        std::fs::write(&obj, "v 0 0 0\nv 1 0 0\nv 0 2 0\nf 1 2 3\n").unwrap();
        let (mut custom_models, _) = CustomModelLibrary::open(models_folder.join("store"));
        let model_id = custom_models.import(&obj).expect("the model imports").model.id;
        assert_eq!(model_id, FIRST_CUSTOM_MODEL_ID);

        let room = project.room_mut(room_id).expect("the room is there");
        let mut pillar = room.objects[index].clone();
        pillar.kind = SceneObjectKind::Model { model_id, data: ModelData::default() };
        pillar.id = room.objects.iter().map(|object| object.id).max().unwrap() + 1;
        pillar.next = None;
        room.objects.push(pillar);
        // Not imported on this computer: the dungeon cannot be exported.
        let checks = check_project(&project, &mut library);
        assert!(
            checks[0].problems.iter().any(|problem| problem.contains("not imported")),
            "{:?}",
            checks[0].problems
        );

        custom_models.register(&mut library);
        let checks = check_project(&project, &mut library);
        assert!(checks[0].is_ready(), "{:?}", checks[0].problems);
        assert_eq!(checks[0].custom_models, 1);
        let with_model = build_mod(&project, &mut library, &details, "Fallback", &[dungeon_id], true)
            .expect("the mod builds");
        let copied: Vec<&str> = with_model.copied_files.iter().map(|file| file.path.as_str()).collect();
        assert!(copied.contains(&format!("Models/{model_id}_model.json").as_str()), "{copied:?}");
        assert!(copied.contains(&format!("Models/{model_id}_texture_0.png").as_str()), "{copied:?}");
        let block =
            with_model.files.iter().find(|file| file.path == format!("WorldData/{block_name}.json")).unwrap();
        let block: serde_json::Value = serde_json::from_str(&block.contents).unwrap();
        let reference = block["RdbBlock"]["ModelReferenceList"]
            .as_array()
            .unwrap()
            .iter()
            .find(|reference| reference["ModelIdNum"] == model_id)
            .expect("the cell refers to the model");
        assert_eq!(reference["Description"], "COL");
        let loose = build_mod(&project, &mut library, &details, "Fallback", &[dungeon_id], false)
            .expect("the mod builds");
        assert!(loose.copied_files.iter().all(|file| !file.path.starts_with("Models/")));

        project.room_mut(room_id).expect("the room is there").objects.pop();
        let _ = std::fs::remove_dir_all(&models_folder);
    }

    // Its name may not repeat a location of its region.
    project.dungeon_mut(dungeon_id).unwrap().name = original.name.clone();
    let checks = check_project(&project, &mut library);
    let problems = &checks[0].problems;
    assert!(problems.iter().any(|problem| problem.contains("already has a location")), "{problems:?}");
}

#[test]
fn reads_what_identifies_a_location_as_daggerfall_unity_does() {
    let Some(mut library) = open_library() else { return };

    // Daggerfall Unity's own reading of this location, saved by a published mod
    // (drcarademono/beautiful-villages-locations, location-0-2.json).
    let dungeons = library.dungeons();
    let ruins = dungeons
        .iter()
        .find(|dungeon| dungeon.region_index == 0 && dungeon.name == "Ruins of The Caorchom Farmstead")
        .expect("the ruins are in the Alik'r Desert");
    let classic = ruins.classic.expect("its game record is read");
    assert_eq!(classic.location_index, 2);
    assert_eq!(classic.map_id, 2_484_750);
    assert_eq!((classic.longitude, classic.latitude), (76_584, 14_376));
    assert_eq!((classic.location_id, classic.dungeon_location_id), (26_219, 26_220));
    assert_eq!((classic.world_x, classic.world_y), (19_609_600, 3_684_353));
    assert!(!classic.discovered);
    assert_eq!(classic.key, 0);
    let world = library.world_map().unwrap();
    assert_eq!(world.location_climate_at(ruins.map_pixel.unwrap()), Some(224));
}

#[test]
fn exports_a_dungeon_replacing_one_of_daggerfalls() {
    use daggerfall_dungeon_maker::export::{build_mod, check_project};
    use daggerfall_dungeon_maker::project::{
        DungeonLocation, DungeonReference, ModDetails, Project, ProjectDungeonRoom,
    };
    let Some(mut library) = open_library() else { return };

    let dungeons = library.dungeons();
    let original =
        dungeons.iter().find(|dungeon| dungeon.name == "Privateer's Hold").expect("Privateer's Hold");
    let classic = original.classic.expect("its game record is read");
    let mut project = Project::default();
    let dungeon_id = project.add_empty_dungeon("My Hold");
    let dungeon = project.dungeon_mut(dungeon_id).unwrap();
    dungeon.dungeon_type = original.dungeon_type;
    dungeon.rooms = ProjectDungeonRoom::layout_of(original);
    dungeon.location = DungeonLocation {
        map_pixel: original.map_pixel,
        replaces: Some(DungeonReference::to(original)),
        ..DungeonLocation::copied_from(original)
    };

    let checks = check_project(&project, &mut library);
    assert!(checks[0].is_ready(), "{:?}", checks[0].problems);
    let mod_files = build_mod(&project, &mut library, &ModDetails::default(), "Replace", &[dungeon_id], true)
        .expect("the mod builds");
    let path = format!("WorldData/location-{}-{}.json", original.region_index, classic.location_index);
    let file = mod_files.files.iter().find(|file| file.path == path).expect("the replacement file");
    let location: serde_json::Value = serde_json::from_str(&file.contents).unwrap();
    assert_eq!(location["Name"], "Privateer's Hold", "a replacement keeps the replaced name");
    assert_eq!(location["LocationIndex"], classic.location_index);
    assert_eq!(location["MapTableData"]["MapId"], classic.map_id);
    assert_eq!(location["Exterior"]["RecordElement"]["Header"]["LocationId"], classic.location_id);
    assert_eq!(location["Dungeon"]["RecordElement"]["Header"]["LocationId"], classic.dungeon_location_id);
    assert_eq!(mod_files.dungeons[0].replaces.as_deref(), Some("Privateer's Hold"));
    assert!(!mod_files.files.iter().any(|file| file.path.contains("locationnew-")));

    // With music of its own, the file goes into the mod with a script that plays it there.
    let music = std::env::temp_dir().join(format!("ddm-music-{}.ogg", std::process::id()));
    std::fs::write(&music, b"OggS").unwrap();
    let location = &mut project.dungeon_mut(dungeon_id).unwrap().location;
    location.custom_music = true;
    location.custom_music_file = music.display().to_string();
    let with_music =
        build_mod(&project, &mut library, &ModDetails::default(), "Replace", &[dungeon_id], true)
            .expect("the mod builds");
    assert_eq!(with_music.copied_files.len(), 1);
    assert_eq!(with_music.copied_files[0].path, "Music/replace_music_0.ogg");
    let script =
        with_music.files.iter().find(|file| file.path.ends_with(".cs.txt")).expect("the music script");
    assert!(script.contents.contains(&format!("{{ {} }}", original.region_index)), "{}", script.contents);
    assert!(script.contents.contains(r#"{ "Privateer's Hold" }"#));
    assert!(script.contents.contains(r#"{ "replace_music_0.ogg" }"#));
    let manifest = with_music.files.iter().find(|file| file.path.ends_with(".dfmod.json")).unwrap();
    assert!(manifest.contents.contains("Music/replace_music_0.ogg") && manifest.contents.contains(".cs.txt"));
    std::fs::remove_file(&music).unwrap();
    // A music file that is not there stops the export.
    let checks = check_project(&project, &mut library);
    assert!(
        checks[0].problems.iter().any(|problem| problem.contains("was not found")),
        "{:?}",
        checks[0].problems
    );
    project.dungeon_mut(dungeon_id).unwrap().location.custom_music = false;

    // With a skybox, the image goes into the mod with a script that shows it there.
    let sky = std::env::temp_dir().join(format!("ddm-sky-{}.png", std::process::id()));
    std::fs::write(&sky, b"\x89PNG").unwrap();
    let location = &mut project.dungeon_mut(dungeon_id).unwrap().location;
    location.skybox = true;
    location.skybox_file = sky.display().to_string();
    let with_sky = build_mod(&project, &mut library, &ModDetails::default(), "Replace", &[dungeon_id], true)
        .expect("the mod builds");
    assert_eq!(with_sky.copied_files.len(), 1);
    assert_eq!(with_sky.copied_files[0].path, "Sky/replace_sky_0.png");
    let script =
        with_sky.files.iter().find(|file| file.path == "ReplaceDungeonSky.cs.txt").expect("the sky script");
    assert!(script.contents.contains(r#"{ "Privateer's Hold" }"#));
    assert!(script.contents.contains(r#"{ "replace_sky_0.mat" }"#));
    assert!(script.contents.contains(r#"{ "replace_sky_0.png" }"#));
    assert!(!with_sky.files.iter().any(|file| file.path.ends_with("DungeonMusic.cs.txt")));
    // Written out, the image is in the mod's Sky folder.
    let out = std::env::temp_dir().join(format!("ddm-sky-export-{}", std::process::id()));
    let mod_folder =
        daggerfall_dungeon_maker::export::write_mod(&with_sky, &out).expect("the mod is written");
    assert!(mod_folder.join("Sky").join("replace_sky_0.png").is_file());
    std::fs::remove_dir_all(&out).unwrap();
    // An image that is not there stops the export.
    std::fs::remove_file(&sky).unwrap();
    let checks = check_project(&project, &mut library);
    assert!(
        checks[0]
            .problems
            .iter()
            .any(|problem| problem.contains("skybox image") && problem.contains("was not found")),
        "{:?}",
        checks[0].problems
    );
    project.dungeon_mut(dungeon_id).unwrap().location.skybox = false;

    // Another dungeon cannot take the same place.
    let other_id = project.add_empty_dungeon("Second Hold");
    let replaced = project.dungeon(dungeon_id).unwrap().location.clone();
    let other = project.dungeon_mut(other_id).unwrap();
    other.dungeon_type = original.dungeon_type;
    other.rooms = ProjectDungeonRoom::layout_of(original);
    other.location = replaced;
    let checks = check_project(&project, &mut library);
    let problems = &checks[1].problems;
    assert!(problems.iter().any(|problem| problem.contains("already at its spot")), "{problems:?}");
}

#[test]
fn a_castle_daggerfall_copy_keeps_its_foyer_doors_ids() {
    use daggerfall_dungeon_maker::export::{build_mod, check_project, CASTLE_DAGGERFALL_MAP_ID};
    use daggerfall_dungeon_maker::project::{
        CellCategory, DungeonLocation, DungeonReference, ModDetails, Project, ProjectDungeonRoom,
        ProjectEntry, ProjectRoom,
    };
    use daggerfall_dungeon_maker::scene::Scene;
    let Some(mut library) = open_library() else { return };

    let dungeons = library.dungeons();
    let castle = dungeons
        .iter()
        .find(|dungeon| dungeon.classic.is_some_and(|classic| classic.map_id == CASTLE_DAGGERFALL_MAP_ID))
        .expect("Castle Daggerfall");
    // Its start cell, S0000160, holds the two magically held foyer doors.
    let start = castle.blocks.iter().find(|block| block.is_starting_block).unwrap();
    assert_eq!(start.block_name, "S0000160.RDB");
    let mut project = Project::default();
    let room_id = project.new_id();
    let scene = Scene::from_rdb_block(&library.rdb_block(&start.block_name).unwrap());
    project.add(
        ProjectEntry::Room(ProjectRoom {
            id: room_id,
            name: "My foyer".to_string(),
            based_on: Some(start.block_name.clone()),
            category: CellCategory::Special,
            objects: scene.objects,
        }),
        None,
    );
    let dungeon_id = project.add_empty_dungeon("My Castle");
    let dungeon = project.dungeon_mut(dungeon_id).unwrap();
    dungeon.dungeon_type = castle.dungeon_type;
    dungeon.rooms = ProjectDungeonRoom::layout_of(castle);
    for room in &mut dungeon.rooms {
        if room.is_starting_block {
            room.room = Some(room_id);
        }
    }
    dungeon.location = DungeonLocation {
        map_pixel: castle.map_pixel,
        replaces: Some(DungeonReference::to(castle)),
        ..DungeonLocation::copied_from(castle)
    };
    let checks = check_project(&project, &mut library);
    assert!(checks[0].is_ready(), "{:?}", checks[0].problems);
    assert!(!checks[0].notes.iter().any(|note| note.contains("foyer")), "{:?}", checks[0].notes);

    // The copy keeps S0000160's block position and the doors' offsets, so the
    // game's ids for them (block position plus offset) stay 29331574 and 29331622.
    let mod_files = build_mod(&project, &mut library, &ModDetails::default(), "Castle", &[dungeon_id], false)
        .expect("the mod builds");
    let block_name = &mod_files.cells[0].block_name;
    let block =
        mod_files.files.iter().find(|file| file.path == format!("WorldData/{block_name}.json")).unwrap();
    let block: serde_json::Value = serde_json::from_str(&block.contents).unwrap();
    let block_position = block["Position"].as_i64().unwrap();
    assert_eq!(Some(block_position), library.block_position("S0000160.RDB"));
    let ids: Vec<i64> = block["RdbBlock"]["ObjectRootList"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|root| root["RdbObjects"].as_array())
        .flatten()
        .map(|object| block_position + object["Position"].as_i64().unwrap())
        .collect();
    assert!(ids.contains(&29_331_574) && ids.contains(&29_331_622));
    let unique: std::collections::HashSet<&i64> = ids.iter().collect();
    assert_eq!(unique.len(), ids.len(), "every object keeps its own id");

    // Moved, the doors cannot be found, and the export says the fix will not work.
    let room = project.room_mut(room_id).unwrap();
    for object in &mut room.objects {
        if matches!(
            object.kind,
            daggerfall_dungeon_maker::scene::SceneObjectKind::Model { model_id: 55004, .. }
        ) {
            object.position.x += 1.0;
        }
    }
    let checks = check_project(&project, &mut library);
    assert!(checks[0].notes.iter().any(|note| note.contains("foyer")), "{:?}", checks[0].notes);
}

#[test]
fn finds_doors_the_game_switches_off_and_dungeon_textures() {
    use daggerfall_dungeon_maker::doors::{dungeon_switched_off, DoorCell};
    use daggerfall_dungeon_maker::dungeon_textures::{uses_dungeon_textures, DungeonTextures, TextureMode};
    use daggerfall_dungeon_maker::export::{cell_origin, daggerfall_dungeon_identity, dungeon_cells};
    use daggerfall_dungeon_maker::project::{Project, ProjectDungeonRoom};
    let Some(mut library) = open_library() else { return };

    let dungeons = library.dungeons();
    let world = library.world_map();
    let tags = library.model_tags();
    let tower = dungeons.iter().find(|dungeon| dungeon.name == "Bechur Tower").expect("Bechur Tower");
    let layout = ProjectDungeonRoom::layout_of(tower);
    let project = Project::default();
    let cells = dungeon_cells(&layout, &project, &mut library);
    let door_cells: Vec<DoorCell<'_>> = cells
        .iter()
        .map(|(placement, objects)| DoorCell {
            objects,
            origin: cell_origin(placement),
            is_start: placement.is_starting_block,
        })
        .collect();
    let off = dungeon_switched_off(&door_cells, &tags, &mut library);
    assert_eq!(off.len(), 5, "{off:?}");

    // Its textures are Daggerfall's classic ones for its ids and climate, and
    // every texture its models swap to is in the game data.
    let identity = daggerfall_dungeon_identity(tower, world.as_deref()).expect("its ids");
    let textures = DungeonTextures::for_dungeon(&identity, TextureMode::Classic);
    assert_ne!(textures.table, daggerfall_dungeon_maker::dungeon_textures::STANDARD_TABLE);
    for (_, objects) in &cells {
        for object in objects.iter().filter(|object| uses_dungeon_textures(object)) {
            let daggerfall_dungeon_maker::scene::SceneObjectKind::Model { model_id, .. } = object.kind else {
                continue;
            };
            let Some(mesh) = library.model(model_id) else { continue };
            for submesh in &mesh.submeshes {
                let key = textures.apply(submesh.texture);
                assert!(library.texture_image(key).is_some(), "{key} for model {model_id}");
            }
        }
    }
}

#[test]
fn finds_openings_that_lead_to_empty_space() {
    use std::collections::HashMap;

    use daggerfall_dungeon_maker::connectors::unclosed_faces;
    use daggerfall_dungeon_maker::scene::SceneObject;
    let Some(mut library) = open_library() else { return };

    let mut cache = HashMap::new();

    // A corridor on its own leads to empty space at both ends.
    let corridor = SceneObject {
        id: 1,
        name: String::new(),
        group_index: 0,
        kind: daggerfall_dungeon_maker::scene::SceneObjectKind::Model {
            model_id: 67001,
            data: Default::default(),
        },
        position: glam::Vec3::new(25.6, 0.0, 25.6),
        rotation_degrees: glam::Vec3::ZERO,
        visible: true,
        next: None,
        scale: None,
        prefab: None,
        folder: None,
    };
    let found = unclosed_faces(std::slice::from_ref(&corridor), |_| true, &mut library, &mut cache);
    let normals: Vec<glam::Vec3> = found.iter().map(|face| face.face.normal.round()).collect();
    assert_eq!(found.len(), 2, "{normals:?}");
    assert!(normals.contains(&glam::Vec3::Z) && normals.contains(&-glam::Vec3::Z), "{normals:?}");

    // Another corridor joined to one end closes it; the far ends stay open.
    // (Each corridor's far end is all that is left.)
    let joined = SceneObject {
        id: 2,
        position: corridor.position + glam::Vec3::new(0.0, 0.0, 12.8),
        ..corridor.clone()
    };
    let found = unclosed_faces(&[corridor, joined], |_| true, &mut library, &mut cache);
    assert_eq!(found.len(), 2);
}

/// Daggerfall's cells join by the same doorways, and its dungeons leave none
/// the player can reach open onto nothing.
#[test]
fn cells_join_by_the_standard_doorways() {
    use std::collections::HashMap;

    use daggerfall_dungeon_maker::doorways::{
        connected_doorways, doorways_to_nowhere, CellDoorways, DoorwaySet, PlacedDoorways, Side,
    };
    use daggerfall_dungeon_maker::project::CellCategory;
    use daggerfall_dungeon_maker::scene::Scene;
    let Some(mut library) = open_library() else { return };

    let mut cells: HashMap<String, CellDoorways> = HashMap::new();
    for name in library.rdb_block_names() {
        let mut scene = Scene::from_rdb_block(&library.rdb_block(&name).unwrap());
        scene.remove_exit_doors();
        let category = CellCategory::of_block(&name).unwrap();
        let doorways = CellDoorways::find(category, true, &scene.objects, &mut library);
        match category {
            CellCategory::Interior | CellCategory::Water | CellCategory::Border => {
                assert_eq!(doorways.open, DoorwaySet::ALL, "{name}");
            }
            CellCategory::Variant => assert!(doorways.open.is_empty(), "{name}"),
            CellCategory::Special => {}
        }
        if category == CellCategory::Border {
            // What is taken for granted of Daggerfall's border cells is what walking through them finds.
            let groups = connected_doorways(&scene.objects, doorways.open, &mut library);
            let as_found = CellDoorways::find(category, false, &scene.objects, &mut library);
            assert!(doorways.is_sealed() && as_found.is_sealed(), "{name}: {groups:?}");
            assert_eq!(groups.len(), 6, "{name}: {groups:?}");
            for group in &groups {
                let sides: Vec<Side> = group.iter().map(|doorway| doorway.side).collect();
                let pair = sides == [Side::North; 2] || sides == [Side::West; 2];
                assert!(pair || sides.len() == 1, "{name}: {groups:?}");
            }
        }
        cells.insert(name, doorways);
    }

    // Only Lysandus' Tomb, a hand-made dungeon of the main story, leaves a side open.
    let mut open = Vec::new();
    for dungeon in library.dungeons().iter() {
        let placed: Vec<PlacedDoorways> = dungeon
            .blocks
            .iter()
            .map(|block| PlacedDoorways {
                spot: (block.grid_x, block.grid_z),
                doorways: cells[&block.block_name].clone(),
            })
            .collect();
        for (cell, doorway) in doorways_to_nowhere(&placed) {
            open.push((dungeon.name.clone(), dungeon.blocks[cell].block_name.clone(), doorway.side));
        }
    }
    let tomb = ("Lysandus' Tomb".to_string(), "S0000140.RDB".to_string(), Side::North);
    assert_eq!(open, [tomb.clone(), tomb]);
}

#[test]
fn reads_daggerfalls_dungeon_songs() {
    use daggerfall_dungeon_maker::arena2::parse_hmi;
    use daggerfall_dungeon_maker::music::{song_for_seed, DUNGEON_SONGS};
    let Some(mut library) = open_library() else { return };

    for song in DUNGEON_SONGS {
        let data = library.midi_song(song.file).expect("the song is in MIDI.BSA");
        let parsed = parse_hmi(&data).expect("the song reads");
        let duration = parsed.duration();
        let notes = parsed.timeline().iter().filter(|(_, message)| message[0] & 0xF0 == 0x90).count();
        println!("{}: {notes} note events, {duration:.0} s", song.label());
        assert!(notes > 50, "{} has notes", song.file);
        assert!((10.0..900.0).contains(&duration), "{} lasts {duration} s", song.file);
    }

    // Daggerfall's dungeons between them play every dungeon song.
    let dungeons = library.dungeons();
    let mut played = std::collections::BTreeMap::new();
    for dungeon in dungeons.iter() {
        if let Some(classic) = dungeon.classic {
            *played
                .entry(song_for_seed(classic.dungeon_music_seed, dungeon.region_index).name)
                .or_insert(0) += 1;
        }
    }
    println!("{played:?}");
    assert_eq!(played.len(), DUNGEON_SONGS.len());
}

#[test]
fn corrects_the_cells_daggerfall_unity_corrects() {
    use daggerfall_dungeon_maker::arena2::{unity_fix_description, RdbObject};
    let Some(library) = open_library() else { return };
    let block = |name: &str| library.rdb_block(name).expect("the cell reads");
    let in_list = |objects: &[RdbObject], list: usize| -> Vec<RdbObject> {
        objects.iter().filter(|object| object.group_index == list).cloned().collect()
    };
    let is_model_at = |object: &RdbObject, x: i32, y: i32, z: i32| {
        matches!(object.kind, RdbObjectKind::Model(_)) && object.position == glam::IVec3::new(x, y, z)
    };
    let marker = |object: &RdbObject, record: u8| matches!(&object.kind, RdbObjectKind::Flat(flat) if flat.texture.archive == 199 && flat.texture.record == record);

    for name in ["N0000022.RDB", "N0000023.RDB"] {
        assert!(in_list(&block(name).objects, 2).is_empty(), "{name} loses its bad door");
    }
    // The door and the lever that are moved.
    let door = in_list(&block("N0000035.RDB").objects, 0)
        .into_iter()
        .filter(|object| object.position.y == -300)
        .count();
    assert_eq!(door, 1, "N0000035.RDB has its door at the corrected height");
    let lever = in_list(&block("N0000052.RDB").objects, 0)
        .into_iter()
        .find(|object| object.position.x == 543)
        .expect("N0000052.RDB has its lever in its corrected place");
    assert!(
        matches!(&lever.kind, RdbObjectKind::Model(model) if model.action.is_some()),
        "the lever has an action"
    );
    assert!(in_list(&block("N0000071.RDB").objects, 4).iter().any(|object| object.position.x == 640));

    // W0000009: the exit, the start marker and the new wall all move to the corner.
    let w9 = block("W0000009.RDB");
    let wall = in_list(&w9.objects, 8)
        .into_iter()
        .find(|object| matches!(&object.kind, RdbObjectKind::Model(model) if model.model_id == 72100))
        .expect("W0000009.RDB gets a brick wall");
    let start =
        in_list(&w9.objects, 4).into_iter().find(|object| marker(object, 10)).expect("a start marker");
    assert_eq!((start.position.x, start.position.z + 128), (wall.position.x, wall.position.z));
    let exit = in_list(&w9.objects, 8).into_iter().next().expect("the exit");
    assert_eq!((exit.position.x, exit.position.z + 2), (wall.position.x, wall.position.z));
    println!("W0000009 corner {:?}, exit {:?}", start.position, exit.position);

    assert!(in_list(&block("W0000018.RDB").objects, 6)
        .iter()
        .any(|object| is_model_at(object, 1152, -1792, 1920)));
    assert!(in_list(&block("W0000020.RDB").objects, 5)
        .iter()
        .any(|object| is_model_at(object, 1152, -384, 1408)));

    assert!(unity_fix_description("w0000020.rdb").is_some());
    assert!(unity_fix_description("N0000004.RDB").is_none());
}

#[test]
fn names_the_sounds_texts_spells_and_factions_cells_refer_to() {
    use std::collections::BTreeMap;
    let Some(library) = open_library() else { return };
    let references = library.references();
    let sounds = references.sounds.as_ref().expect("DAGGER.SND reads");
    let texts = references.texts.as_ref().expect("TEXT.RSC reads");
    assert!(texts.get(8605).is_some_and(|text| text.contains("Blind God")));
    assert_eq!(references.spells.get(&1).map(String::as_str), Some("Fenrik's Door Jam"));
    assert!(references.factions.len() > 300, "{} factions", references.factions.len());

    // What Daggerfall's own cells refer to.
    let mut sound_uses: BTreeMap<u8, usize> = BTreeMap::new();
    let (mut texts_shown, mut texts_missing, mut spells_cast, mut spells_missing) = (0, 0, 0, 0);
    let (mut faction_people, mut faction_missing) = (0, Vec::new());
    for name in library.rdb_block_names() {
        let Ok(block) = library.rdb_block(&name) else { continue };
        for object in &block.objects {
            match &object.kind {
                RdbObjectKind::Model(model) => {
                    let Some(action) = model.action else { continue };
                    if model.sound > 0 {
                        *sound_uses.entry(model.sound).or_default() += 1;
                    }
                    match action.action_type {
                        0x0B => match texts.get(8600 + u16::from(model.sound)) {
                            Some(_) => texts_shown += 1,
                            None => texts_missing += 1,
                        },
                        0x09 => match references.spells.get(&model.sound) {
                            Some(_) => spells_cast += 1,
                            None => spells_missing += 1,
                        },
                        _ => {}
                    }
                }
                RdbObjectKind::Flat(flat)
                    if daggerfall_dungeon_maker::catalog::PEOPLE_FLAT_ARCHIVES
                        .contains(&flat.texture.archive)
                        && flat.faction_or_mobile_id != 0 =>
                {
                    match references.factions.get(&flat.faction_or_mobile_id) {
                        Some(_) => faction_people += 1,
                        None => faction_missing.push(flat.faction_or_mobile_id),
                    }
                }
                _ => {}
            }
        }
    }
    let unnamed: Vec<u8> =
        sound_uses.keys().copied().filter(|&id| sounds.name(u32::from(id)).is_none()).collect();
    for (id, uses) in &sound_uses {
        println!("sound {id}: {uses} uses, {:?}", sounds.name(u32::from(*id)));
    }
    println!("sounds with no sound data: {unnamed:?}");
    println!("show text: {texts_shown} found, {texts_missing} missing; cast spell: {spells_cast} found, {spells_missing} missing");
    println!("people with factions: {faction_people} found, missing {faction_missing:?}");
    assert!(texts_shown > 0 && spells_cast > 0 && faction_people > 0);
}

#[test]
fn export_check_needs_a_marker_to_arrive_at_and_notes_missing_quest_markers() {
    use daggerfall_dungeon_maker::arena2::MapPixel;
    use daggerfall_dungeon_maker::export::check_project;
    use daggerfall_dungeon_maker::project::{
        CellCategory, DungeonLocation, Project, ProjectDungeonRoom, ProjectEntry, ProjectRoom,
    };
    use daggerfall_dungeon_maker::scene::{
        Scene, ENTER_MARKER_RECORD, QUEST_ITEM_MARKER_RECORD, QUEST_MARKER_RECORD, START_MARKER_RECORD,
    };
    let Some(mut library) = open_library() else { return };

    let dungeons = library.dungeons();
    let original =
        dungeons.iter().find(|dungeon| dungeon.name == "Privateer's Hold").expect("Privateer's Hold");
    let world = library.world_map().unwrap();
    let home = original.map_pixel.unwrap();
    let pixel = (-20..=20)
        .flat_map(|dx| (-20..=20).map(move |dy| MapPixel::new(home.x + dx, home.y + dy)))
        .find(|&pixel| {
            world.region_at(pixel) == Some(original.region_index)
                && world.locations_at(pixel).next().is_none()
        })
        .expect("a free spot nearby");
    let start = original.blocks.iter().find(|block| block.is_starting_block).unwrap();
    let objects = Scene::from_rdb_block(&library.rdb_block(&start.block_name).unwrap()).objects;
    let check = |keep: &dyn Fn(&daggerfall_dungeon_maker::scene::SceneObject) -> bool,
                 library: &mut daggerfall_dungeon_maker::arena2::Arena2Library| {
        let mut project = Project::default();
        let room_id = project.new_id();
        let objects = objects.iter().filter(|object| keep(object)).cloned().collect();
        let room = ProjectRoom {
            id: room_id,
            name: "Start".to_string(),
            based_on: None,
            category: CellCategory::Interior,
            objects,
        };
        project.add(ProjectEntry::Room(room), None);
        let dungeon_id = project.add_empty_dungeon("Test Hold of Markers");
        let dungeon = project.dungeon_mut(dungeon_id).unwrap();
        dungeon.dungeon_type = original.dungeon_type;
        dungeon.rooms = vec![ProjectDungeonRoom {
            block_name: String::new(),
            grid_x: 0,
            grid_z: 0,
            is_starting_block: true,
            room: Some(room_id),
        }];
        dungeon.location =
            DungeonLocation { map_pixel: Some(pixel), ..DungeonLocation::copied_from(original) };
        check_project(&project, library).remove(0)
    };
    let mentions = |lines: &[String], text: &str| lines.iter().any(|line| line.contains(text));

    let has_quest_markers = objects.iter().any(|object| {
        object.is_marker_record(QUEST_MARKER_RECORD) || object.is_marker_record(QUEST_ITEM_MARKER_RECORD)
    });
    assert!(has_quest_markers, "Privateer's Hold's start cell has quest markers");
    let whole = check(&|_| true, &mut library);
    assert!(whole.is_ready(), "{:?}", whole.problems);
    assert!(!mentions(&whole.notes, "quest marker"), "{:?}", whole.notes);

    // Without its quest markers quests skip it, which is a note, not a problem.
    let no_quests = check(
        &|object| {
            !object.is_marker_record(QUEST_MARKER_RECORD)
                && !object.is_marker_record(QUEST_ITEM_MARKER_RECORD)
        },
        &mut library,
    );
    assert!(no_quests.is_ready(), "{:?}", no_quests.problems);
    assert!(mentions(&no_quests.notes, "quest marker"), "{:?}", no_quests.notes);

    // Without a start or an enter marker the game cannot load it.
    let nowhere = check(
        &|object| {
            !object.is_marker_record(START_MARKER_RECORD) && !object.is_marker_record(ENTER_MARKER_RECORD)
        },
        &mut library,
    );
    assert!(mentions(&nowhere.problems, "no start marker or enter marker"), "{:?}", nowhere.problems);
}

#[test]
fn reads_every_buildings_inside_and_entrances() {
    use daggerfall_dungeon_maker::arena2::DoorKind;
    use daggerfall_dungeon_maker::buildings::{
        arrival_exit, door_boxes, dungeon_textured_entrances, entrance_centers, interior_exits,
        interior_layout, landing_markers,
    };
    let Some(mut library) = open_library() else { return };
    let (mut buildings, mut with_inside, mut models, mut people, mut doors) = (0, 0, 0, 0, 0);
    let mut without_entrance = Vec::new();
    for name in library.rmb_block_names() {
        let block = library.rmb_block(&name).expect("the outdoor cell reads");
        for (record, building) in block.buildings.iter().enumerate() {
            buildings += 1;
            models += building.interior.models.len();
            people += building.interior.people.len();
            doors += building.interior.doors.len();
            if !building.has_interior() {
                continue;
            }
            with_inside += 1;
            let entrances: usize = building
                .models
                .clone()
                .filter_map(|model| library.model(block.models[model].model_id))
                .map(|mesh| door_boxes(&mesh, DoorKind::Building).len())
                .sum();
            if entrances == 0 {
                without_entrance.push(format!("{name} #{record}"));
            }
        }
    }
    println!(
        "{buildings} buildings, {with_inside} with an inside: {models} models, {people} people, {doors} doors; \
         {} without an entrance: {:?}",
        without_entrance.len(),
        &without_entrance[..without_entrance.len().min(10)]
    );
    // As counted straight from BLOCKS.BSA.
    assert_eq!((buildings, models, people, doors), (9005, 226_268, 14_174, 25_922));
    assert!(without_entrance.len() * 100 < with_inside, "almost every inside has an entrance");

    // Every inside has exits. Walking in, Daggerfall Unity stands the inside in
    // the space of the door's model, so each door lands on an exit there.
    let (mut exits, mut without_exit, mut doors_in, mut far_doors) = (0, Vec::new(), 0, Vec::new());
    let (mut raised, mut rerouted) = (Vec::new(), Vec::new());
    for name in library.rmb_block_names() {
        let block = library.rmb_block(&name).expect("the outdoor cell reads");
        for (record, building) in block.buildings.iter().enumerate() {
            if !building.has_interior() {
                continue;
            }
            let layout = interior_layout(&block, record, &mut library);
            if layout.raised {
                raised.push(format!("{name} #{}", record + 1));
            }
            let inside_exits = interior_exits(&layout.scene, &mut library);
            rerouted.extend(
                dungeon_textured_entrances(&block, record, &mut library)
                    .iter()
                    .map(|door| format!("{name} #{}: {:.1?}", record + 1, door.center())),
            );
            exits += inside_exits.len();
            if inside_exits.is_empty() {
                without_exit.push(format!("{name} #{record}"));
            }
            let markers = landing_markers(&building.interior);
            for door in entrance_centers(&block, record, &mut library) {
                doors_in += 1;
                let nearest = inside_exits
                    .iter()
                    .map(|exit| exit.center().distance(door))
                    .fold(f32::INFINITY, f32::min);
                assert!(arrival_exit(door, &markers, &inside_exits).is_some() || inside_exits.is_empty());
                // Most are within a metre; some insides' doors are set back a little.
                if nearest > 5.0 {
                    far_doors.push(format!("{name} #{record}: {nearest:.1} m"));
                }
            }
        }
    }
    println!(
        "{exits} exits; {} insides without one: {:?}; {} of {doors_in} doors more than 5 m from an exit: {:?}",
        without_exit.len(),
        &without_exit[..without_exit.len().min(10)],
        far_doors.len(),
        &far_doors[..far_doors.len().min(20)]
    );
    assert!(without_exit.is_empty(), "every inside has an exit");

    // The insides that store their rooms by their floor, raised to fit.
    println!("raised: {raised:?}");
    assert_eq!(
        raised,
        [
            "BOOKAS00.RMB #9",
            "CUSTAA05.RMB #1",
            "CUSTAA05.RMB #2",
            "CUSTAA05.RMB #5",
            "CUSTAA05.RMB #6",
            "CUSTAA05.RMB #7",
            "LIBRAM00.RMB #8"
        ]
    );
    // Doors drawn as dungeon doors that lead into their building's inside:
    // the tops of Castle Daggerfall's two big towers and the three small towers' doors.
    println!("dungeon-textured entrances: {rerouted:?}");
    assert_eq!(rerouted.len(), 8);
    assert!(rerouted.iter().all(|door| door.starts_with("CUSTAA05.RMB")));
    assert!(far_doors.len() * 100 < doors_in, "doors land on an exit inside");

    // A tavern's inside: its people and markers, laid out.
    let block = library.rmb_block("TVRNAL01.RMB").unwrap();
    let (record, tavern) =
        block.buildings.iter().enumerate().find(|(_, building)| building.data.building_type == 15).unwrap();
    let scene = interior_layout(&block, record, &mut library).scene;
    assert_eq!(
        scene.objects.len(),
        tavern.interior.models.len()
            + tavern.interior.doors.len()
            + tavern.interior.flats.len()
            + tavern.interior.people.len()
    );
    assert!(!tavern.interior.people.is_empty(), "the tavern has people");
    let (minimum, maximum) = scene.bounds(&mut library).unwrap();
    println!("tavern inside: {} objects, {:?} to {:?}", scene.objects.len(), minimum, maximum);
    assert!((maximum - minimum).max_element() < 120.0, "the inside is the size of a building");
}

#[test]
fn names_settlements_buildings_as_daggerfall_unity_does() {
    use daggerfall_dungeon_maker::buildings::{
        settlement_buildings, BuildingNamer, BANK, GUILD_HALL, PALACE, TEMPLE,
    };
    use daggerfall_dungeon_maker::unity_install::{find_install_folder, UnityText};
    let Some(mut library) = open_library() else { return };
    let locations = library.locations();
    let daggerfall = locations.iter().find(|location| location.name == "Daggerfall").expect("Daggerfall");
    assert!(daggerfall.exterior.port_town, "Daggerfall is a port");
    let blocks: Vec<_> =
        daggerfall.exterior.block_names.iter().map(|name| library.rmb_block(name).ok()).collect();
    let cells: Vec<_> = blocks.iter().map(Option::as_ref).collect();
    let buildings: Vec<_> = settlement_buildings(daggerfall, &cells).into_iter().flatten().collect();
    // Every named building of the city's list goes to a building of its cells.
    let named =
        daggerfall.exterior.buildings.iter().filter(|building| {
            daggerfall_dungeon_maker::buildings::is_named_building(building.building_type)
        });
    for listed in named {
        assert!(buildings.iter().any(|building| building.name_seed == listed.name_seed
            && building.building_type == listed.building_type));
    }

    // Names need Daggerfall Unity's word lists: from DAGGERFALL_UNITY, or found where it is usually unzipped.
    let hints: Vec<std::path::PathBuf> =
        std::env::var_os("DAGGERFALL_UNITY").map(Into::into).into_iter().collect();
    let Some(unity) = find_install_folder(&hints).and_then(|folder| UnityText::load(&folder).ok()) else {
        println!("Daggerfall Unity not found; names not checked");
        return;
    };
    let references = library.references();
    let namer = BuildingNamer { unity: Some(&unity), references: &references };
    let name_of = |building_type: u8| {
        buildings
            .iter()
            .filter(|building| building.building_type == building_type)
            .filter_map(|building| namer.name(building, &daggerfall.name, daggerfall.region_index))
            .collect::<Vec<_>>()
    };
    println!(
        "palace {:?}, banks {:?}, guilds {:?}, temples {:?}",
        name_of(PALACE),
        name_of(BANK),
        name_of(GUILD_HALL),
        name_of(TEMPLE)
    );
    assert!(name_of(PALACE).iter().any(|name| name == "Castle Daggerfall"));
    assert!(name_of(BANK).iter().all(|name| name == "The Bank of Daggerfall"));
    assert!(name_of(GUILD_HALL).iter().any(|name| name == "The Mages Guild"));
    assert!(name_of(TEMPLE).iter().any(|name| name.starts_with("The Temple of")));
    let unnamed = buildings
        .iter()
        .filter(|building| daggerfall_dungeon_maker::buildings::is_named_building(building.building_type))
        .filter(|building| namer.name(building, &daggerfall.name, daggerfall.region_index).is_none())
        .count();
    assert_eq!(unnamed, 0, "every named building of Daggerfall gets a name");
}

#[test]
fn tells_furniture_town_maps_and_who_people_are() {
    use daggerfall_dungeon_maker::arena2::{AUTOMAP_SIDE, WORLD_SCALE};
    use daggerfall_dungeon_maker::buildings::{furniture_use, interior_layout, FurnitureUse};
    use daggerfall_dungeon_maker::people::{outdoor_gender, person_details, PersonName, PersonPlace};
    use daggerfall_dungeon_maker::scene::SceneObjectKind;
    use daggerfall_dungeon_maker::unity_install::{find_install_folder, UnityText};
    use std::collections::BTreeMap;
    let Some(mut library) = open_library() else { return };
    let references = library.references();
    assert!(references.flats.len() > 200, "FLATS.CFG reads: {} images", references.flats.len());

    // Furniture of every inside, and every cell's town map, north up: a
    // building's first model stands on a pixel of its type (plus 1) in most cells.
    let (mut furniture, mut on_its_pixel, mut buildings) = (BTreeMap::new(), 0, 0);
    for name in library.rmb_block_names() {
        let block = library.rmb_block(&name).expect("the outdoor cell reads");
        assert_eq!(block.automap.len(), AUTOMAP_SIDE * AUTOMAP_SIDE, "{name} has its town map");
        for (record, building) in block.buildings.iter().enumerate() {
            if let Some(model) = block.models.get(building.models.start) {
                let pixel = |value: f32| (value / WORLD_SCALE / 64.0).floor() as usize;
                let (x, z) = (pixel(model.position.x), pixel(model.position.z));
                if x < AUTOMAP_SIDE && z < AUTOMAP_SIDE {
                    buildings += 1;
                    let byte = block.automap[(AUTOMAP_SIDE - 1 - z) * AUTOMAP_SIDE + x];
                    on_its_pixel += usize::from(byte == building.data.building_type + 1);
                }
            }
            if !building.has_interior() {
                continue;
            }
            let layout = interior_layout(&block, record, &mut library);
            for &index in &layout.props {
                let SceneObjectKind::Model { model_id, .. } = layout.scene.objects[index].kind else {
                    continue;
                };
                if let Some(kind) = furniture_use(model_id, building.data.building_type) {
                    *furniture.entry(kind.name()).or_insert(0) += 1;
                }
            }
        }
    }
    println!("furniture {furniture:?}; {on_its_pixel} of {buildings} buildings on their town map pixel");
    for kind in
        [FurnitureUse::ShopShelf, FurnitureUse::Bookshelf, FurnitureUse::Container, FurnitureUse::Ladder]
    {
        assert!(furniture.get(kind.name()).is_some_and(|&count| count > 0), "some {}", kind.name());
    }
    assert!(on_its_pixel * 4 > buildings * 3, "town maps are north up");

    // People outdoors: their genders from FLATS.CFG, and their names in a
    // settlement with some when Daggerfall Unity's word lists are found.
    let hints: Vec<std::path::PathBuf> =
        std::env::var_os("DAGGERFALL_UNITY").map(Into::into).into_iter().collect();
    let unity = find_install_folder(&hints).and_then(|folder| UnityText::load(&folder).ok());
    let is_person = |flat: &&daggerfall_dungeon_maker::arena2::RmbFlat| {
        flat.faction_id != 0 && flat.texture.archive != 199
    };
    let mut with_people = std::collections::HashSet::new();
    for name in library.rmb_block_names() {
        let block = library.rmb_block(&name).expect("the outdoor cell reads");
        if block.flats.iter().any(|flat| is_person(&flat)) {
            with_people.insert(name.to_uppercase());
        }
    }
    let locations = library.locations();
    let settlement = locations
        .iter()
        .find(|location| {
            location.exterior.block_names.iter().any(|name| with_people.contains(&name.to_uppercase()))
        })
        .expect("a settlement has people outdoors");
    let place = PersonPlace {
        region_index: settlement.region_index,
        index_in_region: settlement.index_in_region,
        building_key: 0,
    };
    let (mut genders, mut names) = (BTreeMap::new(), Vec::new());
    for name in &settlement.exterior.block_names {
        let block = library.rmb_block(name).expect("the settlement's cells read");
        for flat in block.flats.iter().filter(is_person) {
            let gender = outdoor_gender(flat.texture, flat.flags, &references.flats);
            *genders.entry(gender.name()).or_insert(0) += 1;
            let person = person_details(
                flat.texture,
                flat.faction_id,
                gender,
                flat.record_offset,
                Ok(place),
                unity.as_ref(),
                &references,
            );
            names.push(person.name);
        }
    }
    println!(
        "{} cells have people outdoors; in {}: {genders:?}; {:?}",
        with_people.len(),
        settlement.name,
        &names[..names.len().min(8)]
    );
    assert!(!genders.is_empty());

    // The people inside Daggerfall's buildings, named for where they stand.
    let daggerfall = locations.iter().find(|location| location.name == "Daggerfall").expect("Daggerfall");
    let width = daggerfall.exterior.width.max(1);
    let mut inside = Vec::new();
    for (cell, name) in daggerfall.exterior.block_names.iter().enumerate() {
        let block = library.rmb_block(name).expect("Daggerfall's cells read");
        for (record, building) in block.buildings.iter().enumerate() {
            let place = PersonPlace {
                region_index: daggerfall.region_index,
                index_in_region: daggerfall.index_in_region,
                building_key: daggerfall_dungeon_maker::people::building_key(
                    cell % width,
                    cell / width,
                    record,
                ),
            };
            for person in &building.interior.people {
                let gender = daggerfall_dungeon_maker::people::Gender::from_flags(person.flags);
                let details = person_details(
                    person.texture,
                    person.faction_id,
                    gender,
                    person.record_offset,
                    Ok(place),
                    unity.as_ref(),
                    &references,
                );
                inside.push((gender.name(), details.name));
            }
        }
    }
    println!("{} people inside Daggerfall's buildings: {:?}", inside.len(), &inside[..inside.len().min(6)]);
    assert!(inside.len() > 100);
    if unity.is_some() {
        assert!(inside.iter().all(|(_, name)| matches!(name, PersonName::Named(_) | PersonName::MadeUp(_))));
    }
    if unity.is_some() {
        assert!(names.iter().all(|name| matches!(name, PersonName::Named(_) | PersonName::MadeUp(_))));
    }
}

#[test]
fn knows_factions_groups_rulers_and_dungeon_people() {
    use daggerfall_dungeon_maker::arena2::{
        guild_group_name, ruler_title_name, social_group_name, INDIVIDUAL_FACTION_KIND, PROVINCE_FACTION_KIND,
    };
    use daggerfall_dungeon_maker::people::{
        is_dungeon_person, person_details, Gender, PersonName, PersonPlace, PersonRace, Race,
    };
    use daggerfall_dungeon_maker::unity_install::{find_install_folder, UnityText};
    let Some(mut library) = open_library() else { return };
    let references = library.references();

    // Daggerfall's province: its ruler's title, groups, race and court.
    let daggerfall = references
        .factions
        .values()
        .find(|faction| faction.kind == PROVINCE_FACTION_KIND && faction.name == "Daggerfall")
        .expect("Daggerfall's province");
    assert_eq!(ruler_title_name(daggerfall.ruler), "King");
    assert_eq!(social_group_name(daggerfall.social_group), "Nobility");
    assert_eq!(guild_group_name(daggerfall.guild_group), "Region");
    assert_eq!(daggerfall.race, 3, "Breton");
    let court: Vec<&str> = daggerfall
        .children
        .iter()
        .filter_map(|child| references.factions.get(child))
        .filter(|child| child.kind == INDIVIDUAL_FACTION_KIND)
        .map(|child| child.name.as_str())
        .collect();
    assert!(court.contains(&"King Gothryd"), "{court:?}");

    // The people of Daggerfall's dungeons: who they are, named for where they stand.
    let hints: Vec<std::path::PathBuf> =
        std::env::var_os("DAGGERFALL_UNITY").map(Into::into).into_iter().collect();
    let unity = find_install_folder(&hints).and_then(|folder| UnityText::load(&folder).ok());
    let dungeons = library.dungeons();
    let (mut people, mut named, mut made_up) = (0, Vec::new(), Vec::new());
    let mut by_race = std::collections::BTreeMap::new();
    for dungeon in dungeons.iter().filter(|dungeon| dungeon.classic.is_some()) {
        let classic = dungeon.classic.unwrap();
        let place = PersonPlace {
            region_index: dungeon.region_index,
            index_in_region: classic.location_index,
            building_key: 0,
        };
        for placement in &dungeon.blocks {
            let Ok(block) = library.rdb_block(&placement.block_name) else { continue };
            for object in &block.objects {
                let daggerfall_dungeon_maker::arena2::RdbObjectKind::Flat(flat) = &object.kind else {
                    continue;
                };
                if !is_dungeon_person(flat.texture) {
                    continue;
                }
                people += 1;
                assert!(flat.resource_offset > 0);
                let person = person_details(
                    flat.texture,
                    flat.faction_or_mobile_id,
                    Gender::from_flags(flat.flags as u8),
                    flat.resource_offset,
                    Ok(place),
                    unity.as_ref(),
                    &references,
                );
                let race = match person.race {
                    PersonRace::Faction(race) | PersonRace::Region(race) => race.name(),
                    PersonRace::RegionUnknown => "unknown",
                };
                *by_race.entry(race).or_insert(0) += 1;
                match person.name {
                    PersonName::Named(name) => named.push(name),
                    PersonName::MadeUp(name) => made_up.push(name),
                    PersonName::Unknown(_) => {}
                }
            }
        }
    }
    named.sort();
    named.dedup();
    println!(
        "{people} people in Daggerfall's dungeons; races {by_race:?}; named {:?}; made up {:?}",
        &named[..named.len().min(10)],
        &made_up[..made_up.len().min(6)]
    );
    assert!(named.iter().any(|name| name == "King Eadwyre"), "Wayrest's king stands in its castle");
    assert!(by_race.contains_key(Race::Breton.name()));
    if unity.is_some() {
        assert!(!made_up.is_empty());
    }
}

#[test]
fn lights_gates_and_treasure_as_the_game_has_them() {
    use daggerfall_dungeon_maker::buildings::interior_layout;
    use daggerfall_dungeon_maker::encounters::DungeonType;
    use daggerfall_dungeon_maker::lighting::{scene_lights, GameLighting, LIGHTS_ARCHIVE};
    use daggerfall_dungeon_maker::loot::loot_table;
    use daggerfall_dungeon_maker::scene::{Scene, SceneObjectKind};
    let Some(mut library) = open_library() else { return };

    // Settlements' gates: models 446 (open) and 447 (shut).
    let mut gates = std::collections::BTreeMap::new();
    let mut lamps_outdoors = 0;
    for name in library.rmb_block_names() {
        let block = library.rmb_block(&name).expect("the outdoor cell reads");
        for model in block.models.iter().filter(|model| matches!(model.model_id, 446 | 447)) {
            *gates.entry(model.model_id).or_insert(0) += 1;
        }
        lamps_outdoors += block.flats.iter().filter(|flat| flat.texture.archive == LIGHTS_ARCHIVE).count();
    }
    println!("gates {gates:?}; {lamps_outdoors} lamps outdoors");
    assert!(gates.values().sum::<usize>() > 0, "settlements have gates");
    assert!(lamps_outdoors > 0);

    // A tavern's lamps light its inside, each one a light.
    let block = library.rmb_block("TVRNAL01.RMB").unwrap();
    let (record, _) =
        block.buildings.iter().enumerate().find(|(_, building)| building.data.building_type == 15).unwrap();
    let scene = interior_layout(&block, record, &mut library).scene;
    let lamps = scene
        .objects
        .iter()
        .filter(|object| matches!(object.kind, SceneObjectKind::Flat { texture, .. } if texture.archive == LIGHTS_ARCHIVE))
        .count();
    let lights = scene_lights(&scene, GameLighting::Interior, &mut library);
    println!(
        "the tavern's {lamps} lamps: {:?}",
        lights.iter().map(|light| (light.range, light.intensity)).collect::<Vec<_>>()
    );
    assert!(lamps > 0 && lights.len() == lamps);
    assert!(scene_lights(&scene, GameLighting::Off, &mut library).is_empty());

    // A dungeon cell's lights, each reaching three times its radius.
    let cell = library.rdb_block("S0000160.RDB").unwrap();
    let scene = Scene::from_rdb_block(&cell);
    let radii: Vec<f32> = scene
        .objects
        .iter()
        .filter_map(|object| match object.kind {
            SceneObjectKind::Light { radius, .. } => Some(radius),
            _ => None,
        })
        .collect();
    let lights = scene_lights(&scene, GameLighting::Dungeon, &mut library);
    assert!(!radii.is_empty() && lights.len() == radii.len());
    assert!(lights.iter().zip(&radii).all(|(light, radius)| (light.range - radius * 3.0).abs() < 1e-4));

    // Every dungeon of the game has a treasure table.
    for dungeon in library.dungeons().iter() {
        if let Some(dungeon_type) = dungeon.dungeon_type {
            assert!(loot_table(dungeon_type).is_some(), "{}", dungeon.name);
        }
    }
    println!(
        "Daggerfall's dungeon: {}",
        loot_table(DungeonType::from_name("Human Stronghold").unwrap()).unwrap().describe()
    );
}

#[test]
fn plans_tests_on_empty_spots_and_where_things_are() {
    use daggerfall_dungeon_maker::arena2::{Climate, LocationType};
    use daggerfall_dungeon_maker::playtest::{self, places, Arrival, Setting};
    use daggerfall_dungeon_maker::project::CellCategory;
    use daggerfall_dungeon_maker::scene::Scene;

    let Some(mut library) = open_library() else { return };
    let world = library.world_map().expect("MAPS.BSA");
    let clear_of_locations = |pixel: daggerfall_dungeon_maker::arena2::MapPixel| {
        world.locations.iter().all(|location| {
            (location.pixel.x - pixel.x).abs() > places::CLEAR_RADIUS
                || (location.pixel.y - pixel.y).abs() > places::CLEAR_RADIUS
        })
    };

    // An outdoor cell on its own: a one-cell location in the climate asked for, on flat land.
    let woodlands = Climate::DEFAULT.value;
    let plan =
        playtest::outdoor_cell("CUSTAA05.RMB", woodlands, glam::Vec2::new(51.2, 55.2), &mut library).unwrap();
    assert!(plan.flat_land && clear_of_locations(plan.map_pixel), "{}", plan.map_pixel);
    assert_eq!(world.climate_at(plan.map_pixel), Some(woodlands));
    assert_eq!(plan.arrival, Arrival::Spot(glam::Vec2::new(51.2, 55.2)));
    let (name, location) = &plan.world_data[0];
    assert!(
        name.starts_with("locationnew-CUSTAA05-") && location.contains("\"HasDungeon\": false"),
        "{name}"
    );

    // A dungeon cell on its own without anywhere to put the player gets a start marker.
    let cell = library.rdb_block("N0000004.RDB").unwrap();
    let mut objects = Scene::from_rdb_block(&cell).objects;
    objects.retain(|object| !object.is_marker_record(8) && !object.is_marker_record(10));
    let plan = playtest::dungeon_cell(
        "N0000004.RDB",
        &objects,
        CellCategory::Interior,
        Some("N0000004.RDB"),
        &mut library,
    )
    .unwrap();
    assert_eq!(plan.arrival, Arrival::InsideDungeon);
    assert!(clear_of_locations(plan.map_pixel));
    assert!(plan.notes.iter().any(|note| note.contains("start marker")), "{:?}", plan.notes);
    assert!(plan.world_data.iter().any(|(name, _)| name == "N9999900.RDB.json"));

    // Daggerfall's own dungeons need no world data where they are, and a copy on their own.
    let dungeons = library.dungeons();
    let hold = dungeons.iter().find(|dungeon| dungeon.name == "Privateer's Hold").unwrap().clone();
    let plan = playtest::daggerfall_dungeon(&hold, Setting::WhereItIs, &mut library).unwrap();
    assert!(plan.world_data.is_empty() && !plan.flat_land && plan.arrival == Arrival::DungeonEntrance);
    let plan = playtest::daggerfall_dungeon(&hold, Setting::OnItsOwn, &mut library).unwrap();
    assert!(plan.world_data.len() == 1 && plan.flat_land && clear_of_locations(plan.map_pixel));

    // A settlement where it is arrives as travel does; on its own it keeps its kind.
    let locations = library.locations();
    let city = locations
        .iter()
        .filter(|location| location.name == "Daggerfall")
        .max_by_key(|location| location.exterior.block_names.len())
        .unwrap()
        .clone();
    let plan =
        playtest::settlement(&city, None, Setting::WhereItIs, woodlands, glam::Vec2::ZERO, &mut library)
            .unwrap();
    assert_eq!((plan.map_pixel, plan.arrival), (city.map_pixel, Arrival::Travel));
    let plan =
        playtest::settlement(&city, None, Setting::OnItsOwn, woodlands, glam::Vec2::ZERO, &mut library)
            .unwrap();
    assert_eq!(city.location_type, Some(LocationType::City));
    assert!(plan.world_data[0].1.contains("\"LocationType\": \"TownCity\""));
    println!("{}", plan.plan_file());
}

#[test]
fn tests_carry_imported_models_music_skies_and_scaled_objects() {
    use daggerfall_dungeon_maker::arena2::MapPixel;
    use daggerfall_dungeon_maker::custom_models::CustomModelLibrary;
    use daggerfall_dungeon_maker::music::{song_for_seed, DUNGEON_SONGS};
    use daggerfall_dungeon_maker::playtest::{self, Setting};
    use daggerfall_dungeon_maker::project::{
        CellCategory, DungeonLocation, Project, ProjectDungeonRoom, ProjectEntry, ProjectRoom,
    };
    use daggerfall_dungeon_maker::scene::{ModelData, Scene, SceneObjectKind};

    let Some(mut library) = open_library() else { return };
    let tags = library.model_tags();
    let folder = std::env::temp_dir().join(format!("ddm-test-content-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let obj = folder.join("pillar.obj");
    std::fs::write(&obj, "v 0 0 0\nv 1 0 0\nv 0 2 0\nf 1 2 3\n").unwrap();
    let (mut custom_models, _) = CustomModelLibrary::open(folder.join("store"));
    let model_id = custom_models.import(&obj).expect("the model imports").model.id;
    custom_models.register(&mut library);

    // A dungeon cell with an imported model and a scaled plain model: the
    // model stays in the cell and its files go into the test's content mod,
    // whose script puts the scaled model in place.
    let mut objects = Scene::from_rdb_block(&library.rdb_block("N0000004.RDB").unwrap()).objects;
    let scaled = (0..objects.len())
        .find(|&index| {
            matches!(objects[index].kind, SceneObjectKind::Model { .. })
                && Scene::scale_blocker(&objects, index, &tags).is_none()
        })
        .expect("a plain model");
    objects[scaled].scale = Some(glam::Vec3::splat(2.0));
    let mut pillar = objects[scaled].clone();
    pillar.kind = SceneObjectKind::Model { model_id, data: ModelData::default() };
    pillar.scale = None;
    pillar.id = objects.iter().map(|object| object.id).max().unwrap() + 1;
    pillar.next = None;
    objects.push(pillar);
    let plan = playtest::dungeon_cell(
        "N0000004.RDB",
        &objects,
        CellCategory::Interior,
        Some("N0000004.RDB"),
        &mut library,
    )
    .unwrap();
    let content = plan.content.as_ref().expect("a content mod");
    let copied: Vec<&str> = content.copied_files.iter().map(|file| file.path.as_str()).collect();
    assert!(copied.contains(&format!("Models/{model_id}_model.json").as_str()), "{copied:?}");
    let script = content.files.iter().find(|file| file.path.ends_with("ScaledObjects.cs.txt")).unwrap();
    assert!(script.contents.contains("\"Test of N0000004\"") && script.contents.contains("\"N9999900.RDB\""));
    let manifest = content.files.iter().find(|file| file.path == content.manifest_path()).unwrap();
    assert!(manifest.contents.contains(&format!("Models/{model_id}_model.json")));
    assert!(!manifest.contents.contains("WorldData"), "the world data stays loose");
    let (_, block) = plan.world_data.iter().find(|(name, _)| name == "N9999900.RDB.json").unwrap();
    assert!(block.contains(&format!("\"{model_id}\"")), "the imported model is in the cell");
    assert!(plan.notes.is_empty(), "{:?}", plan.notes);

    // A project dungeon on its own with its own music and sky and a chosen
    // song: the content mod plays and shows them there, and the song plays.
    let music = folder.join("theme.ogg");
    std::fs::write(&music, b"OggS").unwrap();
    let sky = folder.join("sky.png");
    std::fs::write(&sky, b"\x89PNG").unwrap();
    let dungeons = library.dungeons();
    let original = dungeons.iter().find(|dungeon| dungeon.name == "Privateer's Hold").unwrap();
    let start = original.blocks.iter().find(|block| block.is_starting_block).unwrap();
    let mut project = Project::default();
    let room_id = project.new_id();
    project.add(
        ProjectEntry::Room(ProjectRoom {
            id: room_id,
            name: "Start".to_string(),
            based_on: Some(start.block_name.clone()),
            category: CellCategory::Interior,
            objects: Scene::from_rdb_block(&library.rdb_block(&start.block_name).unwrap()).objects,
        }),
        None,
    );
    let dungeon_id = project.add_empty_dungeon("Hold of Tests");
    let song = DUNGEON_SONGS[3];
    let dungeon = project.dungeon_mut(dungeon_id).unwrap();
    dungeon.dungeon_type = original.dungeon_type;
    dungeon.rooms = ProjectDungeonRoom::layout_of(original);
    for room in &mut dungeon.rooms {
        if room.is_starting_block {
            room.room = Some(room_id);
        }
    }
    dungeon.location = DungeonLocation {
        music: Some(song),
        custom_music: true,
        custom_music_file: music.display().to_string(),
        skybox: true,
        skybox_file: sky.display().to_string(),
        ..DungeonLocation::copied_from(original)
    };
    let plan = playtest::project_dungeon(&project, dungeon_id, Setting::OnItsOwn, &mut library).unwrap();
    let content = plan.content.as_ref().expect("a content mod");
    let paths: Vec<&str> = content.files.iter().map(|file| file.path.as_str()).collect();
    let copied: Vec<&str> = content.copied_files.iter().map(|file| file.path.as_str()).collect();
    assert!(paths.iter().any(|path| path.ends_with("DungeonMusic.cs.txt")), "{paths:?}");
    assert!(paths.iter().any(|path| path.ends_with("DungeonSky.cs.txt")), "{paths:?}");
    assert!(copied.contains(&"Music/dungeon_maker_test_content_music_0.ogg"), "{copied:?}");
    assert!(copied.contains(&"Sky/dungeon_maker_test_content_sky_0.png"), "{copied:?}");
    assert!(content
        .files
        .iter()
        .all(|file| !file.path.ends_with(".cs.txt") || file.contents.contains("\"Hold of Tests\"")));
    let (_, location) = plan.world_data.iter().find(|(name, _)| name.starts_with("locationnew-")).unwrap();
    let location: serde_json::Value = serde_json::from_str(location).unwrap();
    let seed = location["Dungeon"]["RecordElement"]["Header"]["Unknown2"].as_u64().unwrap() as u32;
    let region = location["RegionIndex"].as_u64().unwrap() as usize;
    assert_eq!(song_for_seed(seed, region), song);

    // Without its music file, the test goes without it and says so.
    std::fs::remove_file(&music).unwrap();
    let plan = playtest::project_dungeon(&project, dungeon_id, Setting::OnItsOwn, &mut library).unwrap();
    assert!(plan.notes.iter().any(|note| note.contains("was not found")), "{:?}", plan.notes);
    let content = plan.content.as_ref().expect("the sky still needs a content mod");
    assert!(!content.files.iter().any(|file| file.path.ends_with("DungeonMusic.cs.txt")));
    project.dungeon_mut(dungeon_id).unwrap().location.custom_music = false;

    // Where it is, the export's scripts and files come too, without its world data.
    let world = library.world_map().unwrap();
    let home = original.map_pixel.unwrap();
    let pixel = (-20..=20)
        .flat_map(|dx| (-20..=20).map(move |dy| MapPixel::new(home.x + dx, home.y + dy)))
        .find(|&pixel| {
            world.region_at(pixel) == Some(original.region_index)
                && world.locations_at(pixel).next().is_none()
        })
        .expect("a free spot nearby");
    project.dungeon_mut(dungeon_id).unwrap().location.map_pixel = Some(pixel);
    let plan = playtest::project_dungeon(&project, dungeon_id, Setting::WhereItIs, &mut library).unwrap();
    let content = plan.content.as_ref().expect("a content mod");
    assert!(content.files.iter().any(|file| file.path.ends_with("DungeonSky.cs.txt")));
    assert!(content.files.iter().all(|file| !file.path.starts_with("WorldData/")));
    assert!(plan.world_data.iter().any(|(name, _)| name.starts_with("locationnew-Hold_of_Tests-")));
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn copies_places_exports_and_tests_settlements() {
    use daggerfall_dungeon_maker::arena2::MapPixel;
    use daggerfall_dungeon_maker::buildings::is_named_building;
    use daggerfall_dungeon_maker::export::settlements::{check_settlements, exported_buildings};
    use daggerfall_dungeon_maker::export::{build_mod, ModFiles};
    use daggerfall_dungeon_maker::playtest::{self, Arrival, Setting};
    use daggerfall_dungeon_maker::project::{
        LocationReference, ModDetails, Project, ProjectEntry, ProjectSettlement, SettlementCell,
    };

    let Some(mut library) = open_library() else { return };
    let locations = library.locations();
    let dungeons = library.dungeons();
    let world = library.world_map().unwrap();
    let city = locations
        .iter()
        .filter(|location| location.name == "Daggerfall")
        .max_by_key(|location| location.exterior.block_names.len())
        .unwrap()
        .clone();
    let castle = dungeons
        .iter()
        .find(|dungeon| dungeon.region_index == city.region_index && dungeon.name == city.name)
        .expect("the dungeon under Daggerfall");

    // A copy keeps its cells, list of buildings and dungeon, and is not placed.
    let mut project = Project::default();
    let id = project.new_id();
    let copy = ProjectSettlement::copied_from(id, "Daggerfall-Copy", &city, Some(castle));
    assert_eq!((copy.width, copy.height), (city.exterior.width, city.exterior.height));
    assert_eq!(copy.block_names(), city.exterior.block_names);
    assert_eq!(copy.location.map_pixel, None);
    project.add(ProjectEntry::Settlement(copy), None);
    let checks = check_settlements(&project, &mut library);
    assert!(!checks[0].placed && !checks[0].is_ready());

    // Its named buildings are written with the entries the game hands them.
    let blocks: Vec<_> =
        city.exterior.block_names.iter().map(|name| library.rmb_block(name).unwrap()).collect();
    let block_refs: Vec<_> = blocks.iter().collect();
    let written = exported_buildings(&city.exterior.buildings, &block_refs);
    let named = |list: &[daggerfall_dungeon_maker::arena2::LocationBuilding]| -> Vec<(u8, u16, u16, u8)> {
        list.iter()
            .filter(|building| is_named_building(building.building_type))
            .map(|building| {
                (building.building_type, building.name_seed, building.faction_id, building.quality)
            })
            .collect()
    };
    assert_eq!(named(&written), named(&city.exterior.buildings));
    assert_eq!(written.len(), block_refs.iter().map(|block| block.buildings.len()).sum::<usize>());
    assert!(written.windows(2).all(|pair| pair[0].sector <= pair[1].sector));

    // In the original's place, it keeps what the game's map table knows it by.
    project.settlement_mut(id).unwrap().location.replaces = Some(LocationReference::to_location(&city));
    let check = check_settlements(&project, &mut library).remove(0);
    assert!(check.is_ready(), "{:?}", check.problems);
    assert!(check.notes.iter().any(|note| note.contains("still know it as Daggerfall")), "{:?}", check.notes);
    let mod_files: ModFiles =
        build_mod(&project, &mut library, &ModDetails::default(), "Settlements", &[id], false).unwrap();
    assert_eq!(mod_files.settlements, ["Daggerfall-Copy"]);
    let path = format!("WorldData/location-{}-{}.json", city.region_index, city.index_in_region);
    let file = mod_files.files.iter().find(|file| file.path == path).expect("the replacement's file");
    let location: serde_json::Value = serde_json::from_str(&file.contents).unwrap();
    assert_eq!(location["MapTableData"]["MapId"], city.map_id);
    assert_eq!(location["Exterior"]["RecordElement"]["Header"]["LocationId"], city.location_id);
    assert_eq!(location["Exterior"]["RecordElement"]["Header"]["Unknown2"], city.index_in_region);
    assert_eq!(location["HasDungeon"], true);
    assert_eq!(location["Dungeon"]["Blocks"].as_array().unwrap().len(), castle.blocks.len());
    assert_eq!(location["Exterior"]["BuildingCount"], written.len());
    assert_eq!(location["Exterior"]["ExteriorData"]["Width"], city.exterior.width);

    // At a free spot of its own, it is a new location; its name must be its own in its region.
    let home = city.map_pixel;
    let free = (-20..=20)
        .flat_map(|dx| (-20..=20).map(move |dy| MapPixel::new(home.x + dx, home.y + dy)))
        .find(|&pixel| {
            world.region_at(pixel) == Some(city.region_index) && world.locations_at(pixel).next().is_none()
        })
        .expect("a free spot nearby");
    {
        let settlement = project.settlement_mut(id).unwrap();
        settlement.location.replaces = None;
        settlement.location.map_pixel = Some(free);
        settlement.name = "Daggerfall".to_string();
    }
    let check = check_settlements(&project, &mut library).remove(0);
    assert!(
        check.problems.iter().any(|problem| problem.contains("already has a location called")),
        "{:?}",
        check.problems
    );
    project.settlement_mut(id).unwrap().name = "Newfall".to_string();
    let check = check_settlements(&project, &mut library).remove(0);
    assert!(check.is_ready(), "{:?}", check.problems);
    let mod_files =
        build_mod(&project, &mut library, &ModDetails::default(), "Settlements", &[id], false).unwrap();
    let path = format!("WorldData/locationnew-Newfall-{}.json", city.region_index);
    let file = mod_files.files.iter().find(|file| file.path == path).expect("the new location's file");
    let location: serde_json::Value = serde_json::from_str(&file.contents).unwrap();
    assert_eq!(location["Name"], "Newfall");
    let location_id = location["Exterior"]["RecordElement"]["Header"]["LocationId"].as_u64().unwrap();
    assert!(location_id >= 40_000);
    assert!(location["Exterior"]["Buildings"]
        .as_array()
        .unwrap()
        .iter()
        .all(|building| building["LocationId"] == location_id));

    // Without its dungeon, it is a location without one.
    project.settlement_mut(id).unwrap().location.dungeon = None;
    let mod_files =
        build_mod(&project, &mut library, &ModDetails::default(), "Settlements", &[id], false).unwrap();
    let file = mod_files.files.iter().find(|file| file.path == path).unwrap();
    let location: serde_json::Value = serde_json::from_str(&file.contents).unwrap();
    assert_eq!(
        (location["HasDungeon"].clone(), location["MapTableData"]["DungeonType"].clone()),
        (serde_json::json!(false), serde_json::json!("NoDungeon"))
    );

    // An empty settlement cannot be exported or tested until its squares are filled.
    let empty = project.add_empty_settlement("Emptyton");
    project.settlement_mut(empty).unwrap().location.map_pixel = Some(free);
    let check =
        check_settlements(&project, &mut library).into_iter().find(|check| check.id == empty).unwrap();
    assert!(
        check.problems.iter().any(|problem| problem.contains("squares have no cell")),
        "{:?}",
        check.problems
    );
    assert!(check
        .problems
        .iter()
        .any(|problem| problem.contains("Newfall, in this project, is already at its spot")));
    assert!(playtest::project_settlement(
        &project,
        empty,
        Setting::OnItsOwn,
        231,
        glam::Vec2::ZERO,
        &mut library
    )
    .is_err());

    // A cell with a tavern gets the tavern an entry of its own, so it has a name.
    let tavern_cell = library.rmb_block("TVRNAL01.RMB").unwrap();
    let mut settlement = project.settlement(empty).unwrap().clone();
    settlement.cells[0] = SettlementCell::daggerfall("TVRNAL01.RMB");
    let added = daggerfall_dungeon_maker::settlement::fit_buildings(&mut settlement, &[Some(&tavern_cell)]);
    let named_here = tavern_cell
        .buildings
        .iter()
        .filter(|building| is_named_building(building.data.building_type))
        .count();
    assert_eq!(added, named_here);
    assert!(added > 0);

    // Tested on its own on flat land, or where it is, arriving as travel does.
    project.settlement_mut(empty).unwrap().location.map_pixel = None;
    let plan = playtest::project_settlement(
        &project,
        id,
        Setting::OnItsOwn,
        231,
        glam::Vec2::new(10.0, 10.0),
        &mut library,
    )
    .unwrap();
    assert!(plan.flat_land && plan.world_data.len() == 1);
    assert!(plan.world_data[0].1.contains("\"Name\": \"Newfall\""), "the name is free in the test's region");
    let plan =
        playtest::project_settlement(&project, id, Setting::WhereItIs, 231, glam::Vec2::ZERO, &mut library)
            .unwrap();
    assert_eq!((plan.map_pixel, plan.arrival, plan.flat_land), (free, Arrival::Travel, false));
    assert!(plan.world_data[0].0.starts_with("locationnew-Newfall-"));
}

#[test]
fn copies_edits_exports_and_tests_outdoor_cells() {
    use daggerfall_dungeon_maker::arena2::{MapPixel, RmbData, RmbPart, TextureKey};
    use daggerfall_dungeon_maker::export::build_mod;
    use daggerfall_dungeon_maker::export::settlements::check_settlements;
    use daggerfall_dungeon_maker::outdoor_cell::register_project_cells;
    use daggerfall_dungeon_maker::playtest;
    use daggerfall_dungeon_maker::project::{ModDetails, Project, SettlementCell};

    let Some(mut library) = open_library() else { return };

    // Every cell of Daggerfall reads back from its stored form as it lays out,
    // and its town map drawn again covers most of what the game's covers.
    let (mut agree, mut stored) = (0usize, 0usize);
    for name in library.rmb_block_names().iter().step_by(25) {
        let data = library.rmb_data(name).unwrap();
        let block = library.rmb_block(name).unwrap();
        assert_eq!(data.layout(name).models.len(), block.models.len());
        let drawn = data.town_map(&mut library);
        for (old, new) in data.automap.iter().zip(&drawn) {
            if (1..=25).contains(old) {
                stored += 1;
                agree += usize::from(old == new);
            }
        }
    }
    assert!(agree * 10 > stored * 7, "the town maps agree on {agree} of {stored} building pixels");

    // A copy of a tavern cell, changed: its tavern moved and turned, a well and a lamp added, a tree planted.
    let original = "TVRNAL01.RMB";
    let mut data = library.rmb_data(original).unwrap();
    let tavern =
        data.buildings.iter().position(|building| building.data.building_type == 15).expect("a tavern");
    let before = data.layout("TEST.RMB").buildings[tavern].models.clone();
    let start = data.part_position(RmbPart::Building(tavern)).unwrap();
    data.move_part(RmbPart::Building(tavern), glam::Vec3::new(4.0, 0.0, -2.0));
    data.turn_part(RmbPart::Building(tavern), 90.0, start);
    let well = data.add_model(41713, glam::Vec3::new(50.0, 0.0, 50.0), glam::Vec3::ZERO, None).unwrap();
    data.add_flat(TextureKey::new(210, 0), glam::Vec3::new(52.0, 0.0, 50.0), 0, 0).unwrap();
    data.set_tree(3, Some(5));
    data.automap = data.town_map(&mut library);
    assert!(!data.has_shared_record_offsets());
    assert_eq!(data.layout("TEST.RMB").buildings[tavern].models.len(), before.len());

    let mut project = Project::default();
    let cell_id = project.add_outdoor_cell("My tavern", Some(original.to_string()), data.clone());
    let block_name = project.outdoor_cell(cell_id).unwrap().block_name();
    assert!(block_name.starts_with("DDM") && block_name.ends_with(".RMB") && block_name.len() == 12);

    // It is saved and read back whole.
    let text = project.to_file_text();
    let read = Project::from_file_text(&text).unwrap();
    assert_eq!(read.outdoor_cell(cell_id).unwrap().data, data);

    // Registered, it reads as Daggerfall's cells do.
    register_project_cells(&project, &mut library);
    let block = library.rmb_block(&block_name).unwrap();
    assert_eq!(block.buildings.len(), data.buildings.len());
    assert!(matches!(well, RmbPart::Model(_)));

    // A settlement of it, at a free spot, exports the cell as a block file.
    let locations = library.locations();
    let world = library.world_map().unwrap();
    let home = locations.iter().find(|location| location.name == "Daggerfall").unwrap().map_pixel;
    let free = (-20..=20)
        .flat_map(|dx| (-20..=20).map(move |dy| MapPixel::new(home.x + dx, home.y + dy)))
        .find(|&pixel| world.region_at(pixel).is_some() && world.locations_at(pixel).next().is_none())
        .expect("a free spot nearby");
    let settlement_id = project.add_empty_settlement("Tavernton");
    {
        let settlement = project.settlement_mut(settlement_id).unwrap();
        settlement.cells[0] = SettlementCell { block_name: block_name.clone(), cell: Some(cell_id) };
        settlement.location.map_pixel = Some(free);
    }
    let check = check_settlements(&project, &mut library).remove(0);
    assert!(check.is_ready(), "{:?}", check.problems);
    let mod_files =
        build_mod(&project, &mut library, &ModDetails::default(), "Cells", &[settlement_id], false).unwrap();
    let path = format!("WorldData/{block_name}.json");
    let file = mod_files.files.iter().find(|file| file.path == path).expect("the cell's block file");
    let json: serde_json::Value = serde_json::from_str(&file.contents).unwrap();
    assert_eq!(json["Type"], "Rmb");
    assert_eq!(json["Name"], block_name.as_str());
    let header = &json["RmbBlock"]["FldHeader"];
    assert_eq!(header["GroundData"].as_object().unwrap().len(), 3);
    assert_eq!(header["GroundData"]["GroundTiles"].as_array().unwrap().len(), 256);
    assert_eq!(header["GroundData"]["GroundScenery"][3]["TextureRecord"], 5);
    assert_eq!(header["AutoMapData"].as_array().unwrap().len(), 4096);
    assert_eq!(header["BuildingDataList"].as_array().unwrap().len(), data.buildings.len());
    assert_eq!(header["BuildingDataList"][tavern]["BuildingType"], "Tavern");
    let sub_records = json["RmbBlock"]["SubRecords"].as_array().unwrap();
    assert_eq!(sub_records.len(), data.buildings.len());
    assert_eq!(sub_records[tavern]["XPos"], data.buildings[tavern].x);
    assert_eq!(sub_records[tavern]["YRotation"], data.buildings[tavern].rotation);
    assert_eq!(
        sub_records[tavern]["Interior"]["Header"]["Num3dObjectRecords"],
        data.buildings[tavern].interior.models.len()
    );
    assert_eq!(json["RmbBlock"]["Misc3dObjectRecords"].as_array().unwrap().len(), data.models.len());
    assert_eq!(json["RmbBlock"]["MiscFlatObjectRecords"].as_array().unwrap().len(), data.flats.len());
    // The settlement's file names the cell, and lists its tavern.
    let location_path = format!("WorldData/locationnew-Tavernton-{}.json", world.region_at(free).unwrap());
    let location = mod_files.files.iter().find(|file| file.path == location_path).expect("the location");
    let location: serde_json::Value = serde_json::from_str(&location.contents).unwrap();
    assert_eq!(location["Exterior"]["ExteriorData"]["BlockNames"][0], block_name.as_str());

    // A cell made from nothing is plain ground.
    let empty = RmbData::empty();
    assert!(empty.buildings.is_empty() && empty.scenery.iter().all(|&record| record == -1));

    // Tested on its own, the test carries the cell's block file.
    let plan = playtest::outdoor_cell(&block_name, 231, glam::Vec2::new(50.0, 50.0), &mut library).unwrap();
    assert!(plan.world_data.iter().any(|(name, _)| *name == format!("{block_name}.json")));

    // Deleting the cell empties the squares using it.
    project.stop_using_outdoor_cell(cell_id);
    assert!(project.settlement(settlement_id).unwrap().cells[0].is_empty());
}

#[test]
fn makes_buildings_and_builds_their_insides() {
    use daggerfall_dungeon_maker::arena2::{
        DoorKind, MapPixel, RmbData, RmbPart, TextureKey, PROP_OBJECT_TYPE,
    };
    use daggerfall_dungeon_maker::building_inside::{inside_scene, outside_in_inside_space, InsidePart};
    use daggerfall_dungeon_maker::buildings::{
        arrival_exit, interior_exits, landing_markers, outside_doors, HOUSE_2, INTERIOR_DOOR_MODELS,
    };
    use daggerfall_dungeon_maker::export::build_mod;
    use daggerfall_dungeon_maker::export::settlements::check_settlements;
    use daggerfall_dungeon_maker::outdoor_cell::register_project_cells;
    use daggerfall_dungeon_maker::project::{ModDetails, Project, SettlementCell};
    use glam::Vec3;

    let Some(mut library) = open_library() else { return };

    // A tavern's model with its front door, from one of Daggerfall's cells.
    let original = "TVRNAL01.RMB";
    let daggerfall = library.rmb_data(original).unwrap();
    let tavern = daggerfall.buildings.iter().position(|building| building.data.building_type == 15).unwrap();
    let block = library.rmb_block(original).unwrap();
    let door = outside_doors(&block, tavern, &mut library)
        .into_iter()
        .find(|door| door.kind == DoorKind::Building)
        .expect("a door into the tavern");
    let door_model = block.models[door.model].model_id;

    // Placed loose in a cell of plain ground, with a lamp by it, it is made a building.
    let mut data = RmbData::empty();
    let spot = Vec3::new(40.0, 0.0, 40.0);
    let model = data.add_model(door_model, spot, Vec3::new(0.0, 90.0, 0.0), None).unwrap();
    let lamp = data.add_flat(TextureKey::new(210, 0), spot + Vec3::new(3.0, 0.0, 0.0), 0, 0).unwrap();
    let lamp_before = data.layout("TEST.RMB").flats[0].base_position;
    let building = data.make_building(&[model, lamp]).unwrap();
    assert_eq!(building, RmbPart::Building(0));
    assert!(data.models.is_empty() && data.flats.is_empty());
    assert_eq!(data.buildings[0].data.building_type, HOUSE_2);
    assert!(data.buildings[0].interior.models.is_empty());
    assert!(!data.has_shared_record_offsets());

    // It stands where the model stood, its door still a door into it.
    let block = data.layout("TEST.RMB");
    assert!(!block.buildings[0].has_interior());
    let outside = &block.models[block.buildings[0].models.start];
    assert_eq!(outside.model_id, door_model);
    assert!(outside.position.distance(spot) < 0.05, "{} against {spot}", outside.position);
    assert!(
        (outside.rotation_degrees.y.rem_euclid(360.0) - 90.0).abs() < 0.1,
        "{}",
        outside.rotation_degrees
    );
    assert!(block.flats[0].base_position.distance(lamp_before) < 0.05);
    let doors = outside_doors(&block, 0, &mut library);
    let entrance = doors.iter().find(|door| door.kind == DoorKind::Building).expect("a way in");
    assert_eq!(outside_in_inside_space(&block, 0, &mut library).objects.len(), 1);

    // The tavern's own inside, copied in, fits it: walking in lands by an enter marker, in front of an exit.
    data.set_inside(0, daggerfall.buildings[tavern].interior.clone()).unwrap();
    assert!(!data.has_shared_record_offsets());
    let inside = data.buildings[0].interior.clone();
    let (scene, parts) = inside_scene(&inside, &mut library);
    assert_eq!(scene.objects.len(), parts.len());
    let exits = interior_exits(&scene, &mut library);
    let markers = landing_markers(&inside.to_interior());
    assert!(!exits.is_empty() && !markers.is_empty());
    assert!(arrival_exit(entrance.center(), &markers, &exits).is_some());

    // Things added inside stand where asked, and the inside door is a door.
    let floor = markers[0];
    let chair = inside.models.iter().find(|model| model.object_type == PROP_OBJECT_TYPE).unwrap().model_id;
    let chair_bottom = library.model(chair).unwrap().bounds_min.y;
    let added =
        data.add_inside_model(0, chair, floor + Vec3::new(1.0, 0.0, 0.0), 45.0, chair_bottom).unwrap();
    let door_id = INTERIOR_DOOR_MODELS.start;
    let added_door = data.add_inside_model(0, door_id, floor + Vec3::new(-2.0, 0.0, 0.0), 0.0, 0.0).unwrap();
    let marker = data.add_inside_flat(0, TextureKey::new(199, 8), floor + Vec3::new(0.0, 0.0, 1.0)).unwrap();
    let person = data.add_inside_flat(0, TextureKey::new(182, 0), floor + Vec3::new(0.0, 0.0, -1.0)).unwrap();
    assert!(matches!(added, InsidePart::Model(_)) && matches!(added_door, InsidePart::Door(_)));
    assert!(matches!(marker, InsidePart::Flat(_)) && matches!(person, InsidePart::Person(_)));
    assert!(!data.has_shared_record_offsets());
    let (scene, parts) = inside_scene(&data.buildings[0].interior, &mut library);
    let chair_object = parts.iter().position(|part| *part == added).unwrap();
    assert!(scene.objects[chair_object].position.distance(floor + Vec3::new(1.0, 0.0, 0.0)) < 0.05);
    assert_eq!(landing_markers(&data.buildings[0].interior.to_interior()).len(), markers.len() + 1);

    // In a project, the cell reads back as Daggerfall's do, the building with its inside.
    let mut project = Project::default();
    let cell_id = project.add_outdoor_cell("My house", None, data.clone());
    let block_name = project.outdoor_cell(cell_id).unwrap().block_name();
    let read = Project::from_file_text(&project.to_file_text()).unwrap();
    assert_eq!(read.outdoor_cell(cell_id).unwrap().data, data);
    register_project_cells(&project, &mut library);
    let registered = library.rmb_block(&block_name).unwrap();
    assert!(registered.buildings[0].has_interior());
    assert_eq!(registered.buildings[0].interior.people.len(), inside.people.len() + 1);

    // A settlement of it exports the building with its inside.
    let locations = library.locations();
    let world = library.world_map().unwrap();
    let home = locations.iter().find(|location| location.name == "Daggerfall").unwrap().map_pixel;
    let free = (-20..=20)
        .flat_map(|dx| (-20..=20).map(move |dy| MapPixel::new(home.x + dx, home.y + dy)))
        .find(|&pixel| world.region_at(pixel).is_some() && world.locations_at(pixel).next().is_none())
        .expect("a free spot nearby");
    let settlement_id = project.add_empty_settlement("Houseton");
    {
        let settlement = project.settlement_mut(settlement_id).unwrap();
        settlement.cells[0] = SettlementCell { block_name: block_name.clone(), cell: Some(cell_id) };
        settlement.location.map_pixel = Some(free);
    }
    let check = check_settlements(&project, &mut library).remove(0);
    assert!(check.is_ready(), "{:?}", check.problems);
    let mod_files =
        build_mod(&project, &mut library, &ModDetails::default(), "Houses", &[settlement_id], false).unwrap();
    let path = format!("WorldData/{block_name}.json");
    let file = mod_files.files.iter().find(|file| file.path == path).expect("the cell's block file");
    let json: serde_json::Value = serde_json::from_str(&file.contents).unwrap();
    let interior = &json["RmbBlock"]["SubRecords"][0]["Interior"];
    assert_eq!(interior["Header"]["Num3dObjectRecords"], data.buildings[0].interior.models.len());
    assert_eq!(json["RmbBlock"]["FldHeader"]["BuildingDataList"][0]["BuildingType"], "House2");
}

#[test]
fn snaps_inside_pieces_and_exits_where_daggerfall_puts_them() {
    use daggerfall_dungeon_maker::arena2::DoorKind;
    use daggerfall_dungeon_maker::building_inside::{entrance_face, exit_placement, model_exits};
    use daggerfall_dungeon_maker::buildings::{
        interior_exits, interior_layout, outside_doors, INTERIOR_DOOR_MODELS,
    };
    use daggerfall_dungeon_maker::connectors::{find_snap, DoorSlots};
    use daggerfall_dungeon_maker::scene::SceneObjectKind;
    use glam::Vec3;
    let Some(mut library) = open_library() else { return };

    // Wherever one of Daggerfall's insides has an exit just inside a door into
    // the building, standing the exit's model as `exit_placement` does puts it
    // back where Daggerfall has it.
    let (mut pairs, mut matched, mut missed) = (0, 0, Vec::new());
    let mut door_slots = DoorSlots::default();
    let names = library.rmb_block_names();
    for name in &names {
        let block = library.rmb_block(name).unwrap();
        for record in 0..block.buildings.len() {
            if !block.buildings[record].has_interior() {
                continue;
            }
            let scene = interior_layout(&block, record, &mut library).scene;
            door_slots.learn_doors(&scene, &mut library, |model_id| INTERIOR_DOOR_MODELS.contains(&model_id));
            let exits = interior_exits(&scene, &mut library);
            for door in outside_doors(&block, record, &mut library) {
                if door.kind != DoorKind::Building {
                    continue;
                }
                let Some(exit) = exits.iter().find(|exit| exit.center().distance(door.center()) < 0.5) else {
                    continue;
                };
                let object = &scene.objects[exit.object];
                let SceneObjectKind::Model { model_id, .. } = object.kind else { continue };
                let (Some(entrance), Some(mesh)) =
                    (entrance_face(&block, &door, &mut library), library.model(model_id))
                else {
                    continue;
                };
                let middle = (exit.minimum + exit.maximum) * 0.5;
                let Some(own) = model_exits(&mesh).into_iter().find(|own| own.center.distance(middle) < 1e-3)
                else {
                    continue;
                };
                pairs += 1;
                let (position, yaw) = exit_placement(&own, &entrance);
                let turn = (yaw - object.rotation_degrees.y).rem_euclid(360.0);
                // Daggerfall's exits stand up to 5 cm lower than their doors.
                if position.distance(object.position) < 0.06 && (turn < 0.5 || turn > 359.5) {
                    matched += 1;
                } else if missed.len() < 5 {
                    missed.push(format!(
                        "{name} #{record}: {position:.2} {yaw:.0}° against {:.2}",
                        object.position
                    ));
                }
            }
        }
    }
    println!("{matched} of {pairs} rooms with an exit by a door stand as exit_placement stands them; missed {missed:?}");
    assert!(pairs > 8000);
    // The rest stand a little along the wall from their door, or further in.
    assert!(matched * 100 > pairs * 90, "{matched} of {pairs}");
    println!("doorways learned for {} pieces", door_slots.piece_count());
    assert!(door_slots.piece_count() > 100);

    // An inside door moved a little out of its doorway snaps back into it,
    // and a piece whose opening meets a neighbour's back onto it.
    let (mut doors, mut doors_back, mut pieces, mut pieces_back) = (0, 0, 0, 0);
    let mut cache = std::collections::HashMap::new();
    for name in names.iter().step_by(20) {
        let block = library.rmb_block(name).unwrap();
        for record in 0..block.buildings.len() {
            if !block.buildings[record].has_interior() {
                continue;
            }
            let layout = interior_layout(&block, record, &mut library);
            let scene = &layout.scene;
            let pieces_of = |index: usize| !layout.props.contains(&index);
            // Each piece's openings, where they stand.
            let mut openings = Vec::new();
            for (index, object) in scene.objects.iter().enumerate().filter(|(index, _)| pieces_of(*index)) {
                let SceneObjectKind::Model { model_id, .. } = object.kind else { continue };
                let faces = daggerfall_dungeon_maker::connectors::cached_open_faces(
                    model_id,
                    &mut library,
                    &mut cache,
                );
                openings.extend(
                    faces
                        .iter()
                        .filter(|face| !face.is_plug)
                        .map(|face| (index, face.transformed(object.rotation(), object.position))),
                );
            }
            for (index, object) in scene.objects.iter().enumerate().filter(|(index, _)| pieces_of(*index)) {
                let SceneObjectKind::Model { model_id, .. } = object.kind else { continue };
                let is_door = INTERIOR_DOOR_MODELS.contains(&model_id);
                let meets = openings.iter().filter(|(owner, _)| *owner == index).any(|(_, face)| {
                    openings.iter().any(|(other, neighbour)| {
                        *other != index
                            && face.center.distance(neighbour.center) < 0.1
                            && face.normal.dot(neighbour.normal) < -0.99
                    })
                });
                if !is_door && !meets {
                    continue;
                }
                let mut moved = object.clone();
                moved.position += Vec3::new(0.6, if is_door { 0.0 } else { 0.3 }, -0.4);
                let others = |other: usize| other != index && pieces_of(other);
                let snap = find_snap(&moved, &scene.objects, others, &door_slots, &mut library, &mut cache);
                match is_door {
                    true => {
                        // Where the door's middle goes: hinged either way, and
                        // on either face of the wall (0.15 m thick), it fills the doorway.
                        let middle = library.model(model_id).unwrap().bounds_center();
                        let back = snap.is_some_and(|snap| {
                            let turn = snap.rotation.unwrap_or(moved.rotation());
                            (snap.position + turn * middle)
                                .distance(object.position + object.rotation() * middle)
                                < 0.2
                        });
                        doors += 1;
                        doors_back += usize::from(back);
                    }
                    false => {
                        // Flush against the opening, floors level: a little
                        // along it where the opening is wider than the piece's.
                        let back = snap.is_some_and(|snap| {
                            let moved_by = snap.position - object.position;
                            let normal = snap.face.normal;
                            let along = moved_by - normal * moved_by.dot(normal);
                            moved_by.y.abs() < 0.05
                                && moved_by.dot(normal).abs() < 0.05
                                && along.length() < 0.5
                        });
                        pieces += 1;
                        pieces_back += usize::from(back);
                    }
                }
            }
        }
    }
    println!("snapped back: {doors_back} of {doors} inside doors, {pieces_back} of {pieces} pieces meeting a neighbour");
    assert!(doors_back * 10 > doors * 9, "inside doors snap back into their doorways");
    assert!(pieces_back * 20 > pieces * 19, "pieces snap back onto their neighbours");
}

/// The folder of Daggerfall Unity mods pointed to by `DAGGERFALL_UNITY_MODS`, if set.
fn mods_folder() -> Option<PathBuf> {
    std::env::var_os("DAGGERFALL_UNITY_MODS").map(PathBuf::from).filter(|folder| folder.is_dir())
}

#[test]
fn reads_and_imports_daggerfall_unity_mods() {
    use daggerfall_dungeon_maker::custom_models::CustomModelLibrary;
    use daggerfall_dungeon_maker::dfmod::import::{import, ImportChoice, ImportTargets};
    use daggerfall_dungeon_maker::dfmod::ModArchive;
    use daggerfall_dungeon_maker::imported_images::ImportedImages;
    use daggerfall_dungeon_maker::project::{Project, ProjectEntry};

    let (Some(mut library), Some(mods)) = (open_library(), mods_folder()) else { return };
    let scratch = std::env::temp_dir().join(format!("ddm-mod-import-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);

    for file in std::fs::read_dir(&mods).unwrap().flatten() {
        let path = file.path();
        if path.extension().is_none_or(|extension| extension != "dfmod") {
            continue;
        }
        let archive = match ModArchive::open(&path) {
            Ok(archive) => archive,
            Err(error) => panic!("{}: {error}", path.display()),
        };
        let contents = archive.read();
        println!(
            "{}: '{}' {} dungeon cells, {} outdoor cells, {} buildings, {} locations, {} models, {} images, {} problems {:?}",
            path.file_name().unwrap().to_string_lossy(),
            archive.title,
            contents.dungeon_cells.len(),
            contents.outdoor_cells.len(),
            contents.buildings.len(),
            contents.locations.len(),
            contents.models.len(),
            contents.images.len(),
            contents.problems.len(),
            contents.problems.iter().take(3).collect::<Vec<_>>()
        );
    }

    // A dungeon mod brought in whole.
    let path = mods.join("dungeons of daggerfall.dfmod");
    if !path.is_file() {
        return;
    }
    let archive = ModArchive::open(&path).unwrap();
    let contents = archive.read();
    let (mut models, _) = CustomModelLibrary::open(scratch.join("models"));
    let (mut images, _) = ImportedImages::open(scratch.join("images"));
    let mut project = Project::default();
    let choice = ImportChoice::everything(&contents);
    let report = import(
        &archive,
        &contents,
        &choice,
        &[],
        ImportTargets {
            project: &mut project,
            library: &mut library,
            models: &mut models,
            images: &mut images,
        },
    );
    println!(
        "imported {}; problems {:?}; notes {:?}",
        report.summary(),
        report.problems,
        &report.notes[..report.notes.len().min(5)]
    );
    // This mod has two empty block files and a model without a mesh.
    assert!(
        report.problems.iter().all(|problem| problem.contains("is empty") || problem.contains("has no mesh")),
        "{:?}",
        report.problems
    );
    assert_eq!(report.dungeon_cells, contents.dungeon_cells.len() - 1);
    assert_eq!(report.models.len(), contents.models.len() - 1);
    assert!(report.dungeons > 0);
    // The dungeons are built with the cells brought in, which use the models brought in.
    let imported_models: Vec<u32> = report.models.iter().map(|model| model.id).collect();
    let dungeon = project
        .dungeons()
        .into_iter()
        .find(|dungeon| dungeon.rooms.iter().any(|room| room.room.is_some()))
        .expect("a dungeon of the mod's cells");
    let room = project.room(dungeon.rooms.iter().find_map(|room| room.room).unwrap()).unwrap();
    println!("{} uses {} with {} objects", dungeon.name, room.name, room.objects.len());
    assert!(project
        .find(report.folder.unwrap())
        .is_some_and(|entry| matches!(entry, ProjectEntry::Folder(_))));
    let uses_imported = project.dungeons().iter().flat_map(|dungeon| &dungeon.rooms).filter_map(|placement| project.room(placement.room?)).any(|room| {
        room.objects.iter().any(|object| matches!(object.kind, daggerfall_dungeon_maker::scene::SceneObjectKind::Model { model_id, .. } if imported_models.contains(&model_id)))
    });
    assert!(uses_imported, "the mod's cells use its models");
    // The project, with all that, saves and reads back.
    let text = project.to_file_text();
    assert!(Project::from_file_text(&text).is_ok());
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn brings_in_the_models_a_mod_uses_only_from_mods_imported_before() {
    use daggerfall_dungeon_maker::custom_models::CustomModelLibrary;
    use daggerfall_dungeon_maker::dfmod::borrowed::{find_models, imported_mods};
    use daggerfall_dungeon_maker::dfmod::import::{import, ImportChoice, ImportTargets, ModNeeds};
    use daggerfall_dungeon_maker::dfmod::ModArchive;
    use daggerfall_dungeon_maker::imported_images::ImportedImages;
    use daggerfall_dungeon_maker::project::Project;

    let (Some(mut library), Some(mods)) = (open_library(), mods_folder()) else { return };
    let path = mods.join("dungeons of daggerfall.dfmod");
    let pack_path = mods.join("rmb resource pack.dfmod");
    if !path.is_file() || !pack_path.is_file() {
        return;
    }
    let scratch = std::env::temp_dir().join(format!("ddm-mod-import-3-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    let archive = ModArchive::open(&path).unwrap();
    let contents = archive.read();
    let needs = ModNeeds::of(&archive, &contents);
    // Its ruins stand on hills of RMB Resource Pack, which it does not carry.
    let elsewhere = needs.models_from_elsewhere(&contents, |id| library.has_daggerfall_model(id));
    assert!(elsewhere.contains(&52339) && !elsewhere.contains(&864034), "{elsewhere:?}");
    let (mut models, _) = CustomModelLibrary::open(scratch.join("models"));
    let (mut images, _) = ImportedImages::open(scratch.join("images"));
    // Its Dwemer ruin alone.
    let mut dwemer = ImportChoice::everything(&contents);
    dwemer.models.fill(false);
    dwemer.images.fill(false);
    dwemer.dungeon_cells.fill(false);
    dwemer.locations.fill(false);
    for (cell, flag) in contents.outdoor_cells.iter().zip(dwemer.outdoor_cells.iter_mut()) {
        *flag = cell.name == "DWEMER00.RMB";
    }

    // RMB Resource Pack not imported: the hills are only said to be in it, and stay out.
    let found = find_models(&mods, &path, &imported_mods(models.models()), &elsewhere);
    println!(
        "found {:?}; not imported {:?}; missing {:?}",
        found.found.iter().map(|model| model.id).collect::<Vec<_>>(),
        found.not_imported.iter().map(|model| model.id).collect::<Vec<_>>(),
        found.missing
    );
    assert!(found.found.is_empty(), "{:?}", found.found);
    let hill = found.not_imported.iter().find(|model| model.id == 52339).expect("the hill is found");
    assert_eq!(hill.mod_title, "RMB Resource Pack");
    assert!(found.not_imported.iter().all(|model| model.mod_path != path));
    let mut project = Project::default();
    let choice = dwemer.clone().with_needs(&contents, &needs, &found.found);
    let targets = ImportTargets {
        project: &mut project,
        library: &mut library,
        models: &mut models,
        images: &mut images,
    };
    let report = import(&archive, &contents, &choice, &found.found, targets);
    println!("{}; {:?}", report.summary(), report.problems);
    assert!(report.problems.is_empty(), "{:?}", report.problems);
    assert_eq!(report.borrowed_models, 0);
    assert!(report
        .models
        .iter()
        .all(|model| model.from_mod_import && !model.name.contains("RMB Resource Pack")));
    let cell = project.outdoor_cells().into_iter().find(|cell| cell.name == "DWEMER00").expect("the cell");
    assert!(cell.data.model_ids().contains(&52339), "the hill stays out");

    // The hill imported from RMB Resource Pack, the mod counts as imported.
    let pack = ModArchive::open(&pack_path).unwrap();
    let pack_contents = pack.read();
    let mut hill_only = ImportChoice::everything(&pack_contents);
    for flags in [
        &mut hill_only.dungeon_cells,
        &mut hill_only.outdoor_cells,
        &mut hill_only.buildings,
        &mut hill_only.locations,
        &mut hill_only.images,
    ] {
        flags.fill(false);
    }
    for (model, flag) in pack_contents.models.iter().zip(hill_only.models.iter_mut()) {
        *flag = model.id == 52339;
    }
    let mut project = Project::default();
    let targets = ImportTargets {
        project: &mut project,
        library: &mut library,
        models: &mut models,
        images: &mut images,
    };
    let report = import(&pack, &pack_contents, &hill_only, &[], targets);
    assert!(report.problems.is_empty(), "{:?}", report.problems);
    let [imported_hill] = report.models.as_slice() else { panic!("{}", report.summary()) };
    assert!(imported_hill.from_mod_import);
    let imported_hill = imported_hill.id;
    assert!(imported_mods(models.models()).contains(&pack.path));

    // Now the ruin's other hills come from it too, and the hill imported is used again.
    let found = find_models(&mods, &path, &imported_mods(models.models()), &elsewhere);
    let hill = found.found.iter().find(|model| model.id == 52339).expect("the hill is found");
    assert_eq!(hill.mod_title, "RMB Resource Pack");
    assert!(found.not_imported.iter().all(|model| model.mod_title != "RMB Resource Pack"));
    let mut project = Project::default();
    let choice = dwemer.with_needs(&contents, &needs, &found.found);
    let targets = ImportTargets {
        project: &mut project,
        library: &mut library,
        models: &mut models,
        images: &mut images,
    };
    let report = import(&archive, &contents, &choice, &found.found, targets);
    println!("{}; {:?}", report.summary(), report.problems);
    assert!(report.problems.is_empty(), "{:?}", report.problems);
    assert_eq!(report.borrowed_models, 4, "{}", report.summary());
    let made: Vec<_> =
        report.models.iter().filter(|model| model.name.ends_with("(RMB Resource Pack)")).collect();
    assert_eq!(made.len(), 3, "the hill imported before is used again");
    assert!(made.iter().all(|model| !model.from_mod_import), "brought in for another mod's cells");
    let cell = project.outdoor_cells().into_iter().find(|cell| cell.name == "DWEMER00").expect("the cell");
    let used = cell.data.model_ids();
    assert!(used.contains(&imported_hill) && !used.contains(&52339), "the cell uses the imported hill");
    let bounds = &models.get(imported_hill).unwrap().mesh;
    assert!(bounds.bounds_max.y - bounds.bounds_min.y > 40.0, "a hill over 40 m high");
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn imports_replaced_buildings_and_this_editors_own_mods() {
    use daggerfall_dungeon_maker::custom_models::CustomModelLibrary;
    use daggerfall_dungeon_maker::dfmod::import::{import, ImportChoice, ImportTargets};
    use daggerfall_dungeon_maker::dfmod::ModArchive;
    use daggerfall_dungeon_maker::imported_images::ImportedImages;
    use daggerfall_dungeon_maker::project::Project;

    let (Some(mut library), Some(mods)) = (open_library(), mods_folder()) else { return };
    let scratch = std::env::temp_dir().join(format!("ddm-mod-import-2-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    let (mut models, _) = CustomModelLibrary::open(scratch.join("models"));
    let (mut images, _) = ImportedImages::open(scratch.join("images"));

    // Replaced buildings come in as copies of Daggerfall's blocks with those buildings replaced.
    let path = mods.join("taverns redone.dfmod");
    if path.is_file() {
        let archive = ModArchive::open(&path).unwrap();
        let contents = archive.read();
        let mut project = Project::default();
        let report = import(
            &archive,
            &contents,
            &ImportChoice::everything(&contents),
            &[],
            ImportTargets {
                project: &mut project,
                library: &mut library,
                models: &mut models,
                images: &mut images,
            },
        );
        assert!(report.problems.is_empty(), "{:?}", report.problems);
        let blocks: std::collections::BTreeSet<&str> =
            contents.buildings.iter().map(|building| building.block.as_str()).collect();
        assert_eq!(report.outdoor_cells, blocks.len());
        // One of them differs from Daggerfall's block where the building was replaced.
        let building = &contents.buildings[0];
        let original = library.rmb_data(&building.block).unwrap();
        let cell = project
            .outdoor_cells()
            .into_iter()
            .find(|cell| cell.based_on.as_deref() == Some(building.block.as_str()))
            .unwrap();
        assert_eq!(cell.data.buildings.len(), original.buildings.len());
        assert_ne!(cell.data.buildings[building.record], original.buildings[building.record]);
        println!("{}: {}", archive.title, report.summary());
    }

    // This editor's own export reads back: its cell, its dungeon where it was placed, its model.
    let path = mods.join("test.dfmod");
    if path.is_file() {
        let archive = ModArchive::open(&path).unwrap();
        let contents = archive.read();
        let mut project = Project::default();
        let report = import(
            &archive,
            &contents,
            &ImportChoice::everything(&contents),
            &[],
            ImportTargets {
                project: &mut project,
                library: &mut library,
                models: &mut models,
                images: &mut images,
            },
        );
        println!("{}: {}; {:?}", archive.title, report.summary(), report.problems);
        assert!(report.problems.is_empty(), "{:?}", report.problems);
        assert_eq!((report.dungeon_cells, report.dungeons, report.models.len()), (1, 1, 1));
        let dungeon = &project.dungeons()[0];
        assert!(dungeon.rooms.iter().any(|placement| placement.room.is_some()));
        assert!(dungeon.location.map_pixel.is_some());
        assert!(!report.models[0].mesh.submeshes.is_empty());
    }
    let _ = std::fs::remove_dir_all(&scratch);
}
