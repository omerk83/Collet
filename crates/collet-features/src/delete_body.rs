//! `builtin/delete_body`: take bodies out of the part, as SolidWorks' Delete/Keep Body.
//!
//! ```json
//! {"kind": "delete", "bodies": [{"face": "f_x1/cap-end"}]}
//! ```
//!
//! `kind` is `delete` (the default: the picked bodies go) or `keep` (every other body goes).
//! A body is picked by any of its faces (ADR-0022). Features before this one are unchanged,
//! so suppressing or deleting it brings the bodies back.

use collet_doc::{Feature, Object, Selection};
use collet_rebuild::{FeatureError, FeatureKind, ModelingApi, Param, ParamKind};

use crate::bodies::{self, picks};
use crate::fields::{choice, only, ordered};

/// The delete/keep body feature.
#[derive(Debug, Clone, Copy, Default)]
pub struct DeleteBody;

const KEYS: [&str; 2] = ["kind", "bodies"];
const KINDS: [&str; 2] = ["delete", "keep"];

fn read(definition: &Object) -> Result<(bool, Vec<Selection>), String> {
    only(definition, &KEYS, "")?;
    let keep = choice(definition, "kind", &KINDS, "delete")? == "keep";
    Ok((keep, picks(definition, "bodies")?))
}

impl FeatureKind for DeleteBody {
    fn type_name(&self) -> &str {
        "builtin/delete_body"
    }

    fn label(&self) -> &str {
        "Delete/Keep Body"
    }

    fn params(&self) -> Vec<Param> {
        vec![
            Param::new(
                "kind",
                "Type",
                "Delete the picked bodies, or keep them and delete all others.",
                ParamKind::Choice {
                    options: KINDS.map(str::to_owned).to_vec(),
                    default: "delete".to_owned(),
                },
            )
            .optional(),
            bodies::param("bodies", "Bodies", "A face of each body."),
        ]
    }

    fn check(&self, definition: Object) -> Result<Object, String> {
        read(&definition)?;
        Ok(ordered(definition, &KEYS))
    }

    fn build(&self, feature: &Feature, api: &mut dyn ModelingApi) -> Result<(), FeatureError> {
        let (keep, selections) = read(&feature.definition).map_err(FeatureError::invalid)?;
        let picked = bodies::resolve(api, "bodies", &selections)?;
        for body in api.bodies() {
            if picked.contains(&body) != keep {
                api.remove_body(body)?;
            }
        }
        Ok(())
    }
}
