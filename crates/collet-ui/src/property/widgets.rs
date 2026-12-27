//! The pieces every feature panel is built from, as SolidWorks' PropertyManager has them:
//! the header with OK and Cancel, collapsible groups, segmented buttons and selection boxes.

use eframe::egui;
use egui::{Color32, CornerRadius, Pos2, Rect, Role, Stroke, StrokeKind, WidgetInfo};

use super::theme::{self, CARD, CONTROL, HEIGHT};

const OK_GREEN: Color32 = Color32::from_rgb(60, 180, 75);
const CANCEL_RED: Color32 = Color32::from_rgb(220, 80, 80);

/// A square button with a tick or a cross drawn on it, read (by tests and screen readers) as
/// `name`.
pub(crate) fn mark(ui: &mut egui::Ui, tick: bool, name: &str, enabled: bool, size: f32) -> bool {
    // A panel's OK and Cancel look the same everywhere.
    if size >= 24.0 && theme::on(ui) {
        return action(ui, tick, name, enabled);
    }
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(egui::vec2(size + 2.0, size), sense);
    let response = response.on_hover_text(name);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, name));
    let visuals = ui.style().interact(&response);
    ui.painter().rect_filled(rect, 4.0, visuals.weak_bg_fill);
    if response.has_focus() {
        // The same outline as a focused ribbon button: Enter presses this one.
        let outline = ui.visuals().widgets.active.bg_stroke;
        ui.painter()
            .rect_stroke(rect, 4.0, outline, egui::StrokeKind::Inside);
    }
    let color = match (enabled, tick) {
        (false, _) => ui.visuals().weak_text_color(),
        (true, true) => OK_GREEN,
        (true, false) => CANCEL_RED,
    };
    let stroke = Stroke::new(size / 12.0, color);
    cross_or_tick(ui.painter(), tick, rect.center(), size / 28.0, stroke);
    enabled && response.clicked()
}

/// The top of a panel: the feature's name, OK (Enter), Cancel (Escape) and the preview
/// switch. `Some(true)` for OK, `Some(false)` for Cancel.
pub(super) fn header(
    ui: &mut egui::Ui,
    title: &str,
    ready: bool,
    preview: &mut bool,
) -> Option<bool> {
    let mut done = None;
    ui.add(egui::Label::new(egui::RichText::new(title).strong().size(15.0)).wrap());
    ui.horizontal_wrapped(|ui| {
        let designed = theme::on(ui);
        let button = |ui: &mut egui::Ui, tick, name, enabled| {
            if designed {
                action(ui, tick, name, enabled)
            } else {
                mark(ui, tick, name, enabled, 28.0)
            }
        };
        if button(ui, true, "OK", ready) {
            done = Some(true);
        }
        if button(ui, false, "Cancel", true) {
            done = Some(false);
        }
        check(ui, preview, "Preview").on_hover_text(
            "On: the feature is built as you type and drawn tinted. Off: nothing is built \
             until OK, and the view shows the model in front of the feature.",
        );
    });
    ui.separator();
    done
}

/// A header button with its mark and its word: OK filled with the accent, Cancel outlined.
fn action(ui: &mut egui::Ui, tick: bool, name: &str, enabled: bool) -> bool {
    let t = theme::tokens(ui);
    let font = egui::TextStyle::Button.resolve(ui.style());
    let words = ui
        .painter()
        .layout_no_wrap(name.to_owned(), font, Color32::PLACEHOLDER);
    let size = egui::vec2(words.size().x + 36.0, HEIGHT + 4.0);
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, name));
    let hot = enabled && (response.hovered() || response.has_focus());
    let (fill, line, text, symbol) = match (enabled, tick) {
        (false, _) => (t.input, t.border, t.muted, t.muted),
        (true, true) => {
            let fill = if hot {
                t.accent.gamma_multiply(0.85)
            } else {
                t.accent
            };
            (fill, fill, t.on_accent, t.on_accent)
        }
        (true, false) => {
            let fill = if hot { t.input_hover } else { t.input };
            (fill, t.border_strong, t.text, t.error)
        }
    };
    let painter = ui.painter();
    painter.rect(
        rect,
        CONTROL,
        fill,
        Stroke::new(1.0, line),
        StrokeKind::Inside,
    );
    if response.has_focus() {
        // Enter presses this one.
        painter.rect_stroke(
            rect,
            CONTROL,
            Stroke::new(1.5, t.focus),
            StrokeKind::Outside,
        );
    }
    let centre = Pos2::new(rect.left() + 14.0, rect.center().y);
    cross_or_tick(painter, tick, centre, 0.8, Stroke::new(2.0, symbol));
    painter.galley(
        Pos2::new(rect.left() + 26.0, rect.center().y - words.size().y / 2.0),
        words,
        text,
    );
    enabled && response.clicked()
}

