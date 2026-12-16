//! The C# script a mod carries to shape the land under its settlements.
//!
//! Daggerfall Unity makes the land of each map pixel with a terrain sampler,
//! then levels the area of the location there (`TerrainHelper`'s jobs, run by
//! `DaggerfallTerrain`) and sets the location on the land at one spot (55% of
//! the way across the map pixel, both ways, in `StreamingWorld`). The script
//! made here wraps the game's sampler: for a map pixel with a shaped
//! settlement it lets the game's sampler make the land, levels the location
//! as the game would, then raises and lowers each shaped corner by its height
//! (see [`crate::land`]), and tells the game the location is already levelled
//! so it is not levelled again. Once the game has set the location on its
//! land, the script moves it down by the shape's height at that spot, so the
//! town stands on its floor, as the editor shows it.
//!
//! The same sampler class is in the program's test mod
//! ([`crate::playtest::script`]), which reads the shape from the test's plan.

use super::music_script::{identifier, string_literal};
use crate::arena2::MapPixel;

/// One settlement whose land the script shapes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettlementLand {
    /// Its name, for the script's comments.
    pub name: String,
    pub map_pixel: MapPixel,
    /// Its shape as the script reads it (see [`crate::land::LandShape::script_text`]).
    pub corners: String,
}

/// The script for the mod `mod_file_name`, shaping `lands`.
pub fn land_script(mod_file_name: &str, lands: &[SettlementLand]) -> String {
    let class_name = format!("{}Land", identifier(mod_file_name));
    let sampler = format!("{class_name}Sampler");
    let added: String = lands
        .iter()
        .map(|land| {
            format!(
                "        // {}\n        {sampler}.Add({}, {}, {});\n",
                land.name.replace(['\n', '\r'], " "),
                land.map_pixel.x,
                land.map_pixel.y,
                string_literal(&land.corners)
            )
        })
        .collect();
    format!(
        r#"// Written by Daggerfall Dungeon Maker for the mod "{mod_file_name}".
// Shapes the land under and round the mod's settlements.
{USINGS}
public class {class_name}
{{
    [Invoke(StateManager.StateTypes.Start, 0)]
    public static void Init(InitParams initParams)
    {{
{added}        {sampler}.Install();
        initParams.Mod.IsReady = true;
    }}
}}

{}"#,
        sampler_class(&sampler)
    )
}

/// The `using` lines the sampler class needs.
pub(crate) const USINGS: &str = "using System;
using System.Collections.Generic;
using Unity.Collections;
using Unity.Jobs;
using UnityEngine;
using DaggerfallConnect;
using DaggerfallConnect.Arena2;
using DaggerfallConnect.Utility;
using DaggerfallWorkshop;
using DaggerfallWorkshop.Game;
using DaggerfallWorkshop.Game.Utility.ModSupport;
using DaggerfallWorkshop.Utility;
";

/// The C# class `class_name`: a terrain sampler wrapping the game's, which
/// shapes the land of the places added to it (`Add`, then `Install`).
pub(crate) fn sampler_class(class_name: &str) -> String {
    SAMPLER_CLASS.replace("LandSampler", class_name)
}

/// The sampler class, named `LandSampler` until given its name.
const SAMPLER_CLASS: &str = r#"// Raises and lowers the land of the places added, as Daggerfall Dungeon
// Maker shaped them: the game's own sampler makes the land, the location is
// levelled as the game levels it, then each shaped corner of the ground's
// tiles goes up or down by its height.
public class LandSampler : TerrainSampler
{
    // The shaped places, by map pixel: each one's corners' heights in metres,
    // by column and row from the location's south-west corner.
    static readonly Dictionary<int, Dictionary<int, float>> shapes = new Dictionary<int, Dictionary<int, float>>();
    static bool installed;

    readonly ITerrainSampler usual;
    // Whether the map pixel last given its heights was a shaped one whose
    // location this sampler levelled itself (the game asks just after).
    bool levelledHere;

    public LandSampler(ITerrainSampler usual)
    {
        this.usual = usual;
        HeightmapDimension = usual.HeightmapDimension;
        MaxTerrainHeight = usual.MaxTerrainHeight;
        MeanTerrainHeightScale = usual.MeanTerrainHeightScale;
        OceanElevation = usual.OceanElevation;
        BeachElevation = usual.BeachElevation;
    }

