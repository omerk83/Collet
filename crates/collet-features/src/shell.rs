//! `builtin/shell`: hollow a body inward, removing one or more open faces.
//!
//! ```json
//! {"faces": [{"face": "f_p03hz1vd/cap-end"}], "thickness": "2 mm"}
//! ```
//!
//! `faces` is a non-empty list of face selections. All resolved faces must belong to one body. A
//! face that no longer exists is reported as a warning if other faces remain, or fails with
//! [`collet_rebuild::ErrorKind::Lost`] when none remain.

use collet_doc::{EntityKind, Feature, Object, Selection};
use collet_rebuild::{Entity, FeatureError, FeatureKind, ModelingApi, Param, ParamKind};
use serde_json::Value;

use crate::fields::{expression, only, ordered};

/// The shell feature.
#[derive(Debug, Clone, Copy, Default)]
pub struct Shell;

fn read(definition: &Object) -> Result<(Vec<Selection>, String), String> {
    only(definition, &["faces", "thickness"], "")?;
    let faces = match definition.get("faces") {
        Some(Value::Array(list)) if !list.is_empty() => list
            .iter()
            .enumerate()
            .map(|(i, item)| Selection::from_json(item).map_err(|e| format!("faces[{i}]: {e}")))
            .collect::<Result<Vec<_>, _>>()?,
        Some(Value::Array(_)) | None => {
            return Err("faces: pick at least one face to remove".to_owned());
        }
        Some(_) => return Err("faces: expected a list of face selections".to_owned()),
    };
    Ok((faces, expression(definition, "thickness")?))
}

impl FeatureKind for Shell {
    fn type_name(&self) -> &str {
        "builtin/shell"
    }

    fn label(&self) -> &str {
        "Shell"
    }

    fn params(&self) -> Vec<Param> {
        vec![
            Param::new(
                "faces",
                "Faces to remove",
                "The faces to open.",
                ParamKind::Select {
                    entity: EntityKind::Face,
                    faces_too: false,
                },
            ),
            Param::new(
                "thickness",
                "Thickness",
                "The inward wall thickness.",
                ParamKind::Length {
                    default: "2 mm".to_owned(),
                },
            ),
        ]
    }

    fn check(&self, definition: Object) -> Result<Object, String> {
        read(&definition)?;
        Ok(ordered(definition, &["faces", "thickness"]))
    }

    fn build(&self, feature: &Feature, api: &mut dyn ModelingApi) -> Result<(), FeatureError> {
        let (selections, expr) = read(&feature.definition).map_err(FeatureError::invalid)?;
        let thickness = api.length(&expr)?;
        if thickness <= 0.0 {
            return Err(FeatureError::invalid(format!(
                "thickness: `{expr}` is {thickness} mm; it must be more than zero"
            )));
        }
        let mut faces = Vec::new();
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
        if lost > 0 {
            api.warn(format!(
                "faces: {lost} selected face(s) no longer exist and were left out"
            ));
        }
        api.shell(&faces, thickness)
    }
}
