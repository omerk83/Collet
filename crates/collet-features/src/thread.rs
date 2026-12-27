//! `builtin/thread`: a modelled ISO metric thread cut on a shaft or into a hole.
//!
//! ```json
//! {"face": [<face selection>], "pitch": "0 mm", "length": "0 mm", "flip": "no", "hand": "right"}
//! ```
//!
//! - `face`: one cylindrical face. On a shaft its diameter is the major diameter; in a hole it
//!   is the bore before tapping (about the major diameter less one pitch).
//! - `pitch`: `0 mm` (default) takes the ISO coarse pitch that fits the diameter.
//! - `length`: `0 mm` (default) threads the whole face; otherwise the thread starts at the end
//!   of the face with the smaller coordinate along its axis (the axis taken the positive way) (`flip` `yes`: the other end).
//! - The groove is the ISO basic profile (60 degrees, 0.5413 pitch deep). Its faces are named
//!   `side/e_t1` (towards the start), `side/e_t2` (root), `side/e_t3`, `side/e_t4`.

use std::sync::Arc;

use collet_core::{EntityId, FeatureId};
use collet_doc::{Feature, Object, Selection};
use collet_rebuild::{
    BoolOp, CylinderFace, Entity, FeatureError, FeatureKind, Freedom, Helix, ModelingApi, Param,
    ParamKind, Plane, Sketch,
};
use collet_sketch::{Geom, P2, regions};
use serde_json::Value;

use crate::fields::{choice, expression, only, ordered};

/// The thread feature.
#[derive(Debug, Clone, Copy, Default)]
pub struct Thread;

const KEYS: [&str; 5] = ["face", "pitch", "length", "flip", "hand"];
const HANDS: [&str; 2] = ["right", "left"];
const NO_YES: [&str; 2] = ["no", "yes"];

/// ISO metric coarse threads: nominal diameter and pitch, millimetres.
const COARSE: [(f64, f64); 17] = [
    (1.6, 0.35),
    (2.0, 0.4),
    (2.5, 0.45),
    (3.0, 0.5),
    (4.0, 0.7),
    (5.0, 0.8),
    (6.0, 1.0),
    (8.0, 1.25),
    (10.0, 1.5),
    (12.0, 1.75),
    (14.0, 2.0),
    (16.0, 2.0),
    (20.0, 2.5),
    (24.0, 3.0),
    (30.0, 3.5),
    (36.0, 4.0),
    (42.0, 4.5),
];

/// The depth of the groove over the pitch: 5/8 of the fundamental triangle's height.
pub const THREAD_DEPTH: f64 = 0.541_265_877_365_273_6;

/// What to cut: the groove's axis, surface radius and stretch.
pub(crate) struct Groove {
    pub origin: [f64; 3],
    pub axis: [f64; 3],
    pub radius: f64,
    /// Along the axis from `origin`: the groove starts one pitch before the first and runs to
    /// the second.
    pub span: (f64, f64),
    /// Cut into a shaft (true) or into the wall of a hole.
    pub outer: bool,
    pub pitch: f64,
    pub left: bool,
}

/// The tool body that cuts `groove`, not yet part of the part.
pub(crate) fn groove_tool(
    api: &mut dyn ModelingApi,
    feature: &FeatureId,
    ids: &str,
    groove: &Groove,
) -> Result<Vec<collet_rebuild::BodyRef>, FeatureError> {
    let p = groove.pitch;
    let depth = THREAD_DEPTH * p;
    // Past the surface, so that the tool and the face do not share a surface.
    let over = 0.05 * p;
    // Widths of the groove at the surface and at its root (ISO basic profile).
    let (mouth, root) = if groove.outer {
        (7.0 / 8.0 * p, p / 4.0)
    } else {
        (3.0 / 4.0 * p, p / 8.0)
    };
    let wide = mouth + 2.0 * over / 3.0_f64.sqrt();
    let inward = if groove.outer { -1.0 } else { 1.0 };
    let outer = groove.radius - inward * over;
    let deep = groove.radius + inward * depth;
    if deep <= 1e-3 {
        return Err(FeatureError::invalid(
            "pitch: the thread is deeper than the shaft's radius",
        ));
    }
    let from = groove.span.0 - p;
    let turns = (groove.span.1 - groove.span.0) / p + 1.0;
    let middle = from + wide / 2.0;
    // (radius, height along the axis), in order round the profile.
    let corners: [P2; 4] = [
        [outer, middle - wide / 2.0],
        [deep, middle - root / 2.0],
        [deep, middle + root / 2.0],
        [outer, middle + wide / 2.0],
    ];
    let entities = (0..4)
        .map(|i| {
            Ok(collet_sketch::Entity {
                id: EntityId::parse(&format!("{ids}{}", i + 1))
                    .map_err(|e| FeatureError::invalid(e.to_string()))?,
                geom: Geom::Line {
                    from: corners[i],
                    to: corners[(i + 1) % 4],
                },
                construction: false,
                reference: None,
                follows: None,
            })
        })
        .collect::<Result<Vec<_>, FeatureError>>()?;
    let found = regions(&entities, 1e-9).map_err(|e| FeatureError::invalid(e.to_string()))?;
    // The plane through the axis whose sketch x runs away from it and y along it.
    let a = groove.axis;
    let other = if a[0].abs() < 0.9 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let along = other[0] * a[0] + other[1] * a[1] + other[2] * a[2];
    let x = [0, 1, 2].map(|k| other[k] - a[k] * along);
    let normal = [
        x[1] * a[2] - x[2] * a[1],
        x[2] * a[0] - x[0] * a[2],
        x[0] * a[1] - x[1] * a[0],
    ];
    let plane = Plane::new(groove.origin, x, normal)
        .ok_or_else(|| FeatureError::kernel("a thread without an axis"))?;
    let sketch = Arc::new(Sketch {
        feature: feature.clone(),
        plane,
        entities,
        freedom: Freedom::default(),
        space: None,
    });
    let helix = Helix {
        pitch: p,
        turns,
        left: groove.left,
    };
    api.helix(&sketch, &found, [[0.0, 0.0], [0.0, 1.0]], helix)
}

