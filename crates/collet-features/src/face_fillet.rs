//! `builtin/face_fillet`: round between two faces that need not meet (SolidWorks' face
//! fillet).
//!
//! ```json
//! {"first": [{"face": "f_x1/cap-end"}], "second": [{"face": "f_x1/side/e_a2"}], "radius": "4 mm"}
//! ```
//!
//! The rolling ball touches both faces, and whatever lies between them (a chamfer, a step's
//! corner) is consumed. The two faces are flat, or one is flat and the other a cylinder
//! square to it. The round face is named from both.

use collet_doc::{EntityKind, Feature, Object, Selection};
use collet_rebuild::{BodyRef, Entity, FeatureError, FeatureKind, ModelingApi, Param, ParamKind};
use serde_json::Value;

use crate::fields::{expression, only, ordered};

/// The face fillet feature.
#[derive(Debug, Clone, Copy, Default)]
pub struct FaceFillet;

const KEYS: [&str; 3] = ["first", "second", "radius"];

fn read(definition: &Object, key: &str) -> Result<Vec<Selection>, String> {
    match definition.get(key) {
        Some(Value::Array(list)) if !list.is_empty() => list
            .iter()
            .enumerate()
            .map(|(i, item)| Selection::from_json(item).map_err(|e| format!("{key}[{i}]: {e}")))
            .collect(),
        Some(Value::Array(_)) | None => Err(format!("{key}: pick a face")),
        Some(_) => Err(format!("{key}: expected a list of face selections")),
    }
}

/// The one face the selections stand for now.
fn face(
    api: &mut dyn ModelingApi,
    key: &str,
    selections: &[Selection],
) -> Result<(BodyRef, Entity), FeatureError> {
    let mut found = Vec::new();
    for selection in selections {
        for item in api.select(selection)?.items {
            if !matches!(item.1, Entity::Face(_)) {
                return Err(FeatureError::invalid(format!("{key}: pick a face")));
            }
            found.push(item);
        }
    }
    found.sort();
    found.dedup();
    match found[..] {
        [one] => Ok(one),
        [] => Err(FeatureError::lost(format!(
            "{key}: the face no longer exists"
        ))),
        _ => Err(FeatureError::invalid(format!("{key}: pick one face"))),
    }
}

impl FeatureKind for FaceFillet {
    fn type_name(&self) -> &str {
        "builtin/face_fillet"
    }

    fn label(&self) -> &str {
        "Face fillet"
    }

    fn params(&self) -> Vec<Param> {
        let select = |key: &str, label: &str, help: &str| {
            Param::new(
                key,
                label,
                help,
                ParamKind::Select {
                    entity: EntityKind::Face,
                    faces_too: false,
                },
            )
        };
        vec![
            select("first", "Face 1", "The first face the round touches."),
            select("second", "Face 2", "The second face the round touches."),
            Param::new(
                "radius",
                "Radius",
                "The radius of the rounding.",
                ParamKind::Length {
                    default: "2 mm".to_owned(),
                },
            ),
        ]
    }

    fn check(&self, definition: Object) -> Result<Object, String> {
        only(&definition, &KEYS, "")?;
        read(&definition, "first")?;
        read(&definition, "second")?;
        expression(&definition, "radius")?;
        Ok(ordered(definition, &KEYS))
    }

    fn build(&self, feature: &Feature, api: &mut dyn ModelingApi) -> Result<(), FeatureError> {
        let d = &feature.definition;
        let first = read(d, "first").map_err(FeatureError::invalid)?;
        let second = read(d, "second").map_err(FeatureError::invalid)?;
        let expr = expression(d, "radius").map_err(FeatureError::invalid)?;
        let first = face(api, "first", &first)?;
        let second = face(api, "second", &second)?;
        if first == second {
            return Err(FeatureError::invalid("second: pick another face"));
        }
        let radius = api.length(&expr)?;
        if radius <= 0.0 {
            return Err(FeatureError::invalid(format!(
                "radius: `{expr}` is {radius} mm; it must be more than zero"
            )));
        }
        api.face_fillet([first, second], radius)
    }
}
