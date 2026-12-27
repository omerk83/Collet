//! The first dimension of a sketch scales the rest of it, as SolidWorks does: a rough
//! outline keeps its proportions instead of being squashed by the one side that is now
//! right.

use collet_core::Expr;
use collet_core::expr::EmptyScope;
use collet_core::units::Dim;
use glam::DVec2;
use serde_json::{Value, json};

use super::geometry::{Geom, Shape};
use super::measure::Measure;
use crate::Model;

/// The `moved` of the `sketch.add` that puts the first dimension `dimension`, set to
/// `value`, into the open sketch: every entity, scaled by what that dimension grows or
/// shrinks. Empty when this is not to be done: it is not the first dimension, it is an
/// angle, the value is not a plain length, or something holds the sketch where it is (the
/// model, a fixed point, text of a set height).
pub(super) fn to_first(model: &mut Model, dimension: &Value, value: &Value) -> Vec<Value> {
    let Some(contents) = super::contents(model) else {
        return Vec::new();
    };
    let held = contents
        .shapes
        .iter()
        .any(|s| s.reference || s.follows.is_some() || matches!(s.geom, Geom::Text { .. }));
    let fixed = contents
        .relations()
        .iter()
        .any(|c| c.get("fix").is_some() || c.get("on_edge").is_some());
    if held || fixed || !contents.dimension_list().is_empty() {
        return Vec::new();
    }
    let Some(measured) = Measure::of(dimension, &contents.shapes).filter(|m| !m.is_angle()) else {
        return Vec::new();
    };
    let Some(unit) = model
        .session
        .as_ref()
        .map(|s| s.working_snapshot().project.units.length)
    else {
        return Vec::new();
    };
    let wanted = value
        .as_str()
        .and_then(|text| Expr::parse(text).ok())
        .and_then(|e| e.eval_in(&EmptyScope, Dim::LENGTH, Some(unit), None).ok());
    let Some(wanted) = wanted else {
        return Vec::new();
    };
    let factor = wanted.value / measured.value();
    if !factor.is_finite() || factor <= 0.0 || (factor - 1.0).abs() < 1e-6 {
        return Vec::new();
    }
    // What is tied to the origin stays on it; else the sketch keeps its middle.
    let on_origin = contents
        .relations()
        .iter()
        .any(|c| c.to_string().contains("\"origin\""));
    let about = if on_origin {
        DVec2::ZERO
    } else {
        middle(&contents.shapes)
    };
    contents
        .shapes
        .iter()
        .map(|shape| {
            let mut item = json!({"id": shape.id});
            if let (Some(item), Value::Object(geom)) = (
                item.as_object_mut(),
                scaled(&shape.geom, about, factor).to_json(),
            ) {
                item.extend(geom);
            }
            item
        })
        .collect()
}

/// The middle of the box around the shapes.
fn middle(shapes: &[Shape]) -> DVec2 {
    let mut points = shapes.iter().flat_map(|s| s.geom.polyline());
    let Some(first) = points.next() else {
        return DVec2::ZERO;
    };
    let (low, high) = points.fold((first, first), |(low, high), p| (low.min(p), high.max(p)));
    (low + high) / 2.0
}

fn scaled(geom: &Geom, about: DVec2, factor: f64) -> Geom {
    let at = |p: DVec2| about + (p - about) * factor;
    match *geom {
        Geom::Point(p) => Geom::Point(at(p)),
        Geom::Line(a, b) => Geom::Line(at(a), at(b)),
        Geom::Circle { center, radius } => Geom::Circle {
            center: at(center),
            radius: radius * factor,
        },
        Geom::Arc { center, from, to } => Geom::Arc {
            center: at(center),
            from: at(from),
            to: at(to),
        },
        Geom::Ellipse {
            center,
            major,
            minor,
            trim,
        } => Geom::Ellipse {
            center: at(center),
            major: at(major),
            minor: at(minor),
            trim,
        },
        Geom::Spline(ref through, closed, trim) => {
            Geom::Spline(through.iter().map(|p| at(*p)).collect(), closed, trim)
        }
        // Text is left where and as it is; a sketch with any is not scaled.
        Geom::Text { .. } => geom.clone(),
    }
}
