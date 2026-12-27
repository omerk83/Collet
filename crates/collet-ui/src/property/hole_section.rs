//! The drawing of a hole's section in the Hole panel. For a table size it shows the sizes;
//! for custom dimensions each size is a field on the drawing, where it is measured.

use std::time::Instant;

use collet_app_core::{HoleDims, hole_dims};
use eframe::egui;
use egui::{Color32, Pos2, Rect, Role, Stroke, WidgetInfo};
use serde_json::json;

use super::{Editing, theme};
use crate::names::Names;

/// The height of a size's field on the drawing.
const FIELD: f32 = 20.0;

/// The section of the hole the table gives, with its diameters and depths.
pub(super) fn table(ui: &mut egui::Ui, dims: HoleDims, (symbol, per): (&str, f64)) {
    // The numbers are written in the part's units, as its dimensions are.
    let places = if symbol == "mm" { 2 } else { 3 };
    let shown = |mm: f64| format!("{:.places$}", mm / per);
    let width = drawing_width(ui);
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 130.0), egui::Sense::hover());
    let mut words = format!("Ø{}", shown(dims.diameter));
    if let Some((d, deep)) = dims.bore {
        words = format!("{words}, counterbore Ø{} x {}", shown(d), shown(deep));
    }
    if let Some((d, angle)) = dims.sink {
        words = format!("{words}, countersink Ø{} at {angle}°", shown(d));
    }
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &words));
    let at = outline(ui, rect, dims, 0.5, (20.0, 24.0));
    let ink = ui.visuals().text_color();
    let text = |pos: Pos2, align: egui::Align2, words: String, color: Color32| {
        let font = egui::FontId::proportional(11.0);
        ui.painter().text(pos, align, words, font, color);
    };
    let widest = at.widest;
    text(
        Pos2::new(at.x, at.top - 13.0),
        egui::Align2::CENTER_CENTER,
        format!("Ø{}", shown(widest)),
        ink,
    );
    if widest > dims.diameter {
        text(
            Pos2::new(at.x, at.bottom + 17.0),
            egui::Align2::CENTER_CENTER,
            format!("Ø{}", shown(dims.diameter)),
            ink,
        );
    }
    if let Some((_, deep)) = dims.bore {
        text(
            Pos2::new(at.x + at.half + 9.0, at.top + at.deep / 2.0),
            egui::Align2::LEFT_CENTER,
            shown(deep),
            ink,
        );
    }
}

/// The section of a custom hole, drawn as its fields stand, with the fields on it.
pub(super) fn custom(ui: &mut egui::Ui, editing: &mut Editing, names: &Names) {
    let kind = text_of(editing, "kind");
    let kind = if kind.is_empty() { "simple" } else { &kind };
    // What the fields do not say (empty, or an expression) is drawn as an M6 would be.
    let Some(mut dims) = hole_dims(kind, "M6", "normal") else {
        return;
    };
    let per = editing.unit.scale();
    let value = |key: &str, or: f64| number(&text_of(editing, key), per).unwrap_or(or);
    dims.diameter = value("diameter", dims.diameter);
    if let Some((d, deep)) = dims.bore {
        dims.bore = Some((value("bore_diameter", d), value("bore_depth", deep)));
    }
    if let Some((d, angle)) = dims.sink {
        dims.sink = Some((
            value("sink_diameter", d),
            number(&text_of(editing, "sink_angle"), 1.0)
                .unwrap_or(angle)
                .clamp(20.0, 160.0),
        ));
    }
    let width = drawing_width(ui);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 164.0), egui::Sense::hover());
    let at = outline(ui, rect, dims, 0.36, (FIELD + 10.0, FIELD + 14.0));
    let middle =
        |x: f32, y: f32, w: f32| Rect::from_center_size(Pos2::new(x, y), [w, FIELD].into());
    let above = middle(at.x, at.top - 6.0 - FIELD / 2.0, 70.0);
    let inside = middle(at.x, rect.bottom() - FIELD / 2.0, 70.0);
    let left = at.x + at.half + 8.0;
    let beside = Rect::from_min_max(
        Pos2::new(left, at.top + 6.0),
        Pos2::new((left + 76.0).min(rect.right()), at.top + 6.0 + FIELD),
    );
    let places: &[(&str, Rect)] = match (dims.bore, dims.sink) {
        (Some(_), _) => &[
            ("bore_diameter", above),
            ("bore_depth", beside),
            ("diameter", inside),
        ],
        (None, Some(_)) => &[
            ("sink_diameter", above),
            ("sink_angle", beside),
            ("diameter", inside),
        ],
        (None, None) => &[("diameter", above)],
    };
    for &(key, place) in places {
        field(ui, editing, names, key, place);
    }
}