    // Adds the place at map pixel x, y, shaped as "corners" says: for each
    // corner its column, its row and its height in centimetres.
    public static void Add(int mapPixelX, int mapPixelY, string corners)
    {
        Dictionary<int, float> heights = new Dictionary<int, float>();
        string[] words = corners.Split(new char[] { ' ' }, StringSplitOptions.RemoveEmptyEntries);
        for (int i = 0; i + 2 < words.Length; i += 3)
            heights[Key(int.Parse(words[i]), int.Parse(words[i + 1]))] = int.Parse(words[i + 2]) / 100f;
        if (heights.Count > 0)
            shapes[Key(mapPixelX, mapPixelY)] = heights;
    }

    // Puts the sampler in the game's place, once, if there is land to shape.
    public static void Install()
    {
        if (installed || shapes.Count == 0)
            return;
        installed = true;
        DaggerfallUnity.Instance.TerrainSampler = new LandSampler(DaggerfallUnity.Instance.TerrainSampler);
        StreamingWorld.OnCreateLocationGameObject += PlaceLocation;
        Debug.LogFormat("LandSampler: shaping the land of {0} place(s)", shapes.Count);
    }

    static int Key(int x, int y)
    {
        return (x + 4096) * 8192 + (y + 4096);
    }

    static float Corner(Dictionary<int, float> shape, int column, int row)
    {
        float height;
        return shape.TryGetValue(Key(column, row), out height) ? height : 0f;
    }

    // The shape's height at a point between corners, as Unity's terrain is
    // drawn and sampled: each tile is two triangles, split from its
    // south-west corner to its north-east one.
    static float HeightAt(Dictionary<int, float> shape, float x, float y)
    {
        int column = Mathf.FloorToInt(x);
        int row = Mathf.FloorToInt(y);
        float across = x - column;
        float up = y - row;
        float southWest = Corner(shape, column, row);
        float northEast = Corner(shape, column + 1, row + 1);
        if (across > up)
        {
            float southEast = Corner(shape, column + 1, row);
            return southWest + (southEast - southWest) * across + (northEast - southEast) * up;
        }
        float northWest = Corner(shape, column, row + 1);
        return southWest + (northEast - northWest) * across + (northWest - southWest) * up;
    }

    public override int Version
    {
        get { return usual.Version; }
    }

    public override float TerrainHeightScale(int x, int y)
    {
        return usual.TerrainHeightScale(x, y);
    }

    public override bool IsLocationTerrainBlended()
    {
        return levelledHere || usual.IsLocationTerrainBlended();
    }

    public override void GenerateSamples(ref MapPixelData mapPixel)
    {
        usual.GenerateSamples(ref mapPixel);
    }

    public override JobHandle ScheduleGenerateSamplesJob(ref MapPixelData mapPixel)
    {
        levelledHere = false;
        JobHandle samples = usual.ScheduleGenerateSamplesJob(ref mapPixel);
        Dictionary<int, float> shape;
        if (!mapPixel.hasLocation || !shapes.TryGetValue(Key(mapPixel.mapPixelX, mapPixel.mapPixelY), out shape))
            return samples;
        int dimension = HeightmapDimension;
        if (dimension - 1 != MapsFile.WorldMapTileDim)
        {
            Debug.LogWarningFormat("LandSampler: the land has {0} heights a side, not one a tile; it is left as it is", dimension);
            return samples;
        }
        // The location is levelled first, as the game would level it after
        // this, so the shape goes on top of the level land.
        if (!usual.IsLocationTerrainBlended())
        {
            TerrainHelper.SetLocationTiles(ref mapPixel);
            JobHandle average = TerrainHelper.ScheduleCalcAvgMaxHeightJob(ref mapPixel, samples);
            samples = TerrainHelper.ScheduleBlendLocationTerrainJob(ref mapPixel, average);
            levelledHere = true;
        }
        samples.Complete();
        if (levelledHere)
        {
            // The game works out the average and highest heights again after
            // this, adding to what is there, so they start again.
            NativeArray<float> averageAndHighest = mapPixel.avgMaxHeight;
            averageAndHighest[0] = 0f;
            averageAndHighest[1] = float.MinValue;
        }
        DFLocation location = DaggerfallUnity.Instance.ContentReader.MapFileReader.GetLocation(mapPixel.mapRegionIndex, mapPixel.mapLocationIndex);
        DFPosition origin = TerrainHelper.GetLocationTerrainTileOrigin(location);
        float metresPerUnit = MaxTerrainHeight * TerrainScale();
        NativeArray<float> heights = mapPixel.heightmapData;
        foreach (KeyValuePair<int, float> corner in shape)
        {
            int x = origin.X + corner.Key / 8192 - 4096;
            int y = origin.Y + corner.Key % 8192 - 4096;
            // The map pixel's edge stays as it is, to meet the next one's land.
            if (x <= 0 || y <= 0 || x >= dimension - 1 || y >= dimension - 1)
                continue;
            int index = JobA.Idx(y, x, dimension);
            heights[index] = Mathf.Clamp01(heights[index] + corner.Value / metresPerUnit);
        }
        return new JobHandle();
    }