/// The coarse pitch for a cylinder of `diameter`: of the shaft itself, or of a hole drilled a
/// pitch under the nominal size.
pub fn coarse_pitch(diameter: f64, outer: bool) -> Option<f64> {
    COARSE
        .iter()
        .map(|&(d, p)| {
            let fits = if outer { d } else { d - 2.0 * THREAD_DEPTH * p };
            ((fits - diameter).abs(), d, p)
        })
        .filter(|(off, d, _)| *off <= 0.06 * d)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, _, p)| p)
}

fn selections(definition: &Object) -> Result<Vec<Selection>, String> {
    match definition.get("face") {
        Some(Value::Array(list)) if !list.is_empty() => list
            .iter()
            .enumerate()
            .map(|(i, item)| Selection::from_json(item).map_err(|e| format!("face[{i}]: {e}")))
            .collect(),
        Some(Value::Array(_)) | None => Err("face: pick a cylindrical face".to_owned()),
        Some(_) => Err("face: expected a list of face selections".to_owned()),
    }
}

fn length_or_zero(definition: &Object, key: &str) -> Result<Option<String>, String> {
    match definition.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(_) => expression(definition, key).map(Some),
    }
}

impl FeatureKind for Thread {
    fn type_name(&self) -> &str {
        "builtin/thread"
    }

    fn label(&self) -> &str {
        "Thread"
    }

    fn params(&self) -> Vec<Param> {
        let words = |list: &[&str]| list.iter().map(|w| (*w).to_owned()).collect();
        let length = |key: &str, label: &str, help: &str| {
            Param::new(
                key,
                label,
                help,
                ParamKind::Length {
                    default: "0 mm".to_owned(),
                },
            )
            .optional()
        };
        let pick = |key: &str, label: &str, help: &str, list: &[&str]| {
            Param::new(
                key,
                label,
                help,
                ParamKind::Choice {
                    options: words(list),
                    default: list[0].to_owned(),
                },
            )
            .optional()
        };
        vec![
            Param::new(
                "face",
                "Face",
                "The cylinder to thread: a shaft, or the wall of a hole.",
                ParamKind::Select {
                    entity: collet_doc::EntityKind::Face,
                    faces_too: false,
                },
            ),
            length(
                "pitch",
                "Pitch",
                "0 takes the ISO coarse pitch for the diameter.",
            ),
            length("length", "Length", "0 threads the whole face."),
            pick(
                "flip",
                "Flip",
                "Start a shorter thread from the other end.",
                &NO_YES,
            ),
            pick("hand", "Hand", "Which way the thread winds.", &HANDS),
        ]
    }

    fn check(&self, definition: Object) -> Result<Object, String> {
        only(&definition, &KEYS, "")?;
        selections(&definition)?;
        length_or_zero(&definition, "pitch")?;
        length_or_zero(&definition, "length")?;
        choice(&definition, "flip", &NO_YES, "no")?;
        choice(&definition, "hand", &HANDS, "right")?;
        Ok(ordered(definition, &KEYS))
    }

    fn build(&self, feature: &Feature, api: &mut dyn ModelingApi) -> Result<(), FeatureError> {
        let d = &feature.definition;
        let mut found = Vec::new();
        for selection in selections(d).map_err(FeatureError::invalid)? {
            found.extend(api.select(&selection)?.items);
        }
        found.sort();
        found.dedup();
        let face = match found[..] {
            [one] if matches!(one.1, Entity::Face(_)) => one,
            [] => return Err(FeatureError::lost("face: the face no longer exists")),
            _ => return Err(FeatureError::invalid("face: pick one cylindrical face")),
        };
        let CylinderFace {
            origin,
            axis,
            radius,
            span,
            outer,
        } = api.cylinder_of(face)?;
        let mut read = |key: &str| -> Result<f64, FeatureError> {
            match length_or_zero(d, key).map_err(FeatureError::invalid)? {
                Some(text) => api.length(&text),
                None => Ok(0.0),
            }
        };
        let (mut pitch, length) = (read("pitch")?, read("length")?);
        if pitch < 0.0 || length < 0.0 {
            return Err(FeatureError::invalid(
                "pitch and length must not be negative",
            ));
        }
        if pitch == 0.0 {
            pitch = coarse_pitch(2.0 * radius, outer).ok_or_else(|| {
                FeatureError::invalid(format!(
                    "pitch: no ISO coarse thread fits a diameter of {:.3} mm; give the pitch",
                    2.0 * radius
                ))
            })?;
        }
        let flip = choice(d, "flip", &NO_YES, "no").map_err(FeatureError::invalid)? == "yes";
        let span = if length == 0.0 || length >= span.1 - span.0 {
            // A pitch past the far end, so the groove runs out of the face.
            (span.0, span.1 + pitch)
        } else if flip {
            (span.1 - length + pitch, span.1 + pitch)
        } else {
            (span.0, span.0 + length)
        };
        let groove = Groove {
            origin,
            axis,
            radius,
            span,
            outer,
            pitch,
            left: choice(d, "hand", &HANDS, "right").map_err(FeatureError::invalid)? == "left",
        };
        let tools = groove_tool(api, &feature.id, "e_t", &groove)?;
        api.boolean(BoolOp::Subtract, face.0, &tools)?;
        Ok(())
    }
}
