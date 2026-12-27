//! Commands on features and the rollback bar.

use std::sync::Arc;

use collet_core::{ConfigId, DocId, FeatureId};
use collet_doc::{Feature, FeatureType, Freeze, Object, Part};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{
    configuration::configuration_mut, edit_part, feature_mut, no_feature, non_empty, rejected,
};
use crate::registry::{Command, CommandError, Ctx};
use crate::snapshot::Snapshot;

pub(super) fn commands() -> Vec<Command> {
    vec![
        Command::mutation(
            "feature.create",
            "Create feature",
            "Adds a feature to a part and returns its id. `type` is the feature type, such as \
             `builtin/extrude`; `definition` holds its inputs as the type's schema describes. \
             The feature goes in front of `before`, or at the rollback bar, or at the end.",
            create,
        ),
        Command::mutation(
            "feature.edit",
            "Edit feature",
            "Changes a feature's definition. Give `definition` to replace it as a whole, or \
             `set` to change single top-level keys (a `null` value removes the key). With \
             `configuration`, `set` and `dimensions` give the values of that configuration only \
             (`null` goes back to Default's). With `scope` the change is made for `all` \
             configurations, or for `this` one only (`configuration`, or Default without it) \
             while the others keep what they have.",
            edit,
        ),
        Command::mutation(
            "feature.delete",
            "Delete feature",
            "Removes a feature. Later features that refer to its geometry will report lost \
             references on the next rebuild.",
            delete,
        ),
        Command::mutation(
            "feature.reorder",
            "Reorder feature",
            "Moves a feature in front of `before`, or to the end. Also places a detached \
             feature into the order.",
            reorder,
        ),
        Command::mutation(
            "feature.suppress",
            "Suppress feature",
            "Suppresses or unsuppresses a feature. A suppressed feature is skipped by the \
             rebuild. With `configuration` it applies to that configuration only; leave \
             `suppressed` out to follow Default again.",
            suppress,
        ),
        Command::mutation(
            "feature.rename",
            "Rename feature",
            "Changes a feature's name. Renaming a sketch rewrites the expressions that use its \
             dimensions (`D1@Sketch1`).",
            rename,
        ),
        Command::mutation(
            "rollback.set",
            "Move rollback bar",
            "Puts the rollback bar in front of feature `before`: that feature and all after it \
             are not built. Leave `before` out to build the whole part.",
            rollback,
        ),
        Command::mutation(
            "freeze.set",
            "Set freeze bar",
            "Freezes the features down to and including `through`: they cannot be edited, \
             reordered, suppressed or deleted, and they keep the parameter values of this \
             moment when parameters change. Leave `through` out to unfreeze the part.",
            freeze,
        ),
    ]
}

#[derive(Debug, Serialize, JsonSchema)]
struct Done {}

/// `Extrude1`, `Extrude2`, ...: the first number not used by a feature of the part.
/// The two patterns are one type, told apart by the definition's `kind`, and each has its own
/// name, as SolidWorks has two features.
pub(super) fn default_name(part: &Part, feature_type: &FeatureType, definition: &Object) -> String {
    let kind = feature_type.kind();
    // The weldment tools are called as SolidWorks calls them. `kind` has no underscores.
    let base = match kind.as_str() {
        "structuralmember" => "Structural Member".to_owned(),
        "trimmember" => "Trim/Extend".to_owned(),
        "endcap" => "End Cap".to_owned(),
        "pattern" if definition.get("kind").and_then(Value::as_str) == Some("circular") => {
            "CircularPattern".to_owned()
        }
        "pattern" => "LinearPattern".to_owned(),
        _ => {
            let mut base: String = kind.chars().take(1).flat_map(char::to_uppercase).collect();
            base.extend(kind.chars().skip(1));
            base
        }
    };
    let used = |name: &str| {
        part.features
            .iter()
            .chain(&part.detached)
            .any(|f| f.name == name)
    };
    let mut n = 1;
    loop {
        let name = format!("{base}{n}");
        if !used(&name) {
            return name;
        }
        n += 1;
    }
}

