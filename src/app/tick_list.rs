//! The windows that list things with tick boxes to choose from: importing a
//! Daggerfall Unity mod ([`super::mod_import_window`]), and exporting and
//! importing project files ([`super::project_files_window`]).
//!
//! Their lists can be far longer than the screen, so they scroll between a
//! heading and a row of buttons that stay in sight, and the window keeps the
//! size the user gives it.

use eframe::egui;

/// Rows listed under each heading before the rest have to be searched for.
const SHOWN_ROWS: usize = 400;
/// The size such a window has until the user changes it.
const DEFAULT_SIZE: egui::Vec2 = egui::vec2(560.0, 560.0);
/// The smallest size it can be given.
const SMALLEST_SIZE: egui::Vec2 = egui::vec2(340.0, 260.0);
/// The colour of warnings.
pub(super) const WARNING_COLOUR: egui::Color32 = egui::Color32::from_rgb(255, 190, 90);

/// A part of the window, for its contents to draw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Part {
    /// What stays at the top: what the window is for, and the search.
    Heading,
    /// What scrolls: the lists, and any warnings.
    Lists,
    /// What stays at the bottom: the buttons.
    Buttons,
}

/// Draws the window called `title`, with `contents` drawing each of its
/// parts. Returns `false` if the user closed it.
///
/// Nothing in it may take more room than the window has (what could be long
/// belongs in [`Part::Lists`]): a window grows to fit what it holds, which
/// would undo the user's own size for it.
pub(super) fn show_window(
    context: &egui::Context,
    id: &str,
    title: &str,
    mut contents: impl FnMut(&mut egui::Ui, Part),
) -> bool {
    let mut open = true;
    // It always fits on the screen, with its title bar and edges.
    let largest = (context.screen_rect().size() - egui::vec2(24.0, 90.0)).max(SMALLEST_SIZE);
    egui::Window::new(title)
        .id(egui::Id::new(id))
        .open(&mut open)
        .default_size(DEFAULT_SIZE.min(largest))
        .min_size(SMALLEST_SIZE)
        .max_size(largest)
        .resizable(true)
        .collapsible(false)
        .show(context, |ui| {
            contents(ui, Part::Heading);
            ui.add_space(2.0);
            // The buttons first, from the bottom up, so the lists get the room that is left.
            ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                ui.horizontal(|ui| contents(ui, Part::Buttons));
                ui.separator();
                ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("lists")
                        .auto_shrink([false, false])
                        .show(ui, |ui| contents(ui, Part::Lists));
                });
            });
        });
    open
}

/// One list: its heading, what it holds, and the ticks.
pub(super) struct Section<'rows> {
    pub heading: &'static str,
    /// What the list is, shown under its heading.
    pub explanation: &'static str,
    pub rows: &'rows [String],
    /// What is ticked, row by row.
    pub ticked: &'rows mut [bool],
    /// What comes along because something ticked needs it.
    pub needed: &'rows [bool],
}

/// Draws `section`, marking what comes along because something ticked needs
/// it. With a search (in lower case), only the rows holding it are listed,
/// and ticked or cleared together.
pub(super) fn show_section(ui: &mut egui::Ui, section: Section<'_>, search: &str) {
    let Section { heading, explanation, rows, ticked, needed } = section;
    if rows.is_empty() {
        return;
    }
    let found: Vec<usize> = (0..rows.len().min(ticked.len()))
        .filter(|&row| search.is_empty() || rows[row].to_lowercase().contains(search))
        .collect();
    let count = ticked.iter().filter(|&&flag| flag).count();
    let title = match search.is_empty() {
        true => format!("{heading} ({count} of {} ticked)", rows.len()),
        false => format!("{heading} ({count} of {} ticked, {} found)", rows.len(), found.len()),
    };
    egui::CollapsingHeader::new(title).id_salt(("tick_list", heading)).default_open(rows.len() <= 40).show(
        ui,
        |ui| {
            ui.label(egui::RichText::new(explanation).weak().small());
            ui.horizontal(|ui| {
                if ui.small_button("Tick all").clicked() {
                    found.iter().for_each(|&row| ticked[row] = true);
                }
                if ui.small_button("Tick none").clicked() {
                    found.iter().for_each(|&row| ticked[row] = false);
                }
            });
            for &row in found.iter().take(SHOWN_ROWS) {
                let flag = &mut ticked[row];
                if !*flag && needed.get(row).copied().unwrap_or(false) {
                    ui.checkbox(flag, format!("{}   (needed)", rows[row]))
                        .on_hover_text("Comes along anyway: something ticked needs it");
                } else {
                    ui.checkbox(flag, rows[row].as_str());
                }
            }
            if found.len() > SHOWN_ROWS {
                ui.label(egui::RichText::new("…and more: search to find them").weak());
            }
        },
    );
}

#[cfg(test)]
mod tests {
    use super::super::headless::draw;
    use super::*;

    /// Draws a window of `rows` long rows with warnings above them, and returns its area.
    fn window(context: &egui::Context, events: &[egui::Event], rows: usize) -> egui::Rect {
        let rows: Vec<String> =
            (0..rows).map(|row| format!("Row {row} with a rather long name ").repeat(4)).collect();
        let mut ticked = vec![false; rows.len()];
        draw(context, events, |context| {
            show_window(context, "test_list", "Long lists", |ui, part| match part {
                Part::Heading => {
                    ui.label("Tick what to bring in. ".repeat(6));
                }
                Part::Lists => {
                    ui.colored_label(WARNING_COLOUR, "Something is missing. ".repeat(40));
                    let section = Section {
                        heading: "Rows",
                        explanation: "All of them",
                        rows: &rows,
                        ticked: &mut ticked,
                        needed: &[],
                    };
                    show_section(ui, section, "");
                }
                Part::Buttons => {
                    let _ = ui.button("Import");
                }
            });
        });
        context.memory(|memory| memory.area_rect("test_list")).expect("the window is drawn")
    }

    #[test]
    fn long_lists_scroll_in_a_window_that_keeps_its_size() {
        let context = egui::Context::default();
        let first = window(&context, &[], 40);
        assert!(first.height() < 650.0 && first.width() < 620.0, "it starts at {first:?}");
        for _ in 0..5 {
            assert_eq!(window(&context, &[], 40), first, "it grew while nothing was done");
        }

        // Dragged by its corner it takes the size it is given, smaller or larger, and keeps it.
        let drag = |from: egui::Pos2, to: egui::Pos2| {
            let button = |pos, pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::default(),
            };
            [
                egui::Event::PointerMoved(from),
                button(from, true),
                egui::Event::PointerMoved(from.lerp(to, 0.5)),
                egui::Event::PointerMoved(to),
                button(to, false),
            ]
        };
        let mut size = first;
        for by in [egui::vec2(-120.0, -200.0), egui::vec2(300.0, 260.0), egui::vec2(-200.0, -100.0)] {
            let corner = size.max - egui::vec2(3.0, 3.0);
            let resized = window(&context, &drag(corner, corner + by), 40);
            assert!((resized.max - (size.max + by)).length() < 12.0, "{size:?} by {by:?} became {resized:?}");
            assert!((resized.min - size.min).length() < 1.0, "it moved: {resized:?}");
            for _ in 0..3 {
                assert_eq!(window(&context, &[], 40), resized, "it did not keep its size");
            }
            size = resized;
        }
    }
}
