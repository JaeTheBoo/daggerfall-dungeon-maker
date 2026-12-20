//! Helpers shared by every 3D viewport: screen projection, camera controls
//! and painting the rendered image.

use eframe::{egui, egui_wgpu};
use glam::{Mat4, Vec2, Vec3};

use super::view_options::ViewOptions;
use crate::arena2::{Arena2Library, TextureKey, RDB_BLOCK_SIDE};
use crate::camera::OrbitCamera;
use crate::catalog::AssetCatalog;
use crate::connectors::{is_inside_cell, is_on_cell_edge, unclosed_faces, OpenFace};
use crate::custom_models::CustomModelLibrary;
use crate::custom_names::CustomNames;
use crate::doorways::{cell_beyond, doorways_to_nowhere, Doorway, PlacedDoorways};
use crate::dungeon_textures::{DungeonIdentity, DungeonTextures, TextureMode, TextureSetting};
use crate::prefabs::PrefabLibrary;
use crate::render::{FrameRequest, SceneRenderer, ViewportTarget};
use crate::scene::SceneObject;

/// Fly speed as a fraction of the orbit distance per second.
const FLY_SPEED_FACTOR: f32 = 0.8;
/// Multiplier applied to fly speed while Shift is held.
const FLY_FAST_MULTIPLIER: f32 = 3.0;
/// Background shown when no GPU renderer is available.
const NO_RENDERER_BACKGROUND: egui::Color32 = egui::Color32::from_rgb(9, 10, 13);

/// Shared, long-lived resources that every editor and view needs while drawing.
pub struct EditorResources<'resources> {
    pub library: &'resources mut Arena2Library,
    pub render_state: Option<&'resources egui_wgpu::RenderState>,
    pub renderer: Option<&'resources mut SceneRenderer>,
    pub catalog: &'resources AssetCatalog,
    /// The user's own names for rooms and models, editable from any editor.
    pub custom_names: &'resources mut CustomNames,
    /// The user's prefabs, listed in the asset palette and made from any editor.
    pub prefabs: &'resources mut PrefabLibrary,
    /// The user's own models, listed in the asset palette: imported, or combined in a cell editor.
    pub custom_models: &'resources mut CustomModelLibrary,
    /// Which textures dungeons are drawn with (View > Dungeon textures).
    pub texture_setting: &'resources mut TextureSetting,
    /// How the views draw: every view takes these over when it is drawn.
    pub view_options: &'resources mut ViewOptions,
    /// The texture mode in Daggerfall Unity's own settings, if they were found.
    pub game_texture_mode: Option<TextureMode>,
    /// Daggerfall Unity's word lists, which people's names are made from, if found.
    pub unity: Option<&'resources crate::unity_install::UnityText>,
}

impl EditorResources<'_> {
    /// The textures a dungeon that the game knows as `identity` is drawn with,
    /// or `None` for the standard ones (also when the dungeon is not placed).
    pub fn dungeon_textures(&self, identity: Option<&DungeonIdentity>) -> Option<DungeonTextures> {
        let mode = self.texture_setting.mode(self.game_texture_mode)?;
        Some(DungeonTextures::for_dungeon(identity?, mode))
    }

    /// Makes the models `objects`, which are `of` somewhere, one model of the
    /// user's own called `name` (see [`crate::combine::combine`], which takes
    /// `drawn_with`). Returns its id, and where it stands as they do.
    pub fn combine_models(
        &mut self,
        objects: &[&SceneObject],
        drawn_with: impl Fn(&SceneObject, TextureKey) -> TextureKey,
        name: &str,
        of: &str,
    ) -> Result<(u32, Vec3), String> {
        let made = crate::combine::combine(objects, drawn_with, self.custom_models, self.library)?;
        let source = format!("{}: {} models of {of}", crate::combine::COMBINED_SOURCE, objects.len());
        let model = self.custom_models.add_model(name, &source, false, made.submeshes, made.images)?;
        self.library.add_custom_model(model.mesh.clone(), model.textures.clone(), model.files.clone());
        let id = model.id;
        self.custom_names.set_model_name(id, name);
        Ok((id, made.base))
    }
}

