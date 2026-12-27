//! `builtin/sweep`: a profile carried along a path of lines and arcs (kernel-gap plan).
//!
//! ```json
//! {"profile": {"sketch": "f_a"}, "path": {"sketch": "f_b"}, "operation": "new"}
//! ```
//!
//! `profile` is a sketch with closed regions, as for an extrude. `path` is a sketch of lines
//! and arcs that join end to end into one open chain; the feature finds the order and the
//! direction from the ends, so the path may be drawn in any order. The path starts at the
//! profile: its first end must lie in the profile's plane. `operation` is as for an extrude.
//!
//! Optionally one of `twist` (an angle: how far the profile turns about the path, end to end)
//! or `guide` (`{"sketch": "f_c"}`, a chain like the path, running the whole length of it: the
//! profile grows and shrinks with the guide's distance from the path).
//! Faces are named `side/<profile entity>`, `cap-start` and `cap-end`.

use collet_core::FeatureId;
use collet_doc::{Feature, Object};
use collet_rebuild::{Curve2, FeatureError, FeatureKind, ModelingApi, Param, ParamKind};
use collet_sketch::{Geom, P2};
use serde_json::Value;

use crate::extrude::{OPERATIONS, combine, profile, read_profile};
use crate::fields::{choice, expression, only, ordered, string};

/// The sweep feature.
#[derive(Debug, Clone, Copy, Default)]
pub struct Sweep;

const KEYS: [&str; 5] = ["profile", "path", "twist", "guide", "operation"];

pub(crate) fn sketch_at(definition: &Object, key: &str) -> Result<FeatureId, String> {
    let chosen = crate::fields::object(definition, key)?;
    FeatureId::parse(string(chosen, "sketch").map_err(|e| format!("{key}.{e}"))?)
        .map_err(|e| format!("{key}.sketch: {e}"))
}

fn guide_sketch(definition: &Object) -> Result<Option<FeatureId>, String> {
    match definition.get("guide") {
        None | Some(Value::Null) => Ok(None),
        Some(_) => sketch_at(definition, "guide").map(Some),
    }
}

fn twist(definition: &Object) -> Result<Option<String>, String> {
    match definition.get("twist") {
        None | Some(Value::Null) => Ok(None),
        Some(_) => expression(definition, "twist").map(Some),
    }
}

