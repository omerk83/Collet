//! `builtin/import`: the solids of a STEP file kept inside the part.
//!
//! ```json
//! {
//!   "file": "9f2c...64 hex digits of the file's SHA-256...",
//!   "bodies": ["3a91c0d27be4f801", "c04b17e9aa5d2236"]
//! }
//! ```
//!
//! - `file`: the content hash of a STEP file in the part's `imports` folder
//!   (`parts/<name>/imports/<hash>.step`). The file is stored once, where the project is, so
//!   the project stays self-contained and the feature does not depend on a path on one
//!   machine.
//! - `bodies`: one geometric fingerprint per solid, in the order the file lists them when it
//!   was imported. The kernel's own order is never used; see ADR-0019. Optional: without it
//!   the bodies are sorted by fingerprint.
//!
//! Every solid becomes one body of the part. Faces are named from their geometry
//! (`feature/imported/#k`); faces geometry cannot tell apart share a name and the feature
//! carries a warning. The feature has no inputs a person edits, so it declares no parameters:
//! the file is chosen when it is imported (`part.import_step`).

use collet_doc::{Feature, Object, is_import_hash};
use collet_rebuild::{FeatureError, FeatureKind, ModelingApi, Param};
use serde_json::Value;

use crate::fields::{only, ordered, string};

/// The import feature.
#[derive(Debug, Clone, Copy, Default)]
pub struct Import;

const KEYS: [&str; 2] = ["file", "bodies"];

struct Definition {
    file: String,
    bodies: Vec<String>,
}

fn read(definition: &Object) -> Result<Definition, String> {
    only(definition, &KEYS, "")?;
    let file = string(definition, "file")?;
    if !is_import_hash(file) {
        return Err("file: expected the 64 hex digits of the file's SHA-256".to_owned());
    }
    let bodies = match definition.get("bodies") {
        None => Vec::new(),
        Some(Value::Array(list)) => list
            .iter()
            .map(|v| match v.as_str() {
                Some(text) if !text.is_empty() => Ok(text.to_owned()),
                _ => Err("bodies: expected a list of fingerprints".to_owned()),
            })
            .collect::<Result<_, _>>()?,
        Some(_) => return Err("bodies: expected a list of fingerprints".to_owned()),
    };
    Ok(Definition {
        file: file.to_owned(),
        bodies,
    })
}

impl FeatureKind for Import {
    fn type_name(&self) -> &str {
        "builtin/import"
    }

    fn label(&self) -> &str {
        "Imported"
    }

    fn params(&self) -> Vec<Param> {
        Vec::new()
    }

    fn check(&self, definition: Object) -> Result<Object, String> {
        read(&definition)?;
        Ok(ordered(definition, &KEYS))
    }

    fn build(&self, feature: &Feature, api: &mut dyn ModelingApi) -> Result<(), FeatureError> {
        let definition = read(&feature.definition).map_err(FeatureError::invalid)?;
        for body in api.import_step(&definition.file, &definition.bodies)? {
            api.add_body(body)?;
        }
        Ok(())
    }
}
