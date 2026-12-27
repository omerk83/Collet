//! The axis of a Revolve picked in the view (round 5, R5-4): while the panel is open the
//! profile's sketch is drawn in its plane, hovering one of its lines lights it, and a click
//! sets `axis.line`. The list in the panel stays as the second way; both write the same
//! input, so the preview follows either.

use eframe::egui;
use serde_json::json;

use super::{Editing, ParamKind};
use crate::Model;
use crate::sketch::geometry::{Geom, Plane, Shape};
use crate::sketch::{self, Definition};
use crate::view3d::View3d;

/// How near, in points, the pointer has to come to a line to light it.
const REACH: f32 = 8.0;

/// The input that takes a line of the sketch, and the sketch chosen for the profile.
fn target(editing: &Editing) -> Option<(usize, String)> {
    let (index, profile) =
        editing
            .kind
            .params
            .iter()
            .enumerate()
            .find_map(|(i, p)| match &p.kind {
                ParamKind::SketchLine { profile } => Some((i, profile.clone())),
                _ => None,
            })?;
    let at = editing.kind.params.iter().position(|p| p.key == profile)?;
    let sketch = editing.values[at]["sketch"].as_str()?.to_owned();
    Some((index, sketch))
}

/// True while the view picks an axis: a panel with a line input, whose sketch is built.
pub(crate) fn picking(model: &Model) -> bool {
    let Some(editing) = &model.editing else {
        return false;
    };
    // Face picking (a fillet) and sketching have the view to themselves.
    if editing.picking.is_some() || model.sketch.open() {
        return false;
    }
    target(editing)
        .is_some_and(|(_, sketch)| sketch::solved(model, &editing.part, &sketch).is_some())
}

/// The distance from `p` to the segment `a`–`b`, on screen.
fn distance(p: egui::Pos2, a: egui::Pos2, b: egui::Pos2) -> f32 {
    let ab = b - a;
    let length = ab.length_sq();
    let t = if length < 1e-6 {
        0.0
    } else {
        ((p - a).dot(ab) / length).clamp(0.0, 1.0)
    };
    (p - (a + ab * t)).length()
}

/// The line of `shapes` nearest the pointer, within reach.
fn nearest(
    view: &View3d,
    rect: egui::Rect,
    plane: &Plane,
    shapes: &[Shape],
    pointer: egui::Pos2,
) -> Option<String> {
    shapes
        .iter()
        .filter_map(|shape| match shape.geom {
            Geom::Line(a, b) => {
                let [a, b] = [a, b].map(|p| view.on_screen(rect, plane.at(p)));
                Some((distance(pointer, a, b), &shape.id))
            }
            _ => None,
        })
        .filter(|(d, _)| *d <= REACH)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, id)| id.clone())
}

/// Draws the profile's sketch over the view, lights the line under the pointer and the
/// axis already chosen, and takes a click on a line as the axis.
pub(crate) fn overlay(
    model: &mut Model,
    view: &View3d,
    response: &egui::Response,
    painter: &egui::Painter,
    pointer: Option<egui::Pos2>,
    dark: bool,
) {
    let Some(editing) = &model.editing else {
        return;
    };
    let Some((index, sketch)) = target(editing) else {
        return;
    };
    let Some((plane, shapes)) = sketch::solved(model, &editing.part, &sketch) else {
        return;
    };
    let chosen = editing.values[index]["line"].as_str().map(str::to_owned);
    let rect = response.rect;
    let hover = pointer.and_then(|pos| nearest(view, rect, &plane, &shapes, pos));
    let lit = sketch::draw_lit(dark);
    let plain = sketch::colour(Definition::Fully, dark);
    for shape in &shapes {
        let is_chosen = chosen.as_deref() == Some(shape.id.as_str());
        let is_hover = hover.as_deref() == Some(shape.id.as_str());
        let stroke = match (is_chosen, is_hover) {
            (true, _) => egui::Stroke::new(3.5, lit),
            (false, true) => egui::Stroke::new(3.0, lit.gamma_multiply(0.7)),
            _ => egui::Stroke::new(1.5, plain),
        };
        let points: Vec<egui::Pos2> = shape
            .geom
            .polyline()
            .into_iter()
            .map(|p| view.on_screen(rect, plane.at(p)))
            .collect();
        if shape.construction && !is_chosen && !is_hover {
            sketch::dash_dot(painter, &points, stroke);
        } else if let [only] = points[..] {
            painter.circle_filled(only, 3.0, stroke.color);
        } else {
            painter.add(egui::Shape::line(points, stroke));
        }
    }
    if let Some(id) = hover {
        response.ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
        if response.clicked()
            && let Some(editing) = &mut model.editing
        {
            editing.values[index] = json!({"line": id});
        }
    }
}
