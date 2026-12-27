//! Deleting a parameter that is in use: each use gets its value as a number first, as
//! "Delete, keep values" does for a sketch dimension.

use std::sync::Arc;

use collet_core::{DocId, Expr, Quantity};
use collet_doc::{Document, Part, Project, parameter_values, rename_parameter, report};
use serde_json::Value;

use super::{configured_value, remove, visible};
use crate::registry::{CommandError, Ctx};
use crate::snapshot::Snapshot;

use super::super::{part, rejected};

/// A name no person types, which stands for the uses of the deleted parameter for a moment.
const MARK: &str = "frozenvalue";

pub(super) fn delete_keeping_values(
    snapshot: &Snapshot,
    owner: Option<&DocId>,
    name: &str,
    ctx: &mut Ctx<'_>,
) -> Result<Snapshot, CommandError> {
    let text = value_text(snapshot, owner, name)?;
    same_in_every_configuration(snapshot, owner, name)?;
    let id = owner
        .map(|id| part(snapshot, id))
        .transpose()?
        .map_or(&snapshot.project.parameters, |p| &p.parameters)
        .iter()
        .find(|p| p.name == name)
        .map(|p| p.id.clone());
    let mut next = snapshot.clone();
    let changed = rename_parameter(&mut next.project, owner, name, MARK).map_err(rejected)?;
    put_value(&mut next.project, &text);
    let mut next = remove(&next, owner, MARK)?;
    if let Some(id) = id {
        forget_overrides(&mut next.project, id.as_str());
    }
    for (part_id, id) in changed {
        let found = part(&next, &part_id)?;
        let feature = found
            .features
            .iter()
            .chain(&found.detached)
            .find(|f| f.id == id);
        if let Some(feature) = feature {
            ctx.features
                .check(&feature.feature_type, feature.definition.clone())
                .map_err(|m| rejected(format!("definition of `{}`: {m}", feature.name)))?;
        }
    }
    nothing_loses_its_value(snapshot, &next)?;
    Ok(next)
}

/// Fails if a parameter or an equation that is still there has lost its value. The
/// equations that are numbers now are no longer equations, which is what was asked for.
fn nothing_loses_its_value(before: &Snapshot, after: &Snapshot) -> Result<(), CommandError> {
    let was = report(&before.project);
    let now = report(&after.project);
    let lost = now
        .globals
        .iter()
        .filter(|g| was.globals.iter().any(|w| w.id == g.id && w.value.is_ok()))
        .map(|g| (&g.name, &g.value))
        .chain(
            now.equations
                .iter()
                .filter(|e| {
                    was.equations
                        .iter()
                        .any(|w| w.feature == e.feature && w.place == e.place && w.value.is_ok())
                })
                .map(|e| (&e.label, &e.value)),
        )
        .find_map(|(label, value)| Some((label, value.as_ref().err()?)));
    match lost {
        Some((label, message)) => Err(rejected(format!("this would break `{label}`: {message}"))),
        None => Ok(()),
    }
}

/// The text that stands for the parameter's value: its expression if that is a plain
/// number (which keeps the unit that was typed), else the value in millimetres or degrees.
fn value_text(
    snapshot: &Snapshot,
    owner: Option<&DocId>,
    name: &str,
) -> Result<String, CommandError> {
    let found = owner.map(|id| part(snapshot, id)).transpose()?;
    let table = match &found {
        Some(part) => &part.parameters,
        None => &snapshot.project.parameters,
    };
    let index =
        table
            .iter()
            .position(|p| p.name == name)
            .ok_or_else(|| CommandError::NotFound {
                what: "parameter",
                id: name.to_owned(),
            })?;
    let expr = &table[index].expr;
    if Expr::parse(expr).is_ok_and(|e| e.idents().is_empty()) {
        return Ok(expr.clone());
    }
    let values = parameter_values(&snapshot.project, found.as_ref().map(|p| p.as_ref()));
    let values = if found.is_some() {
        &values.part
    } else {
        &values.project
    };
    match values.get(index) {
        Some(Ok(value)) => written(*value, name),
        _ => Err(rejected(format!("`{name}` has no value to keep"))),
    }
}