/// The View > Dungeon textures menu: which textures dungeons are drawn with.
pub fn dungeon_texture_menu(ui: &mut egui::Ui, setting: &mut TextureSetting, game_mode: Option<TextureMode>) {
    ui.menu_button("Dungeon textures", |ui| {
        let game = match game_mode {
            Some(mode) => format!("As in Daggerfall Unity ({}, your setting)", mode.label()),
            None => "As in Daggerfall Unity (classic; your settings were not found)".to_string(),
        };
        ui.radio_value(setting, TextureSetting::AsInGame, game).on_hover_text(
            "The textures the game gives each dungeon, picked as the RandomDungeonTextures setting in              Daggerfall Unity's settings.ini says",
        );
        ui.radio_value(setting, TextureSetting::Standard, "Standard")
            .on_hover_text("Daggerfall's standard dungeon textures, the same in every dungeon");
        ui.separator();
        for mode in TextureMode::ALL {
            let label = format!("{} ({})", mode.label(), mode.setting());
            let response = ui.radio_value(setting, TextureSetting::Mode(mode), label);
            if mode.is_approximate() {
                response.on_hover_text(
                    "Picked with Unity's random numbers, which the editor imitates; the game's may differ",
                );
            }
        }
    });
}

/// Maps between world space and a viewport rectangle on screen.
pub struct ViewportProjection {
    pub rect: egui::Rect,
    pub view_projection: Mat4,
}

impl ViewportProjection {
    /// Builds the projection for `camera` drawn into `rect`.
    pub fn new(camera: &OrbitCamera, rect: egui::Rect) -> Self {
        Self { rect, view_projection: camera.view_projection(aspect_ratio(rect)) }
    }

    /// Projects a world position to screen coordinates, or `None` if it is behind the camera.
    pub fn world_to_screen(&self, world_position: Vec3) -> Option<egui::Pos2> {
        let clip = self.view_projection * world_position.extend(1.0);
        if clip.w <= 1e-4 {
            return None;
        }
        let ndc = clip.truncate() / clip.w;
        Some(egui::pos2(
            self.rect.left() + (ndc.x + 1.0) * 0.5 * self.rect.width(),
            self.rect.top() + (1.0 - ndc.y) * 0.5 * self.rect.height(),
        ))
    }

    /// Converts a screen position to normalised device coordinates.
    pub fn screen_to_ndc(&self, screen_position: egui::Pos2) -> Vec2 {
        Vec2::new(
            (screen_position.x - self.rect.left()) / self.rect.width() * 2.0 - 1.0,
            1.0 - (screen_position.y - self.rect.top()) / self.rect.height() * 2.0,
        )
    }
}

/// Width divided by height of a rectangle, guarding against zero height.
pub fn aspect_ratio(rect: egui::Rect) -> f32 {
    rect.width() / rect.height().max(1.0)
}

