//! Those that import need Daggerfall's data, as `tests/real_data.rs` does:
//! set `DAGGERFALL_ARENA2` to an `ARENA2` folder to run them; they pass
//! without checking anything otherwise.

use std::io::{Read, Write};

use glam::IVec3;
use serde_json::{json, Value};

use super::*;
use crate::arena2::{RmbFlatRecord, RmbModelRecord, RmbObjects};
use crate::custom_models::FIRST_CUSTOM_MODEL_ID;
use crate::project::{CellCategory, DungeonLocation, ProjectDungeonRoom, ProjectRoom, SettlementCell};
use crate::scene::{FlatData, ModelData};

/// The folder names that stand for the sender's computer.
const PRIVATE: &str = "C:/Users/someone-private";

/// A folder for a test's files, deleted after it.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("ddm-files-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A project, and the user's models and images, kept in a folder of its own.
struct User {
    folder: Folder,
    project: Project,
    models: CustomModelLibrary,
    images: ImportedImages,
}

impl User {
    fn new(name: &str) -> Self {
        let folder = Folder::new(name);
        let (models, _) = CustomModelLibrary::open(folder.0.join("models"));
        let (images, _) = ImportedImages::open(folder.0.join("images"));
        Self { folder, project: Project::default(), models, images }
    }

    fn listing(&self) -> Listing {
        Listing::of_project(&self.project, &self.models, &|_| None, None)
    }

    fn sources(&self) -> ExportSources<'_> {
        ExportSources { project: &self.project, models: &self.models, images: Some(&self.images) }
    }

    fn add_model(&mut self, name: &str, side: f32) -> u32 {
        let geometry = SubmeshFile {
            material: "stone".to_string(),
            positions: vec![0.0, 0.0, 0.0, side, 0.0, 0.0, 0.1, side, 0.3],
            normals: [0.0, 0.0, -1.0].repeat(3),
            uvs: vec![0.0, 0.0, 1.0, 0.0, 0.25, 1.0],
            indices: vec![0, 1, 2],
            ..SubmeshFile::default()
        };
        let source = format!("{PRIVATE}/{name}.obj");
        self.models.add_model(name, &source, false, vec![geometry], vec![image(side as u8)]).unwrap().id
    }

    /// Exports everything flagged by `choose` to `name`, and returns the file.
    fn export(&self, name: &str, choose: impl Fn(&ListedItem) -> bool) -> PathBuf {
        let listing = self.listing();
        let chosen: Vec<bool> = listing.items.iter().map(choose).collect();
        let path = self.folder.0.join(name);
        export(&self.sources(), &listing, &chosen, &path).unwrap();
        path
    }

    /// Imports everything in the file at `path`.
    fn import(&mut self, path: &Path, library: &mut Arena2Library) -> ImportReport {
        let files = ProjectFiles::read(path).unwrap();
        let listing = files.listing();
        let chosen = vec![true; listing.items.len()];
        let targets = ImportTargets {
            project: &mut self.project,
            library,
            models: &mut self.models,
            images: &mut self.images,
        };
        files.import(&listing, &chosen, targets)
    }
}

fn image(shade: u8) -> RgbaImage {
    RgbaImage { width: 2, height: 2, pixels: [shade, 10, 200, 255].repeat(4) }
}

fn object(id: u32, name: &str, kind: SceneObjectKind) -> SceneObject {
    SceneObject {
        id,
        name: name.to_string(),
        group_index: 0,
        kind,
        position: Vec3::new(1.5, -2.0, 3.0),
        rotation_degrees: Vec3::new(0.0, 90.0, 0.0),
        visible: true,
        next: (id == 1).then_some(2),
        scale: None,
        prefab: None,
        folder: None,
    }
}

fn model_record(model_id: u32) -> RmbModelRecord {
    RmbModelRecord {
        model_id,
        object_type: 3,
        position: IVec3::new(10, -20, 30),
        rotation: IVec3::new(0, 512, 0),
        scale: None,
    }
}

fn building(outside: u32, inside: Option<u32>) -> RmbBuildingRecord {
    let person = RmbFlatRecord {
        record_offset: 40,
        position: IVec3::ZERO,
        texture: TextureKey::new(182, 3),
        faction_id: 5,
        flags: 32,
    };
    RmbBuildingRecord {
        exterior: RmbObjects { models: vec![model_record(outside)], ..RmbObjects::default() },
        interior: inside.map_or_else(RmbObjects::default, |inside| RmbObjects {
            models: vec![model_record(inside)],
            people: vec![person],
            ..RmbObjects::default()
        }),
        ..RmbBuildingRecord::default()
    }
}