/// The field of input `key`, at `place`.
fn field(ui: &mut egui::Ui, editing: &mut Editing, names: &Names, key: &str, place: Rect) {
    let Some(index) = editing.kind.params.iter().position(|p| p.key == key) else {
        return;
    };
    let param = &editing.kind.params[index];
    let (label, help) = (param.label.clone(), names.readable(&param.help));
    let before = editing.values[index]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let mut text = before.clone();
    let edit = ui
        .put(
            place,
            egui::TextEdit::singleline(&mut text)
                .id_salt(("length", key))
                .align(egui::Align2::CENTER_CENTER),
        )
        .on_hover_text(format!(
            "{label}. {help}\nA value (12 mm), or an expression (width / 2 + 3 mm)."
        ));
    edit.widget_info(|| {
        let mut info = WidgetInfo::text_edit(true, &before, &text, "");
        info.label = Some(label.clone());
        info
    });
    if edit.changed() {
        editing.typed_at = Some(Instant::now());
        editing.values[index] = json!(text);
    }
}

fn text_of(editing: &Editing, key: &str) -> String {
    let at = editing.kind.params.iter().position(|p| p.key == key);
    at.and_then(|at| editing.values[at].as_str())
        .unwrap_or_default()
        .to_owned()
}

/// The number of a plain value such as `6.6 mm` or `0.25 in`, in millimetres or degrees;
/// a number with no unit is `bare` of them. `None` for anything else.
fn number(text: &str, bare: f64) -> Option<f64> {
    let text = text.trim();
    let end = text
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(text.len());
    let factor = match text[end..].trim() {
        "" => bare,
        "mm" | "deg" => 1.0,
        "cm" => 10.0,
        "in" => 25.4,
        _ => return None,
    };
    let value = text[..end].parse::<f64>().ok()? * factor;
    (value > 0.0).then_some(value)
}

fn drawing_width(ui: &egui::Ui) -> f32 {
    ui.available_width().min(ui.clip_rect().width()).min(240.0)
}

/// Where an outline was drawn.
struct Outline {
    /// Its axis.
    x: f32,
    top: f32,
    bottom: f32,
    /// The widest diameter, and half of it on screen.
    widest: f64,
    half: f32,
    /// How deep the counterbore or countersink goes on screen.
    deep: f32,
}

/// Draws the section as a drawing has it: hatched material, the walls, the axis, and the
/// dimension lines of the diameters and of a counterbore's depth. The widest diameter
/// takes `share` of the width.
fn outline(
    ui: &egui::Ui,
    rect: Rect,
    dims: HoleDims,
    share: f64,
    (head, foot): (f32, f32),
) -> Outline {
    let width = rect.width();
    let widest = dims
        .bore
        .or(dims.sink)
        .map_or(dims.diameter, |(d, _)| d)
        .max(dims.diameter);
    // A counterbore leaves room below it.
    let bore = dims.bore.map_or(0.0, |(_, deep)| deep);
    let across = f64::from(width) * share / widest;
    let scale = if bore > 0.0 {
        across.min(46.0 / bore) as f32
    } else {
        across as f32
    };
    let (x, top, bottom) = (rect.center().x, rect.top() + head, rect.bottom() - foot);
    let half = |d: f64| (d as f32) * scale / 2.0;
    let (r, wide) = (half(dims.diameter), half(widest));
    let room = bottom - top - 16.0;
    // How far down the step or the cone goes.
    let deep = match (dims.bore, dims.sink) {
        (Some((_, deep)), _) => (deep as f32 * scale).min(room),
        (None, Some((d, angle))) => {
            let slope = (angle / 2.0).to_radians().tan() as f32;
            ((half(d) - r) / slope).clamp(0.0, room)
        }
        (None, None) => 0.0,
    };
    // Half the hole's width at `down` below the face.
    let wall = |down: f32| {
        if down >= deep {
            r
        } else if dims.bore.is_some() {
            wide
        } else {
            wide - (wide - r) * down / deep
        }
    };
    let t = theme::tokens(ui);
    let edge = width * 0.46;
    let painter = ui.painter();
    hatch(painter, x, top, bottom, edge, &wall, t.border_strong);
    let ink = Stroke::new(1.5, t.text);
    let mouth = if dims.bore.or(dims.sink).is_some() {
        wide
    } else {
        r
    };
    for side in [-1.0_f32, 1.0] {
        let at = |dx: f32, down: f32| Pos2::new(x + side * dx, top + down);
        let mut line = vec![at(r, bottom - top)];
        if dims.bore.is_some() {
            line.extend([at(r, deep), at(mouth, deep)]);
        } else if dims.sink.is_some() {
            line.push(at(r, deep));
        }
        line.extend([at(mouth, 0.0), at(edge, 0.0)]);
        painter.add(egui::Shape::line(line, ink));
        painter.line_segment([at(r, bottom - top), at(edge, bottom - top)], ink);
    }
    let thin = Stroke::new(1.0, t.muted);
    painter.extend(egui::Shape::dashed_line(
        &[Pos2::new(x, top - 2.0), Pos2::new(x, bottom + 3.0)],
        thin,
        7.0,
        3.0,
    ));
    // The diameter at the face, above it.
    across_line(painter, x, wide, top - 5.0, top, thin);
    if widest > dims.diameter {
        // The hole's own, below the part.
        across_line(painter, x, r, bottom + 9.0, bottom, thin);
    }
    if dims.bore.is_some() {
        let line = x + wide + 4.0;
        for y in [top, top + deep] {
            painter.hline(x + wide..=line + 3.0, y, thin);
        }
        painter.vline(line, top..=top + deep, thin);
        for (tip, back) in [(top, 5.0), (top + deep, -5.0)] {
            arrow(
                painter,
                Pos2::new(line, tip),
                egui::vec2(0.0, back),
                t.muted,
            );
        }
    }
    Outline {
        x,
        top,
        bottom,
        widest,
        half: wide,
        deep,
    }
}

