//! Commands on the configurations of a part (ADR-0039). Values that differ per configuration
//! are set with the `configuration` option of the appearance, property and feature commands.

use collet_core::{ConfigId, DocId};
use collet_doc::{Configuration, DEFAULT_CONFIGURATION, Part, configured_part};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::{edit_part, non_empty, part, rejected};
use crate::registry::{Command, CommandError, Ctx};
use crate::snapshot::Snapshot;

pub(super) fn commands() -> Vec<Command> {
    vec![
        Command::mutation(
            "configuration.create",
            "Add configuration",
            "Adds a configuration (a named variant) to a part. It follows Default, the part as \
             it is, until values are set for it with the `configuration` option of \
             feature.suppress, feature.edit, material.set, appearance.set, \
             body.set_appearance and property.set. `copy_of` starts it from another \
             configuration's values.",
            create,
        ),
        Command::mutation(
            "configuration.rename",
            "Rename configuration",
            "Changes the name of a configuration.",
            rename,
        ),
        Command::mutation(
            "configuration.delete",
            "Delete configuration",
            "Removes a configuration and its values. A part that was in it goes back to \
             Default.",
            delete,
        ),
        Command::mutation(
            "configuration.activate",
            "Activate configuration",
            "Shows and builds a part in a configuration; leave `id` out for Default. Nothing \
             in the project files changes.",
            activate,
        ),
        Command::query(
            "configuration.list",
            "List configurations",
            "The configurations of a part with their values, the active one, and values that \
             name something which no longer exists.",
            list,
        ),
    ]
}

/// The configuration `id` of `part`, to change.
pub(super) fn configuration_mut<'a>(
    part: &'a mut Part,
    id: &ConfigId,
) -> Result<&'a mut Configuration, CommandError> {
    part.configurations
        .iter_mut()
        .find(|c| &c.id == id)
        .ok_or_else(|| no_configuration(id))
}

fn no_configuration(id: &ConfigId) -> CommandError {
    CommandError::NotFound {
        what: "configuration",
        id: id.to_string(),
    }
}

/// `name` checked: not empty, not Default, not the name of another configuration.
pub(super) fn free_name(
    part: &Part,
    name: &str,
    except: Option<&ConfigId>,
) -> Result<String, CommandError> {
    let name = non_empty(name, "a configuration name")?;
    if name.eq_ignore_ascii_case(DEFAULT_CONFIGURATION) {
        return Err(rejected(
            "`Default` is the part itself; choose another name",
        ));
    }
    if part
        .configurations
        .iter()
        .any(|c| Some(&c.id) != except && c.name.eq_ignore_ascii_case(&name))
    {
        return Err(rejected(format!(
            "there is already a configuration `{name}`"
        )));
    }
    Ok(name)
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Create {
    /// The part.
    #[schemars(with = "String")]
    part: DocId,
    /// The configuration's name.
    name: String,
    /// Start with the values of this configuration.
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    copy_of: Option<ConfigId>,
}

#[derive(Debug, Serialize, JsonSchema)]
struct Created {
    /// The new configuration's id.
    #[schemars(with = "String")]
    id: ConfigId,
}

fn create(
    snapshot: &Snapshot,
    params: Create,
    ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Created), CommandError> {
    let id = ConfigId::mint_from(ctx.ids).map_err(|e| rejected(e.to_string()))?;
    edit_part(snapshot, &params.part, |part| {
        let name = free_name(part, &params.name, None)?;
        if part.configuration(&id).is_some() {
            return Err(rejected(format!("id `{id}` is already used")));
        }
        let mut made = match &params.copy_of {
            Some(source) => part
                .configuration(source)
                .ok_or_else(|| no_configuration(source))?
                .clone(),
            None => Configuration::new(id.clone(), ""),
        };
        made.id = id.clone();
        made.name = name;
        part.configurations.push(made);
        Ok(Created { id })
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Rename {
    /// The part.
    #[schemars(with = "String")]
    part: DocId,
    /// The configuration.
    #[schemars(with = "String")]
    id: ConfigId,
    /// The new name.
    name: String,
}

#[derive(Debug, Serialize, JsonSchema)]
struct Done {}

fn rename(
    snapshot: &Snapshot,
    params: Rename,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    edit_part(snapshot, &params.part, |part| {
        let name = free_name(part, &params.name, Some(&params.id))?;
        configuration_mut(part, &params.id)?.name = name;
        Ok(Done {})
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Target {
    /// The part.
    #[schemars(with = "String")]
    part: DocId,
    /// The configuration.
    #[schemars(with = "String")]
    id: ConfigId,
}

fn delete(
    snapshot: &Snapshot,
    params: Target,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    let (mut next, done) = edit_part(snapshot, &params.part, |part| {
        configuration_mut(part, &params.id)?;
        part.configurations.retain(|c| c.id != params.id);
        Ok(Done {})
    })?;
    if next.active.get(&params.part) == Some(&params.id) {
        next.active.remove(&params.part);
    }
    Ok((next, done))
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Activate {
    /// The part.
    #[schemars(with = "String")]
    part: DocId,
    /// The configuration; leave out for Default.
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    id: Option<ConfigId>,
}

fn activate(
    snapshot: &Snapshot,
    params: Activate,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    let found = part(snapshot, &params.part)?;
    let mut next = snapshot.clone();
    match params.id {
        Some(id) => {
            if found.configuration(&id).is_none() {
                return Err(no_configuration(&id));
            }
            next.active.insert(params.part, id);
        }
        None => {
            next.active.remove(&params.part);
        }
    }
    Ok((next, Done {}))
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Of {
    /// The part.
    #[schemars(with = "String")]
    part: DocId,
}

fn list(snapshot: &Snapshot, params: Of) -> Result<Map<String, Value>, CommandError> {
    let part = part(snapshot, &params.part)?;
    let rows: Vec<Value> = part
        .configurations
        .iter()
        .map(|c| {
            let (_, problems) = configured_part(part, &snapshot.project.parameters, c);
            json!({"configuration": c, "problems": problems})
        })
        .collect();
    let mut out = Map::new();
    out.insert(
        "active".to_owned(),
        json!(snapshot.active.get(&params.part).map(ConfigId::as_str)),
    );
    out.insert("configurations".to_owned(), rows.into());
    Ok(out)
}