/// A user with one of everything, some of it using other things of it.
fn sender(name: &str) -> User {
    let mut user = User::new(name);
    let pillar = user.add_model("Pillar", 1.0);
    let table = user.add_model("Table", 2.0);
    user.add_model("Unused", 3.0);
    for archive in [1517, 1600] {
        let imported =
            ImportedImage { image: image(9), scale: Vec2::splat(1.5), source: "A mod".to_string() };
        user.images.add(TextureKey::new(archive, 0), imported).unwrap();
    }

    let hall = user.project.new_id();
    let objects = vec![
        object(1, "Pillar", SceneObjectKind::Model { model_id: pillar, data: ModelData::default() }),
        object(
            2,
            "Statue",
            SceneObjectKind::Flat { texture: TextureKey::new(1517, 0), data: FlatData::default() },
        ),
        object(3, "Wall", SceneObjectKind::Model { model_id: 55000, data: ModelData::default() }),
    ];
    user.project.add(
        ProjectEntry::Room(ProjectRoom {
            id: hall,
            name: "Hall".to_string(),
            based_on: Some("N0000004.RDB".to_string()),
            category: CellCategory::Interior,
            objects,
        }),
        None,
    );
    user.project.add_empty_room("Spare");
    let keep = user.project.add_empty_dungeon("The Keep");
    let placed = |block: &str, grid_x, room| ProjectDungeonRoom {
        block_name: block.to_string(),
        grid_x,
        grid_z: 0,
        is_starting_block: grid_x == 0,
        room,
    };
    let dungeon = user.project.dungeon_mut(keep).unwrap();
    dungeon.region_name = "Daggerfall".to_string();
    dungeon.rooms = vec![
        placed("N0000004.RDB", 0, Some(hall)),
        placed("N0000004.RDB", 1, Some(hall)),
        placed("B0000001.RDB", 2, None),
    ];
    dungeon.location = DungeonLocation {
        map_pixel: Some(MapPixel::new(200, 210)),
        custom_music: true,
        custom_music_file: format!("{PRIVATE}/song.ogg"),
        skybox: true,
        skybox_file: format!("{PRIVATE}/sky.png"),
        ..DungeonLocation::default()
    };

    // (101 is one of Daggerfall's models.)
    let mut data = RmbData::empty();
    data.add_building(building(100, None)).unwrap();
    data.add_building(building(101, Some(table))).unwrap();
    data.models.push(model_record(55000));
    let tree = TextureKey::new(504, 3);
    let place = IVec3::new(900, 0, 900);
    data.flats.push(RmbFlatRecord {
        record_offset: 7000,
        position: place,
        texture: tree,
        faction_id: 0,
        flags: 0,
    });
    let square = user.project.add_outdoor_cell("Square", Some("TVRNAS00.RMB".to_string()), data);
    let town = user.project.add_empty_settlement("Newtown");
    let settlement = user.project.settlement_mut(town).unwrap();
    settlement.resize(2, 1);
    settlement.cells = vec![
        SettlementCell { block_name: outdoor_block_name(square), cell: Some(square) },
        SettlementCell::daggerfall("TVRNAS00.RMB"),
    ];
    settlement.location.map_pixel = Some(MapPixel::new(300, 310));
    settlement.land.set(3, 4, 2.5);
    user
}

/// The lines of text the file at `path` unpacks to.
fn lines(path: &Path) -> Vec<String> {
    let mut text = String::new();
    let bytes = std::fs::read(path).unwrap();
    flate2::read::GzDecoder::new(bytes.as_slice()).read_to_string(&mut text).unwrap();
    text.lines().map(str::to_string).collect()
}

/// Reads a file of `lines`, packed as an export packs them.
fn read_lines(lines: &[String]) -> Result<ProjectFiles, String> {
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    for line in lines {
        encoder.write_all(line.as_bytes()).unwrap();
        encoder.write_all(b"\n").unwrap();
    }
    ProjectFiles::unpack(Path::new("Made by hand.ddm"), &encoder.finish().unwrap())
}

