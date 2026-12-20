//! Runs parts of the interface without a window, for tests that click in it.

use eframe::egui;

/// Draws `contents` with `events`, one event a frame (as egui needs to see a
/// click) and a few frames more, and returns every text drawn in the last
/// frame with the middle of where it is.
pub(super) fn draw(
    context: &egui::Context,
    events: &[egui::Event],
    mut contents: impl FnMut(&egui::Context),
) -> Vec<(String, egui::Pos2)> {
    fn texts(shape: &egui::Shape, found: &mut Vec<(String, egui::Pos2)>) {
        match shape {
            egui::Shape::Text(text) => {
                found.push((text.galley.text().to_string(), text.visual_bounding_rect().center()));
            }
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| texts(shape, found)),
            _ => {}
        }
    }
    let mut found = Vec::new();
    let frames = events.iter().cloned().map(|event| vec![event]).chain(vec![Vec::new(); 3]);
    for events in frames {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, 900.0))),
            events,
            ..Default::default()
        };
        let output = context.run(input, &mut contents);
        found.clear();
        output.shapes.iter().for_each(|clipped| texts(&clipped.shape, &mut found));
    }
    found
}

/// The events of a click with `button` at `pos`.
pub(super) fn click(pos: egui::Pos2, button: egui::PointerButton) -> [egui::Event; 3] {
    let press =
        |pressed| egui::Event::PointerButton { pos, button, pressed, modifiers: egui::Modifiers::default() };
    [egui::Event::PointerMoved(pos), press(true), press(false)]
}

/// Where the text `wanted` is among the `texts` drawn.
pub(super) fn find_text(texts: &[(String, egui::Pos2)], wanted: &str) -> Option<egui::Pos2> {
    texts.iter().find(|(text, _)| text == wanted).map(|(_, at)| *at)
}
