//! The left pane while a sketch is open, as in the owner's design: the sketch's name and what
//! the tool wants, then cards for what is selected, the relations it can take and has,
//! options and parameters.

use eframe::egui;
use egui::{Pos2, Rect, Stroke, StrokeKind, Vec2};
use serde_json::{Value, json};

use super::geometry::{Geom, Shape};
use super::tools::Tool;
use super::{
    Contents, Definition, describe, dimension, edit, entities_of, marks, measure, relations, text,
};
use crate::Model;
use crate::property::theme::{self, CARD, CONTROL};
use crate::property::widgets;

/// Draws the pane for the open sketch.
pub(super) fn show(ui: &mut egui::Ui, model: &mut Model, contents: &Contents) {
    header(ui, model);
    if model
        .sketch
        .editor
        .as_ref()
        .is_some_and(|e| e.editing.is_some())
    {
        edit::panel(ui, model);
    }
    if let Some(drawing) = model
        .sketch
        .editor
        .as_mut()
        .and_then(|e| e.drawing.as_mut())
        && drawing.tool == Tool::Text
    {
        drawing.text.show(ui);
    }
    if let Some(message) = &contents.message {
        let message = crate::names::readable(model, message);
        if contents.definition == Definition::Over {
            widgets::banner(ui, &message);
        } else {
            ui.colored_label(ui.visuals().warn_fg_color, message);
        }
    }
    let Some(editor) = &model.sketch.editor else {
        return;
    };
    let selected = editor.selected.clone();
    if let Some(relation) = editor.relation.clone() {
        marks::panel(ui, model, contents, &relation);
    }
    if selected.is_empty() {
        return;
    }
    chips(ui, model, contents, &selected);
    // A dimension or a text is picked to be changed: its fields come first, not below
    // the fold.
    let to_change = selected.iter().any(|id| {
        contents.dimension_list().iter().any(|d| d["id"] == *id)
            || contents
                .shapes
                .iter()
                .any(|s| s.id == *id && matches!(s.geom, Geom::Text { .. }))
    });
    if to_change {
        parameters(ui, model, contents, &selected);
    }
    add_relations(ui, model, contents, &selected);
    existing(ui, model, contents, &selected);
    options(ui, model, contents, &selected);
    if !to_change {
        parameters(ui, model, contents, &selected);
    }
    if ui.button("Delete selected").clicked() {
        model.remove_selected();
    }
}

/// The sketch's name, then the tool in use and what it wants.
fn header(ui: &mut egui::Ui, model: &Model) {
    let Some(editor) = &model.sketch.editor else {
        return;
    };
    let t = theme::tokens(ui);
    ui.strong(&editor.name);
    if let Some(drawing) = &editor.drawing {
        ui.strong(drawing.tool.label());
        ui.colored_label(t.muted, drawing.tool.prompt(drawing.placed.len()));
        ui.colored_label(t.muted, "Hold Ctrl to place a point without snapping.");
    } else if let Some(dimensioning) = &editor.dimensioning {
        ui.strong("Smart Dimension");
        ui.colored_label(
            t.muted,
            if dimensioning.picks.is_empty() {
                "Click a line, a circle, an arc, a point or an edge of the model."
            } else {
                "Click a second entity or point, or click where the dimension goes."
            },
        );
    } else if editor.editing.is_none() {
        ui.strong("Select");
        ui.colored_label(
            t.muted,
            "Click entities to add relations, or choose a tool on the Sketch tab.",
        );
    }
}

/// What is selected, as chips; the cross on one takes it out of the selection.
fn chips(ui: &mut egui::Ui, model: &mut Model, contents: &Contents, selected: &[String]) {
    let names = crate::names::Names::of(model);
    let mut drop = None;
    widgets::group(ui, "Selected Entities", |ui| {
        let t = theme::tokens(ui);
        ui.horizontal_wrapped(|ui| {
            for reference in selected {
                let words = names
                    .name(reference)
                    .unwrap_or_else(|| describe(contents, reference));
                egui::Frame::NONE
                    .fill(t.accent_light)
                    .stroke(Stroke::new(1.0, t.accent))
                    .corner_radius(CONTROL)
                    .inner_margin(egui::Margin::symmetric(6, 0))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(&words);
                            let name = format!("Remove {words} from the selection");
                            if widgets::mark(ui, false, &name, true, 14.0) {
                                drop = Some(reference.clone());
                            }
                        });
                    });
            }
        });
        let count = selected.len();
        let noun = if count == 1 { "entity" } else { "entities" };
        ui.colored_label(t.muted, format!("{count} {noun} selected"));
    });
    if let Some(dropped) = drop
        && let Some(editor) = &mut model.sketch.editor
    {
        editor.selected.retain(|s| *s != dropped);
    }
}