fn cross_or_tick(painter: &egui::Painter, tick: bool, centre: Pos2, scale: f32, stroke: Stroke) {
    let at = |x: f32, y: f32| centre + egui::vec2(x, y) * scale;
    if tick {
        painter.line_segment([at(-6.0, 0.0), at(-2.0, 5.0)], stroke);
        painter.line_segment([at(-2.0, 5.0), at(7.0, -5.0)], stroke);
    } else {
        painter.line_segment([at(-5.0, -5.0), at(5.0, 5.0)], stroke);
        painter.line_segment([at(-5.0, 5.0), at(5.0, -5.0)], stroke);
    }
}

/// A check box, filled with the accent when it is on.
pub(crate) fn check(ui: &mut egui::Ui, on: &mut bool, words: &str) -> egui::Response {
    if !theme::on(ui) {
        return ui.checkbox(on, words);
    }
    let t = theme::tokens(ui);
    let font = egui::TextStyle::Body.resolve(ui.style());
    let room = (ui.available_width() - 22.0).max(40.0);
    let text = ui.painter().layout(words.to_owned(), font, t.text, room);
    let gap = if words.is_empty() { 0.0 } else { 6.0 };
    let size = egui::vec2(16.0 + gap + text.size().x, HEIGHT.max(text.size().y));
    let (rect, mut response) = ui.allocate_exact_size(size, egui::Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    let checked = *on;
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::selected(Role::CheckBox, enabled, checked, words));
    let tile = Rect::from_center_size(
        Pos2::new(rect.left() + 8.0, rect.center().y),
        egui::vec2(15.0, 15.0),
    );
    let lit = response.hovered() || response.has_focus();
    let (fill, line) = match (checked, lit) {
        (true, _) => (t.accent, t.accent),
        (false, true) => (t.input_hover, t.focus),
        (false, false) => (t.input, t.border_strong),
    };
    let faded = |c: Color32| if enabled { c } else { c.gamma_multiply(0.45) };
    ui.painter().rect(
        tile,
        3,
        faded(fill),
        Stroke::new(1.0, faded(line)),
        StrokeKind::Inside,
    );
    if checked {
        let stroke = Stroke::new(1.8, faded(t.on_accent));
        cross_or_tick(ui.painter(), true, tile.center(), 0.7, stroke);
    }
    ui.painter().galley(
        Pos2::new(tile.right() + gap, rect.center().y - text.size().y / 2.0),
        text,
        faded(t.text),
    );
    response
}

/// A collapsible group, as a card with a header bar.
pub(crate) fn group(ui: &mut egui::Ui, title: &str, body: impl FnOnce(&mut egui::Ui)) {
    card(ui, title, true, body);
}

/// A [`card`] that stays open while `held`.
pub(crate) fn held_card(
    ui: &mut egui::Ui,
    title: &str,
    held: bool,
    body: impl FnOnce(&mut egui::Ui),
) {
    if held {
        let id = ui.make_persistent_id(("card", title));
        let mut state =
            egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, true);
        state.set_open(true);
        state.store(ui.ctx());
    }
    card(ui, title, held, body);
}

