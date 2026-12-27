//! The pattern's dots in the view: one per copy, at the seed's middle moved as the copy is.
//! A click on a dot skips that copy, a click on a hollow dot brings it back, as SolidWorks'
//! "Instances to skip" does. The places come from the inputs as they stand, so they are
//! there before the preview is built.

use collet_app_core::DisplayBody;
use collet_app_core::measure::{Curve, Shape, Surface};
use collet_core::expr::{EmptyScope, Expr};
use eframe::egui;
use glam::{DQuat, DVec3};
use serde_json::{Value, json};

use super::Editing;
use super::handles::plain_mm;
use crate::Model;
use crate::view3d::View3d;

/// How near, in points, a click has to come to a dot.
const REACH: f32 = 9.0;

/// More dots than this are not drawn.
const MAX_DOTS: usize = 200;

fn value<'a>(editing: &'a Editing, key: &str) -> Option<&'a Value> {
    let at = editing.kind.params.iter().position(|p| p.key == key)?;
    Some(&editing.values[at])
}

fn text<'a>(editing: &'a Editing, key: &str) -> Option<&'a str> {
    value(editing, key)?.as_str()
}

fn yes(editing: &Editing, key: &str) -> bool {
    text(editing, key) == Some("yes")
}

/// A count or an angle typed as a plain expression.
fn number(editing: &Editing, key: &str) -> Option<f64> {
    let expr = Expr::parse(text(editing, key)?).ok()?;
    Some(expr.eval(&EmptyScope).ok()?.value)
}

fn world(word: &str) -> Option<DVec3> {
    let (sign, axis) = match word.strip_prefix('-') {
        Some(rest) => (-1.0, rest),
        None => (1.0, word),
    };
    let unit = match axis {
        "x" => DVec3::X,
        "y" => DVec3::Y,
        "z" => DVec3::Z,
        _ => return None,
    };
    Some(unit * sign)
}

/// The positive way along an edge, as the feature takes it: the largest component positive.
fn positive(v: DVec3) -> DVec3 {
    let parts = v.to_array();
    let mut best = 0;
    for i in 1..3 {
        if parts[i].abs() > parts[best].abs() + 1e-9 {
            best = i;
        }
    }
    if parts[best] < 0.0 { -v } else { v }
}

fn point(value: &Value) -> Option<DVec3> {
    let a = value.as_array()?;
    Some(DVec3::new(
        a.first()?.as_f64()?,
        a.get(1)?.as_f64()?,
        a.get(2)?.as_f64()?,
    ))
}

/// A point and direction of the axis or edge picked in input `key`.
fn picked(model: &Model, editing: &Editing, key: &str) -> Option<(DVec3, DVec3)> {
    let entry = value(editing, key)?.as_array()?.first()?;
    if let Some(id) = entry["plane"].as_str() {
        let parts = model.display.as_ref()?.report["parts"].as_array()?;
        let features = parts.iter().filter_map(|p| p["features"].as_array());
        let plane = features.flatten().find(|f| f["id"] == id)?;
        let plane = &plane["sketch"]["plane"];
        return Some((point(&plane["origin"])?, point(&plane["x"])?));
    }
    let mut bare = entry.clone();
    bare.as_object_mut()?.remove("hint");
    let bodies: &[DisplayBody] = &editing.input;
    bodies
        .iter()
        .flat_map(|body| body.edges.iter().chain(&body.faces))
        .find(|entity| entity.is_referred_to_by(&bare))
        .and_then(|entity| match &entity.shape {
            Shape::Edge {
                curve: Curve::Line { dir },
                point,
                ..
            } => Some((DVec3::from_array(*point), positive(DVec3::from_array(*dir)))),
            Shape::Edge {
                curve: Curve::Circle { center, axis, .. },
                ..
            } => Some((
                DVec3::from_array(*center),
                positive(DVec3::from_array(*axis)),
            )),
            Shape::Face {
                surface: Surface::Plane { origin, normal },
                ..
            } => Some((DVec3::from_array(*origin), DVec3::from_array(*normal))),
            _ => None,
        })
}

/// The middle of the faces the seed made, by area.
fn seed_centre(editing: &Editing) -> Option<DVec3> {
    let whole = text(editing, "repeat") == Some("bodies");
    // Of a feature, the faces it made; of bodies, every face of the first one picked.
    let prefix = match whole {
        true => String::new(),
        false => format!("{}/", text(editing, "seed")?),
    };
    // The body is picked by a face and, when the part has several, by the body it is on: two
    // bodies of one feature share face names.
    let first = whole
        .then(|| value(editing, "bodies")?.get(0).cloned())
        .flatten()
        .and_then(|mut entry| {
            entry.as_object_mut()?.remove("hint");
            Some(entry)
        });
    let mut sum = DVec3::ZERO;
    let mut area = 0.0;
    let chosen = |body: &&collet_app_core::DisplayBody| {
        !whole
            || first
                .as_ref()
                .is_some_and(|entry| body.faces.iter().any(|f| f.is_referred_to_by(entry)))
    };
    for body in editing
        .input
        .iter()
        .filter(chosen)
        .take(if whole { 1 } else { usize::MAX })
    {
        for (triangle, face) in body.mesh.triangles.iter().zip(&body.mesh.triangle_face) {
            let of_seed = body
                .faces
                .get(face.0 as usize)
                .is_some_and(|f| f.name.starts_with(&prefix));
            if !of_seed {
                continue;
            }
            let [a, b, c] = triangle.map(|i| {
                body.mesh
                    .positions
                    .get(i as usize)
                    .map_or(DVec3::ZERO, |p| DVec3::from_array(*p))
            });
            let size = (b - a).cross(c - a).length() / 2.0;
            sum += (a + b + c) / 3.0 * size;
            area += size;
        }
    }
    (area > 0.0).then(|| sum / area)
}