fn names(listing: &Listing, chosen: &[bool]) -> Vec<String> {
    listing.chosen(chosen).map(|item| item.name.clone()).collect()
}

/// Daggerfall's data, if `DAGGERFALL_ARENA2` says where it is.
fn library() -> Option<Arena2Library> {
    let folder = PathBuf::from(std::env::var_os("DAGGERFALL_ARENA2")?);
    Some(Arena2Library::open(&folder).expect("ARENA2 folder should load"))
}

#[test]
fn what_is_chosen_brings_what_it_needs() {
    let user = sender("needs");
    let listing = user.listing();
    let everything = vec![true; listing.items.len()];
    let all =
        ["The Keep", "Hall", "Spare", "Newtown", "Square", "Square, building 2", "Pillar", "Table", "Unused"];
    assert_eq!(names(&listing, &everything), all);
    let needs = |name: &str| {
        let chosen: Vec<bool> = listing.items.iter().map(|item| item.name == name).collect();
        listing.with_needs(&chosen)
    };
    assert_eq!(names(&listing, &needs("The Keep")), ["The Keep", "Hall", "Pillar"]);
    assert_eq!(names(&listing, &needs("Newtown")), ["Newtown", "Square", "Table"]);
    assert_eq!(names(&listing, &needs("Square, building 2")), ["Square, building 2", "Table"]);
    assert_eq!(names(&listing, &needs("Spare")), ["Spare"]);
    assert_eq!(listing.summary(&needs("The Keep")), "1 dungeon, 1 dungeon cell, 1 custom model");
    // Only the images its flats show.
    let shown = listing.images_used(&needs("The Keep"), &user.images);
    assert_eq!(shown.iter().map(|(key, _)| key.archive).collect::<Vec<_>>(), [1517]);
    assert!(listing.images_used(&needs("Newtown"), &user.images).is_empty());

    // A model that was deleted is told of.
    let mut user = user;
    user.models.delete(FIRST_CUSTOM_MODEL_ID).unwrap();
    let listing = user.listing();
    assert_eq!(listing.with_missing_models(&vec![true; listing.items.len()]), [("Hall", 1)]);
}

#[test]
fn files_read_back_as_exported() {
    let user = sender("round-trip");
    let path = user.export("All of it.ddm", |_| true);
    assert!(is_packed(&path));
    assert!(!user.folder.0.join("All of it.ddm.part").exists());

    let files = ProjectFiles::read(&path).unwrap();
    assert_eq!(files.title(), "All of it");
    let (listing, original) = (files.listing(), user.listing());
    let everything = vec![true; original.items.len()];
    assert_eq!(names(&listing, &everything), names(&original, &everything));
    assert_eq!(files.image_count(), 1);
    for room in user.project.rooms() {
        assert_eq!(files.contents.room(room.id), Some(room));
    }
    for cell in user.project.outdoor_cells() {
        assert_eq!(files.contents.outdoor_cell(cell.id), Some(cell));
    }
    let town = files.contents.settlements()[0];
    assert_eq!(ProjectSettlement { id: user.project.settlements()[0].id, ..town.clone() }, {
        user.project.settlements()[0].clone()
    });
    for (item, model) in files.models.iter().zip(user.models.models()) {
        assert_eq!((item.id, &item.name), (model.id, &model.name));
        assert_eq!(same_model(item, &[model.textures[0].1.clone()], &user.models), Some(model.id));
    }

    // Nothing of the sender's computer is in it.
    let text = lines(&path).join("\n");
    let folder = serde_json::to_string(&user.folder.0.display().to_string()).unwrap();
    for private in ["someone", "song.ogg", "sky.png", folder.trim_matches('"')] {
        assert!(!text.contains(private), "it holds {private}");
    }

    // A part of it, without images.
    let listing = user.listing();
    let chosen: Vec<bool> = listing.items.iter().map(|item| item.name == "Hall").collect();
    let path = user.folder.0.join("hall.ddm");
    let sources = ExportSources { images: None, ..user.sources() };
    let written = export(&sources, &listing, &chosen, &path).unwrap();
    assert!(written.starts_with("1 dungeon cell, 1 custom model to "), "{written}");
    assert_eq!(ProjectFiles::read(&path).unwrap().image_count(), 0);
}