pub(super) fn position(part: &Part, id: &FeatureId) -> Result<usize, CommandError> {
    part.position(id).ok_or_else(|| no_feature(id))
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Create {
    /// The part to add the feature to.
    #[schemars(with = "String")]
    part: DocId,
    /// The feature type, such as `builtin/extrude`.
    #[serde(rename = "type")]
    feature_type: String,
    /// The name in the feature tree. Leave out for `Extrude1`, `Extrude2`, ...
    #[serde(default)]
    name: Option<String>,
    /// The feature's inputs.
    #[serde(default)]
    definition: Object,
    /// Put the new feature in front of this one.
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    before: Option<FeatureId>,
}

#[derive(Debug, Serialize, JsonSchema)]
struct Created {
    /// The new feature's id.
    #[schemars(with = "String")]
    id: FeatureId,
    /// Its name.
    name: String,
    /// Its position in the part, from 0.
    index: usize,
}

fn create(
    snapshot: &Snapshot,
    params: Create,
    ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Created), CommandError> {
    if params.feature_type.trim().is_empty() {
        return Err(rejected("`type` must not be empty"));
    }
    let feature_type = FeatureType(params.feature_type);
    let definition = ctx
        .features
        .check(&feature_type, params.definition)
        .map_err(|m| rejected(format!("definition of `{}`: {m}", feature_type.as_str())))?;
    let id = FeatureId::mint_from(ctx.ids).map_err(|e| rejected(e.to_string()))?;
    let bar = snapshot.rollback.get(&params.part);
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
        let mut feature = Feature::new(feature_type, name.clone(), definition);
        feature.id = id.clone();
        part.features.insert(index, Arc::new(feature));
        Ok(Created { id, name, index })
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Edit {
    /// The part.
    #[schemars(with = "String")]
    part: DocId,
    /// The feature.
    #[schemars(with = "String")]
    id: FeatureId,
    /// A whole new definition.
    #[serde(default)]
    definition: Option<Object>,
    /// Top-level keys to change; `null` removes a key.
    #[serde(default)]
    set: Option<Object>,
    /// Change this configuration only.
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    configuration: Option<ConfigId>,
    /// With `configuration`: values of sketch dimensions by their id; `null` goes back to
    /// Default's.
    #[serde(default)]
    dimensions: Option<Object>,
    /// Which configurations the change is for. With it, `set` and `dimensions` say what
    /// changes, and a `null` in `set` removes the key.
    #[serde(default)]
    scope: Option<Scope>,
}

/// Which configurations a change is for, as in SolidWorks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum Scope {
    /// Every configuration: values that configurations had of their own are dropped.
    All,
    /// Only `configuration`, or only Default without it.
    This,
}

fn edit(
    snapshot: &Snapshot,
    params: Edit,
    ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    match (params.scope, &params.configuration) {
        (Some(Scope::All), Some(_)) => {
            return Err(rejected("give `configuration` or `scope: all`, not both"));
        }
        (Some(scope), None) => return edit_scoped(snapshot, params, scope, ctx),
        _ => {}
    }
    if let Some(id) = params.configuration.clone() {
        return edit_in_configuration(snapshot, params, &id, ctx);
    }
    if params.dimensions.is_some() {
        return Err(rejected(
            "`dimensions` is for a configuration; use sketch.set_dimension for Default",
        ));
    }
    if params.definition.is_none() && params.set.is_none() {
        return Err(CommandError::InvalidParams(
            "give `definition` or `set`".to_owned(),
        ));
    }
    edit_part(snapshot, &params.part, |part| {
        let feature = feature_mut(part, &params.id)?;
        let mut definition = params
            .definition
            .unwrap_or_else(|| feature.definition.clone());
        for (key, value) in params.set.unwrap_or_default() {
            if value == Value::Null {
                // Keeps the order of the remaining keys.
                definition.shift_remove(&key);
            } else {
                definition.insert(key, value);
            }
        }
        feature.definition = ctx
            .features
            .check(&feature.feature_type, definition)
            .map_err(|m| rejected(format!("definition of `{}`: {m}", feature.name)))?;
        Ok(Done {})
    })
}

/// `feature.edit` with a configuration: changes its overrides, then checks that the feature
/// is still valid with them.
fn edit_in_configuration(
    snapshot: &Snapshot,
    params: Edit,
    id: &ConfigId,
    ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    if params.definition.is_some() {
        return Err(rejected(
            "a configuration changes single values: give `set` or `dimensions`",
        ));
    }
    if params.set.is_none() && params.dimensions.is_none() {
        return Err(CommandError::InvalidParams(
            "give `set` or `dimensions`".to_owned(),
        ));
    }
    edit_part(snapshot, &params.part, |part| {
        let feature = feature_mut(part, &params.id)?.clone();
        let configuration = configuration_mut(part, id)?;
        let key = params.id.to_string();
        let mut change = configuration.features.remove(&key).unwrap_or_default();
        for (field, value) in params.set.unwrap_or_default() {
            // With a scope, `null` removes the key in this configuration; without one it
            // goes back to Default's.
            let absent = params.scope.is_some() && feature.definition.contains_key(&field);
            if value == Value::Null && !absent {
                change.values.shift_remove(&field);
            } else {
                change.values.insert(field, value);
            }
        }
        let mut set_now = Vec::new();
        for (dimension, value) in params.dimensions.unwrap_or_default() {
            match value {
                Value::Null => {
                    change.dimensions.remove(&dimension);
                }
                Value::String(expr) => {
                    set_now.push(dimension.clone());
                    change.dimensions.insert(dimension, expr);
                }
                Value::Number(n) => {
                    set_now.push(dimension.clone());
                    change.dimensions.insert(dimension, n.to_string());
                }
                _ => return Err(rejected("a dimension value is an expression or a number")),
            }
        }
        let (definition, missing) = change.apply_to(&feature.definition);
        if let Some(bad) = missing.iter().find(|m| set_now.contains(m)) {
            return Err(rejected(format!(
                "`{}` has no driving dimension `{bad}`",
                feature.name
            )));
        }
        ctx.features
            .check(&feature.feature_type, definition)
            .map_err(|m| rejected(format!("definition of `{}`: {m}", feature.name)))?;
        if !change.is_default() {
            configuration.features.insert(key, change);
        }
        Ok(Done {})
    })
}

/// `feature.edit` with a scope and no configuration: changes the part itself, and what the
/// configurations say about the changed values, so that they all follow (`All`) or keep what
/// they had (`This`, which is then Default).
fn edit_scoped(
    snapshot: &Snapshot,
    params: Edit,
    scope: Scope,
    ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    if params.definition.is_some() {
        return Err(rejected(
            "with `scope`, say what changes: give `set` or `dimensions`",
        ));
    }
    if params.set.is_none() && params.dimensions.is_none() {
        return Err(CommandError::InvalidParams(
            "give `set` or `dimensions`".to_owned(),
        ));
    }
    edit_part(snapshot, &params.part, |part| {
        let feature = feature_mut(part, &params.id)?;
        let before = feature.definition.clone();
        let mut definition = before.clone();
        let mut fields = Vec::new();
        for (key, value) in params.set.unwrap_or_default() {
            if before.get(&key).unwrap_or(&Value::Null) == &value {
                if scope == Scope::All {
                    fields.push(key);
                }
                continue;
            }
            if value == Value::Null {
                definition.shift_remove(&key);
            } else {
                definition.insert(key.clone(), value);
            }
            fields.push(key);
        }
        let mut dimensions = Vec::new();
        for (id, value) in params.dimensions.unwrap_or_default() {
            let expr = match value {
                Value::String(expr) => expr,
                Value::Number(n) => n.to_string(),
                _ => return Err(rejected("a dimension value is an expression or a number")),
            };
            let item = definition
                .get_mut("dimensions")
                .and_then(Value::as_array_mut)
                .into_iter()
                .flatten()
                .filter_map(Value::as_object_mut)
                .find(|d| d.get("id").and_then(Value::as_str) == Some(&id))
                .filter(|d| !d.contains_key("driven"));
            let Some(item) = item else {
                return Err(rejected(format!(
                    "`{}` has no driving dimension `{id}`",
                    feature.name
                )));
            };
            let old = item.insert("value".to_owned(), Value::String(expr.clone()));
            let old = match old {
                Some(Value::String(old)) => old,
                Some(other) => other.to_string(),
                None => continue,
            };
            if old != expr || scope == Scope::All {
                dimensions.push((id, old));
            }
        }
        feature.definition = ctx
            .features
            .check(&feature.feature_type, definition)
            .map_err(|m| rejected(format!("definition of `{}`: {m}", feature.name)))?;
        let (now, feature_type, name) = (
            feature.definition.clone(),
            feature.feature_type.clone(),
            feature.name.clone(),
        );
        let key = params.id.to_string();
        for configuration in &mut part.configurations {
            let mut change = configuration.features.remove(&key).unwrap_or_default();
            match scope {
                Scope::All => {
                    for field in &fields {
                        change.values.shift_remove(field);
                    }
                    for (id, _) in &dimensions {
                        change.dimensions.remove(id);
                    }
                }
                Scope::This => {
                    for field in &fields {
                        let old = before.get(field).cloned().unwrap_or(Value::Null);
                        change.values.entry(field.clone()).or_insert(old);
                    }
                    for (id, old) in &dimensions {
                        change
                            .dimensions
                            .entry(id.clone())
                            .or_insert_with(|| old.clone());
                    }
                }
            }
            let (made, _) = change.apply_to(&now);
            ctx.features.check(&feature_type, made).map_err(|m| {
                rejected(format!(
                    "`{name}` in configuration `{}`: {m}",
                    configuration.name
                ))
            })?;
            if !change.is_default() {
                configuration.features.insert(key.clone(), change);
            }
        }
        Ok(Done {})
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Target {
    /// The part.
    #[schemars(with = "String")]
    part: DocId,
    /// The feature.
    #[schemars(with = "String")]
    id: FeatureId,
}

/// Takes feature `id` out of the part. If the rollback bar sat in front of it, the bar moves
/// to the feature that followed.
fn take(
    next: &mut Snapshot,
    part_id: &DocId,
    part: &mut Part,
    id: &FeatureId,
) -> Result<Arc<Feature>, CommandError> {
    if let Some(index) = part.detached.iter().position(|f| &f.id == id) {
        return Ok(part.detached.remove(index));
    }
    let index = position(part, id)?;
    let feature = part.features.remove(index);
    if next.rollback.get(part_id) == Some(id) {
        match part.features.get(index) {
            Some(follower) => next.rollback.insert(part_id.clone(), follower.id.clone()),
            None => next.rollback.remove(part_id),
        };
    }
    Ok(feature)
}

/// Like [`edit_part`], for edits that may also move the rollback bar.
fn edit_part_and_bar<R>(
    snapshot: &Snapshot,
    part_id: &DocId,
    edit: impl FnOnce(&mut Snapshot, &mut Part) -> Result<R, CommandError>,
) -> Result<(Snapshot, R), CommandError> {
    let mut next = snapshot.clone();
    let mut part = Part::clone(super::part(snapshot, part_id)?);
    let result = edit(&mut next, &mut part)?;
    let (next, ()) = edit_part(&next, part_id, |slot| {
        *slot = part;
        Ok(())
    })?;
    Ok((next, result))
}

fn delete(
    snapshot: &Snapshot,
    params: Target,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    edit_part_and_bar(snapshot, &params.part, |next, part| {
        take(next, &params.part, part, &params.id)?;
        // The bodies the feature added had looks (ADR-0016); they go with it.
        let prefix = format!("{}/", params.id);
        part.bodies.retain(|key, _| !key.starts_with(&prefix));
        part.sketches.remove(params.id.as_str());
        Ok(Done {})
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Reorder {
    /// The part.
    #[schemars(with = "String")]
    part: DocId,
    /// The feature to move.
    #[schemars(with = "String")]
    id: FeatureId,
    /// Move it in front of this feature. Leave out to move it to the end.
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    before: Option<FeatureId>,
}

#[derive(Debug, Serialize, JsonSchema)]
struct Moved {
    /// The feature's new position, from 0.
    index: usize,
}

fn reorder(
    snapshot: &Snapshot,
    params: Reorder,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Moved), CommandError> {
    if params.before.as_ref() == Some(&params.id) {
        return Err(rejected("a feature cannot be moved in front of itself"));
    }
    edit_part_and_bar(snapshot, &params.part, |next, part| {
        // Look the target up first, so that a bad `before` changes nothing.
        if let Some(before) = &params.before {
            position(part, before)?;
        }
        let feature = take(next, &params.part, part, &params.id)?;
        let index = match &params.before {
            Some(before) => position(part, before)?,
            None => part.features.len(),
        };
        part.features.insert(index, feature);
        if let Some(problem) = broken_use(part, index) {
            return Err(rejected(problem));
        }
        Ok(Moved { index })
    })
}

/// Whether `feature`'s definition names `other`. Features refer to one another by id, and a
/// reference to an edge or a face carries the id of its feature inside its name.
fn uses(feature: &Feature, other: &FeatureId) -> bool {
    serde_json::to_string(&feature.definition).is_ok_and(|text| text.contains(other.as_str()))
}

/// The use that a move breaks, if the feature now at `index` has been put in front of one it
/// uses, or behind one that uses it.
fn broken_use(part: &Part, index: usize) -> Option<String> {
    let moved = &part.features[index];
    for (i, other) in part.features.iter().enumerate() {
        if i > index && uses(moved, &other.id) {
            return Some(format!(
                "`{}` uses `{}`, so it cannot be placed above it.",
                moved.name, other.name
            ));
        }
        if i < index && uses(other, &moved.id) {
            return Some(format!(
                "`{}` uses `{}`, so it cannot be placed below it.",
                other.name, moved.name
            ));
        }
    }
    None
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Suppress {
    /// The part.
    #[schemars(with = "String")]
    part: DocId,
    /// The feature.
    #[schemars(with = "String")]
    id: FeatureId,
    /// True to suppress, false to unsuppress.
    #[serde(default)]
    suppressed: Option<bool>,
    /// Change this configuration only.
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    configuration: Option<ConfigId>,
}

fn suppress(
    snapshot: &Snapshot,
    params: Suppress,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    edit_part(snapshot, &params.part, |part| {
        let Some(id) = &params.configuration else {
            let Some(suppressed) = params.suppressed else {
                return Err(CommandError::InvalidParams("give `suppressed`".to_owned()));
            };
            feature_mut(part, &params.id)?.suppressed = suppressed;
            return Ok(Done {});
        };
        feature_mut(part, &params.id)?;
        let configuration = configuration_mut(part, id)?;
        let key = params.id.to_string();
        let mut change = configuration.features.remove(&key).unwrap_or_default();
        change.suppressed = params.suppressed;
        if !change.is_default() {
            configuration.features.insert(key, change);
        }
        Ok(Done {})
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Rename {
    /// The part.
    #[schemars(with = "String")]
    part: DocId,
    /// The feature.
    #[schemars(with = "String")]
    id: FeatureId,
    /// The new name.
    name: String,
}

fn rename(
    snapshot: &Snapshot,
    params: Rename,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    let name = non_empty(&params.name, "a feature name")?;
    edit_part(snapshot, &params.part, |part| {
        let feature = feature_mut(part, &params.id)?;
        let is_sketch = collet_doc::is_sketch(feature.feature_type.as_str());
        let old = std::mem::replace(&mut feature.name, name.clone());
        if is_sketch {
            // Equations that use this sketch's dimensions follow its new name.
            collet_doc::rename_sketch_uses(part, &old, &name);
        }
        Ok(Done {})
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetFreeze {
    /// The part.
    #[schemars(with = "String")]
    part: DocId,
    /// The last feature to freeze. Leave out to unfreeze.
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    through: Option<FeatureId>,
}

fn freeze(
    snapshot: &Snapshot,
    params: SetFreeze,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    // The values a build uses now, so those of the active configuration.
    let effective = snapshot.effective_project();
    let parameters = effective.parameters.clone();
    let own = effective
        .part(&params.part)
        .map(|p| p.parameters.clone())
        .unwrap_or_default();
    edit_part(snapshot, &params.part, |part| {
        part.freeze = match params.through {
            Some(through) => {
                position(part, &through)?;
                Some(Freeze {
                    through,
                    project: parameters,
                    part: own,
                })
            }
            None => None,
        };
        Ok(Done {})
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Rollback {
    /// The part.
    #[schemars(with = "String")]
    part: DocId,
    /// The bar goes in front of this feature. Leave out to build everything.
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    before: Option<FeatureId>,
}

fn rollback(
    snapshot: &Snapshot,
    params: Rollback,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    let part = super::part(snapshot, &params.part)?;
    let mut next = snapshot.clone();
    match params.before {
        Some(before) => {
            position(part, &before)?;
            next.rollback.insert(params.part, before);
        }
        None => {
            next.rollback.remove(&params.part);
        }
    }
    Ok((next, Done {}))
}
