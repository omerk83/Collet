//! `builtin/revolve`: turns the closed regions of a sketch about a line of the same sketch.
//!
//! ```json
//! {
//!   "profile": {"sketch": "f_7kq2m9xa", "regions": [["e_a1", "e_a2", "e_a3", "e_a4"]]},
//!   "axis": {"line": "e_c1"},
//!   "angle": "360 deg",
//!   "direction": "forward",
//!   "operation": "new"
//! }
//! ```
//!
//! - `profile` as for `builtin/extrude`.
//! - `axis.line`: a line entity of the profile's sketch, by id. It may be one of the
//!   profile's own edges or a line beside it (construction or not); the profile must stay on
//!   one side of it. The turn is right-handed about the line's direction, from its `from`
//!   end to its `to` end.
//! - `angle`: an angle expression; `360 deg` is a full turn with no caps.
//! - `direction`: `forward` (right-handed about the axis, the default), `reverse`,
//!   `symmetric` (half each way).
//! - `operation` as for `builtin/extrude`.
//!
//! Faces are named as an extrude's: `side/<entity>` for what a profile entity sweeps,
//! `cap-start` (in the sketch plane, or the start of a symmetric turn) and `cap-end` for a
//! turn of less than 360 degrees.

use collet_core::EntityId;
use collet_doc::{Feature, Object};
use collet_rebuild::{Extent, FeatureError, FeatureKind, ModelingApi, Param, ParamKind};
use collet_sketch::Geom;

use crate::extrude::{OPERATIONS, combine, profile, read_profile};
use crate::fields::{choice, expression, object, only, ordered, string};

/// The revolve feature.
#[derive(Debug, Clone, Copy, Default)]
pub struct Revolve;

const KEYS: [&str; 5] = ["profile", "axis", "angle", "direction", "operation"];
const DIRECTIONS: [&str; 3] = ["forward", "reverse", "symmetric"];

/// Angles closer than this to a full turn are a full turn, in radians.
const FULL_TURN_TOLERANCE: f64 = 1e-9;

struct Definition {
    profile: crate::extrude::ProfileChoice,
    axis: EntityId,
    angle: String,
    direction: String,
    operation: String,
}

fn read(definition: &Object) -> Result<Definition, String> {
    only(definition, &KEYS, "")?;
    let axis = object(definition, "axis")?;
    only(axis, &["line"], "axis: ")?;
    let line = string(axis, "line").map_err(|e| format!("axis.{e}"))?;
    let axis = EntityId::parse(line).map_err(|e| format!("axis.line: {e}"))?;
    Ok(Definition {
        profile: read_profile(definition)?,
        axis,
        angle: expression(definition, "angle")?,
        direction: choice(definition, "direction", &DIRECTIONS, "forward")?.to_owned(),
        operation: choice(definition, "operation", &OPERATIONS, "new")?.to_owned(),
    })
}

impl FeatureKind for Revolve {
    fn type_name(&self) -> &str {
        "builtin/revolve"
    }

    fn label(&self) -> &str {
        "Revolve"
    }

    fn params(&self) -> Vec<Param> {
        let words = |list: &[&str]| list.iter().map(|w| (*w).to_owned()).collect();
        vec![
            Param::new(
                "profile",
                "Sketch",
                "The sketch whose closed regions are turned.",
                ParamKind::Profile,
            ),
            Param::new(
                "axis",
                "Axis",
                "A line of the sketch to turn about; the profile must stay on one side of it.",
                ParamKind::SketchLine {
                    profile: "profile".to_owned(),
                },
            ),
            Param::new(
                "angle",
                "Angle",
                "How far to turn, as an angle or an expression; 360 deg is a full turn.",
                ParamKind::Angle {
                    default: "360 deg".to_owned(),
                },
            ),
            Param::new(
                "direction",
                "Direction",
                "Which way about the axis, or half each way.",
                ParamKind::Choice {
                    options: words(&DIRECTIONS),
                    default: DIRECTIONS[0].to_owned(),
                },
            )
            .optional(),
            Param::new(
                "operation",
                "Operation",
                "A new body, or added to, cut from or intersected with the bodies there are.",
                ParamKind::Choice {
                    options: words(&OPERATIONS),
                    default: OPERATIONS[0].to_owned(),
                },
            )
            .optional(),
        ]
    }

    fn check(&self, definition: Object) -> Result<Object, String> {
        read(&definition)?;
        Ok(ordered(definition, &KEYS))
    }

    fn build(&self, feature: &Feature, api: &mut dyn ModelingApi) -> Result<(), FeatureError> {
        let definition = read(&feature.definition).map_err(FeatureError::invalid)?;
        let (sketch, found) = profile(&definition.profile, api)?;
        let axis = sketch
            .entities
            .iter()
            .find(|e| e.id == definition.axis)
            .ok_or_else(|| {
                FeatureError::lost(format!(
                    "axis.line: the sketch has no entity `{}`",
                    definition.axis
                ))
            })?;
        let Geom::Line { from, to } = axis.geom else {
            return Err(FeatureError::invalid(format!(
                "axis.line: `{}` is not a line",
                definition.axis
            )));
        };

        let angle = api.angle(&definition.angle)?;
        let full = std::f64::consts::TAU;
        if angle <= 0.0 || angle > full + FULL_TURN_TOLERANCE {
            return Err(FeatureError::invalid(format!(
                "angle: `{}` is {:.6} deg; it must be more than 0 and at most 360 deg",
                definition.angle,
                angle.to_degrees()
            )));
        }
        let angle = angle.min(full);
        let turn = match definition.direction.as_str() {
            "reverse" => Extent {
                from: -angle,
                to: 0.0,
            },
            "symmetric" => Extent {
                from: -angle / 2.0,
                to: angle / 2.0,
            },
            _ => Extent {
                from: 0.0,
                to: angle,
            },
        };

        let targets = api.bodies();
        let swept = api.revolve(&sketch, &found, [from, to], turn)?;
        combine(api, &definition.operation, targets, swept)
    }
}