/// A dimension line from one side of the axis to the other at height `y`, with extension
/// lines from `from`.
fn across_line(painter: &egui::Painter, x: f32, half: f32, y: f32, from: f32, stroke: Stroke) {
    painter.hline(x - half..=x + half, y, stroke);
    for side in [-1.0_f32, 1.0] {
        let end = x + side * half;
        painter.line_segment([Pos2::new(end, from), Pos2::new(end, y)], stroke);
        let back = egui::vec2(-side * 5.0, 0.0);
        arrow(painter, Pos2::new(end, y), back, stroke.color);
    }
}

/// An arrow head with its tip at `tip` and its length along `back`.
fn arrow(painter: &egui::Painter, tip: Pos2, back: egui::Vec2, color: Color32) {
    let side = egui::vec2(-back.y, back.x) * 0.4;
    painter.add(egui::Shape::convex_polygon(
        vec![tip, tip + back + side, tip + back - side],
        color,
        Stroke::NONE,
    ));
}

/// Section lines at 45 degrees over the material: outside the hole's wall, inside `edge`.
fn hatch(
    painter: &egui::Painter,
    x: f32,
    top: f32,
    bottom: f32,
    edge: f32,
    wall: &impl Fn(f32) -> f32,
    color: Color32,
) {
    let stroke = Stroke::new(1.0, color);
    let mut start = x - edge + top;
    while start < x + edge + bottom {
        // Along the line `px + py = start`, the runs that lie in the material.
        let mut run: Option<(Pos2, Pos2)> = None;
        let mut y = top;
        while y <= bottom {
            let px = start - y;
            let off = (px - x).abs();
            if off <= edge && off >= wall(y - top) {
                let here = Pos2::new(px, y);
                run = Some((run.map_or(here, |(first, _)| first), here));
            } else if let Some((first, last)) = run.take() {
                painter.line_segment([first, last], stroke);
            }
            y += 1.0;
        }
        if let Some((first, last)) = run {
            painter.line_segment([first, last], stroke);
        }
        start += 8.0;
    }
}

#[cfg(test)]
mod tests {
    use super::number;

    #[test]
    fn plain_values_are_read_for_the_drawing() {
        assert_eq!(number("6.6 mm", 1.0), Some(6.6));
        assert_eq!(
            number("2", 25.4),
            Some(50.8),
            "a bare number is in the part's unit"
        );
        assert_eq!(number("0.5in", 1.0), Some(12.7));
        assert_eq!(number("90 deg", 1.0), Some(90.0));
        assert_eq!(number("width / 2", 1.0), None);
        assert_eq!(number("2 * 3 mm", 1.0), None);
    }
}