/// The relations the selection can take.
fn add_relations(ui: &mut egui::Ui, model: &mut Model, contents: &Contents, selected: &[String]) {
    let offers = relations::offers(selected, &contents.shapes, contents.relations());
    if offers.is_empty() {
        return;
    }
    let mut chosen = None;
    widgets::group(ui, "Add Relations", |ui| {
        ui.horizontal_wrapped(|ui| {
            for offer in &offers {
                if relation_button(ui, offer.name).clicked() {
                    chosen = Some(offer.constraints.clone());
                }
            }
        });
    });
    if let Some(constraints) = chosen {
        model.add_to_sketch(json!({ "constraints": constraints }));
    }
}

/// A button with the relation's sign before its name.
fn relation_button(ui: &mut egui::Ui, name: &str) -> egui::Response {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let ink = ui.visuals().text_color();
    let galley = ui.painter().layout_no_wrap(name.to_owned(), font, ink);
    let size = egui::vec2(galley.size().x + 30.0, 24.0);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    let visuals = ui.style().interact(&response);
    ui.painter().rect(
        rect,
        visuals.corner_radius,
        visuals.weak_bg_fill,
        visuals.bg_stroke,
        StrokeKind::Inside,
    );
    let sign_at = Pos2::new(rect.left() + 13.0, rect.center().y);
    sign(
        ui.painter(),
        sign_at,
        name,
        Stroke::new(1.3, theme::tokens(ui).accent),
    );
    let words = Pos2::new(rect.left() + 23.0, rect.center().y - galley.size().y / 2.0);
    ui.painter().galley(words, galley, ink);
    response
}

/// The small sign of a relation, ten points across, around `c`.
fn sign(painter: &egui::Painter, c: Pos2, name: &str, stroke: Stroke) {
    let line = |a: (f32, f32), b: (f32, f32)| {
        painter.line_segment([c + Vec2::new(a.0, a.1), c + Vec2::new(b.0, b.1)], stroke);
    };
    match name {
        "Horizontal" => line((-5.0, 0.0), (5.0, 0.0)),
        "Vertical" => line((0.0, -5.0), (0.0, 5.0)),
        "Collinear" => {
            line((-5.0, 4.0), (-1.0, 1.0));
            line((1.0, -1.0), (5.0, -4.0));
        }
        "Parallel" => {
            line((-5.0, 3.0), (1.0, -5.0));
            line((-1.0, 5.0), (5.0, -3.0));
        }
        "Perpendicular" => {
            line((-5.0, 4.0), (5.0, 4.0));
            line((0.0, 4.0), (0.0, -5.0));
        }
        "Equal" => {
            line((-5.0, -2.0), (5.0, -2.0));
            line((-5.0, 2.0), (5.0, 2.0));
        }
        "Coincident" => {
            painter.circle_stroke(c, 4.0, stroke);
            painter.circle_filled(c, 1.5, stroke.color);
        }
        "Midpoint" => {
            line((-5.0, 0.0), (5.0, 0.0));
            painter.circle_filled(c, 2.0, stroke.color);
        }
        "Tangent" => {
            painter.circle_stroke(c + Vec2::new(0.0, 1.5), 3.5, stroke);
            line((-5.0, -2.0), (5.0, -2.0));
        }
        "Concentric" => {
            painter.circle_stroke(c, 5.0, stroke);
            painter.circle_stroke(c, 2.0, stroke);
        }
        "Symmetric" => {
            line((0.0, -5.0), (0.0, 5.0));
            line((-4.0, -3.0), (-4.0, 3.0));
            line((4.0, -3.0), (4.0, 3.0));
        }
        _ => {
            painter.rect_stroke(
                Rect::from_center_size(c, Vec2::splat(7.0)),
                1,
                stroke,
                StrokeKind::Middle,
            );
        }
    }
}