fn near(a: P2, b: P2) -> bool {
    (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-6
}

/// The lines and arcs of a sketch as one open chain, each run in the direction of travel.
pub(crate) fn chain(
    entities: &[collet_sketch::Entity],
    what: &str,
) -> Result<Vec<Curve2>, FeatureError> {
    let mut pieces: Vec<(Curve2, bool)> = Vec::new();
    for entity in entities.iter().filter(|e| !e.construction) {
        match entity.geom {
            Geom::Line { from, to } => pieces.push((Curve2::Line { from, to }, false)),
            Geom::Arc { center, from, to } => pieces.push((
                Curve2::Arc {
                    from,
                    to,
                    center,
                    ccw: true,
                },
                false,
            )),
            Geom::Ellipse { .. } | Geom::Spline { .. } => {
                return Err(FeatureError::invalid(format!(
                    "{what}: `{}` is an ellipse or a spline, which features cannot use yet",
                    entity.id
                )));
            }
            Geom::Circle { .. } | Geom::Point { .. } | Geom::Text { .. } => {
                return Err(FeatureError::invalid(format!(
                    "{what}: `{}` is not a line or an arc",
                    entity.id
                )));
            }
        }
    }
    let ends = |c: &Curve2| match *c {
        Curve2::Line { from, to } | Curve2::Arc { from, to, .. } => (from, to),
        Curve2::Circle { center, .. } | Curve2::Ellipse { center, .. } => (center, center),
        Curve2::Spline { .. } => c.ends(),
    };
    if pieces.is_empty() {
        return Err(FeatureError::invalid(format!(
            "{what}: the sketch has no lines or arcs"
        )));
    }
    // The start is an end that no other piece touches.
    let mut points: Vec<P2> = Vec::new();
    for (c, _) in &pieces {
        let (a, b) = ends(c);
        points.push(a);
        points.push(b);
    }
    let lonely: Vec<P2> = points
        .iter()
        .copied()
        .filter(|p| points.iter().filter(|q| near(*p, **q)).count() == 1)
        .collect();
    let [start, _] = lonely[..] else {
        return Err(FeatureError::invalid(format!(
            "{what}: the lines and arcs must make one open chain (two free ends, no branches)"
        )));
    };
    let mut at = start;
    let mut ordered_path = Vec::with_capacity(pieces.len());
    while !pieces.is_empty() {
        let Some(i) = pieces.iter().position(|(c, _)| {
            let (a, b) = ends(c);
            near(a, at) || near(b, at)
        }) else {
            return Err(FeatureError::invalid(format!(
                "{what}: the pieces do not join into one chain"
            )));
        };
        let (curve, _) = pieces.remove(i);
        let (a, b) = ends(&curve);
        let forward = near(a, at);
        let run = match curve {
            Curve2::Line { from, to } if forward => Curve2::Line { from, to },
            Curve2::Line { from, to } => Curve2::Line { from: to, to: from },
            Curve2::Arc {
                from,
                to,
                center,
                ccw,
            } if forward => Curve2::Arc {
                from,
                to,
                center,
                ccw,
            },
            Curve2::Arc {
                from,
                to,
                center,
                ccw,
            } => Curve2::Arc {
                from: to,
                to: from,
                center,
                ccw: !ccw,
            },
            other => other,
        };
        at = if forward { b } else { a };
        ordered_path.push(run);
    }
    Ok(ordered_path)
}

impl FeatureKind for Sweep {
    fn type_name(&self) -> &str {
        "builtin/sweep"
    }

    fn label(&self) -> &str {
        "Sweep"
    }

    fn params(&self) -> Vec<Param> {
        vec![
            Param::new(
                "profile",
                "Profile",
                "The sketch whose closed regions are carried along the path.",
                ParamKind::Profile,
            ),
            Param::new(
                "path",
                "Path",
                "A sketch of lines and arcs that join into one open chain, starting at the profile.",
                ParamKind::Profile,
            ),
            Param::new(
                "twist",
                "Twist",
                "How far the profile turns about the path from one end to the other.",
                ParamKind::Angle {
                    default: "0 deg".to_owned(),
                },
            )
            .optional(),
            Param::new(
                "guide",
                "Guide curve",
                "A sketch of lines and arcs beside the path: the profile grows with its distance.",
                ParamKind::Profile,
            )
            .optional(),
            Param::new(
                "operation",
                "Operation",
                "A new body, or added to, cut from or intersected with the bodies there are.",
                ParamKind::Choice {
                    options: OPERATIONS.iter().map(|w| (*w).to_owned()).collect(),
                    default: OPERATIONS[0].to_owned(),
                },
            )
            .optional(),
        ]
    }

    fn check(&self, definition: Object) -> Result<Object, String> {
        only(&definition, &KEYS, "")?;
        read_profile(&definition)?;
        sketch_at(&definition, "path")?;
        twist(&definition)?;
        guide_sketch(&definition)?;
        choice(&definition, "operation", &OPERATIONS, "new")?;
        Ok(ordered(definition, &KEYS))
    }

    fn build(&self, feature: &Feature, api: &mut dyn ModelingApi) -> Result<(), FeatureError> {
        let d = &feature.definition;
        let choice_of = read_profile(d).map_err(FeatureError::invalid)?;
        let (sketch, found) = profile(&choice_of, api)?;
        let path_id = sketch_at(d, "path").map_err(FeatureError::invalid)?;
        let path_sketch = api.sketch(&path_id)?;
        let path = chain(&path_sketch.entities, "path")?;
        let turn = match twist(d).map_err(FeatureError::invalid)? {
            Some(text) => api.angle(&text)?,
            None => 0.0,
        };
        let guide = match guide_sketch(d).map_err(FeatureError::invalid)? {
            Some(id) => {
                let drawn = api.sketch(&id)?;
                Some((chain(&drawn.entities, "guide")?, drawn.plane))
            }
            None => None,
        };
        if turn != 0.0 && guide.is_some() {
            return Err(FeatureError::invalid(
                "a sweep takes a twist or a guide curve, not both",
            ));
        }
        let operation = choice(d, "operation", &OPERATIONS, "new")
            .map_err(FeatureError::invalid)?
            .to_owned();
        let targets = api.bodies();
        let swept = api
            .sweep_shaped(
                &sketch,
                &found,
                &path,
                path_sketch.plane,
                turn,
                guide.as_ref().map(|(c, p)| (c.as_slice(), *p)),
            )
            // Past a turn the kernel's own guess, the bends of the path, is not the cause.
            .map_err(|error| {
                if turn.abs() <= std::f64::consts::TAU {
                    return error;
                }
                FeatureError::invalid(format!(
                    "twist: the sweep could not be built with {:.0} turns; make the twist smaller",
                    turn.abs() / std::f64::consts::TAU
                ))
            })?;
        combine(api, &operation, targets, swept)
    }
}