    // How many times its own height the land is drawn (the game's setting).
    static float TerrainScale()
    {
        StreamingWorld world = GameManager.Instance != null ? GameManager.Instance.StreamingWorld : null;
        return world != null ? world.TerrainScale : TerrainHelper.defaultTerrainScale;
    }

    // The game sets a location on its land where it samples the land, 55% of
    // the way across the map pixel both ways. The town's floor is the level
    // land under the shape, so the location goes down by the shape there.
    static void PlaceLocation(DaggerfallLocation dfLocation)
    {
        Dictionary<int, float> shape;
        if (!shapes.TryGetValue(Key(dfLocation.Summary.MapPixelX, dfLocation.Summary.MapPixelY), out shape))
            return;
        DFPosition origin = TerrainHelper.GetLocationTerrainTileOrigin(dfLocation.Summary.LegacyLocation);
        float spot = DaggerfallUnity.Instance.TerrainSampler.HeightmapDimension * 0.55f;
        float raised = HeightAt(shape, spot - origin.X, spot - origin.Y);
        if (raised == 0f)
            return;
        Vector3 position = dfLocation.transform.position;
        position.y -= raised;
        dfLocation.transform.position = position;
    }
}
"#;

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<SettlementLand> {
        vec![
            SettlementLand {
                name: "Hilltop".to_string(),
                map_pixel: MapPixel::new(207, 213),
                corners: "3 -2 123 -1 4 -50".to_string(),
            },
            SettlementLand {
                name: "Dale".to_string(),
                map_pixel: MapPixel::new(10, 20),
                corners: "0 0 5".to_string(),
            },
        ]
    }

    #[test]
    fn writes_each_settlements_shape_into_the_script() {
        let script = land_script("My_Mod", &sample());
        assert!(script.contains("public class My_ModLand\n"));
        assert!(script.contains("public class My_ModLandSampler : TerrainSampler"));
        assert!(script.contains("My_ModLandSampler.Add(207, 213, \"3 -2 123 -1 4 -50\");"));
        assert!(script.contains("My_ModLandSampler.Add(10, 20, \"0 0 5\");"));
        assert!(script.contains("My_ModLandSampler.Install();"));
        assert!(script.contains("new My_ModLandSampler(DaggerfallUnity.Instance.TerrainSampler)"));
        // The game's levelling runs first, and is not run again.
        assert!(script.contains("TerrainHelper.ScheduleBlendLocationTerrainJob(ref mapPixel, average)"));
        assert!(script.contains("return levelledHere || usual.IsLocationTerrainBlended();"));
        assert!(script.contains("StreamingWorld.OnCreateLocationGameObject += PlaceLocation;"));
        // The class is named after the mod everywhere.
        assert_eq!(script.matches("LandSampler").count(), script.matches("My_ModLandSampler").count());
        assert_eq!(script.matches('{').count(), script.matches('}').count());
    }

    /// Writes a sample script to the path in `DDM_LAND_SCRIPT_OUT`, for
    /// compiling it with other tools: `cargo test sample_land_script -- --ignored`.
    #[test]
    #[ignore]
    fn sample_land_script() {
        let Some(path) = std::env::var_os("DDM_LAND_SCRIPT_OUT") else { return };
        std::fs::write(path, land_script("Sample", &sample())).unwrap();
    }
}