#[test]
fn an_export_never_takes_the_place_of_a_saved_project() {
    let user = sender("overwrite");
    let saved = user.folder.0.join("project.ddm");
    user.project.save(&saved).unwrap();
    let before = std::fs::read(&saved).unwrap();
    let listing = user.listing();
    let chosen = vec![true; listing.items.len()];
    let error = export(&user.sources(), &listing, &chosen, &saved).unwrap_err();
    assert!(error.contains("saved project"), "{error}");
    assert_eq!(std::fs::read(&saved).unwrap(), before);
    assert!(!is_packed(&saved));
    // It says what to do with one chosen to import.
    let error = ProjectFiles::read(&saved).err().unwrap();
    assert!(error.contains("Open project"), "{error}");
    // Nor can exported files be opened as a project.
    let path = user.export("files.ddm", |_| true);
    assert!(Project::load(&path).is_err());

    // An earlier export is replaced; one that fails leaves it as it was, and nothing else.
    let small = user.export("files.ddm", |item| item.name == "Spare");
    let whole = std::fs::read(&small).unwrap();
    assert_eq!(ProjectFiles::read(&small).unwrap().listing().items.len(), 1);
    let mut broken = sender("overwrite-broken");
    let hall = broken.project.rooms()[0].id;
    broken.project.room_mut(hall).unwrap().objects[0].position.x = f32::NAN;
    let error = export(&broken.sources(), &broken.listing(), &chosen, &small).unwrap_err();
    assert!(error.contains("Could not export"), "{error}");
    assert_eq!(std::fs::read(&small).unwrap(), whole);
    assert!(!user.folder.0.join("files.ddm.part").exists());
}

/// Puts `value` in the place of what `pointer` finds in the line of the kind `kind` that has it.
fn changed(lines: &[String], kind: &str, pointer: &str, value: Value) -> Vec<String> {
    let mut lines = lines.to_vec();
    let line = lines
        .iter_mut()
        .find(|line| serde_json::from_str::<Value>(line).unwrap()[kind].pointer(pointer).is_some())
        .unwrap_or_else(|| panic!("no {kind} has {pointer}"));
    let mut read: Value = serde_json::from_str(line).unwrap();
    *read[kind].pointer_mut(pointer).unwrap() = value;
    *line = read.to_string();
    lines
}

