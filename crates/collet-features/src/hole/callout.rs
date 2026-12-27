//! What a drawing's hole callout says about one hole of a `builtin/hole` feature.

use collet_doc::Object;

use super::sizes::{nominal, pitch};
use super::{clearance, read};

/// One hole, as its settings give it. Lengths that the feature writes as expressions are read
/// with the caller's `length`; angles are degrees.
#[derive(Debug, Clone, PartialEq)]
pub struct HoleFacts {
    /// The hole's own diameter, millimetres.
    pub diameter: f64,
    /// The depth of a blind hole.
    pub depth: Option<f64>,
    /// What the end says instead of a depth; `None` for blind and through holes.
    pub end: Option<&'static str>,
    /// Counterbore diameter and depth.
    pub bore: Option<(f64, f64)>,
    /// Countersink diameter and included angle where the hole enters.
    pub sink: Option<(f64, f64)>,
    /// The countersink where it leaves.
    pub far_sink: Option<(f64, f64)>,
    /// A tapped hole's screw size, its pitch for a metric one, and the thread's depth.
    pub thread: Option<(String, Option<f64>, Option<f64>)>,
    /// The screw size of a PEM nut's hole.
    pub pem: Option<String>,
}

/// The facts of the hole at `point` of a hole feature defined by `definition`; `None` if the
/// settings cannot be read, or the point is skipped.
pub fn hole_facts(
    definition: &Object,
    point: &str,
    length: &dyn Fn(&str) -> Option<f64>,
    angle: &dyn Fn(&str) -> Option<f64>,
) -> Option<HoleFacts> {
    let read = read(definition).ok()?;
    let spec = match read.overrides.get(point) {
        Some((_, true)) => return None,
        Some((spec, false)) => spec,
        None => &read.spec,
    };
    let text = |t: &Option<String>| t.as_deref().and_then(length);
    let kind = spec.kind.as_str();
    let diameter = match spec.size {
        None => text(&spec.diameter)?,
        Some(size) => match kind {
            "tapped" => size.tap,
            "pem" => size.pem.unwrap_or(size.clearance),
            _ => clearance(size, &spec.fit),
        },
    };
    let degrees = |t: &Option<String>, default: f64| match t {
        Some(t) => angle(t),
        None => Some(default),
    };
    let bore = if kind == "counterbore" {
        let (wide, deep) = match spec.size {
            Some(size) => (size.bore, size.bore_depth),
            None => (text(&spec.bore_diameter)?, text(&spec.bore_depth)?),
        };
        let plug = text(&spec.plug).unwrap_or(0.0);
        let recess = text(&spec.recess).unwrap_or(0.0);
        Some((wide, deep + recess + plug))
    } else {
        None
    };
    let added = |wide: &Option<String>, at: &Option<String>| -> Option<(f64, f64)> {
        Some((text(wide)?, degrees(at, 90.0)?))
    };
    let sink = if kind == "countersink" {
        Some(match spec.size {
            Some(size) => (size.sink, size.sink_angle),
            None => (text(&spec.sink_diameter)?, degrees(&spec.sink_angle, 90.0)?),
        })
    } else {
        added(&spec.near_sink, &spec.near_sink_angle)
    };
    let far_sink = matches!(spec.end.as_str(), "through" | "up_to_next")
        .then(|| added(&spec.far_sink, &spec.far_sink_angle))
        .flatten();
    let thread = match (kind, spec.size) {
        ("tapped", Some(size)) => {
            let metric = size.name.starts_with('M');
            let name = match nominal(size) {
                Some(_) => size.name.to_owned(),
                None => return None,
            };
            Some((
                name,
                metric.then(|| pitch(size)).flatten(),
                text(&spec.thread_depth),
            ))
        }
        _ => None,
    };
    Some(HoleFacts {
        diameter,
        depth: if spec.end == "blind" {
            Some(text(&spec.depth)?)
        } else {
            None
        },
        end: match spec.end.as_str() {
            "up_to_next" => Some("UP TO NEXT"),
            "up_to_surface" => Some("UP TO SURFACE"),
            "offset_from_surface" => Some("OFFSET FROM SURFACE"),
            _ => None,
        },
        bore,
        sink,
        far_sink,
        thread,
        pem: (kind == "pem")
            .then(|| spec.size.map(|s| s.name.to_owned()))
            .flatten(),
    })
}
