//! What the window marks for the cosmetic weld beads of a project.

use collet_commands::Snapshot;
use collet_doc::Selection;
use collet_features::BEAD_TYPE;
use serde_json::Value;

/// The edges of every weld bead that is not suppressed, as a displayed edge refers to them.
pub fn weld_bead_edges(snapshot: &Snapshot) -> Vec<Value> {
    snapshot
        .project
        .parts()
        .flat_map(|part| &part.features)
        .filter(|f| !f.suppressed && f.feature_type.as_str() == BEAD_TYPE)
        .filter_map(|f| f.definition.get("edges")?.as_array())
        .flatten()
        .filter_map(|edge| Selection::from_json(edge).ok())
        .map(|edge| edge.to_json())
        .collect()
}
