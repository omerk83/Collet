//! `builtin/full_round`: round a face away completely, between two parallel faces.
//!
//! ```json
//! {"centre": [{"face": "f_x1/side/e_a2"}], "sides": [{"face": "f_x1/cap-start"}, {"face": "f_x1/cap-end"}]}
//! ```
//!
//! `centre` is the face to remove; `sides` are the two parallel planar faces it runs between.
//! The result is a half-cylinder tangent to both, of radius half the gap. The cylinder takes
//! the centre face's name.

use collet_doc::{EntityKind, Feature, Object, Selection};
use collet_rebuild::{Entity, FeatureError, FeatureKind, ModelingApi, Param, ParamKind};
use serde_json::Value;

use crate::fields::{only, ordered};

/// The full round feature.
#[derive(Debug, Clone, Copy, Default)]
pub struct FullRound;

const KEYS: [&str; 2] = ["centre", "sides"];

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

fn faces(
    api: &mut dyn ModelingApi,
    key: &str,
    selections: &[Selection],
) -> Result<Vec<(collet_rebuild::BodyRef, Entity)>, FeatureError> {
    let mut found = Vec::new();
    for selection in selections {
        let selected = api.select(selection)?;
        for item in selected.items {
            if !matches!(item.1, Entity::Face(_)) {
                return Err(FeatureError::invalid(format!("{key}: pick faces")));
            }
            found.push(item);
        }
    }
    found.sort();
    found.dedup();
    if found.is_empty() {
        return Err(FeatureError::lost(format!(
            "{key}: the face no longer exists"
        )));
    }
    Ok(found)
}

impl FeatureKind for FullRound {
    fn type_name(&self) -> &str {
        "builtin/full_round"
    }

    fn label(&self) -> &str {
        "Full round"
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
            select(
                "centre",
                "Face to round",
                "The face that becomes a half-cylinder.",
            ),
            select(
                "sides",
                "Between faces",
                "The two parallel planar faces it runs between.",
            ),
        ]
    }

    fn check(&self, definition: Object) -> Result<Object, String> {
        only(&definition, &KEYS, "")?;
        read(&definition, "centre")?;
        read(&definition, "sides")?;
        Ok(ordered(definition, &KEYS))
    }

    fn build(&self, feature: &Feature, api: &mut dyn ModelingApi) -> Result<(), FeatureError> {
        let d = &feature.definition;
        let centre = read(d, "centre").map_err(FeatureError::invalid)?;
        let sides = read(d, "sides").map_err(FeatureError::invalid)?;
        let centre = faces(api, "centre", &centre)?;
        let sides = faces(api, "sides", &sides)?;
        let ([centre], [a, b]) = (&centre[..], &sides[..]) else {
            return Err(FeatureError::invalid(
                "a full round takes one face to round and two faces it runs between",
            ));
        };
        api.full_round(*centre, [*a, *b])
    }
}
