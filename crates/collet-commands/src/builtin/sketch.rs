//! Commands on the contents of a sketch.
//!
//! A sketch is a feature of type `builtin/sketch`; these commands change the `entities`,
//! `constraints` and `dimensions` lists of its definition one item at a time, so that an
//! edit does not have to send the whole sketch (`feature.edit` can still do that). What the
//! lists may hold is the feature type's business: every result is checked by the catalog.

use collet_core::{ConstraintId, DocId, EntityId, FeatureId};
use collet_doc::equations::Kind;
use collet_doc::{
    Object, check_dimension_name, dimension_names, dimension_users, equations,
    freeze_dimension_uses, materialize_dimension_names, next_dimension_name, parameter_values,
    rename_dimension_uses,
};
use collet_sketch::SHAPES;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{edit_part, feature_mut, part, rejected};
use crate::registry::{Command, CommandError, Ctx};
use crate::snapshot::Snapshot;

const LISTS: [&str; 3] = ["entities", "constraints", "dimensions"];

pub(super) fn commands() -> Vec<Command> {
    vec![
        Command::mutation(
            "sketch.add",
            "Add to sketch",
            "Adds entities, constraints and dimensions to a sketch and returns their ids. An \
             item without `id` gets one; give ids yourself (`e_...` for entities, `c_...` for \
             constraints and dimensions) when items of the same call refer to each other. \
             Entities: `{\"line\": {\"from\": [0, 0], \"to\": [40, 0]}}`, `arc` (`center`, \
             `from`, `to`, counter-clockwise), `circle` (`center`, `radius`), `point` (`at`), \
             `ellipse` (`center`, `major` and `minor` axis ends at a right angle), `spline` \
             (`points` it runs through, optional `closed`; refer to them as `e_a.p1`), `text` (`at` on the baseline, `string`, `height` of a \
             capital; optional `angle` in degrees, `bold`, `align` left/center/right; refer \
             to its anchor as `e_a`). \
             Constraints: `{\"coincident\": [\"e_a1.end\", \"e_a2.start\"]}`, also `on`, \
             `horizontal`, `vertical`, `parallel`, `perpendicular`, `collinear`, `equal`, `tangent`, \
             `concentric`, `midpoint`, `symmetric`, `fix` (with `at`). Dimensions: \
             `{\"distance\": {\"of\": [\"e_a1\"]}, \"value\": \"width\"}`, also `radius`, \
             `diameter`, `angle`. Positions are where the solve starts, so draw roughly the \
             shape that is meant. A 3D sketch (`builtin/sketch3d`) takes the same call with \
             three coordinates and its own relations; `feature_schema` lists them.",
            add,
        ),
        Command::mutation(
            "sketch.remove",
            "Remove from sketch",
            "Removes entities, constraints and dimensions from a sketch by id. Constraints \
             and dimensions that refer to a removed entity go with it; the result lists \
             everything that was removed.",
            remove,
        ),
        Command::mutation(
            "sketch.set_dimension",
            "Change dimension",
            "Changes one dimension of a sketch. `value` is an expression, such as `60 mm` or \
             `width / 2`, and may use another dimension: `D1` for one of the same sketch, \
             `D1@Sketch1` for one of an earlier sketch (`\"D1@Base plate\"` when the sketch's \
             name has spaces), so that `D2 = D1 * 2` keeps two lengths in proportion; `name` \
             renames the dimension and every expression that uses it; `driven: true` makes the dimension a reference that shows the measured \
             value and is never solved for, `driven: false` makes it a driving one again (with a \
             `value`); `at` is where it is drawn, as an offset in millimetres from its anchor.",
            set_dimension,
        ),
        Command::mutation(
            "sketch.move",
            "Move sketch geometry",
            "Puts entities of a sketch at new positions, keeping their ids, their construction \
             flag and every constraint and dimension on them. Each item is an entity's id with \
             its shape in the form `sketch.add` takes, of the same kind as before: \
             `{\"id\": \"e_a1\", \"line\": {\"from\": [0, 0], \"to\": [40, 0]}}`. The \
             positions are where the next solve starts; the window writes the result of a drag \
             this way, as one step.",
            move_entities,
        ),
        Command::mutation(
            "sketch.set_construction",
            "Construction geometry",
            "Marks entities of a sketch as construction geometry, or as ordinary geometry again. \
             Construction geometry takes part in constraints and dimensions but is left out of \
             the regions that features such as extrude sweep.",
            set_construction,
        ),
    ]
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Add {
    /// The part.
    #[schemars(with = "String")]
    part: DocId,
    /// The sketch feature.
    #[schemars(with = "String")]
    sketch: FeatureId,
    /// Entities to add.
    #[serde(default)]
    entities: Vec<Object>,
    /// Geometric constraints to add.
    #[serde(default)]
    constraints: Vec<Object>,
    /// Driving dimensions to add.
    #[serde(default)]
    dimensions: Vec<Object>,
    /// New positions for entities already there, in the form `sketch.move` takes: the same
    /// step, before anything is added.
    #[serde(default)]
    moved: Vec<Object>,
}

#[derive(Debug, Serialize, JsonSchema)]
struct Added {
    /// The ids of the added entities, in the order given.
    entities: Vec<String>,
    /// The ids of the added constraints.
    constraints: Vec<String>,
    /// The ids of the added dimensions.
    dimensions: Vec<String>,
}

/// Changes the definition of sketch `id` and has the catalog check the result.
pub(super) fn edit_sketch<R>(
    snapshot: &Snapshot,
    part: &DocId,
    id: &FeatureId,
    ctx: &mut Ctx<'_>,
    edit: impl FnOnce(&mut Object, &mut Ctx<'_>) -> Result<R, CommandError>,
) -> Result<(Snapshot, R), CommandError> {
    edit_part(snapshot, part, |part| {
        let feature = feature_mut(part, id)?;
        if !collet_doc::is_sketch(feature.feature_type.as_str()) {
            return Err(rejected(format!("`{}` is not a sketch", feature.name)));
        }
        let mut definition = feature.definition.clone();
        // Names that were only positions become stored, so that deleting a dimension does
        // not renumber the ones after it (and the equations that use them).
        materialize_dimension_names(&mut definition);
        let result = edit(&mut definition, ctx)?;
        feature.definition = ctx
            .features
            .check(&feature.feature_type, definition)
            .map_err(|m| rejected(format!("sketch `{}`: {m}", feature.name)))?;
        Ok(result)
    })
}

/// The list `key` of a sketch definition, made if it is not there.
pub(super) fn list<'a>(
    definition: &'a mut Object,
    key: &str,
) -> Result<&'a mut Vec<Value>, CommandError> {
    definition
        .entry(key.to_owned())
        .or_insert_with(|| Value::Array(Vec::new()))
        .as_array_mut()
        .ok_or_else(|| rejected(format!("the sketch's `{key}` is not a list")))
}

