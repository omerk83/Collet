//! The guard of the freeze bar (ADR-0046): no command changes a frozen feature.

use collet_doc::{Document, Part};

use crate::registry::CommandError;
use crate::snapshot::Snapshot;

/// What a rebuild reads of the features down to the freeze bar. Names are left out: renaming
/// a frozen feature changes nothing that is built.
fn frozen(part: &Part) -> Option<Vec<(&str, &str, &collet_doc::Object, bool)>> {
    let through = part.position(&part.freeze.as_ref()?.through)?;
    Some(
        part.features[..=through]
            .iter()
            .map(|f| {
                (
                    f.id.as_str(),
                    f.feature_type.as_str(),
                    &f.definition,
                    f.suppressed,
                )
            })
            .collect(),
    )
}

/// Refuses `after` if it differs from `before` above a freeze bar that stayed where it was.
pub(crate) fn check(before: &Snapshot, after: &Snapshot) -> Result<(), CommandError> {
    for document in &before.project.documents {
        let Document::Part(part) = document else {
            continue;
        };
        let Some(now) = after.project.part(&part.id) else {
            continue;
        };
        if now.freeze == part.freeze && frozen(part) != frozen(now) {
            return Err(CommandError::Rejected(format!(
                "that would change a frozen feature of `{}`; move the freeze bar up first",
                part.name
            )));
        }
    }
    Ok(())
}