#[test]
fn files_made_to_do_harm_are_refused() {
    let user = sender("hostile");
    let lines = lines(&user.export("files.ddm", |_| true));
    assert!(read_lines(&lines).is_ok());
    let refused = |lines: &[String]| read_lines(lines).err().expect("it was accepted");

    // Not such a file, or a newer one, or not whole.
    assert!(refused(&[]).contains("empty"));
    assert!(refused(&lines[1..]).contains("does not hold exported"));
    let newer = lines[0].replace("\"version\":1", "\"version\":2");
    assert!(refused(&[newer]).contains("newer version"));
    for (index, line) in lines.iter().enumerate().skip(1) {
        // Each item twice.
        let mut twice = lines.clone();
        twice.push(line.clone());
        let is_numbered = !line.contains("\"type\":\"dungeon\"")
            && !line.contains("\"type\":\"settlement\"")
            && !line.starts_with("{\"inside\"");
        assert_eq!(read_lines(&twice).is_err(), is_numbered, "{}", &line[..60]);
        // Each left out: those that use it are refused, or (for a model or image) say so when imported.
        let mut without = lines.clone();
        without.remove(index);
        let is_used = line.contains("\"name\":\"Hall\"") || line.contains("\"name\":\"Square\"");
        assert_eq!(read_lines(&without).is_err(), is_used, "{}", &line[..60]);
    }
    for other in [
        "{\"script\":\"using System;\"}",
        "{\"item\":{\"type\":\"folder\",\"name\":\"x\",\"entries\":[]}}",
        "{\"item\":{\"type\":\"program\"}}",
        "[]",
        "",
        "\u{0}",
    ] {
        let mut with = lines.clone();
        with.push(other.to_string());
        refused(&with);
    }
    let deep = format!("{{\"item\":{}", "[".repeat(100_000));
    refused(&[lines[0].clone(), deep]);

    let image = || json!("iVBORw0KGgo=");
    for (kind, pointer, value, says) in [
        ("item", "/objects/0/position/0", json!(1e30), "nowhere near"),
        ("item", "/objects/0/position/0", json!(1e300), ""),
        ("item", "/objects/0/rotation/1", json!(1e20), "turn or scale"),
        ("item", "/objects/0/id", json!(u32::MAX), "number"),
        ("item", "/objects/0/kind/model_id", json!(u32::MAX), "not a model"),
        ("item", "/rooms/0/grid_x", json!(i32::MAX), "far outside"),
        ("item", "/rooms/2/block", json!("../../evil.RDB"), "not a cell's name"),
        ("item", "/rooms/0/room", json!(999), "does not hold a cell"),
        ("item", "/location/map_pixel", json!([-5, 100_000]), "off the world map"),
        ("item", "/cells/1/block", json!("..\\x.RMB"), "not a cell's name"),
        // It could show whichever cell of the user's has that name.
        ("item", "/cells/1/block", json!("DDM00001.RMB"), "not a cell's name"),
        ("item", "/cells/0/cell", json!(999), "does not hold a cell"),
        ("item", "/width", json!(u64::MAX), "cannot be"),
        ("item", "/land/west", json!(i32::MAX), "far outside"),
        ("item", "/land/south", json!(5000), "far outside"),
        ("item", "/cell/models", json!(["1 0 0,0,2147483647 0,0,0"]), "models"),
        ("item", "/cell/flats", json!(["4294967295 200.1 0,0,0 0 0"]), "flats"),
        ("item", "/cell/trees/0", json!("99999999 ".repeat(16)), "trees"),
        ("item", "/cell/buildings/0/at", json!("0 2147483647 0"), "nowhere near"),
        ("item", "/cell/town_map/0", json!("é".repeat(64)), "town map"),
        ("inside", "/cell/buildings", json!([]), "not one building"),
        ("inside", "/id", json!(u64::MAX), "too large"),
        ("model", "/id", json!(55000), "not a custom model's"),
        ("model", "/id", json!(FIRST_CUSTOM_MODEL_ID + 60_000), "not a custom model's"),
        ("model", "/parts", json!([]), "no parts"),
        ("model", "/parts/0/geometry/indices/0", json!(3), "a vertex it does not have"),
        ("model", "/parts/0/geometry/indices", json!([0, 1]), "a vertex it does not have"),
        ("model", "/parts/0/geometry/indices", json!([]), "no triangles"),
        ("model", "/parts/0/geometry/positions", json!([0.0, 1.0]), "incomplete"),
        ("model", "/parts/0/geometry/normals/0", json!(1e38), "cannot be used"),
        ("model", "/parts/0/image", image(), "image cannot be read"),
        ("model", "/parts/0/image", json!("not base 64!"), "cannot be read"),
        // One of Daggerfall's, and one of the user's own models'.
        ("image", "/archive", json!(210), "not a mod's"),
        ("image", "/archive", json!(0xF000), "not a mod's"),
        ("image", "/scale/0", json!(-1.0), "scale"),
        ("image", "/png", image(), "image cannot be read"),
    ] {
        let changed = changed(&lines, kind, pointer, value.clone());
        let Err(error) = read_lines(&changed) else { panic!("{kind} {pointer} {value} was accepted") };
        assert!(error.contains(says), "{kind} {pointer} {value}: {error}");
    }
}

#[test]
fn a_settlement_comes_in_no_larger_than_one_can_be() {
    let user = sender("wide");
    let lines = lines(&user.export("files.ddm", |_| true));
    let files = read_lines(&changed(&lines, "item", "/width", json!(900))).unwrap();
    let town = files.contents.settlements()[0];
    assert_eq!((town.width, town.height, town.cells.len()), (8, 1, 8));
}

