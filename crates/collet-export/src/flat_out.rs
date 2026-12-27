//! A sheet metal flat pattern written as DXF, for a laser, punch or router.
//!
//! The cut boundary is on the layer `OUTLINE`; bend centre lines are on `BEND_UP` and
//! `BEND_DOWN` (the way the flange folds, seen from this side), dashed, so that a machine can
//! be told to mark or skip them. Lengths are in the document's unit.

use std::f64::consts::{FRAC_PI_2, TAU};

use collet_core::units::Unit;
use collet_kernel_api::{FlatCurve, FlatPattern};
use dxf::Drawing;
use dxf::Point;
use dxf::entities::{EntityType, Line};
use dxf::enums::{AcadVersion, Units};
use dxf::tables::{Layer, LineType};

use crate::ExportError;
use crate::dxf_out::{add, arc, point, polyline};

const OUTLINE: &str = "OUTLINE";
const BEND_UP: &str = "BEND_UP";
const BEND_DOWN: &str = "BEND_DOWN";
const DASHED: &str = "CENTER";

fn angle_within(angle: f64, start: f64, sweep: f64) -> bool {
    let from = if sweep >= 0.0 { start } else { start + sweep };
    (angle - from).rem_euclid(TAU) <= sweep.abs()
}

/// The points that bound a curve: its ends and, for an arc, where it turns back.
fn extremes(curve: &FlatCurve) -> Vec<[f64; 2]> {
    match curve {
        FlatCurve::Line { from, to } => vec![*from, *to],
        FlatCurve::Polyline(points) => points.clone(),
        FlatCurve::Arc {
            center,
            radius,
            start,
            sweep,
        } => {
            let at = |a: f64| [center[0] + radius * a.cos(), center[1] + radius * a.sin()];
            let mut out = vec![at(*start), at(start + sweep)];
            out.extend(
                (0..4)
                    .map(|quarter| f64::from(quarter) * FRAC_PI_2)
                    .filter(|a| angle_within(*a, *start, *sweep))
                    .map(at),
            );
            out
        }
    }
}

/// The smallest and largest corner of the blank, millimetres; `None` if it has no outline.
pub fn flat_bounds(pattern: &FlatPattern) -> Option<([f64; 2], [f64; 2])> {
    pattern
        .edges
        .iter()
        .flat_map(|e| extremes(&e.curve))
        .fold(None, |found, p| {
            let (low, high) = found.unwrap_or((p, p));
            Some((
                [low[0].min(p[0]), low[1].min(p[1])],
                [high[0].max(p[0]), high[1].max(p[1])],
            ))
        })
}

fn dxf_units(unit: Unit) -> Result<Units, ExportError> {
    Ok(match unit {
        Unit::Mm => Units::Millimeters,
        Unit::Cm => Units::Centimeters,
        Unit::M => Units::Meters,
        Unit::Um => Units::Microns,
        Unit::In => Units::Inches,
        Unit::Ft => Units::Feet,
        _ => return Err(ExportError::Unit(unit.symbol())),
    })
}

/// `pattern` as a DXF file (R2000) in `unit`, its lower left corner at the origin.
pub fn flat_dxf(pattern: &FlatPattern, unit: Unit) -> Result<Vec<u8>, ExportError> {
    let units = dxf_units(unit)?;
    let Some((low, high)) = flat_bounds(pattern) else {
        return Err(ExportError::Empty);
    };
    let scale = unit.scale();
    let place = |p: [f64; 2]| [(p[0] - low[0]) / scale, (p[1] - low[1]) / scale];

    let mut out = Drawing::new();
    out.header.version = AcadVersion::R2000;
    out.header.default_drawing_units = units;
    let corner = place(high);
    out.header.minimum_drawing_extents = Point::origin();
    out.header.maximum_drawing_extents = Point::new(corner[0], corner[1], 0.0);
    // Dash and gap of 12 and 3 mm.
    let dashes = [12.0 / scale, -3.0 / scale, 2.0 / scale, -3.0 / scale];
    out.add_line_type(LineType {
        name: DASHED.to_owned(),
        element_count: dashes.len() as i32,
        total_pattern_length: dashes.iter().map(|d| d.abs()).sum(),
        dash_dot_space_lengths: dashes.to_vec(),
        ..LineType::default()
    });
    for (name, line_type) in [
        (OUTLINE, "CONTINUOUS"),
        (BEND_UP, DASHED),
        (BEND_DOWN, DASHED),
    ] {
        out.add_layer(Layer {
            name: name.to_owned(),
            line_type_name: line_type.to_owned(),
            ..Layer::default()
        });
    }
    let line = |out: &mut Drawing, layer: &str, from: [f64; 2], to: [f64; 2]| {
        let specific = Line {
            p1: point(place(from)),
            p2: point(place(to)),
            ..Line::default()
        };
        add(out, layer, EntityType::Line(specific));
    };
    for edge in &pattern.edges {
        match &edge.curve {
            FlatCurve::Line { from, to } => line(&mut out, OUTLINE, *from, *to),
            FlatCurve::Arc {
                center,
                radius,
                start,
                sweep,
            } => add(
                &mut out,
                OUTLINE,
                arc(place(*center), radius / scale, *start, *sweep),
            ),
            FlatCurve::Polyline(points) => {
                let points: Vec<_> = points.iter().map(|p| place(*p)).collect();
                polyline(&mut out, OUTLINE, &points);
            }
        }
    }
    for bend in &pattern.bends {
        let layer = if bend.angle >= 0.0 {
            BEND_UP
        } else {
            BEND_DOWN
        };
        line(&mut out, layer, bend.line[0], bend.line[1]);
    }
    let mut bytes = Vec::new();
    out.save(&mut bytes)?;
    Ok(bytes)
}
