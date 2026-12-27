//! The frame of the Options window, from the owner's design (2026-12-26): a header, the pages
//! and the search on the left, cards on the right, and OK and Cancel below them.

use eframe::egui;
use egui::{Color32, Pos2, Sense, Stroke, StrokeKind, Vec2, WidgetInfo};

use crate::property::theme::{self, CARD, CONTROL};

/// The size of the window, and of its parts, in points.
pub(super) const SIZE: Vec2 = Vec2::new(720.0, 480.0);
pub(super) const SIDEBAR: f32 = 180.0;
pub(super) const HEADER: f32 = 36.0;
pub(super) const FOOTER: f32 = 44.0;
/// The mark on a setting changed since the window opened.
pub(super) const CHANGED: Color32 = Color32::from_rgb(0xE8, 0x82, 0x2C);

/// The window's name and its close button. True when that was pressed.
pub(super) fn header(ui: &mut egui::Ui) -> bool {
    let t = theme::tokens(ui);
    let mut close = false;
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), HEADER),
        egui::Layout::right_to_left(egui::Align::Center),
        |ui| {
            ui.add_space(8.0);
            let (rect, response) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
            response.widget_info(|| WidgetInfo::labeled(egui::Role::Button, true, "Close window"));
            if response.hovered() || response.has_focus() {
                ui.painter().rect_filled(rect, CONTROL, t.card_header);
            }
            let stroke = Stroke::new(1.5, t.muted);
            for side in [egui::vec2(4.0, 4.0), egui::vec2(4.0, -4.0)] {
                ui.painter()
                    .line_segment([rect.center() - side, rect.center() + side], stroke);
            }
            close = response.clicked();
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.add_space(12.0);
                ui.label(egui::RichText::new("Options").strong().size(15.0));
            });
        },
    );
    close
}

/// A page's entry in the sidebar. `faded` is one a search found nothing on.
pub(super) fn entry(ui: &mut egui::Ui, name: &str, current: bool, faded: bool) -> bool {
    let t = theme::tokens(ui);
    let size = egui::vec2(ui.available_width(), 28.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| WidgetInfo::selected(egui::Role::Button, true, current, name));
    let fill = if current {
        Some(t.accent_light)
    } else if response.hovered() || response.has_focus() {
        Some(t.card_header)
    } else {
        None
    };
    if let Some(fill) = fill {
        ui.painter().rect_filled(rect, CONTROL, fill);
    }
    let ink = match (current, faded) {
        (true, _) => t.accent,
        (false, true) => t.muted.gamma_multiply(0.5),
        (false, false) => t.text,
    };
    ui.painter().text(
        Pos2::new(rect.left() + 10.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        name,
        egui::TextStyle::Button.resolve(ui.style()),
        ink,
    );
    response.clicked()
}

/// A card across the page.
pub(super) fn card(ui: &mut egui::Ui, body: impl FnOnce(&mut egui::Ui)) {
    let t = theme::tokens(ui);
    egui::Frame::NONE
        .fill(t.card)
        .stroke(Stroke::new(1.0, t.border))
        .corner_radius(CARD)
        .inner_margin(12.0)
        .show(ui, |ui| {
            // Room for the page's scroll bar.
            ui.set_width(ui.available_width() - 8.0);
            body(ui);
        });
    ui.add_space(2.0);
}

/// A card's heading, with the part a search matched tinted and a dot once it is changed.
pub(super) fn title(ui: &mut egui::Ui, words: &str, search: &str, changed: bool) {
    let t = theme::tokens(ui);
    let font = egui::TextStyle::Body.resolve(ui.style());
    let plain = egui::TextFormat::simple(font, t.text);
    let mut job = egui::text::LayoutJob::default();
    let found = (!search.is_empty())
        .then(|| words.to_ascii_lowercase().find(search))
        .flatten();
    match found {
        Some(at) => {
            let end = at + search.len();
            let mut marked = plain.clone();
            marked.background = t.accent_light;
            job.append(&words[..at], 0.0, plain.clone());
            job.append(&words[at..end], 0.0, marked);
            job.append(&words[end..], 0.0, plain);
        }
        None => job.append(words, 0.0, plain),
    }
    ui.horizontal(|ui| {
        ui.label(job);
        if changed {
            dot(ui).on_hover_text("Changed");
        }
    });
}

/// The orange dot of an unsaved change.
pub(super) fn dot(ui: &mut egui::Ui) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 3.5, CHANGED);
    response
}

/// A radio button filled with the accent when it is the one chosen.
pub(super) fn radio<T: PartialEq>(
    ui: &mut egui::Ui,
    value: &mut T,
    choice: T,
    words: &str,
) -> egui::Response {
    let t = theme::tokens(ui);
    let font = egui::TextStyle::Button.resolve(ui.style());
    let text = ui.painter().layout_no_wrap(words.to_owned(), font, t.text);
    let size = egui::vec2(text.size().x + 24.0, text.size().y.max(20.0));
    let (rect, mut response) = ui.allocate_exact_size(size, Sense::click());
    if response.clicked() && *value != choice {
        *value = choice;
        response.mark_changed();
        ui.request_repaint();
        return response;
    }
    let on = *value == choice;
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::selected(egui::Role::RadioButton, enabled, on, words));
    let centre = Pos2::new(rect.left() + 8.0, rect.center().y);
    let line = if on || response.hovered() || response.has_focus() {
        t.accent
    } else {
        t.border_strong
    };
    let painter = ui.painter();
    painter.circle(centre, 7.0, t.input, Stroke::new(1.5, line));
    if on {
        painter.circle_filled(centre, 4.0, t.accent);
    }
    if response.has_focus() {
        painter.rect_stroke(
            rect,
            CONTROL,
            Stroke::new(1.0, t.focus),
            StrokeKind::Outside,
        );
    }
    let at = Pos2::new(rect.left() + 22.0, rect.center().y - text.size().y / 2.0);
    painter.galley(at, text, t.text);
    response
}
