//! `builtin/coil`: a profile carried along a helix about a line of its sketch (springs, worm
//! and thread forms).
//!
//! ```json
//! {"profile": {"sketch": "f_a"}, "axis": {"line": "e_c1"}, "pitch": "4 mm", "turns": "5",
//!  "hand": "right", "operation": "new"}
//! ```
//!
//! - `profile` as for `builtin/extrude`; it must be on one side of the axis and clear of it.
//! - `axis.line`: a line of the same sketch. The helix climbs from its `from` end to its `to`
//!   end, `pitch` in each of `turns` turns. `hand` `left` winds the other way.
//! - With more than one turn the pitch must be more than the profile's height along the axis.
//! - `operation` as for `builtin/extrude`. Faces are named as a sweep's.

use collet_core::EntityId;
use collet_doc::{Feature, Object};
use collet_rebuild::{FeatureError, FeatureKind, Helix, ModelingApi, Param, ParamKind};
use collet_sketch::Geom;

use crate::extrude::{OPERATIONS, combine, profile, read_profile};
use crate::fields::{choice, expression, object, only, ordered, string};

/// The helical sweep feature.
#[derive(Debug, Clone, Copy, Default)]
pub struct Coil;

const KEYS: [&str; 6] = ["profile", "axis", "pitch", "turns", "hand", "operation"];
const HANDS: [&str; 2] = ["right", "left"];

struct Definition {
    profile: crate::extrude::ProfileChoice,
    axis: EntityId,
    pitch: String,
    turns: String,
    left: bool,
    operation: String,
}

fn read(definition: &Object) -> Result<Definition, String> {
    only(definition, &KEYS, "")?;
    let axis = object(definition, "axis")?;
    only(axis, &["line"], "axis: ")?;
    let line = string(axis, "line").map_err(|e| format!("axis.{e}"))?;
    Ok(Definition {
        profile: read_profile(definition)?,
        axis: EntityId::parse(line).map_err(|e| format!("axis.line: {e}"))?,
        pitch: expression(definition, "pitch")?,
        turns: expression(definition, "turns")?,
        left: choice(definition, "hand", &HANDS, "right")? == "left",
        operation: choice(definition, "operation", &OPERATIONS, "new")?.to_owned(),
    })
}

impl FeatureKind for Coil {
    fn type_name(&self) -> &str {
        "builtin/coil"
    }

    fn label(&self) -> &str {
        "Helical Sweep"
    }

    fn params(&self) -> Vec<Param> {
        let words = |list: &[&str]| list.iter().map(|w| (*w).to_owned()).collect();
        vec![
            Param::new(
                "profile",
                "Sketch",
                "The sketch whose closed regions are carried round the helix.",
                ParamKind::Profile,
            ),
            Param::new(
                "axis",
                "Axis",
                "A line of the sketch to wind about; the profile must be clear of it.",
                ParamKind::SketchLine {
                    profile: "profile".to_owned(),
                },
            ),
            Param::new(
                "pitch",
                "Pitch",
                "How far the helix climbs along the axis in one turn.",
                ParamKind::Length {
                    default: "5 mm".to_owned(),
                },
            ),
            Param::new(
                "turns",
                "Turns",
                "How many times it goes round, whole or not.",
                ParamKind::Number {
                    default: "5".to_owned(),
                },
            ),
            Param::new(
                "hand",
                "Hand",
                "Which way it winds.",
                ParamKind::Choice {
                    options: words(&HANDS),
                    default: HANDS[0].to_owned(),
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
        let line = sketch
            .entities
            .iter()
            .find(|e| e.id == definition.axis)
            .ok_or_else(|| {
                FeatureError::lost(format!(
                    "axis.line: the sketch has no entity `{}`",
                    definition.axis
                ))
            })?;
        let Geom::Line { from, to } = line.geom else {
            return Err(FeatureError::invalid(format!(
                "axis.line: `{}` is not a line",
                definition.axis
            )));
        };
        let helix = Helix {
            pitch: api.length(&definition.pitch)?,
            turns: api.number(&definition.turns)?,
            left: definition.left,
        };
        let targets = api.bodies();
        let made = api.helix(&sketch, &found, [from, to], helix)?;
        combine(api, &definition.operation, targets, made)
    }
}
