//! Whether a sketch is drawn in the 3D view (ADR-0024).
//!
//! A sketch nobody has shown or hidden follows the SolidWorks rule: shown until a feature
//! uses it, hidden after. This command records a choice; the rule itself is applied where
//! the rebuild report is made, because it depends on the features that use the sketch.

use collet_core::{DocId, FeatureId};
use collet_doc::{Part, SketchLook};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{edit_part, no_feature, rejected};
use crate::registry::{Command, CommandError, Ctx};
use crate::snapshot::Snapshot;

pub(super) fn commands() -> Vec<Command> {
    vec![Command::mutation(
        "sketch.set_hidden",
        "Hide or show sketch",
        "Hides a sketch (it is not drawn in the 3D view) or shows it again. The sketch still \
         exists and features still use it. Leave `hidden` out to go back to the default: a \
         sketch is shown until a feature uses it and hidden after.",
        set_hidden,
    )]
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Hidden {
    /// The part.
    #[schemars(with = "String")]
    part: DocId,
    /// The sketch feature.
    #[schemars(with = "String")]
    feature: FeatureId,
    /// True to hide, false to show; leave out for the default.
    #[serde(default)]
    hidden: Option<bool>,
}

#[derive(Debug, Serialize, JsonSchema)]
struct Done {}

fn set_hidden(
    snapshot: &Snapshot,
    params: Hidden,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    edit_part(snapshot, &params.part, |part: &mut Part| {
        let feature = part
            .feature(&params.feature)
            .ok_or_else(|| no_feature(&params.feature))?;
        if !collet_doc::is_sketch(feature.feature_type.as_str()) {
            return Err(rejected(format!(
                "`{}` is not a sketch; only sketches can be shown or hidden this way",
                feature.name
            )));
        }
        let key = params.feature.to_string();
        match params.hidden {
            Some(hidden) => {
                let mut look = part.sketches.remove(&key).unwrap_or(SketchLook {
                    hidden,
                    extra: Default::default(),
                });
                look.hidden = hidden;
                part.sketches.insert(key, look);
            }
            None => {
                part.sketches.remove(&key);
            }
        }
        Ok(Done {})
    })
}