/// [`group`], open or closed the first time it is shown.
pub(crate) fn card(ui: &mut egui::Ui, title: &str, open: bool, body: impl FnOnce(&mut egui::Ui)) {
    if !theme::on(ui) {
        egui::CollapsingHeader::new(egui::RichText::new(title).strong())
            .default_open(open)
            .show(ui, body);
        return;
    }
    let t = theme::tokens(ui);
    let id = ui.make_persistent_id(("card", title));
    let mut state =
        egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, open);
    egui::Frame::NONE
        .fill(t.card)
        .stroke(Stroke::new(1.0, t.border))
        .corner_radius(CARD)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let width = ui.available_width();
            let (bar, response) =
                ui.allocate_exact_size(egui::vec2(width, HEIGHT + 2.0), egui::Sense::click());
            response.widget_info(|| WidgetInfo::labeled(Role::Button, true, title));
            if response.clicked() {
                state.toggle(ui);
            }
            let open = state.is_open();
            let fill = if response.hovered() || response.has_focus() {
                t.input_hover
            } else {
                t.card_header
            };
            let corners = CornerRadius {
                nw: CARD,
                ne: CARD,
                sw: if open { 0 } else { CARD },
                se: if open { 0 } else { CARD },
            };
            ui.painter().rect_filled(bar, corners, fill);
            triangle(
                ui.painter(),
                Pos2::new(bar.left() + 12.0, bar.center().y),
                open,
                t.text,
            );
            let font = egui::TextStyle::Button.resolve(ui.style());
            ui.painter().text(
                Pos2::new(bar.left() + 24.0, bar.center().y),
                egui::Align2::LEFT_CENTER,
                title,
                font,
                t.text,
            );
            state.show_body_unindented(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                egui::Frame::NONE.inner_margin(8.0).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    body(ui);
                });
            });
        });
    state.store(ui.ctx());
}

fn triangle(painter: &egui::Painter, centre: Pos2, open: bool, color: Color32) {
    let at = |x: f32, y: f32| centre + egui::vec2(x, y);
    let points = if open {
        vec![at(-4.0, -2.5), at(4.0, -2.5), at(0.0, 3.5)]
    } else {
        vec![at(-2.5, -4.0), at(3.5, 0.0), at(-2.5, 4.0)]
    };
    painter.add(egui::Shape::convex_polygon(points, color, Stroke::NONE));
}

/// A row of joined buttons, one of them down. `options` are (value, words); the chosen
/// value is returned when another is clicked. The buttons share the width; where a word
/// does not fit its share, the row wraps as separate buttons.
pub(super) fn segmented<'a>(
    ui: &mut egui::Ui,
    current: &str,
    options: &[(&'a str, &str)],
) -> Option<&'a str> {
    if !theme::on(ui) {
        let mut chosen = None;
        ui.horizontal_wrapped(|ui| {
            for &(value, words) in options {
                if ui.selectable_label(current == value, words).clicked() && current != value {
                    chosen = Some(value);
                }
            }
        });
        return chosen;
    }
    let t = theme::tokens(ui);
    let font = egui::TextStyle::Button.resolve(ui.style());
    let layout = |ui: &egui::Ui, words: &str| {
        ui.painter()
            .layout_no_wrap(words.to_owned(), font.clone(), Color32::PLACEHOLDER)
    };
    let widest = options
        .iter()
        .map(|(_, words)| layout(ui, words).size().x)
        .fold(0.0, f32::max);
    let room = ui.available_width().min(ui.clip_rect().width());
    let count = options.len().max(1) as f32;
    let share = (room / count).floor();
    let total: f32 = options
        .iter()
        .map(|(_, words)| layout(ui, words).size().x + 8.0)
        .sum();
    // Joined with equal shares where the longest word fits one, and with shares to suit
    // each word where only the whole row fits.
    let joined = total <= room;
    let equal = widest + 8.0 <= share;
    let spare = ((room - total) / count).floor().max(0.0);
    let mut chosen = None;
    ui.horizontal_wrapped(|ui| {
        if joined {
            ui.spacing_mut().item_spacing.x = 0.0;
        }
        for (at, &(value, words)) in options.iter().enumerate() {
            let text = layout(ui, words);
            let width = match (joined, equal) {
                (true, true) => share,
                (true, false) => text.size().x + 8.0 + spare,
                (false, _) => text.size().x + 16.0,
            };
            let (rect, response) =
                ui.allocate_exact_size(egui::vec2(width, HEIGHT + 2.0), egui::Sense::click());
            let down = current == value;
            response.widget_info(|| WidgetInfo::selected(Role::Button, true, down, words));
            let lit = response.hovered() || response.has_focus();
            let fill = match (down, lit) {
                (true, _) => t.accent,
                (false, true) => t.input_hover,
                (false, false) => t.input,
            };
            let (first, last) = (!joined || at == 0, !joined || at + 1 == options.len());
            let corners = CornerRadius {
                nw: if first { CONTROL } else { 0 },
                sw: if first { CONTROL } else { 0 },
                ne: if last { CONTROL } else { 0 },
                se: if last { CONTROL } else { 0 },
            };
            let line = if down { t.accent } else { t.border };
            ui.painter().rect(
                rect,
                corners,
                fill,
                Stroke::new(1.0, line),
                StrokeKind::Inside,
            );
            let color = if down { t.on_accent } else { t.text };
            ui.painter()
                .galley(rect.center() - text.size() / 2.0, text, color);
            if response.clicked() && !down {
                chosen = Some(value);
            }
        }
    });
    chosen
}

