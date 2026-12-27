//! Commands on parameters.

use collet_core::expr::{is_reserved, is_valid_name};
use std::sync::Arc;

use collet_core::{ConfigId, DocId, Expr, FeatureId, ParamId};
use collet_doc::{
    Configuration, Document, Equation, Parameter, Place, broken_by, configured_part,
    parameter_values, rename_parameter, report,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{configuration::configuration_mut, edit_part, part, rejected};
use crate::registry::{Command, CommandError, Ctx};
use crate::snapshot::Snapshot;

mod freeze;

pub(super) fn commands() -> Vec<Command> {
    vec![
        Command::mutation(
            "parameter.set",
            "Set parameter",
            "Creates a parameter or changes its expression. Without `part` the parameter belongs \
             to the project and every part can use it. The expression may use units (`40 mm`, \
             `30 deg`), other parameters and functions (`width / 2`, `sqrt(a^2 + b^2)`). The \
             command fails, and nothing changes, if the expression has no value or if the \
             change would break another parameter. With `part` and `configuration` the expression \
             of an existing parameter is set for that configuration only.",
            set,
        ),
        Command::mutation(
            "parameter.delete",
            "Delete parameter",
            "Deletes a parameter. Fails if another parameter, a sketch dimension or a feature \
             uses it, unless `keep_values` is true: then each of those gets the parameter's \
             value as a number first. With `part` and `configuration` only that configuration's expression is \
             removed, so it follows Default again.",
            delete,
        ),
        Command::mutation(
            "parameter.rename",
            "Rename parameter",
            "Gives a parameter a new name and rewrites every parameter, sketch dimension and \
             feature field that uses it. No value changes.",
            rename,
        ),
    ]
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Set {
    /// The part that owns the parameter. Leave out for a project parameter.
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    part: Option<DocId>,
    /// The parameter's name: letters, digits and `_`, not starting with a digit.
    name: String,
    /// The expression, such as `40 mm` or `width / 2`.
    expr: String,
    /// A note. Leave out to keep the current note; an empty string removes it.
    #[serde(default)]
    note: Option<String>,
    /// Set the expression for this configuration only (needs `part`).
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    configuration: Option<ConfigId>,
}

/// A value in base units.
#[derive(Debug, Serialize, JsonSchema)]
pub(super) struct ValueOut {
    /// The number, in millimetres, radians and their products.
    pub(super) value: f64,
    /// What it measures: `length`, `angle`, `number`, `area`, ...
    pub(super) dimension: String,
}

impl From<collet_core::Quantity> for ValueOut {
    fn from(q: collet_core::Quantity) -> Self {
        Self {
            value: q.value,
            dimension: q.dim.to_string(),
        }
    }
}

#[derive(Debug, Serialize, JsonSchema)]
struct SetResult {
    /// The parameter's id.
    #[schemars(with = "String")]
    id: ParamId,
    /// True if the parameter is new.
    created: bool,
    /// Its value.
    value: ValueOut,
}

/// The parameter table `owner` names, in a copy of the snapshot.
fn edit_table<R>(
    snapshot: &Snapshot,
    owner: Option<&DocId>,
    edit: impl FnOnce(&mut Vec<Parameter>) -> Result<R, CommandError>,
) -> Result<(Snapshot, R), CommandError> {
    match owner {
        Some(id) => edit_part(snapshot, id, |part| edit(&mut part.parameters)),
        None => {
            let mut next = snapshot.clone();
            let result = edit(&mut next.project.parameters)?;
            Ok((next, result))
        }
    }
}

/// Whether one parameter has a value.
struct Health {
    owner: Option<DocId>,
    id: ParamId,
    name: String,
    state: Result<(), String>,
}

/// The state of every parameter of the project and its parts.
fn health(snapshot: &Snapshot) -> Vec<Health> {
    let project = &snapshot.project;
    let entry =
        |owner: Option<&DocId>, p: &Parameter, v: &Result<collet_core::Quantity, String>| Health {
            owner: owner.cloned(),
            id: p.id.clone(),
            name: p.name.clone(),
            state: v.clone().map(|_| ()),
        };
    let globals = parameter_values(project, None);
    let mut out: Vec<Health> = project
        .parameters
        .iter()
        .zip(&globals.project)
        .map(|(p, v)| entry(None, p, v))
        .collect();
    for part in project.parts() {
        let values = parameter_values(project, Some(part));
        out.extend(
            part.parameters
                .iter()
                .zip(&values.part)
                .map(|(p, v)| entry(Some(&part.id), p, v)),
        );
    }
    out
}

/// `snapshot` with part `id` as `configuration` makes it.
fn in_configuration(snapshot: &Snapshot, id: &DocId, configuration: &Configuration) -> Snapshot {
    let mut next = snapshot.clone();
    for document in &mut next.project.documents {
        if let Document::Part(part) = document
            && part.id == *id
        {
            let (made, _) = configured_part(part, &snapshot.project.parameters, configuration);
            *part = Arc::new(made);
        }
    }
    next
}

/// Fails if a parameter or an equation that had a value in `before` has none in `after`, in
/// Default or in any configuration.
pub(super) fn nothing_else_breaks(before: &Snapshot, after: &Snapshot) -> Result<(), CommandError> {
    breaks_nothing(before, after, &|_| false)?;
    for part in after.project.parts() {
        for configuration in &part.configurations {
            let Some(old) = before.project.part(&part.id) else {
                continue;
            };
            // A new configuration is compared with Default, which it starts as.
            let new = Configuration::new(configuration.id.clone(), configuration.name.clone());
            let was = old.configuration(&configuration.id).unwrap_or(&new);
            // What this change wrote itself is judged by whether it has a value, not by what
            // stood there before.
            let rewritten = |e: &Equation| {
                e.part == part.id && changed(was, configuration, &e.feature, &e.place)
            };
            breaks_nothing(
                &in_configuration(before, &part.id, was),
                &in_configuration(after, &part.id, configuration),
                &rewritten,
            )
            .map_err(|e| rejected(format!("in configuration `{}`: {e}", configuration.name)))?;
        }
    }
    Ok(())
}

/// Whether the two configurations say something different about one expression of a feature.
fn changed(was: &Configuration, now: &Configuration, feature: &FeatureId, place: &Place) -> bool {
    let of = |c: &Configuration| {
        let entry = c.features.get(feature.as_str());
        match place {
            Place::Dimension { id, .. } => entry
                .and_then(|e| e.dimensions.get(id))
                .map(|v| v.as_str().into()),
            Place::Field { pointer } => {
                let field = pointer.split('/').nth(1).unwrap_or_default();
                entry.and_then(|e| e.values.get(field)).cloned()
            }
        }
    };
    let of: &dyn Fn(&Configuration) -> Option<serde_json::Value> = &of;
    of(was) != of(now)
}

fn breaks_nothing(
    before: &Snapshot,
    after: &Snapshot,
    rewritten: &dyn Fn(&Equation) -> bool,
) -> Result<(), CommandError> {
    let was = health(before);
    for now in health(after) {
        let Err(message) = &now.state else { continue };
        let was_fine = was
            .iter()
            .any(|w| w.owner == now.owner && w.id == now.id && w.state.is_ok());
        if was_fine {
            let name = &now.name;
            return Err(rejected(format!(
                "this would break parameter `{name}`: {message}. Change `{name}` first."
            )));
        }
    }
    let mut was = report(&before.project);
    let now = report(&after.project);
    if let Some(bad) = now
        .equations
        .iter()
        .find(|e| rewritten(e) && e.value.is_err())
        && let Err(message) = &bad.value
    {
        return Err(rejected(format!("`{}`: {message}", bad.label)));
    }
    was.equations.retain(|e| !rewritten(e));
    if let Some((label, message)) = broken_by(&was, &now) {
        return Err(rejected(format!(
            "this would break `{label}`: {message}. Change `{label}` first."
        )));
    }
    Ok(())
}

/// Fails if `name` cannot be a parameter's name.
fn check_name(name: &str) -> Result<(), CommandError> {
    if !is_valid_name(name) {
        return Err(rejected(format!(
            "`{name}` is not a valid name: use letters, digits and `_`, not starting with a digit"
        )));
    }
    if is_reserved(name) {
        return Err(rejected(format!(
            "`{name}` is a unit, a function or a constant and cannot be a parameter name"
        )));
    }
    Ok(())
}

fn set(
    snapshot: &Snapshot,
    params: Set,
    ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, SetResult), CommandError> {
    let name = params.name.trim().to_owned();
    check_name(&name)?;
    let expr = params.expr.trim().to_owned();
    Expr::parse(&expr).map_err(|e| rejected(format!("`{expr}`: {e}")))?;
    if let Some(configuration) = &params.configuration {
        if params.note.is_some() {
            return Err(rejected("a configuration has no note of its own"));
        }
        let Some(part_id) = &params.part else {
            return Err(rejected("give the `part` whose configuration it is"));
        };
        return set_in_configuration(snapshot, part_id, configuration, &name, expr);
    }

    let (next, (id, created, index)) = edit_table(snapshot, params.part.as_ref(), |table| {
        let (index, created) = match table.iter().position(|p| p.name == name) {
            Some(index) => {
                table[index].expr = expr.clone();
                (index, false)
            }
            None => {
                let id = ParamId::mint_from(ctx.ids).map_err(|e| rejected(e.to_string()))?;
                if table.iter().any(|p| p.id == id) {
                    return Err(rejected(format!("id `{id}` is already used")));
                }
                let mut parameter = Parameter::new(name.clone(), expr.clone());
                parameter.id = id;
                table.push(parameter);
                (table.len() - 1, true)
            }
        };
        if let Some(note) = &params.note {
            table[index].note = (!note.is_empty()).then(|| note.clone());
        }
        Ok((table[index].id.clone(), created, index))
    })?;

    let owner = match &params.part {
        Some(id) => Some(part(&next, id)?),
        None => None,
    };
    let values = parameter_values(&next.project, owner.map(|p| p.as_ref()));
    let table = if owner.is_some() {
        &values.part
    } else {
        &values.project
    };
    let value = match table.get(index) {
        Some(Ok(q)) => *q,
        Some(Err(message)) => return Err(rejected(format!("`{name} = {expr}`: {message}"))),
        None => return Err(rejected("the parameter was not evaluated")),
    };
    nothing_else_breaks(snapshot, &next)?;
    Ok((
        next,
        SetResult {
            id,
            created,
            value: value.into(),
        },
    ))
}

/// The id of the parameter `name` as part `id` sees it: its own, else the project's.
pub(super) fn visible(
    snapshot: &Snapshot,
    id: &DocId,
    name: &str,
) -> Result<ParamId, CommandError> {
    part(snapshot, id)?
        .parameters
        .iter()
        .chain(&snapshot.project.parameters)
        .find(|p| p.name == name)
        .map(|p| p.id.clone())
        .ok_or_else(|| {
            rejected(format!(
                "there is no parameter `{name}`; add it to Default first"
            ))
        })
}

/// The value of parameter `id` in part `part_id` as `configuration` makes it.
pub(super) fn configured_value(
    snapshot: &Snapshot,
    part_id: &DocId,
    configuration: &ConfigId,
    id: &ParamId,
) -> Result<collet_core::Quantity, String> {
    let gone = || "the parameter no longer exists".to_owned();
    let found = part(snapshot, part_id).map_err(|e| e.to_string())?;
    let configuration = found.configuration(configuration).ok_or_else(gone)?;
    let project = &snapshot.project;
    let (made, _) = configured_part(found, &project.parameters, configuration);
    let values = parameter_values(project, Some(&made));
    let own = made.parameters.iter().position(|p| p.id == *id);
    match own {
        Some(i) => values.part.get(i).cloned().ok_or_else(gone)?,
        None => {
            let i = project.parameters.iter().position(|p| p.id == *id);
            i.and_then(|i| values.project.get(i).cloned())
                .ok_or_else(gone)?
        }
    }
}

fn set_in_configuration(
    snapshot: &Snapshot,
    part_id: &DocId,
    configuration: &ConfigId,
    name: &str,
    expr: String,
) -> Result<(Snapshot, SetResult), CommandError> {
    let id = visible(snapshot, part_id, name)?;
    let (next, ()) = edit_part(snapshot, part_id, |part| {
        configuration_mut(part, configuration)?
            .parameters
            .insert(id.to_string(), expr.clone());
        Ok(())
    })?;
    let value = configured_value(&next, part_id, configuration, &id)
        .map_err(|m| rejected(format!("`{name} = {expr}`: {m}")))?;
    nothing_else_breaks(snapshot, &next)?;
    Ok((
        next,
        SetResult {
            id,
            created: false,
            value: value.into(),
        },
    ))
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Delete {
    /// The part that owns the parameter. Leave out for a project parameter.
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    part: Option<DocId>,
    /// The parameter's name.
    name: String,
    /// Remove only this configuration's expression (needs `part`).
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    configuration: Option<ConfigId>,
    /// Put the parameter's value, as a number, in place of every use of it, then delete it.
    #[serde(default)]
    keep_values: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
struct Done {}

fn delete(
    snapshot: &Snapshot,
    params: Delete,
    ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    if let Some(configuration) = &params.configuration {
        let Some(part_id) = &params.part else {
            return Err(rejected("give the `part` whose configuration it is"));
        };
        let id = visible(snapshot, part_id, &params.name)?;
        let (next, ()) = edit_part(snapshot, part_id, |part| {
            configuration_mut(part, configuration)?
                .parameters
                .remove(id.as_str());
            Ok(())
        })?;
        nothing_else_breaks(snapshot, &next)?;
        return Ok((next, Done {}));
    }
    if params.keep_values {
        let next =
            freeze::delete_keeping_values(snapshot, params.part.as_ref(), &params.name, ctx)?;
        return Ok((next, Done {}));
    }
    let next = remove(snapshot, params.part.as_ref(), &params.name)?;
    nothing_else_breaks(snapshot, &next).map_err(|e| {
        rejected(format!(
            "{e} Or delete it with its value kept (`keep_values`)."
        ))
    })?;
    Ok((next, Done {}))
}

/// `snapshot` without the parameter `name` of `owner`, whatever uses it.
fn remove(
    snapshot: &Snapshot,
    owner: Option<&DocId>,
    name: &str,
) -> Result<Snapshot, CommandError> {
    let (next, ()) =
        edit_table(snapshot, owner, |table| {
            let index = table.iter().position(|p| p.name == name).ok_or_else(|| {
                CommandError::NotFound {
                    what: "parameter",
                    id: name.to_owned(),
                }
            })?;
            table.remove(index);
            Ok(())
        })?;
    Ok(next)
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Rename {
    /// The part that owns the parameter. Leave out for a project parameter.
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    part: Option<DocId>,
    /// The parameter's name now.
    name: String,
    /// The new name: letters, digits and `_`, not starting with a digit.
    new_name: String,
}

fn rename(
    snapshot: &Snapshot,
    params: Rename,
    ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    let new = params.new_name.trim().to_owned();
    check_name(&new)?;
    let (_, exists) = edit_table(snapshot, params.part.as_ref(), |table| {
        if !table.iter().any(|p| p.name == params.name) {
            return Err(CommandError::NotFound {
                what: "parameter",
                id: params.name.clone(),
            });
        }
        Ok(table.iter().any(|p| p.name == new))
    })?;
    if new == params.name {
        return Ok((snapshot.clone(), Done {}));
    }
    if exists {
        return Err(rejected(format!("there is already a parameter `{new}`")));
    }
    let mut next = snapshot.clone();
    let changed = rename_parameter(&mut next.project, params.part.as_ref(), &params.name, &new)
        .map_err(rejected)?;
    for (part_id, id) in changed {
        let owner = part(&next, &part_id)?;
        let feature = owner
            .features
            .iter()
            .chain(&owner.detached)
            .find(|f| f.id == id);
        if let Some(feature) = feature {
            ctx.features
                .check(&feature.feature_type, feature.definition.clone())
                .map_err(|m| rejected(format!("definition of `{}`: {m}", feature.name)))?;
        }
    }
    // Every value stays what it was: a new name must not pick up another meaning.
    let values = |s: &Snapshot| {
        let report = report(&s.project);
        let globals = report
            .globals
            .into_iter()
            .map(|g| (g.id.to_string(), g.value));
        let equations = report
            .equations
            .into_iter()
            .map(|e| (format!("{} {:?}", e.feature, e.place), e.value));
        globals
            .chain(equations)
            .map(|(key, value)| (key, value.ok()))
            .collect::<Vec<_>>()
    };
    if values(snapshot) != values(&next) {
        return Err(rejected(format!(
            "renaming `{}` to `{new}` would change what an expression means: `{new}` is \
             already used for something else",
            params.name
        )));
    }
    Ok((next, Done {}))
}
