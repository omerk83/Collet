//! Snapping to the model while drawing (#589): the corners and edges that lie in the sketch
//! plane, and the corners off it where they project onto it (#685), as SolidWorks snaps to
//! them and ties the new geometry to them.
//!
//! What lies in the plane is offered to the aim as shapes with stand-in ids (`@0`, `@1`,
//! ...). When a click ties new geometry to one, the reference entity that follows that edge
//! or corner goes into the same `sketch.add`, so one undo takes back both.

use collet_app_core::measure::{Curve, Shape as Measured};
use glam::{DVec2, DVec3};
use serde_json::{Value, json};

use super::geometry::{Geom, Plane, Shape};
use super::tools;
use crate::Model;
use crate::view3d::View3d;

/// How far off the sketch plane still counts as lying in it, in millimetres.
const FLAT: f64 = 1e-6;

/// A corner or edge of the model that the pointer can snap to.
#[derive(Debug, Clone)]
pub(crate) struct Target {
    /// The selection that refers to it, as a reference entity stores it.
    of: Value,
    /// The shape it has in the sketch, with its stand-in id.
    pub shape: Shape,
}

/// The targets the open sketch can snap to: those in its plane and the corners off it, of
/// its own part, that no feature at or after the sketch made, and that it does not follow
/// already.
pub(crate) fn targets(model: &Model, view: &View3d, followed: &Value) -> Vec<Target> {
    let Some(editor) = &model.sketch.editor else {
        return Vec::new();
    };
    let later = later_features(model, &editor.part, &editor.sketch);
    let followed: Vec<&Value> = followed
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|e| e.get("reference"))
        .collect();
    let mut found = Vec::new();
    // Corners off the plane, with how far off they are.
    let mut beyond: Vec<(f64, String, Target)> = Vec::new();
    for (number, (entity, points)) in view.model_elements(&editor.part).into_iter().enumerate() {
        if entity.reference.is_null() || followed.contains(&&entity.reference) {
            continue;
        }
        let text = entity.reference.to_string();
        if later.iter().any(|id| text.contains(id.as_str())) {
            continue;
        }
        let target = |geom| Target {
            of: entity.reference.clone(),
            shape: Shape {
                id: format!("@{number}"),
                geom,
                construction: true,
                reference: true,
                follows: None,
            },
        };
        if let Some(geom) = in_plane(&editor.plane, &entity.shape, &points) {
            found.push(target(geom));
        } else if let (Measured::Point(_), Some(p)) = (&entity.shape, points.first()) {
            let (at, off) = projected(&editor.plane, p);
            beyond.push((off.abs(), text, target(Geom::Point(at))));
        }
    }
    // Of several corners behind one another, the nearest to the plane, and never one that
    // hides a corner in the plane. Ordered by what they are, not by how the kernel lists them.
    beyond.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    for (_, _, target) in beyond {
        let Geom::Point(at) = target.shape.geom else {
            continue;
        };
        let taken = found.iter().any(|t| match t.shape.geom {
            Geom::Point(p) => p.distance(at) <= FLAT,
            _ => false,
        });
        if !taken {
            found.push(target);
        }
    }
    found
}

/// Where a point of the model falls on the plane, and how far off it lies.
fn projected(plane: &Plane, p: &[f64; 3]) -> (DVec2, f64) {
    let from = DVec3::from_array(*p) - plane.origin;
    (
        DVec2::new(from.dot(plane.x), from.dot(plane.y())),
        from.dot(plane.normal),
    )
}

/// The ids of the sketch and of every feature after it, which it must not depend on.
fn later_features(model: &Model, part: &str, sketch: &str) -> Vec<String> {
    let Some(session) = &model.session else {
        return Vec::new();
    };
    let snapshot = session.working_snapshot();
    let features = snapshot
        .project
        .parts()
        .filter(|p| p.id.as_str() == part)
        .flat_map(|p| p.features.iter());
    features
        .map(|f| f.id.as_str().to_owned())
        .skip_while(|id| id != sketch)
        .collect()
}

/// What an edge or corner is in the sketch, if all of it lies in the sketch plane.
fn in_plane(plane: &Plane, shape: &Measured, points: &[[f64; 3]]) -> Option<Geom> {
    let flat = |p: &[f64; 3]| -> Option<DVec2> {
        let (at, off) = projected(plane, p);
        (off.abs() <= FLAT).then_some(at)
    };
    match shape {
        Measured::Point(_) => Some(Geom::Point(flat(points.first()?)?)),
        Measured::Edge {
            curve: Curve::Line { .. },
            ..
        } => Some(Geom::Line(flat(points.first()?)?, flat(points.last()?)?)),
        Measured::Edge {
            curve:
                Curve::Circle {
                    center,
                    axis,
                    radius,
                },
            length,
            ..
        } => {
            if DVec3::from_array(*axis).dot(plane.normal).abs() < 1.0 - 1e-9 {
                return None;
            }
            let center = flat(center)?;
            let whole = std::f64::consts::TAU * radius;
            if (length - whole).abs() <= 1e-6 * whole {
                return Some(Geom::Circle {
                    center,
                    radius: *radius,
                });
            }
            let from = flat(points.first()?)?;
            let to = flat(points.last()?)?;
            let middle = flat(points.get(points.len() / 2)?)?;
            // An arc goes counterclockwise from its start to its end.
            let turn = |p: DVec2| (from - center).angle_to(p - center).rem_euclid(TAU);
            let (from, to) = if turn(middle) <= turn(to) {
                (from, to)
            } else {
                (to, from)
            };
            Some(Geom::Arc { center, from, to })
        }
        _ => None,
    }
}

const TAU: f64 = std::f64::consts::TAU;

/// Replaces the stand-in ids in the `sketch.add` parameters of a click with reference
/// entities, which go in with it.
pub(crate) fn tie(params: &mut Value, targets: &[Target]) {
    let mut made: Vec<(String, String)> = Vec::new();
    let mut references = Vec::new();
    if let Some(constraints) = params.get_mut("constraints") {
        replace(constraints, &mut |stand_in| {
            if let Some((_, id)) = made.iter().find(|(s, _)| s == stand_in) {
                return Some(id.clone());
            }
            let target = targets.iter().find(|t| t.shape.id == stand_in)?;
            let id = tools::mint();
            let mut entity = tools::with_id(&id, target.shape.geom.clone());
            entity["construction"] = json!(true);
            entity["reference"] = target.of.clone();
            references.push(entity);
            made.push((stand_in.to_owned(), id.clone()));
            Some(id)
        });
    }
    if let Some(entities) = params.get_mut("entities").and_then(Value::as_array_mut) {
        entities.splice(0..0, references);
    }
}

/// Calls `real` on every `@` id in `value` (with or without a `.start` and the like) and
/// puts what it gives in its place.
fn replace(value: &mut Value, real: &mut impl FnMut(&str) -> Option<String>) {
    match value {
        Value::String(text) if text.starts_with('@') => {
            let (id, point) = match text.split_once('.') {
                Some((id, point)) => (id.to_owned(), format!(".{point}")),
                None => (text.clone(), String::new()),
            };
            if let Some(id) = real(&id) {
                *text = format!("{id}{point}");
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|v| replace(v, real)),
        Value::Object(map) => map.values_mut().for_each(|v| replace(v, real)),
        _ => {}
    }
}
