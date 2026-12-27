//! `builtin/move_face` and `builtin/delete_face`: direct edits of faces, on any body, imported
//! ones included, as SolidWorks' Move Face and Delete Face (patch).
//!
//! ```json
//! {"faces": [{"face": "f_x1/cap-end"}], "distance": "2 mm"}
//! {"faces": [{"face": "f_x1/side/e_c"}], "type": "translate", "dx": "15 mm"}
//! {"faces": [{"face": "f_x1/side/e_c"}]}
//! ```
//!
//! Move Face with `type` = `offset` (the default) pushes each face along its outward normal by
//! `distance`, into the body with `flip` = `yes`. With `translate` it moves the faces by `dx`,
//! `dy`, `dz`: flat faces only are pushed along their normals by the part of the move that lies
//! along each; with a curved face among them they are one feature (a hole, a boss) that moves
//! as a whole. Delete Face takes the faces away and extends the faces around to close the gap.

use collet_doc::{EntityKind, Feature, Object, Selection};
use collet_rebuild::{BodyRef, Entity, FeatureError, FeatureKind, ModelingApi, Param, ParamKind};
use serde_json::Value;

use crate::fields::{choice, expression, only, ordered};

/// The move face feature.
#[derive(Debug, Clone, Copy, Default)]
pub struct MoveFace;

/// The delete face feature.
#[derive(Debug, Clone, Copy, Default)]
pub struct DeleteFace;

const MOVE_KEYS: [&str; 7] = ["faces", "type", "distance", "flip", "dx", "dy", "dz"];
const DELETE_KEYS: [&str; 1] = ["faces"];
const TYPES: [&str; 2] = ["offset", "translate"];
const YES_NO: [&str; 2] = ["no", "yes"];

enum Motion {
    Offset { distance: String, flip: bool },
    Translate([String; 3]),
}

fn faces(definition: &Object) -> Result<Vec<Selection>, String> {
    match definition.get("faces") {
        Some(Value::Array(list)) if !list.is_empty() => list
            .iter()
            .enumerate()
            .map(|(i, item)| Selection::from_json(item).map_err(|e| format!("faces[{i}]: {e}")))
            .collect(),
        Some(Value::Array(_)) | None => Err("faces: pick at least one face".to_owned()),
        Some(_) => Err("faces: expected a list of face selections".to_owned()),
    }
}

fn read_move(definition: &Object) -> Result<(Vec<Selection>, Motion), String> {
    only(definition, &MOVE_KEYS, "")?;
    let picked = faces(definition)?;
    let motion = if choice(definition, "type", &TYPES, "offset")? == "offset" {
        Motion::Offset {
            distance: expression(definition, "distance")?,
            flip: choice(definition, "flip", &YES_NO, "no")? == "yes",
        }
    } else {
        let or_zero = |key: &str| {
            if definition.contains_key(key) {
                expression(definition, key)
            } else {
                Ok("0".to_owned())
            }
        };
        Motion::Translate([or_zero("dx")?, or_zero("dy")?, or_zero("dz")?])
    };
    Ok((picked, motion))
}

/// The faces the selections name now, with a warning for those that are gone.
fn resolve(
    api: &mut dyn ModelingApi,
    selections: &[Selection],
) -> Result<Vec<(BodyRef, Entity)>, FeatureError> {
    let mut picked = Vec::new();
    let mut lost = 0;
    for (i, selection) in selections.iter().enumerate() {
        let selected = api.select(selection)?;
        lost += selected.lost;
        for item in selected.items {
            if !matches!(item.1, Entity::Face(_)) {
                return Err(FeatureError::invalid(format!(
                    "faces[{i}]: this selects something that is not a face"
                )));
            }
            picked.push(item);
        }
    }
    picked.sort();
    picked.dedup();
    if picked.is_empty() {
        return Err(FeatureError::lost(
            "faces: none of the selected faces exists any more",
        ));
    }
    if lost > 0 {
        api.warn(format!(
            "faces: {lost} selected face(s) no longer exist and were left out"
        ));
    }
    Ok(picked)
}

fn faces_param(help: &str) -> Param {
    Param::new(
        "faces",
        "Faces",
        help,
        ParamKind::Select {
            entity: EntityKind::Face,
            faces_too: false,
        },
    )
}

fn choices(key: &str, label: &str, help: &str, options: [&str; 2]) -> Param {
    Param::new(
        key,
        label,
        help,
        ParamKind::Choice {
            options: options.map(str::to_owned).to_vec(),
            default: options[0].to_owned(),
        },
    )
    .optional()
}

fn length(key: &str, label: &str, help: &str, default: &str) -> Param {
    Param::new(
        key,
        label,
        help,
        ParamKind::Length {
            default: default.to_owned(),
        },
    )
}

impl FeatureKind for MoveFace {
    fn type_name(&self) -> &str {
        "builtin/move_face"
    }

    fn label(&self) -> &str {
        "Move Face"
    }

    fn params(&self) -> Vec<Param> {
        let along = |key: &str, label: &str| {
            length(key, label, "How far to move along this axis.", "0")
                .optional()
                .when("type", &["translate"])
        };
        vec![
            faces_param("The faces to move."),
            choices(
                "type",
                "Type",
                "Offset each face along its normal, or translate the faces together.",
                TYPES,
            ),
            length(
                "distance",
                "Distance",
                "How far to push each face out of the body.",
                "2 mm",
            )
            .optional()
            .when("type", &["offset"]),
            choices("flip", "Flip", "Push into the body instead.", YES_NO)
                .when("type", &["offset"]),
            along("dx", "ΔX"),
            along("dy", "ΔY"),
            along("dz", "ΔZ"),
        ]
    }

    fn check(&self, definition: Object) -> Result<Object, String> {
        read_move(&definition)?;
        Ok(ordered(definition, &MOVE_KEYS))
    }

    fn build(&self, feature: &Feature, api: &mut dyn ModelingApi) -> Result<(), FeatureError> {
        let (selections, motion) = read_move(&feature.definition).map_err(FeatureError::invalid)?;
        match motion {
            Motion::Offset { distance, flip } => {
                let mut by = api.length(&distance)?;
                if by == 0.0 {
                    return Err(FeatureError::invalid("distance: must not be zero"));
                }
                if flip {
                    by = -by;
                }
                let picked = resolve(api, &selections)?;
                api.offset_faces(&picked, by)
            }
            Motion::Translate(expressions) => {
                let mut by = [0.0; 3];
                for (out, expression) in by.iter_mut().zip(&expressions) {
                    *out = api.length(expression)?;
                }
                let picked = resolve(api, &selections)?;
                api.move_faces(&picked, by)
            }
        }
    }
}

impl FeatureKind for DeleteFace {
    fn type_name(&self) -> &str {
        "builtin/delete_face"
    }

    fn label(&self) -> &str {
        "Delete Face"
    }

    fn params(&self) -> Vec<Param> {
        vec![faces_param("The faces to delete and close over.")]
    }

    fn check(&self, definition: Object) -> Result<Object, String> {
        only(&definition, &DELETE_KEYS, "")?;
        faces(&definition)?;
        Ok(ordered(definition, &DELETE_KEYS))
    }

    fn build(&self, feature: &Feature, api: &mut dyn ModelingApi) -> Result<(), FeatureError> {
        let selections = faces(&feature.definition).map_err(FeatureError::invalid)?;
        let picked = resolve(api, &selections)?;
        api.delete_faces(&picked)
    }
}