/// The box around a selection input, outlined in the accent while it takes picks.
pub(crate) fn selection_box(ui: &mut egui::Ui, active: bool, body: impl FnOnce(&mut egui::Ui)) {
    let frame = if theme::on(ui) {
        let t = theme::tokens(ui);
        let stroke = if active {
            Stroke::new(1.5, t.focus)
        } else {
            Stroke::new(1.0, t.border_strong)
        };
        egui::Frame::NONE
            .stroke(stroke)
            .fill(t.pick)
            .corner_radius(CARD)
            .inner_margin(6.0)
    } else {
        let visuals = ui.visuals();
        let (stroke, fill) = if active {
            (visuals.selection.stroke, visuals.extreme_bg_color)
        } else {
            (
                visuals.widgets.noninteractive.bg_stroke,
                Color32::TRANSPARENT,
            )
        };
        egui::Frame::NONE
            .stroke(stroke)
            .fill(fill)
            .corner_radius(4.0)
            .inner_margin(4.0)
    };
    frame.show(ui, |ui| {
        ui.vertical(body);
    });
}

/// What is wrong, in a banner with a warning sign. The words can be selected and copied.
pub(crate) fn banner(ui: &mut egui::Ui, text: &str) {
    let t = theme::tokens(ui);
    egui::Frame::NONE
        .stroke(Stroke::new(1.0, t.error_border))
        .fill(t.error_fill)
        .corner_radius(CARD)
        .inner_margin(8.0)
        .show(ui, |ui| {
            ui.horizontal_top(|ui| {
                let (sign, _) =
                    ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
                let at = |x: f32, y: f32| sign.min + egui::vec2(x, y);
                let line = Stroke::new(1.3, t.error);
                ui.painter().add(egui::Shape::closed_line(
                    vec![at(7.0, 1.0), at(13.5, 13.0), at(0.5, 13.0)],
                    line,
                ));
                ui.painter()
                    .line_segment([at(7.0, 5.0), at(7.0, 9.0)], line);
                ui.painter().circle_filled(at(7.0, 11.0), 0.9, t.error);
                ui.vertical(|ui| {
                    ui.set_width(ui.available_width());
                    crate::copy::error_wrapped(ui, text);
                });
            });
        });
}

/// The small x that takes one entry out of a selection box.
pub(super) fn remove_button(ui: &mut egui::Ui) -> bool {
    mark(ui, false, "Remove", true, 18.0)
}

/// A selection's line, without what every entry of a list repeats: the feature in front of
/// `side face`, so that the lines of one box can be told apart in a narrow panel.
pub(super) fn short_name(text: &str) -> String {
    let parts: Vec<&str> = text.split(" | ").collect();
    let lines: Option<Vec<&str>> = parts
        .iter()
        .map(|part| {
            let (_, rest) = part.split_once(" side face (")?;
            rest.strip_suffix(')')
        })
        .collect();
    match lines {
        Some(lines) if lines.len() > 1 => lines.join(" / "),
        _ => text.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::short_name;

    #[test]
    fn an_edge_between_two_side_faces_reads_as_its_two_lines() {
        let text = "Extrude1 side face (Line 1) | Extrude1 side face (Line 2)";
        assert_eq!(short_name(text), "Line 1 / Line 2");
        let other = "Extrude1 end cap | Extrude1 side face (Line 2)";
        assert_eq!(short_name(other), other);
    }
}