/// The relations and dimensions on what is selected, each with its cross.
fn existing(ui: &mut egui::Ui, model: &mut Model, contents: &Contents, selected: &[String]) {
    let names = crate::names::Names::of(model);
    let mut rows: Vec<(String, String, String)> = Vec::new();
    for item in contents.relations().iter().chain(contents.dimension_list()) {
        let Some(id) = item["id"].as_str() else {
            continue;
        };
        if !selected.iter().any(|s| relations::touches(item, s)) {
            continue;
        }
        let name = match relations::rule(item) {
            Some(rule) if item.get("value").is_none() && item.get("driven").is_none() => {
                relations::name(rule).to_owned()
            }
            _ if item.get("driven").is_some() => "Driven dimension".to_owned(),
            _ => format!("Dimension {}", item["value"].as_str().unwrap_or_default()),
        };
        rows.push((id.to_owned(), name, ties(&names, item)));
    }
    if rows.is_empty() {
        return;
    }
    let current = model
        .sketch
        .editor
        .as_ref()
        .and_then(|e| e.relation.clone());
    let mut delete = None;
    let mut chosen = None;
    widgets::group(ui, "Existing Relations", |ui| {
        let t = theme::tokens(ui);
        for (id, name, ties) in &rows {
            egui::Frame::NONE
                .stroke(Stroke::new(1.0, t.border))
                .corner_radius(CARD)
                .inner_margin(egui::Margin::symmetric(6, 1))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        if marks::is_relation(contents, id) {
                            let on = current.as_deref() == Some(id.as_str());
                            if ui.selectable_label(on, name).clicked() {
                                chosen = Some(id.clone());
                            }
                        } else {
                            ui.label(name);
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if widgets::mark(ui, false, "Delete", true, 16.0) {
                                delete = Some(id.clone());
                            }
                            if !ties.is_empty() {
                                ui.add(
                                    egui::Label::new(egui::RichText::new(ties).color(t.muted))
                                        .truncate(),
                                );
                            }
                        });
                    });
                });
        }
    });
    if let Some(id) = delete {
        model.remove_item(&id);
    } else if let Some(id) = chosen
        && let Some(editor) = &mut model.sketch.editor
    {
        editor.relation = Some(id);
    }
}

/// The names of what a relation ties: `Line 1, Line 2`.
fn ties(names: &crate::names::Names, item: &Value) -> String {
    let mut all: Vec<String> = Vec::new();
    for reference in relations::references(item) {
        let entity = reference.split_once('.').map_or(&*reference, |(e, _)| e);
        let name = match entity {
            "origin" => Some("Origin".to_owned()),
            _ => names.name(entity),
        };
        if let Some(name) = name
            && !all.contains(&name)
        {
            all.push(name);
        }
    }
    all.join(", ")
}

/// For construction.
fn options(ui: &mut egui::Ui, model: &mut Model, contents: &Contents, selected: &[String]) {
    let entities: Vec<&Shape> = entities_of(selected)
        .iter()
        .filter_map(|id| contents.shapes.iter().find(|s| s.id == *id))
        .collect();
    if entities.is_empty() {
        return;
    }
    let mut construction = entities.iter().all(|s| s.construction);
    let mut clicked = false;
    widgets::group(ui, "Options", |ui| {
        clicked = widgets::check(ui, &mut construction, "For construction").clicked();
    });
    if clicked {
        model.set_construction(construction);
    }
}

/// The value of a picked dimension, the fields of a picked text, and the size of a single
/// line, arc or circle.
fn parameters(ui: &mut egui::Ui, model: &mut Model, contents: &Contents, selected: &[String]) {
    let shape = match selected {
        [id] => contents.shapes.iter().find(|s| s.id == *id),
        _ => None,
    };
    let dimension_picked = selected
        .iter()
        .any(|id| contents.dimension_list().iter().any(|d| d["id"] == *id));
    let unit = model.length_unit();
    let long = |v: f64| format!("{} {}", measure::length(v, unit), unit.symbol());
    let mut read: Vec<(&str, String)> = Vec::new();
    match shape.map(|s| &s.geom) {
        Some(Geom::Line(a, b)) => {
            let along = *b - *a;
            read.push(("Length", long(along.length())));
            let angle = along.y.atan2(along.x).to_degrees().rem_euclid(360.0);
            read.push(("Angle", format!("{angle:.1}\u{b0}")));
        }
        Some(Geom::Circle { radius, .. }) => read.push(("Radius", long(*radius))),
        Some(Geom::Arc { center, from, .. }) => {
            read.push(("Radius", long(center.distance(*from))));
        }
        _ => {}
    }
    let text = matches!(shape.map(|s| &s.geom), Some(Geom::Text { .. }));
    if !dimension_picked && !text && read.is_empty() {
        return;
    }
    widgets::group(ui, "Parameters", |ui| {
        dimension::panel(ui, model, contents, selected);
        text::panel(ui, model, contents, selected);
        let muted = theme::tokens(ui).muted;
        for (name, value) in &read {
            ui.colored_label(muted, format!("{name}: {value}"));
        }
    });
}
