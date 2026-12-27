//! Commands that bring files into a part.

use std::sync::Arc;

use collet_core::{DocId, FeatureId};
use collet_doc::{Feature, FeatureType, Object};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::feature::{default_name, position};
use super::{edit_part, non_empty, rejected};
use crate::registry::{Command, CommandError, Ctx, Kind};
use crate::snapshot::{Snapshot, sha256};

/// The biggest STEP file a part takes, in bytes: a project is a folder of small text files
/// and goes through git.
pub const MAX_STEP_BYTES: usize = 64 * 1024 * 1024;

pub(super) fn commands() -> Vec<Command> {
    vec![
        Command::mutation(
            "part.import_step",
            "Import STEP",
            "Adds the solids of a STEP file to a part as one `builtin/import` feature and returns \
         its id. `content` is the text of the file (STEP is text); it is kept inside the \
         project. Each solid becomes one body; later features can build on them, for example \
         fillet an imported edge. `bodies` is optional: one fingerprint per solid in file \
         order, as the application records when it imports from a path.",
            import_step,
        ),
        Command::new(
            "part.export_step",
            Kind::Effect,
            "Export STEP",
            "Writes the visible bodies of a part, built up to its rollback bar, to a STEP \
             file at `path` (an absolute path or one relative to the project folder). Does \
             not change the document.",
            crate::registry::schema::<ExportStep>(),
            crate::registry::schema::<Exported>(),
            |_, _, _| Err(CommandError::Rejected(EFFECT_NOTE.to_owned())),
        ),
    ]
}

const EFFECT_NOTE: &str = "part.export_step writes a file and runs through the application session";

/// Parameters of `part.export_step`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExportStep {
    /// The part.
    #[schemars(with = "String")]
    pub part: DocId,
    /// Where to write the file.
    pub path: String,
}

/// Result of `part.export_step`.
#[derive(Debug, Serialize, JsonSchema)]
pub struct Exported {
    /// The file written.
    pub path: String,
    /// Its size in bytes.
    pub bytes: u64,
}

/// Parameters of `part.import_step`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImportStep {
    /// The part.
    #[schemars(with = "String")]
    pub part: DocId,
    /// The text of the STEP file (`ISO-10303-21; ... END-ISO-10303-21;`).
    #[serde(default)]
    pub content: Option<String>,
    /// Instead of `content`: the path of a STEP file (absolute, or relative to the project
    /// folder). The application reads it before the command runs; the command itself only
    /// ever sees the text, so a replay needs no file.
    #[serde(default)]
    pub path: Option<String>,
    /// The name in the feature tree. Leave out for `Import1`, `Import2`, ...
    #[serde(default)]
    pub name: Option<String>,
    /// One fingerprint per solid, in file order. The application fills this in.
    #[serde(default)]
    pub bodies: Vec<String>,
    /// Put the new feature in front of this one; by default at the rollback bar or the end.
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    pub before: Option<FeatureId>,
}

#[derive(Debug, Serialize, JsonSchema)]
struct Imported {
    /// The new feature's id.
    #[schemars(with = "String")]
    id: FeatureId,
    /// Its name.
    name: String,
    /// Where the file is kept: the content hash that names it.
    file: String,
}

/// Whether `text` starts like a STEP exchange file.
fn looks_like_step(text: &str) -> bool {
    text.trim_start().starts_with("ISO-10303-21;")
}

fn import_step(
    snapshot: &Snapshot,
    params: ImportStep,
    ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Imported), CommandError> {
    let Some(content) = params.content else {
        return Err(rejected(
            "give `path` (a STEP file) or `content` (its text); a command that sees neither \
             was not run through the application session",
        ));
    };
    if !looks_like_step(&content) {
        return Err(rejected(
            "`content` is not a STEP file: it must start with `ISO-10303-21;`",
        ));
    }
    if content.len() > MAX_STEP_BYTES {
        return Err(rejected(format!(
            "the STEP file is {} MB; a part takes at most {} MB",
            content.len() / (1024 * 1024),
            MAX_STEP_BYTES / (1024 * 1024)
        )));
    }
    let file = sha256(&content);
    let mut definition = Object::new();
    definition.insert("file".to_owned(), Value::String(file.clone()));
    if !params.bodies.is_empty() {
        definition.insert(
            "bodies".to_owned(),
            Value::Array(params.bodies.into_iter().map(Value::String).collect()),
        );
    }
    let feature_type = FeatureType("builtin/import".to_owned());
    let definition = ctx
        .features
        .check(&feature_type, definition)
        .map_err(|m| rejected(format!("definition of `builtin/import`: {m}")))?;
    let id = FeatureId::mint_from(ctx.ids).map_err(|e| rejected(e.to_string()))?;
    let bar = snapshot.rollback.get(&params.part);
    let content: Arc<str> = Arc::from(content);
    edit_part(snapshot, &params.part, |part| {
        if part
            .features
            .iter()
            .chain(&part.detached)
            .any(|f| f.id == id)
        {
            return Err(rejected(format!("id `{id}` is already used")));
        }
        let index = match params.before.as_ref().or(bar) {
            Some(before) => position(part, before)?,
            None => part.features.len(),
        };
        let name = match &params.name {
            Some(name) => non_empty(name, "a feature name")?,
            None => default_name(part, &feature_type, &definition),
        };
        part.imports.insert(file.clone(), content);
        let mut feature = Feature::new(feature_type, name.clone(), definition);
        feature.id = id.clone();
        part.features.insert(index, Arc::new(feature));
        Ok(Imported { id, name, file })
    })
}
