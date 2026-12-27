//! Commands on the datums of a part: whether a plane or the origin is drawn (ADR-0023).
//!
//! A datum is named as a sketch names it: `XY`, `XZ`, `YZ`, or `origin`.

use collet_core::DocId;
use collet_doc::{DATUMS, DatumLook, Part};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{edit_part, rejected};
use crate::registry::{Command, CommandError, Ctx};
use crate::snapshot::Snapshot;

pub(super) fn commands() -> Vec<Command> {
    vec![Command::mutation(
        "plane.set_hidden",
        "Hide or show plane",
        "Hides or shows some of a part's planes (`XY`, `XZ`, `YZ`) and its `origin` in the 3D \
         view, as `planes`, for example `[\"XY\", \"origin\"]`. A part with no body shows them \
         all whatever this says; after that a plane is hidden unless it was shown and the origin \
         is shown unless it was hidden.",
        set_hidden,
    )]
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Hidden {
    /// The part.
    #[schemars(with = "String")]
    part: DocId,
    /// Which: `XY` (Top), `XZ` (Front), `YZ` (Right) or `origin`.
    planes: Vec<String>,
    /// True to hide, false to show.
    hidden: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
struct Done {}

fn set_hidden(
    snapshot: &Snapshot,
    params: Hidden,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    if params.planes.is_empty() {
        return Err(rejected("`planes` names no plane".to_owned()));
    }
    if let Some(bad) = params.planes.iter().find(|p| !DATUMS.contains(&p.as_str())) {
        return Err(rejected(format!(
            "`{bad}` is not a plane; use XY, XZ, YZ or origin"
        )));
    }
    edit_part(snapshot, &params.part, |part: &mut Part| {
        for plane in &params.planes {
            let mut entry = part.datums.remove(plane).unwrap_or_default();
            entry.set_hidden(plane, params.hidden);
            if !DatumLook::is_default(&entry) {
                part.datums.insert(plane.clone(), entry);
            }
        }
        Ok(Done {})
    })
}