#[test]
fn paths_and_odd_names_in_a_file_are_not_used() {
    let user = sender("names");
    let lines = lines(&user.export("files.ddm", |_| true));
    let name = "\u{202E}Ha\u{0}ll\n\r\t \u{200B}";
    let mut lines = changed(&lines, "item", "/rooms/0/block", json!("../../x"));
    lines = changed(&lines, "model", "/name", json!("../../../evil\u{7}"));
    lines = changed(&lines, "model", "/parts/0/geometry/texture", json!("../../../evil.png"));
    let mut dungeon: Value = serde_json::from_str(&lines[1]).unwrap();
    dungeon["item"]["name"] = json!(name);
    dungeon["item"]["region"] = json!("Nowhere");
    dungeon["item"]["location"]["custom_music_file"] = json!("\\\\evil.example\\share\\song.ogg");
    dungeon["item"]["location"]["skybox_file"] = json!("\\\\evil.example\\share\\sky.png");
    lines[1] = dungeon.to_string();
    let mut room: Value = serde_json::from_str(&lines[2]).unwrap();
    room["item"]["name"] = json!("x".repeat(100_000));
    room["item"]["based_on"] = json!("..\\..\\x.RDB");
    lines[2] = room.to_string();

    let files = read_lines(&lines).unwrap();
    let dungeon = files.contents.dungeons()[0];
    assert_eq!((dungeon.name.as_str(), dungeon.region_name.as_str()), ("Hall", ""));
    assert_eq!(
        (dungeon.location.custom_music_file.as_str(), dungeon.location.skybox_file.as_str()),
        ("", "")
    );
    let room = files.contents.rooms()[0];
    assert_eq!((room.name.chars().count(), &room.based_on), (120, &None));
    assert_eq!(files.models[0].name, "../../../evil");

    // The model's files are named by the receiver, in their own folder.
    let mut receiver = User::new("names-receiver");
    let model = &files.models[0];
    let parts = model.parts.iter().map(|part| part.geometry.clone()).collect();
    let made = receiver.models.add_model(&model.name, "", false, parts, vec![image(1)]).unwrap();
    for file in &made.files {
        assert_eq!(file.parent(), Some(receiver.folder.0.join("models").as_path()));
        assert!(file.file_name().unwrap().to_string_lossy().starts_with(&made.id.to_string()));
    }
}

/// Every place in `value` that is not a list or an object, by pointer.
fn leaves(value: &Value, pointer: &str, found: &mut Vec<String>) {
    match value {
        Value::Object(fields) => {
            for (key, value) in fields {
                leaves(value, &format!("{pointer}/{key}"), found);
            }
        }
        Value::Array(values) => {
            for (index, value) in values.iter().enumerate() {
                leaves(value, &format!("{pointer}/{index}"), found);
            }
        }
        _ => found.push(pointer.to_string()),
    }
    found.push(pointer.to_string());
}

/// Whatever is put in the place of anything in a file, it is refused, or can
/// be listed and imported: nothing stops the program.
#[test]
fn no_value_anywhere_in_a_file_stops_the_program() {
    let user = sender("any-value");
    let lines = lines(&user.export("files.ddm", |_| true));
    let values = [
        json!(null),
        json!(-1),
        json!(0),
        json!(i32::MAX),
        json!(i32::MIN),
        json!(u64::MAX),
        json!(1e38),
        json!(""),
        json!("é"),
        json!("9999999999 -1.5 é"),
        json!([]),
        json!({}),
    ];
    let mut library = library();
    let mut receiver = User::new("any-value-receiver");
    let (mut read, mut accepted) = (0, 0);
    for (index, line) in lines.iter().enumerate().skip(1) {
        let whole: Value = serde_json::from_str(line).unwrap();
        let mut places = Vec::new();
        leaves(&whole, "", &mut places);
        // (Every eighth of the town map's many rows will do.)
        places.retain(|place| {
            let row = place.split("/town_map/").nth(1).and_then(|row| row.parse::<usize>().ok());
            row.is_none_or(|row| row % 8 == 0)
        });
        for place in places {
            for value in &values {
                let mut changed = whole.clone();
                *changed.pointer_mut(&place).unwrap() = value.clone();
                let mut lines = lines.clone();
                lines[index] = changed.to_string();
                read += 1;
                let Ok(files) = read_lines(&lines) else { continue };
                accepted += 1;
                let listing = files.listing();
                if let Some(library) = library.as_mut().filter(|_| accepted % 5 == 0) {
                    let targets = ImportTargets {
                        project: &mut receiver.project,
                        library,
                        models: &mut receiver.models,
                        images: &mut receiver.images,
                    };
                    files.import(&listing, &vec![true; listing.items.len()], targets);
                    crate::outdoor_cell::register_project_cells(&receiver.project, library);
                    receiver.project = Project::default();
                }
            }
        }
    }
    assert!(read > 2000 && accepted > 100, "only {read} read and {accepted} accepted");
}

