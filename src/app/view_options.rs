//! How the views draw, as the user last set it: the choices of the View menu
//! and the matching switches in the properties panels.
//!
//! There is one [`ViewOptions`] for the whole program. Every view takes it
//! over each time it is drawn, so a choice holds for whatever is opened next
//! and in every open window, and it is saved between runs.

use serde::{Deserialize, Serialize};

use crate::render::ViewSettings;

/// The choices. Dungeons, settlements and insides start out drawn
/// differently (only dungeons with a grid), so each has [`ViewSettings`] of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ViewOptions {
    /// For dungeons and dungeon cells.
    pub dungeons: ViewSettings,
    /// For settlements and outdoor cells.
    pub settlements: ViewSettings,
    /// For the insides of buildings, whether shown or edited.
    pub insides: ViewSettings,
    /// Whether a dungeon's skybox is drawn behind it.
    pub show_skybox: bool,
    /// Whether the doorways a dungeon cell is expected to have are drawn.
    /// Until the user chooses, they are for project cells and not for Daggerfall's.
    pub show_expected_doorways: Option<bool>,
    /// Whether a dungeon cell's asset palette is shown.
    pub show_asset_palette: bool,
    /// Whether the boxes round buildings' entrances are drawn.
    pub show_building_entrances: bool,
    /// Whether the boxes round dungeons' entrances are drawn.
    pub show_dungeon_entrances: bool,
    /// Whether a shown inside's exits are boxed.
    pub show_exits: bool,
    /// Whether a building's outside is drawn faded round its edited inside.
    /// Until the user chooses, it is round an inside that was opened empty.
    pub show_outside: Option<bool>,
}

impl Default for ViewOptions {
    fn default() -> Self {
        let dungeons = ViewSettings::default();
        let settlements = ViewSettings { show_grid: false, ..dungeons };
        Self {
            dungeons,
            settlements,
            insides: ViewSettings { show_room_outline: false, ..settlements },
            show_skybox: true,
            show_expected_doorways: None,
            show_asset_palette: true,
            show_building_entrances: true,
            show_dungeon_entrances: true,
            show_exits: true,
            show_outside: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::app::project_panel::{PanelSection, PanelView};

    /// The program's storage, in memory.
    #[derive(Default)]
    struct Stored(HashMap<String, String>);

    impl eframe::Storage for Stored {
        fn get_string(&self, key: &str) -> Option<String> {
            self.0.get(key).cloned()
        }

        fn set_string(&mut self, key: &str, value: String) {
            self.0.insert(key.to_string(), value);
        }

        fn flush(&mut self) {}
    }

    #[test]
    fn choices_are_kept_between_runs() {
        let mut options = ViewOptions::default();
        options.dungeons.show_grid = false;
        options.settlements.game_lighting = true;
        options.insides.show_flats = false;
        options.show_expected_doorways = Some(false);
        options.show_outside = Some(true);
        options.show_asset_palette = false;
        let panel = PanelView { is_open: false, section: PanelSection::Cells, show_daggerfall: false };
        let mut stored = Stored::default();
        eframe::set_value(&mut stored, "options", &options);
        eframe::set_value(&mut stored, "panel", &panel);
        assert_eq!(eframe::get_value(&stored, "options"), Some(options));
        assert_eq!(eframe::get_value(&stored, "panel"), Some(panel));
    }

    #[test]
    fn what_another_version_stored_is_still_read() {
        let mut stored = Stored::default();
        let mut store = |key: &str, text: &str| eframe::Storage::set_string(&mut stored, key, text.into());
        // Written before the panel kept whether it is shown.
        store("panel", "(section:Cells,show_daggerfall:false)");
        store("options", "(insides:(show_grid:true),show_exits:false,something_newer:3)");
        let panel = PanelView { is_open: true, section: PanelSection::Cells, show_daggerfall: false };
        assert_eq!(eframe::get_value(&stored, "panel"), Some(panel));
        let options: ViewOptions =
            eframe::get_value(&stored, "options").expect("the rest keeps its defaults");
        let defaults = ViewOptions::default();
        assert!(options.insides.show_grid && !options.show_exits);
        assert_eq!((options.dungeons, options.settlements), (defaults.dungeons, defaults.settlements));
    }
}
