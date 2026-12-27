//! Exit and Cancel over the view, top centre: SolidWorks' confirmation corner, as the owner's
//! design draws it.

use eframe::egui;
use egui::{Color32, Pos2, Rect, Stroke, StrokeKind, Vec2};

use crate::property::theme::{self, CONTROL};

/// Draws the two buttons over the view `rect`; which of them was clicked.
pub(super) fn show(ui: &mut egui::Ui, rect: Rect) -> (bool, bool) {
    let size = Vec2::new(68.0, 26.0);
    let wide = Vec2::new(82.0, 26.0);
    let left = rect.center().x - (size.x + 8.0 + wide.x) / 2.0;
    let exit_at = Rect::from_min_size(Pos2::new(left, rect.top() + 10.0), size);
    let cancel_at = Rect::from_min_size(Pos2::new(exit_at.right() + 8.0, exit_at.top()), wide);
    let exit = button(ui, exit_at, "Exit", true)
        .on_hover_text("Exit Sketch: keep what was drawn")
        .clicked();
    let cancel = button(ui, cancel_at, "Cancel", false)
        .on_hover_text("Leave the sketch and discard everything done since entering it")
        .clicked();
    (exit, cancel)
}

/// A tick and "Exit" on the accent, or a red cross and "Cancel" on the card.
fn button(ui: &mut egui::Ui, at: Rect, name: &str, keep: bool) -> egui::Response {
    let t = theme::tokens(ui);
    let response = ui.interact(
        at,
        ui.scope_id().with(("corner", name)),
        egui::Sense::click(),
    );
    let enabled = ui.is_enabled();
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, name));
    let lit = response.hovered() || response.has_focus();
    let (fill, line, words, sign) = if keep {
        let fill = if lit {
            t.accent.gamma_multiply(0.85)
        } else {
            t.accent
        };
        (fill, t.accent, t.on_accent, t.on_accent)
    } else {
        let fill = if lit { t.input_hover } else { t.card };
        (fill, t.border_strong, t.error, t.error)
    };
    let line: Color32 = if response.has_focus() { t.focus } else { line };
    let painter = ui.painter();
    painter.rect(
        at,
        CONTROL,
        fill,
        Stroke::new(1.0, line),
        StrokeKind::Inside,
    );
    let c = Pos2::new(at.left() + 16.0, at.center().y);
    let stroke = Stroke::new(1.8, sign);
    let line = |a: (f32, f32), b: (f32, f32)| {
        painter.line_segment([c + Vec2::new(a.0, a.1), c + Vec2::new(b.0, b.1)], stroke);
    };
    if keep {
        line((-5.0, 0.0), (-1.5, 3.5));
        line((-1.5, 3.5), (5.0, -3.5));
    } else {
        line((-4.0, -4.0), (4.0, 4.0));
        line((-4.0, 4.0), (4.0, -4.0));
    }
    painter.text(
        Pos2::new(c.x + 12.0, at.center().y),
        egui::Align2::LEFT_CENTER,
        name,
        egui::TextStyle::Button.resolve(ui.style()),
        words,
    );
    response
}
