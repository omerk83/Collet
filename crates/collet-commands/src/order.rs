//! The guard of the tree's order (#660): a feature uses only what comes before it. No
//! command adds a use of a later feature, whoever calls it.

use std::collections::BTreeSet;

use collet_doc::{Document, Feature, Part};
use serde_json::Value;

use crate::registry::CommandError;
use crate::snapshot::Snapshot;

/// Whether a string anywhere in `value` carries `id`. A reference into another component
/// (`external`, ADR-0052) names that component's features, which have no place in this tree.
fn names(value: &Value, id: &str) -> bool {
    match value {
        Value::String(text) => text.contains(id),
        Value::Array(items) => items.iter().any(|v| names(v, id)),
        Value::Object(map) => map
            .iter()
            .any(|(key, v)| key != "external" && (key.contains(id) || names(v, id))),
        _ => false,
    }
}

/// The later features `feature`, at `index`, uses, in Default or in a configuration.
fn forward<'a>(part: &'a Part, index: usize, feature: &Feature) -> BTreeSet<&'a str> {
    let values = std::iter::once(&feature.definition).chain(
        part.configurations
            .iter()
            .filter_map(|c| c.features.get(feature.id.as_str()))
            .map(|o| &o.values),
    );
    let values: Vec<Value> = values
        .map(|v| Value::Object(v.clone().into_iter().collect()))
        .collect();
    part.features[index + 1..]
        .iter()
        .map(|later| later.id.as_str())
        .filter(|id| values.iter().any(|v| names(v, id)))
        .collect()
}

/// Refuses `after` if a feature in it uses a later one that it did not use in `before`. A
/// use that was already there stays, so that a broken part can still be repaired.
pub(crate) fn check(before: &Snapshot, after: &Snapshot) -> Result<(), CommandError> {
    for document in &after.project.documents {
        let Document::Part(part) = document else {
            continue;
        };
        let old = before.project.part(&part.id);
        if old.is_some_and(|old| std::sync::Arc::ptr_eq(old, part)) {
            continue;
        }
        for (index, feature) in part.features.iter().enumerate() {
            let was = old.and_then(|old| {
                let at = old.position(&feature.id)?;
                Some((old, at))
            });
            if let Some((old, at)) = was
                && old.features[at].definition == feature.definition
                && old.configurations == part.configurations
            {
                continue;
            }
            let mut new = forward(part, index, feature);
            if let Some((old, at)) = was {
                for id in forward(old, at, &old.features[at]) {
                    new.remove(id);
                }
            }
            if let Some(id) = new.first() {
                let later = part
                    .features
                    .iter()
                    .find(|f| f.id.as_str() == *id)
                    .map_or(*id, |f| f.name.as_str());
                return Err(CommandError::Rejected(format!(
                    "`{}` cannot use `{later}`, which comes after it in the tree.",
                    feature.name
                )));
            }
        }
    }
    Ok(())
}