pub(super) fn id_of(item: &Value) -> Option<&str> {
    item.get("id").and_then(Value::as_str)
}

fn add(
    snapshot: &Snapshot,
    params: Add,
    ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Added), CommandError> {
    let Add {
        part,
        sketch,
        entities,
        constraints,
        dimensions,
        moved,
    } = params;
    edit_sketch(snapshot, &part, &sketch, ctx, |definition, ctx| {
        if !moved.is_empty() {
            apply_moves(definition, moved)?;
        }
        let mut added: Vec<Vec<String>> = Vec::new();
        let taken_names = dimension_names(definition);
        let mut new_names: Vec<String> = Vec::new();
        for (key, items) in LISTS.iter().zip([entities, constraints, dimensions]) {
            let mut ids = Vec::with_capacity(items.len());
            if items.is_empty() {
                added.push(ids);
                continue;
            }
            let target = list(definition, key)?;
            for item in items {
                let id = match item.get("id") {
                    Some(Value::String(id)) => id.clone(),
                    Some(_) => return Err(rejected(format!("{key}: `id` must be text"))),
                    None if *key == "entities" => EntityId::mint_from(ctx.ids)
                        .map_err(|e| rejected(e.to_string()))?
                        .to_string(),
                    None => ConstraintId::mint_from(ctx.ids)
                        .map_err(|e| rejected(e.to_string()))?
                        .to_string(),
                };
                // The id comes first, as in the file format; a dimension's name follows its
                // kind (`distance`, ...).
                let mut with_id = Object::new();
                with_id.insert("id".to_owned(), Value::String(id.clone()));
                let mut item = item;
                if *key == "dimensions" {
                    let name = match item.shift_remove("name") {
                        Some(Value::String(name)) => {
                            check_dimension_name(&name).map_err(rejected)?;
                            name
                        }
                        Some(_) => return Err(rejected("a dimension's `name` must be text")),
                        None => {
                            let mut taken = taken_names.clone();
                            taken.extend(new_names.iter().cloned());
                            next_dimension_name(&taken)
                        }
                    };
                    if taken_names.contains(&name) || new_names.contains(&name) {
                        return Err(rejected(format!(
                            "this sketch already has a dimension called `{name}`"
                        )));
                    }
                    new_names.push(name.clone());
                    for (n, (k, v)) in item.into_iter().filter(|(k, _)| k != "id").enumerate() {
                        with_id.insert(k, v);
                        if n == 0 {
                            with_id.insert("name".to_owned(), Value::String(name.clone()));
                        }
                    }
                } else {
                    with_id.extend(item.into_iter().filter(|(k, _)| k != "id"));
                }
                target.push(Value::Object(with_id));
                ids.push(id);
            }
            added.push(ids);
        }
        let mut added = added.into_iter();
        let mut next = || added.next().unwrap_or_default();
        Ok(Added {
            entities: next(),
            constraints: next(),
            dimensions: next(),
        })
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Remove {
    /// The part.
    #[schemars(with = "String")]
    part: DocId,
    /// The sketch feature.
    #[schemars(with = "String")]
    sketch: FeatureId,
    /// Ids of entities, constraints and dimensions.
    ids: Vec<String>,
    /// True: a dimension that equations use is deleted anyway, and those equations keep its
    /// value as a number. False (the default): such a dimension is refused.
    #[serde(default)]
    freeze_equations: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
struct Removed {
    /// Everything that was removed, including constraints and dimensions that referred to
    /// a removed entity.
    removed: Vec<String>,
}

/// True if a constraint or dimension refers to one of `entities`. References are text:
/// `e_a1`, or a point of it, `e_a1.start`.
fn refers_to(item: &Value, entities: &[String]) -> bool {
    let Some(map) = item.as_object() else {
        return false;
    };
    map.iter().filter(|(k, _)| *k != "id").any(|(_, value)| {
        let refs = match value {
            Value::Array(refs) => Some(refs),
            Value::Object(body) => body.get("of").and_then(Value::as_array),
            _ => None,
        };
        refs.into_iter().flatten().any(|r| {
            r.as_str().is_some_and(|text| {
                let entity = text.split_once('.').map_or(text, |(id, _)| id);
                entities.iter().any(|e| e == entity)
            })
        })
    })
}

/// Rejects removing any dimension of `sketch` whose id is in `removed` when another remaining
/// dimension or feature in `part` uses it in an expression.
pub(super) fn check_removed_dimensions(
    snapshot: &Snapshot,
    part_id: &DocId,
    sketch_id: &FeatureId,
    removed: &[String],
) -> Result<(), CommandError> {
    if removed.is_empty() {
        return Ok(());
    }
    let part = part(snapshot, part_id)?;
    let Some(feature) = part.feature(sketch_id) else {
        return Ok(());
    };
    let items: &[Value] = feature
        .definition
        .get("dimensions")
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice);
    let names = dimension_names(&feature.definition);
    let removed_dims: Vec<(String, String)> = items
        .iter()
        .zip(names)
        .filter_map(|(item, name)| {
            let id = id_of(item)?;
            removed
                .iter()
                .any(|r| r == id)
                .then(|| (id.to_owned(), name))
        })
        .collect();
    if removed_dims.is_empty() {
        return Ok(());
    }
    let removed_dim_ids: Vec<String> = removed_dims.iter().map(|(id, _)| id.clone()).collect();
    for (_, dim_name) in &removed_dims {
        let users = dimension_users(part, sketch_id, &feature.name, dim_name, &removed_dim_ids);
        if !users.is_empty() {
            let list = match users.as_slice() {
                [only] => only.clone(),
                [a, b] => format!("{a} and {b}"),
                [head @ .., last] => format!("{} and {last}", head.join(", ")),
                [] => unreachable!(),
            };
            let pronoun = if users.len() == 1 { "it" } else { "those" };
            return Err(rejected(format!(
                "{dim_name} is used by {list}; change {pronoun} first, or delete it with \
                 its value kept (the equations then hold the number)"
            )));
        }
    }
    Ok(())
}

fn remove(
    snapshot: &Snapshot,
    params: Remove,
    ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Removed), CommandError> {
    let (next, result) = edit_sketch(
        snapshot,
        &params.part,
        &params.sketch,
        ctx,
        |definition, _| {
            let mut removed = Vec::new();
            let mut gone_entities = Vec::new();
            for key in LISTS {
                if !definition.contains_key(key) {
                    continue;
                }
                let items = list(definition, key)?;
                items.retain(|item| {
                    let named = id_of(item).is_some_and(|id| params.ids.iter().any(|x| x == id));
                    let goes = named || (key != "entities" && refers_to(item, &gone_entities));
                    if goes && let Some(id) = id_of(item) {
                        removed.push(id.to_owned());
                        if key == "entities" {
                            gone_entities.push(id.to_owned());
                        }
                    }
                    !goes
                });
            }
            // An offset whose source went stays as an ordinary spline, without its
            // distance.
            let mut unlinked = Vec::new();
            if definition.contains_key("entities") {
                for item in list(definition, "entities")?.iter_mut() {
                    let gone = item["offset_of"]["of"]
                        .as_str()
                        .is_some_and(|of| gone_entities.iter().any(|g| g == of));
                    if gone && let Some(object) = item.as_object_mut() {
                        object.remove("offset_of");
                        unlinked.extend(id_of(item).map(str::to_owned));
                    }
                }
            }
            if definition.contains_key("dimensions") {
                list(definition, "dimensions")?.retain(|item| {
                    let of = &item["distance"]["of"];
                    let goes = of.as_array().is_some_and(
                        |of| matches!(&of[..], [one] if unlinked.iter().any(|u| one == u.as_str())),
                    );
                    if goes {
                        removed.extend(id_of(item).map(str::to_owned));
                    }
                    !goes
                });
            }
            match params.ids.iter().find(|id| !removed.contains(id)) {
                Some(id) => Err(CommandError::NotFound {
                    what: "sketch item",
                    id: id.clone(),
                }),
                None => Ok(Removed { removed }),
            }
        },
    )?;
    // With the equations frozen nothing uses the removed dimensions any more.
    if params.freeze_equations {
        let next = freeze_removed(
            snapshot,
            next,
            &params.part,
            &params.sketch,
            &result.removed,
        )?;
        return Ok((next, result));
    }
    check_removed_dimensions(snapshot, &params.part, &params.sketch, &result.removed)?;
    Ok((next, result))
}

/// `next`, in which the equations that used the removed dimensions of `sketch` hold their
/// values (as they were in `before`) as numbers.
fn freeze_removed(
    before: &Snapshot,
    next: Snapshot,
    part_id: &DocId,
    sketch_id: &FeatureId,
    removed: &[String],
) -> Result<Snapshot, CommandError> {
    let old = part(before, part_id)?;
    let values = parameter_values(&before.project, Some(old));
    let known = equations(&before.project, old, &values);
    let mut next = next;
    for entry in known.entries.iter().filter(|e| {
        removed.contains(&e.id) && old.feature(sketch_id).is_some_and(|f| f.name == e.sketch)
    }) {
        let Ok(value) = &entry.value else { continue };
        let text = match entry.kind {
            Kind::Length => format!("{} mm", value.value),
            Kind::Angle => format!("{} deg", value.value.to_degrees()),
        };
        let (name, sketch_name) = (entry.name.clone(), entry.sketch.clone());
        (next, ()) = edit_part(&next, part_id, |part| {
            freeze_dimension_uses(part, sketch_id, &sketch_name, &name, &text);
            Ok(())
        })?;
    }
    Ok(next)
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetDimension {
    /// The part.
    #[schemars(with = "String")]
    part: DocId,
    /// The sketch feature.
    #[schemars(with = "String")]
    sketch: FeatureId,
    /// The dimension.
    id: String,
    /// The new value: an expression such as `60 mm` or `width / 2`.
    #[serde(default)]
    value: Option<String>,
    /// True: a driven (reference) dimension. False: a driving one, which needs a value.
    #[serde(default)]
    driven: Option<bool>,
    /// Where the dimension is drawn: an offset `[x, y]` in millimetres from its anchor.
    #[serde(default)]
    at: Option<[f64; 2]>,
    /// A new name for the dimension (`width`, `D4`): letters, digits and `_`. Expressions
    /// that use the old name are rewritten.
    #[serde(default)]
    name: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
struct Done {}

fn set_dimension(
    snapshot: &Snapshot,
    params: SetDimension,
    ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    let (sketch, id) = (params.sketch.clone(), params.part.clone());
    let (next, renamed) = edit_sketch(
        snapshot,
        &params.part,
        &params.sketch,
        ctx,
        |definition, _| {
            let names = dimension_names(definition);
            let items = definition
                .get_mut("dimensions")
                .and_then(Value::as_array_mut)
                .ok_or(CommandError::NotFound {
                    what: "dimension",
                    id: params.id.clone(),
                })?;
            let position = items
                .iter()
                .position(|d| id_of(d) == Some(&params.id))
                .ok_or(CommandError::NotFound {
                    what: "dimension",
                    id: params.id.clone(),
                })?;
            let dimension = items[position]
                .as_object_mut()
                .ok_or(CommandError::NotFound {
                    what: "dimension",
                    id: params.id.clone(),
                })?;
            if params.value.is_none()
                && params.driven.is_none()
                && params.at.is_none()
                && params.name.is_none()
            {
                return Err(rejected(
                    "give `value`, `driven`, `at` or `name`: there is nothing to change".to_owned(),
                ));
            }
            let mut renamed = None;
            if let Some(name) = &params.name {
                let name = name.trim();
                check_dimension_name(name).map_err(rejected)?;
                if name != names[position] {
                    if names.iter().any(|n| n == name) {
                        return Err(rejected(format!(
                            "this sketch already has a dimension called `{name}`"
                        )));
                    }
                    dimension.insert("name".to_owned(), Value::String(name.to_owned()));
                    renamed = Some((names[position].clone(), name.to_owned()));
                }
            }
            let driven = params.driven.unwrap_or(dimension.contains_key("driven"));
            if let Some(value) = &params.value {
                dimension.insert("value".to_owned(), Value::String(value.clone()));
            }
            if driven {
                dimension.shift_remove("value");
                dimension.insert("driven".to_owned(), Value::Bool(true));
            } else {
                dimension.shift_remove("driven");
                if !dimension.contains_key("value") {
                    return Err(rejected(
                        "a driving dimension needs a `value`: give one with `driven: false`"
                            .to_owned(),
                    ));
                }
            }
            if let Some([x, y]) = params.at {
                if !(x.is_finite() && y.is_finite()) {
                    return Err(rejected("`at` needs two finite numbers".to_owned()));
                }
                dimension.insert("at".to_owned(), serde_json::json!([x, y]));
            }
            Ok(renamed)
        },
    )?;
    let Some((old, new)) = renamed else {
        return Ok((next, Done {}));
    };
    // The expressions that used the old name now use the new one.
    edit_part(&next, &id, |part| {
        let name = feature_mut(part, &sketch)?.name.clone();
        rename_dimension_uses(part, &sketch, &name, &old, &new);
        Ok(Done {})
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Move {
    /// The part.
    #[schemars(with = "String")]
    part: DocId,
    /// The sketch feature.
    #[schemars(with = "String")]
    sketch: FeatureId,
    /// Each entity's id with its new shape (`line`, `arc`, `circle`, `point`, `ellipse`,
    /// `spline` or `text`, of the same kind as it has now).
    entities: Vec<Object>,
}

#[derive(Debug, Serialize, JsonSchema)]
struct Moved {
    /// The ids of the entities that were moved.
    moved: Vec<String>,
}

/// The shape key of an entity, if it has exactly one.
fn shape_of(item: &Object) -> Option<&'static str> {
    let mut found = SHAPES.iter().filter(|k| item.contains_key(**k));
    match (found.next(), found.next()) {
        (Some(key), None) => Some(key),
        _ => None,
    }
}

fn move_entities(
    snapshot: &Snapshot,
    params: Move,
    ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Moved), CommandError> {
    edit_sketch(
        snapshot,
        &params.part,
        &params.sketch,
        ctx,
        |definition, _| {
            let moved = apply_moves(definition, params.entities)?;
            Ok(Moved { moved })
        },
    )
}

/// Puts the entities `items` names at the shapes they give; the ids of what moved.
fn apply_moves(definition: &mut Object, items: Vec<Object>) -> Result<Vec<String>, CommandError> {
    let mut moved = Vec::with_capacity(items.len());
    let entities = list(definition, "entities")?;
    for (i, item) in items.into_iter().enumerate() {
        let id = item
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| rejected(format!("entities[{i}]: `id` is missing")))?
            .to_owned();
        if let Some(other) = item
            .keys()
            .find(|k| *k != "id" && !SHAPES.contains(&k.as_str()))
        {
            return Err(rejected(format!(
                "entities[{i}]: `{other}` cannot be moved; give the id and the shape only"
            )));
        }
        let shape = shape_of(&item).ok_or_else(|| {
                    rejected(format!(
                        "entities[{i}]: give one of `line`, `arc`, `circle`, `point`, `ellipse`, `spline`, `text`"
                    ))
                })?;
        let target = entities
            .iter_mut()
            .filter_map(Value::as_object_mut)
            .find(|e| e.get("id").and_then(Value::as_str) == Some(id.as_str()))
            .ok_or_else(|| CommandError::NotFound {
                what: "sketch entity",
                id: id.clone(),
            })?;
        if shape_of(target) != Some(shape) {
            return Err(rejected(format!(
                "entities[{i}]: `{id}` is not a {shape}; moving cannot change its kind"
            )));
        }
        if moved.contains(&id) {
            return Err(rejected(format!("entities[{i}]: `{id}` is given twice")));
        }
        // Points of a spline are referred to by number, so their count stays.
        let count = |v: Option<&Value>| {
            v.and_then(|s| s.get("points"))
                .and_then(Value::as_array)
                .map(Vec::len)
        };
        if shape == "spline" && count(item.get(shape)) != count(target.get(shape)) {
            return Err(rejected(format!(
                "entities[{i}]: moving cannot change how many points `{id}` has"
            )));
        }
        // Replaced in place, so the keys keep their order.
        if let Some(value) = item.get(shape) {
            target.insert(shape.to_owned(), value.clone());
        }
        moved.push(id);
    }
    Ok(moved)
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetConstruction {
    /// The part.
    #[schemars(with = "String")]
    part: DocId,
    /// The sketch feature.
    #[schemars(with = "String")]
    sketch: FeatureId,
    /// Ids of entities.
    ids: Vec<String>,
    /// True for construction geometry, false for ordinary geometry.
    construction: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
struct Changed {
    /// The ids of the entities whose flag changed.
    changed: Vec<String>,
}

fn set_construction(
    snapshot: &Snapshot,
    params: SetConstruction,
    ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Changed), CommandError> {
    edit_sketch(
        snapshot,
        &params.part,
        &params.sketch,
        ctx,
        |definition, _| {
            let entities = list(definition, "entities")?;
            let mut changed = Vec::new();
            for id in &params.ids {
                let entity = entities
                    .iter_mut()
                    .filter_map(Value::as_object_mut)
                    .find(|e| e.get("id").and_then(Value::as_str) == Some(id.as_str()))
                    .ok_or_else(|| CommandError::NotFound {
                        what: "sketch entity",
                        id: id.clone(),
                    })?;
                let was = entity.get("construction") == Some(&Value::Bool(true));
                if was == params.construction {
                    continue;
                }
                if params.construction {
                    // After the id and the shape, as the file format writes it.
                    entity.insert("construction".to_owned(), Value::Bool(true));
                } else {
                    // Ordinary geometry carries no flag, as in a sketch that never had one.
                    entity.remove("construction");
                }
                changed.push(id.clone());
            }
            Ok(Changed { changed })
        },
    )
}

#[cfg(test)]
mod tests {
    use super::shape_of;
    use collet_sketch::SHAPES;
    use serde_json::json;

    #[test]
    fn an_entity_has_one_shape() {
        let one = json!({"id": "e_a", "line": {}});
        assert_eq!(shape_of(one.as_object().expect("an object")), Some("line"));
        let two = json!({"id": "e_a", "line": {}, "point": {}});
        assert_eq!(shape_of(two.as_object().expect("an object")), None);
        assert_eq!(SHAPES.len(), 7);
    }
}