/// Orbit (right drag), pan (middle drag or Shift + right drag), zoom (wheel)
/// and movement keys, which work while the pointer is over the view: W A S D
/// move forwards, left, back and right along the ground; Space rises and Ctrl
/// sinks (and E and Q, with the right mouse button held); Shift goes faster. Letters do nothing with Ctrl or Alt held
/// (those are shortcuts such as Ctrl+S), and Ctrl only sinks when held on its
/// own. Pressing a mouse button over the view takes the keyboard away from any
/// text field, so the keys move the camera rather than type.
/// Returns whether the camera moved, so what is under the pointer can be
/// worked out again even though the pointer itself did not move.
pub fn handle_camera_input(camera: &mut OrbitCamera, ui: &egui::Ui, response: &egui::Response) -> bool {
    let before = camera.clone();
    let drag_delta = response.drag_delta();
    let drag_delta = Vec2::new(drag_delta.x, drag_delta.y);
    let shift_held = ui.input(|input| input.modifiers.shift);

    let is_panning = response.dragged_by(egui::PointerButton::Middle)
        || (response.dragged_by(egui::PointerButton::Secondary) && shift_held);
    if is_panning {
        camera.pan(drag_delta, response.rect.height());
    } else if response.dragged_by(egui::PointerButton::Secondary) {
        camera.orbit(drag_delta);
    }

    if response.hovered() {
        let scroll = ui.input(|input| input.smooth_scroll_delta.y);
        if scroll != 0.0 {
            camera.zoom(scroll);
        }
    }

    let over_view = response.hovered() || response.dragged();
    // Clicking the view (with any button) takes the keyboard away from a text field.
    if over_view && ui.input(|input| input.pointer.any_pressed()) {
        ui.memory_mut(|memory| {
            if let Some(focused) = memory.focused() {
                memory.surrender_focus(focused);
            }
        });
    }
    // Keys typed into a text field are not for the camera.
    let typing = ui.ctx().wants_keyboard_input();
    if over_view && !typing {
        // Space would also press whichever button has keyboard focus (the last one
        // clicked), so that focus is let go while Space is used here.
        if ui.input(|input| input.key_down(egui::Key::Space)) {
            ui.memory_mut(|memory| {
                if let Some(focused) = memory.focused() {
                    memory.surrender_focus(focused);
                }
            });
        }
        let (offset, delta_time) = ui.input(|input| {
            let modifiers = input.modifiers;
            // Letters held with Ctrl or Alt are shortcuts, not movement.
            let letters = !modifiers.command && !modifiers.alt;
            let key = |key| letters && input.key_down(key);
            let axis =
                |positive, negative| f32::from(u8::from(key(positive))) - f32::from(u8::from(key(negative)));
            let ctrl_alone = modifiers.command
                && !modifiers.shift
                && !modifiers.alt
                && input.keys_down.is_empty()
                && !input.pointer.any_down();
            // Without the right mouse button, Q and E turn objects in the cell editor.
            let flying = input.pointer.secondary_down();
            let up = input.key_down(egui::Key::Space) || (flying && key(egui::Key::E));
            let down = ctrl_alone || (flying && key(egui::Key::Q));
            let offset = Vec3::new(
                axis(egui::Key::D, egui::Key::A),
                f32::from(u8::from(up)) - f32::from(u8::from(down)),
                axis(egui::Key::W, egui::Key::S),
            );
            (offset, input.stable_dt.min(0.1))
        });
        if offset != Vec3::ZERO {
            let speed_multiplier = if shift_held { FLY_FAST_MULTIPLIER } else { 1.0 };
            let speed = camera.distance.max(2.0) * FLY_SPEED_FACTOR * speed_multiplier;
            camera.walk(offset.normalize() * speed * delta_time);
            ui.ctx().request_repaint();
        }
    }
    *camera != before
}

/// Renders `request` into `target` and paints the result over `rect`.
///
/// Falls back to a plain background if there is no GPU renderer.
pub fn paint_scene(
    ui: &egui::Ui,
    rect: egui::Rect,
    resources: &mut EditorResources<'_>,
    target: &mut ViewportTarget,
    request: &FrameRequest<'_>,
) {
    let painter = ui.painter_at(rect);
    match (resources.render_state, resources.renderer.as_deref_mut()) {
        (Some(render_state), Some(renderer)) => {
            let texture_id = renderer.render(render_state, resources.library, target, request);
            let full_texture = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
            painter.image(texture_id, rect, full_texture, egui::Color32::WHITE);
        }
        _ => {
            painter.rect_filled(rect, 0.0, NO_RENDERER_BACKGROUND);
        }
    }
}

/// Size in physical pixels of a rectangle measured in points.
pub fn size_in_pixels(ui: &egui::Ui, rect: egui::Rect) -> [u32; 2] {
    let pixels_per_point = ui.ctx().pixels_per_point();
    [
        (rect.width() * pixels_per_point).round().max(1.0) as u32,
        (rect.height() * pixels_per_point).round().max(1.0) as u32,
    ]
}

/// Fill and outline of the pane over an opening that leads to empty space.
const UNCLOSED_FILL: egui::Color32 = egui::Color32::from_rgba_premultiplied(90, 75, 10, 90);
const UNCLOSED_STROKE: egui::Color32 = egui::Color32::from_rgb(255, 210, 40);
/// Shortest time between two checks of the openings while things keep changing, in seconds.
pub const UNCLOSED_CHECK_INTERVAL: f64 = 0.3;

