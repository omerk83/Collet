//! `builtin/draft`: tilt faces about where they cross a neutral plane (R9-6).
//!
//! ```json
//! {
//!   "neutral": [{"face": "f_p03hz1vd/cap-start"}],
//!   "faces": [{"face": "f_p03hz1vd/side/e_a1"}],
//!   "angle": "5 deg",
//!   "flip": "no"
//! }
//! ```
//!
//! `neutral` is a datum (`{"datum": "XY"}`), a reference plane or sketch (`{"plane": <id>}`), or
//! a planar face selection, given either as a single entry or a one-element list. `faces` is a
//! non-empty list of face selections on one body. `angle` is strictly between 0 and 90 degrees.
//! `flip` (`"no"` default / `"yes"`) reverses the pull direction.

use collet_doc::{EntityKind, Feature, Object, Selection};
use collet_rebuild::{Entity, FeatureError, FeatureKind, ModelingApi, Param, ParamKind, Plane};
use serde_json::Value;

use crate::fields::{choice, expression, only, ordered};
use crate::plane::{Base, base, base_plane};

/// The draft feature.
#[derive(Debug, Clone, Copy, Default)]
pub struct Draft;

const KEYS: [&str; 4] = ["neutral", "faces", "angle", "flip"];
const FLIPS: [&str; 2] = ["no", "yes"];

struct Definition {
    neutral: Base,
    faces: Vec<Selection>,
    angle: String,
    flip: bool,
}

fn read(definition: &Object) -> Result<Definition, String> {
    only(definition, &KEYS, "")?;
    let neutral = match definition.get("neutral") {
        Some(Value::Array(list)) => match list.as_slice() {
            [item] => base(item, "neutral[0]: ")?,
            [] => return Err("neutral: pick a neutral plane or planar face".to_owned()),
            _ => return Err("neutral: expected one neutral plane or planar face".to_owned()),
        },
        Some(item @ Value::Object(_)) => base(item, "neutral: ")?,
        Some(_) => return Err("neutral: expected a neutral plane or planar face".to_owned()),
        None => return Err("neutral: missing".to_owned()),
    };
    let faces = match definition.get("faces") {
        Some(Value::Array(list)) if !list.is_empty() => list
            .iter()
            .enumerate()
            .map(|(i, item)| Selection::from_json(item).map_err(|e| format!("faces[{i}]: {e}")))
            .collect::<Result<Vec<_>, _>>()?,
        Some(Value::Array(_)) | None => {
            return Err("faces: pick at least one face to draft".to_owned());
        }
        Some(_) => return Err("faces: expected a list of face selections".to_owned()),
    };
    let angle = expression(definition, "angle")?;
    let flip = choice(definition, "flip", &FLIPS, "no")? == "yes";
    Ok(Definition {
        neutral,
        faces,
        angle,
        flip,
    })
}

impl FeatureKind for Draft {
    fn type_name(&self) -> &str {
        "builtin/draft"
    }

    fn label(&self) -> &str {
        "Draft"
    }

    fn params(&self) -> Vec<Param> {
        vec![
            Param::new(
                "neutral",
                "Neutral plane",
                "The plane or planar face that stays fixed and sets the pull direction.",
                ParamKind::Select {
                    entity: EntityKind::Face,
                    faces_too: false,
                },
            ),
            Param::new(
                "faces",
                "Faces to draft",
                "The faces to tilt.",
                ParamKind::Select {
                    entity: EntityKind::Face,
                    faces_too: false,
                },
            ),
            Param::new(
                "angle",
                "Angle",
                "The draft angle (more than 0 and less than 90 degrees).",
                ParamKind::Angle {
                    default: "5 deg".to_owned(),
                },
            ),
            Param::new(
                "flip",
                "Flip",
                "Turn the pull direction over.",
                ParamKind::Choice {
                    options: FLIPS.iter().map(|w| (*w).to_owned()).collect(),
                    default: FLIPS[0].to_owned(),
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
        let d = read(&feature.definition).map_err(FeatureError::invalid)?;
        let angle = api.angle(&d.angle)?;
        if !(angle > 0.0 && angle < std::f64::consts::FRAC_PI_2) {
            return Err(FeatureError::invalid(format!(
                "angle: `{}` must be more than 0 deg and less than 90 deg",
                d.angle
            )));
        }
        let mut neutral = base_plane(&d.neutral, api)?;
        // A planar face's normal points out of the solid; pulling into the solid narrows the
        // body away from that face, matching SolidWorks' Neutral Plane default.
        let flip_normal = matches!(d.neutral, Base::Face(_)) ^ d.flip;
        if flip_normal {
            neutral = Plane::new(
                neutral.origin,
                neutral.x,
                [-neutral.normal[0], -neutral.normal[1], -neutral.normal[2]],
            )
            .ok_or_else(|| FeatureError::kernel("neutral: degenerate plane"))?;
        }
        let mut faces = Vec::new();
        let mut lost = 0;
        for (i, selection) in d.faces.iter().enumerate() {
            let selected = api.select(selection)?;
            lost += selected.lost;
            for item in selected.items {
                if !matches!(item.1, Entity::Face(_)) {
                    return Err(FeatureError::invalid(format!(
                        "faces[{i}]: this selects something that is not a face"
                    )));
                }
                faces.push(item);
            }
        }
        faces.sort();
        faces.dedup();
        if faces.is_empty() {
            return Err(FeatureError::lost(
                "faces: none of the selected faces exists any more",
            ));
        }
        let first_body = faces[0].0;
        if faces.iter().any(|(body, _)| *body != first_body) {
            return Err(FeatureError::invalid(
                "faces: all faces to draft must belong to one body",
            ));
        }
        if lost > 0 {
            api.warn(format!(
                "faces: {lost} selected face(s) no longer exist and were left out"
            ));
        }
        api.draft(&faces, neutral, angle)
    }
}