/// The step of one direction of a linear pattern, over `count` instances.
fn step(model: &Model, editing: &Editing, suffix: &str, count: usize) -> Option<DVec3> {
    let key = |name: &str| format!("{name}{suffix}");
    let direction = picked(model, editing, &key("reference"))
        .map(|(_, dir)| dir)
        .or_else(|| world(text(editing, &key("direction"))?))?;
    let mut spacing = plain_mm(text(editing, &key("spacing"))?, editing.unit)?;
    if yes(editing, "equal") {
        spacing /= (count.max(2) - 1) as f64;
    }
    if yes(editing, &key("flip")) {
        spacing = -spacing;
    }
    Some(direction * spacing)
}

/// Every copy but the seed, with where it is.
fn copies(model: &Model, editing: &Editing) -> Option<Vec<([u32; 2], DVec3)>> {
    let centre = seed_centre(editing)?;
    let count = (number(editing, "count")?.round() as usize).clamp(1, MAX_DOTS);
    if text(editing, "kind") == Some("circular") {
        let (origin, axis) = picked(model, editing, "reference")
            .or_else(|| Some((DVec3::ZERO, world(text(editing, "axis")?)?)))?;
        // The angle field is in degrees unless it says otherwise.
        let typed = text(editing, "angle")?;
        let angle = Expr::parse(typed).ok()?.eval(&EmptyScope).ok()?;
        let total = if t_has_unit(typed) {
            angle.value
        } else {
            angle.value.to_radians()
        };
        let turn = if yes(editing, "per_instance") {
            total
        } else if total >= std::f64::consts::TAU - 1e-9 {
            total / count as f64
        } else {
            total / (count.max(2) - 1) as f64
        };
        let axis = axis.try_normalize()?;
        return Some(
            (1..count)
                .map(|i| {
                    let by = DQuat::from_axis_angle(axis, turn * i as f64);
                    ([i as u32, 0], origin + by * (centre - origin))
                })
                .collect(),
        );
    }
    let count2 = number(editing, "count2").map_or(1, |n| n.round().max(1.0) as usize);
    let count2 = count2.min(MAX_DOTS / count.max(1) + 1);
    let a = step(model, editing, "", count)?;
    let b = if count2 > 1 {
        step(model, editing, "2", count2)?
    } else {
        DVec3::ZERO
    };
    Some(
        (0..count2)
            .flat_map(|j| (0..count).map(move |i| [i as u32, j as u32]))
            .filter(|copy| *copy != [0, 0])
            .take(MAX_DOTS)
            .map(|[i, j]| ([i, j], centre + a * f64::from(i) + b * f64::from(j)))
            .collect(),
    )
}

/// True if an angle expression names its unit.
fn t_has_unit(text: &str) -> bool {
    text.contains("deg") || text.contains("rad")
}

/// The place of `copy` in the skip list.
fn skipped_at(list: &[Value], copy: [u32; 2]) -> Option<usize> {
    list.iter().position(|entry| {
        let [i, j] = copy;
        *entry == json!([i, j]) || (j == 0 && *entry == json!(i))
    })
}

/// True if `pos` is on a dot, so that a click there skips a copy and picks nothing.
pub(crate) fn takes_click(model: &Model, view: &View3d, rect: egui::Rect, pos: egui::Pos2) -> bool {
    let editing = model
        .editing
        .as_ref()
        .filter(|e| e.kind.type_name == "builtin/pattern" && dots_clickable(e));
    model.preview.on()
        && editing
            .and_then(|editing| copies(model, editing))
            .is_some_and(|copies| {
                copies
                    .iter()
                    .any(|(_, place)| pos.distance(view.on_screen(rect, *place)) <= REACH)
            })
}

/// A click while a direction or the seed is picked is a pick, not a skip. The bodies box
/// stays open all the while its dots are shown, so it does not count.
fn dots_clickable(editing: &Editing) -> bool {
    editing.picking.is_none_or(|at| {
        editing
            .kind
            .params
            .get(at)
            .is_some_and(|p| p.key == "bodies")
    })
}

/// Draws the dots and takes a click on one.
pub(super) fn over_view(
    painter: &egui::Painter,
    model: &mut Model,
    view: &View3d,
    response: &egui::Response,
    colour: egui::Color32,
) {
    let Some(editing) = &model.editing else {
        return;
    };
    let clicking = dots_clickable(editing);
    let Some(copies) = copies(model, editing) else {
        return;
    };
    let Some(at) = editing.kind.params.iter().position(|p| p.key == "skip") else {
        return;
    };
    let mut list = editing.values[at].as_array().cloned().unwrap_or_default();
    let rect = response.rect;
    let pointer = response.hover_pos();
    let mut hit = None;
    for (copy, place) in copies {
        let on = view.on_screen(rect, place);
        let hover = clicking && pointer.is_some_and(|p| p.distance(on) <= REACH);
        let radius = if hover { 6.0 } else { 4.0 };
        if skipped_at(&list, copy).is_some() {
            painter.circle_stroke(on, radius, egui::Stroke::new(1.5, colour));
        } else {
            painter.circle_filled(on, radius, colour);
        }
        if hover {
            hit = Some(copy);
        }
    }
    if let Some(copy) = hit.filter(|_| response.clicked()) {
        match skipped_at(&list, copy) {
            Some(found) => {
                list.remove(found);
            }
            None => list.push(match copy {
                [i, 0] => json!(i),
                [i, j] => json!([i, j]),
            }),
        }
        if let Some(editing) = &mut model.editing {
            editing.values[at] = Value::Array(list);
            editing.picks_changed();
        }
    }
}