/// An opening that leads to empty space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UnclosedOpening {
    /// The cell it is in, by its place among the cells checked.
    pub cell: usize,
    /// The opening, in world space.
    pub face: OpenFace,
}

impl UnclosedOpening {
    /// Whether it is inside the cell at grid spot `spot` rather than on its
    /// edge. Inside Daggerfall's own cells, unchanged, such an opening is as it
    /// is meant to be: a corridor that a lever turns into place, for example.
    pub fn is_inside_cell(&self, (x, z): (i32, i32)) -> bool {
        let origin = glam::Vec3::new(x as f32, 0.0, z as f32) * RDB_BLOCK_SIDE;
        is_inside_cell(&OpenFace { center: self.face.center - origin, ..self.face }, RDB_BLOCK_SIDE)
    }
}

/// The openings of the first `checked` objects of `objects` that lead to empty
/// space: those of their pieces (see [`unclosed_faces`]), leaving out those
/// Daggerfall's own dungeons leave open too, and the doorways of the first
/// `checked_cells` of `cells` that open onto nothing (see
/// [`doorways_to_nowhere`]). The rest of `objects` and `cells` (the cells
/// around an edited one) can close openings but are not checked. `None` until
/// the openings Daggerfall leaves open have been learned.
///
/// Without `cells`, for a cell edited on its own, openings on the cell's edge
/// are left out: there it meets its neighbours. With several cells checked, an
/// object's `group_index` is the cell it is in.
pub fn find_unclosed_openings(
    objects: &[SceneObject],
    checked: usize,
    cells: &[PlacedDoorways],
    checked_cells: usize,
    library: &mut Arena2Library,
    catalog: &AssetCatalog,
    faces_cache: &mut std::collections::HashMap<u32, std::sync::Arc<[OpenFace]>>,
) -> Option<Vec<UnclosedOpening>> {
    let left_open = catalog.openings_left_open.clone()?;
    // The doorways with nothing beyond them. Whether those can be reached
    // decides, also for the openings of the pieces they are in.
    let doorway_face = |cell: usize, doorway: Doorway| {
        let (x, z) = cells[cell].spot;
        let face = doorway.face();
        let origin = glam::Vec3::new(x as f32, 0.0, z as f32) * RDB_BLOCK_SIDE;
        OpenFace { center: face.center + origin, ..face }
    };
    let unmet: Vec<OpenFace> = (0..checked_cells.min(cells.len()))
        .flat_map(|cell| cells[cell].doorways.open.iter().map(move |doorway| (cell, doorway)))
        .filter(|&(cell, doorway)| cell_beyond(cells, cell, doorway).is_none())
        .map(|(cell, doorway)| doorway_face(cell, doorway))
        .collect();

    let pieces = unclosed_faces(objects, |index| index < checked, library, faces_cache)
        .into_iter()
        .filter(|found| !left_open.contains(found.model_id, found.face_index))
        .filter(|found| !(cells.is_empty() && is_on_cell_edge(&found.face, RDB_BLOCK_SIDE)))
        .filter(|found| !unmet.iter().any(|doorway| found.face.holds(doorway)))
        .map(|found| UnclosedOpening {
            cell: if checked_cells > 1 { objects[found.owner].group_index } else { 0 },
            face: found.face,
        });
    let doorways = doorways_to_nowhere(cells)
        .into_iter()
        .filter(|&(cell, _)| cell < checked_cells)
        .map(|(cell, doorway)| UnclosedOpening { cell, face: doorway_face(cell, doorway) });
    Some(pieces.chain(doorways).collect())
}

/// Draws a yellow pane over each opening that leads to empty space.
pub fn draw_unclosed_openings(
    painter: &egui::Painter,
    projection: &ViewportProjection,
    openings: &[UnclosedOpening],
) {
    for opening in openings {
        let corners: Option<Vec<egui::Pos2>> =
            opening.face.corners().iter().map(|&corner| projection.world_to_screen(corner)).collect();
        if let Some(corners) = corners {
            painter.add(egui::Shape::convex_polygon(
                corners,
                UNCLOSED_FILL,
                egui::Stroke::new(1.5_f32, UNCLOSED_STROKE),
            ));
        }
    }
}
