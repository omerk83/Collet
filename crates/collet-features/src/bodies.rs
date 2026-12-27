//! Inputs that take whole bodies. A body is picked by any of its faces, tagged with its body
//! when the part has several (ADR-0022).

use collet_doc::{EntityKind, Object, Selection};
use collet_rebuild::{BodyRef, FeatureError, ModelingApi, Param, ParamKind};
use serde_json::Value;

/// The input that picks bodies.
pub fn param(key: &str, label: &str, help: &str) -> Param {
    Param::new(
        key,
        label,
        help,
        ParamKind::Select {
            entity: EntityKind::Face,
            faces_too: false,
        },
    )
}

/// The selections of input `key`; at least one.
pub fn picks(definition: &Object, key: &str) -> Result<Vec<Selection>, String> {
    match definition.get(key) {
        Some(Value::Array(list)) if !list.is_empty() => list
            .iter()
            .enumerate()
            .map(|(i, item)| Selection::from_json(item).map_err(|e| format!("{key}[{i}]: {e}")))
            .collect(),
        Some(Value::Array(_)) | None => Err(format!("{key}: pick a body by one of its faces")),
        Some(_) => Err(format!("{key}: expected a list of face selections")),
    }
}

/// The bodies the picks of input `key` are on, each once, in the order they were picked.
pub fn resolve(
    api: &mut dyn ModelingApi,
    key: &str,
    selections: &[Selection],
) -> Result<Vec<BodyRef>, FeatureError> {
    let mut found = Vec::new();
    for selection in selections {
        let selected = api.select(selection)?;
        // Carrying on with a body missing would silently give another shape.
        if selected.lost > 0 || selected.items.is_empty() {
            return Err(FeatureError::lost(format!(
                "{key}: a picked body no longer exists"
            )));
        }
        for (body, _) in selected.items {
            if !found.contains(&body) {
                found.push(body);
            }
        }
    }
    Ok(found)
}