fn written(value: Quantity, name: &str) -> Result<String, CommandError> {
    let dim = value.dim.to_string();
    let text = match dim.as_str() {
        "length" => format!("{} mm", value.value),
        "angle" => format!("{} deg", value.value.to_degrees()),
        "number" => format!("{}", value.value),
        _ => {
            return Err(rejected(format!(
                "`{name}` is a {dim}, which cannot be written as a number here; change what \
                 uses it first"
            )));
        }
    };
    Ok(text)
}

/// A configuration that gives the parameter another value would change if the value of
/// Default were written in its place.
fn same_in_every_configuration(
    snapshot: &Snapshot,
    owner: Option<&DocId>,
    name: &str,
) -> Result<(), CommandError> {
    for found in snapshot.project.parts() {
        let shadowed = owner.is_none() && found.parameters.iter().any(|p| p.name == name);
        if owner.is_some_and(|id| *id != found.id) || shadowed {
            continue;
        }
        let id = visible(snapshot, &found.id, name)?;
        let values = parameter_values(&snapshot.project, Some(found));
        let own = found.parameters.iter().position(|p| p.id == id);
        let default = match own {
            Some(i) => values.part.get(i),
            None => {
                let at = snapshot.project.parameters.iter().position(|p| p.id == id);
                at.and_then(|i| values.project.get(i))
            }
        };
        let default = default.and_then(|v| v.as_ref().ok());
        for configuration in &found.configurations {
            let here = configured_value(snapshot, &found.id, &configuration.id, &id).ok();
            if here.as_ref() != default {
                return Err(rejected(format!(
                    "configuration `{}` gives `{name}` its own value, which one number cannot \
                     keep; remove that value first",
                    configuration.name
                )));
            }
        }
    }
    Ok(())
}

/// Drops the configurations' own expressions of the parameter `id`, which is gone.
fn forget_overrides(project: &mut Project, id: &str) {
    for document in &mut project.documents {
        let Document::Part(part) = document else {
            continue;
        };
        let has = |p: &Part| {
            p.configurations
                .iter()
                .any(|c| c.parameters.contains_key(id))
        };
        if has(part) {
            for configuration in &mut Arc::make_mut(part).configurations {
                configuration.parameters.remove(id);
            }
        }
    }
}

/// Replaces the mark by `text` in every expression of the project.
fn put_value(project: &mut Project, text: &str) {
    let replace = |expr: &mut String| {
        if expr == MARK {
            text.clone_into(expr);
        } else if expr.contains(MARK) {
            *expr = expr.replace(MARK, &format!("({text})"));
        }
    };
    for parameter in &mut project.parameters {
        if parameter.name != MARK {
            replace(&mut parameter.expr);
        }
    }
    for document in &mut project.documents {
        let Document::Part(part) = document else {
            continue;
        };
        put_in_part(Arc::make_mut(part), &replace);
    }
}

fn put_in_part(part: &mut Part, replace: &dyn Fn(&mut String)) {
    for parameter in &mut part.parameters {
        replace(&mut parameter.expr);
    }
    for feature in part.features.iter_mut().chain(part.detached.iter_mut()) {
        let mut definition = Value::Object(feature.definition.clone());
        put_in_value(&mut definition, replace);
        if let Value::Object(map) = definition
            && map != feature.definition
        {
            Arc::make_mut(feature).definition = map;
        }
    }
    for configuration in &mut part.configurations {
        configuration.parameters.values_mut().for_each(replace);
        for entry in configuration.features.values_mut() {
            entry.dimensions.values_mut().for_each(replace);
            for value in entry.values.values_mut() {
                put_in_value(value, replace);
            }
        }
    }
}

fn put_in_value(value: &mut Value, replace: &dyn Fn(&mut String)) {
    match value {
        Value::String(s) => replace(s),
        Value::Array(items) => items.iter_mut().for_each(|i| put_in_value(i, replace)),
        Value::Object(map) => map.values_mut().for_each(|i| put_in_value(i, replace)),
        _ => {}
    }
}