#[test]
fn an_import_gets_numbers_of_its_own() {
    let Some(mut library) = library() else { return };
    let user = sender("import-sender");
    let path = user.export("Keep and town.ddm", |_| true);
    let mut receiver = User::new("import-receiver");
    // Numbers the file uses are taken by other things.
    let theirs = receiver.add_model("Theirs", 9.0);
    let their_room = receiver.project.add_empty_room("Hall");
    let their_dungeon = receiver.project.add_empty_dungeon("Already there");
    receiver.project.dungeon_mut(their_dungeon).unwrap().location.map_pixel = Some(MapPixel::new(200, 210));

    let report = receiver.import(&path, &mut library);
    assert_eq!(report.problems, Vec::<String>::new());
    assert_eq!(
        report.summary(),
        "1 dungeon, 1 settlement, 2 cells, 1 outdoor cell, 1 interior, 3 models, 1 image"
    );
    let notes = report.notes.join("\n");
    assert!(notes.contains("The Keep: Already there is at its spot"), "{notes}");
    assert!(notes.contains("music file") && notes.contains("sky image"), "{notes}");
    assert_eq!(report.notes.len(), 3, "{notes}");

    // Theirs are as they were.
    assert_eq!(receiver.models.get(theirs).unwrap().name, "Theirs");
    assert_eq!(receiver.project.room(their_room).unwrap().name, "Hall");
    let Some(ProjectEntry::Folder(folder)) = receiver.project.find(report.folder.unwrap()) else {
        panic!("it made no folder")
    };
    assert_eq!((folder.name.as_str(), folder.entries.len()), ("Keep and town", 6));

    // What came in uses what came in.
    let model = |name: &str| receiver.models.models().iter().find(|model| model.name == name).unwrap();
    assert_eq!(model("Pillar").source, path.display().to_string());
    let dungeons = receiver.project.dungeons();
    let keep = dungeons.iter().find(|dungeon| dungeon.name == "The Keep").unwrap();
    assert_eq!(keep.location.map_pixel, None);
    assert!(!keep.location.custom_music && !keep.location.skybox);
    let hall = receiver.project.room(keep.rooms[0].room.unwrap()).unwrap();
    assert_eq!((hall.name.as_str(), hall.objects.len()), ("Hall-Copy", 3));
    assert_ne!(hall.id, their_room);
    assert_eq!((keep.rooms[1].room, keep.rooms[2].room), (Some(hall.id), None));
    assert!(hall.objects[0].is_model(model("Pillar").id) && hall.objects[2].is_model(55000));
    let town = receiver.project.settlements()[0];
    let square = receiver.project.outdoor_cell(town.cells[0].cell.unwrap()).unwrap();
    assert_eq!((square.name.as_str(), &town.cells[0].block_name), ("Square", &square.block_name()));
    assert_eq!(town.location.map_pixel, Some(MapPixel::new(300, 310)));
    assert_eq!(square.data.buildings[1].interior.models[0].model_id, model("Table").id);
    let cells = receiver.project.outdoor_cells();
    let inside = cells.iter().find(|cell| cell.name == "Square, building 2").unwrap();
    assert_eq!(inside.data.buildings.len(), 1);
    assert_eq!(inside.data.buildings[0].interior.models[0].model_id, model("Table").id);
    assert!(inside.data.automap.iter().any(|&pixel| pixel != 0), "its town map is empty");

    // The same file again: its models are there already, and its images.
    let count = receiver.models.models().len();
    let report = receiver.import(&path, &mut library);
    assert_eq!(receiver.models.models().len(), count);
    assert_eq!((report.reused_models, report.images, report.models.len()), (3, 0, 0));
    // Models alone make no folder.
    let path = user.export("models.ddm", |item| item.name == "Unused");
    let entries = receiver.project.entries.len();
    assert!(receiver.import(&path, &mut library).folder.is_none());
    assert_eq!(receiver.project.entries.len(), entries);

    // A model its sender no longer had leaves no other in its place.
    let mut user = user;
    user.models.delete(FIRST_CUSTOM_MODEL_ID).unwrap();
    let path = user.export("without.ddm", |item| item.name == "Hall");
    let mut receiver = User::new("import-other");
    receiver.add_model("Theirs", 9.0);
    let report = receiver.import(&path, &mut library);
    assert!(report.notes[0].contains("1 object was left out"), "{:?}", report.notes);
    assert_eq!(receiver.project.rooms()[0].objects.len(), 2);
}
