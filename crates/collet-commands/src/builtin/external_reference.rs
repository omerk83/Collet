//! Sketch references to a neighbour's geometry (ADR-0052). The commands take the captured
//! shape in their parameters: reading the assembly is the session's job.

use collet_core::{DocId, EntityId, FeatureId};
use collet_doc::Object;
use collet_doc::external::{CapturedShape, ExternalReference};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::rejected;
use super::sketch::{edit_sketch, id_of, list};
use super::sketch_reference::Kind;
use crate::registry::{Command, CommandError, Ctx};
use crate::snapshot::Snapshot;

pub(super) fn commands() -> Vec<Command> {
    vec![
        Command::mutation(
            "sketch.add_external_reference",
            "Reference a neighbour in an assembly",
            "Makes a neighbour's edge or vertex usable in a sketch of a part edited in an \
             assembly. `reference` holds the assembly, the two component chains, the \
             neighbour's `element` and its captured `shape` in this part's coordinates; \
             `kind` is what it becomes (`line`, `arc`, `circle` or `point`, a point taking the \
             centre of a circle). The sketch follows the captured shape until \
             `sketch.update_external_references` changes it.",
            add,
        ),
        Command::mutation(
            "sketch.update_external_references",
            "Update references to neighbours",
            "Writes the neighbours' new shapes into the external references of a part. Locked \
             references are left as they are.",
            update,
        ),
        Command::mutation(
            "sketch.set_external_reference",
            "Lock, unlock or break a reference",
            "`action` is `lock` (updates skip it), `unlock` or `break`: the entity stops \
             following the neighbour and becomes ordinary geometry of the shape given in \
             `shape`, in the form `sketch.add` takes.",
            set,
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
    /// `assembly`, `own`, `component`, `element`, `shape` and optionally `locked`.
    reference: Object,
    /// What it is in the sketch.
    kind: Kind,
    /// Where it is now in the sketch, as an entity's shape. Leave out to have the rebuild
    /// place it.
    #[serde(default)]
    at: Option<Object>,
}

#[derive(Debug, Serialize, JsonSchema)]
struct Added {
    /// The reference entity.
    entity: String,
    /// True if the sketch already referenced that element of that neighbour.
    existing: bool,
}

fn read(reference: &Value) -> Result<ExternalReference, CommandError> {
    ExternalReference::read(reference)
        .ok_or_else(|| rejected("this is not an external reference"))?
        .map_err(|e| rejected(format!("reference: {e}")))
}

fn add(
    snapshot: &Snapshot,
    params: Add,
    ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Added), CommandError> {
    let new = read(&json!({"external": params.reference}))?;
    if matches!(new.shape, CapturedShape::Plane { .. }) {
        return Err(rejected(
            "a face is referenced as the sketch's plane: give `plane` as \
             {\"external\": ...} when making or editing the sketch",
        ));
    }
    edit_sketch(
        snapshot,
        &params.part,
        &params.sketch,
        ctx,
        |definition, ctx| {
            let entities = list(definition, "entities")?;
            let same = entities.iter().find(|e| {
                e.get("reference")
                    .and_then(ExternalReference::read)
                    .and_then(Result::ok)
                    .is_some_and(|old| old.component == new.component && old.element == new.element)
            });
            if let Some(id) = same.and_then(id_of) {
                return Ok(Added {
                    entity: id.to_owned(),
                    existing: true,
                });
            }
            let id = EntityId::mint_from(ctx.ids)
                .map_err(|e| rejected(e.to_string()))?
                .to_string();
            let mut entity = Object::new();
            entity.insert("id".to_owned(), json!(id));
            match params.at {
                Some(shape) => entity.extend(shape),
                None => {
                    entity.insert(params.kind.key().to_owned(), params.kind.placeholder());
                }
            }
            entity.insert("construction".to_owned(), json!(true));
            entity.insert("reference".to_owned(), new.to_json());
            entities.push(Value::Object(entity));
            Ok(Added {
                entity: id,
                existing: false,
            })
        },
    )
}

/// The entity `id` of a sketch's `entities`, and its external reference.
fn external<'a>(
    entities: &'a mut [Value],
    id: &str,
) -> Result<(&'a mut Object, ExternalReference), CommandError> {
    let entity = entities
        .iter_mut()
        .find(|e| id_of(e) == Some(id))
        .and_then(Value::as_object_mut)
        .ok_or_else(|| CommandError::NotFound {
            what: "sketch entity",
            id: id.to_owned(),
        })?;
    let reference = read(entity.get("reference").unwrap_or(&Value::Null))
        .map_err(|_| rejected(format!("`{id}` is not a reference to a neighbour")))?;
    Ok((entity, reference))
}

/// The external reference the sketch's plane is.
fn plane_reference(definition: &Object) -> Result<ExternalReference, CommandError> {
    read(definition.get("plane").unwrap_or(&Value::Null))
        .map_err(|_| rejected("the sketch is not on a neighbour's face"))
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Change {
    /// The sketch feature.
    #[schemars(with = "String")]
    sketch: FeatureId,
    /// The reference entity. Leave out for the sketch's plane.
    #[serde(default)]
    entity: Option<String>,
    /// Where the neighbour's edge, vertex or face is now, in this part's coordinates.
    #[schemars(with = "Object")]
    shape: CapturedShape,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Update {
    /// The part.
    #[schemars(with = "String")]
    part: DocId,
    /// The new shapes.
    updates: Vec<Change>,
}

#[derive(Debug, Serialize, JsonSchema)]
struct Updated {
    /// How many references now have another shape.
    changed: usize,
    /// Entities (or sketches, for their plane) left alone because they are locked.
    locked: Vec<String>,
}

fn update(
    snapshot: &Snapshot,
    params: Update,
    ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Updated), CommandError> {
    let mut done = Updated {
        changed: 0,
        locked: Vec::new(),
    };
    let mut out = snapshot.clone();
    for change in params.updates {
        let (next, ()) = edit_sketch(&out, &params.part, &change.sketch, ctx, |definition, _| {
            let plane = matches!(change.shape, CapturedShape::Plane { .. });
            if plane != change.entity.is_none() {
                return Err(rejected(
                    "a face's shape goes with the sketch's plane (no `entity`), any other \
                     shape with an entity",
                ));
            }
            let Some(id) = &change.entity else {
                let mut reference = plane_reference(definition)?;
                if reference.locked {
                    done.locked.push(change.sketch.to_string());
                } else if reference.shape != change.shape {
                    reference.shape = change.shape;
                    definition.insert("plane".to_owned(), reference.to_json());
                    done.changed += 1;
                }
                return Ok(());
            };
            let entities = list(definition, "entities")?;
            let (entity, mut reference) = external(entities, id)?;
            if reference.locked {
                done.locked.push(id.clone());
            } else if reference.shape != change.shape {
                reference.shape = change.shape;
                entity.insert("reference".to_owned(), reference.to_json());
                done.changed += 1;
            }
            Ok(())
        })?;
        out = next;
    }
    Ok((out, done))
}

#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Action {
    Lock,
    Unlock,
    Break,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Set {
    /// The part.
    #[schemars(with = "String")]
    part: DocId,
    /// The sketch feature.
    #[schemars(with = "String")]
    sketch: FeatureId,
    /// The reference entity. Leave out for the sketch's plane, which can be locked and
    /// unlocked (to break it, edit the sketch's `plane`).
    #[serde(default)]
    entity: Option<String>,
    /// What to do.
    action: Action,
    /// Break only: where the entity is now in the sketch, which it keeps.
    #[serde(default)]
    shape: Option<Object>,
}

#[derive(Debug, Serialize, JsonSchema)]
struct Done {}

fn set(
    snapshot: &Snapshot,
    params: Set,
    ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    edit_sketch(
        snapshot,
        &params.part,
        &params.sketch,
        ctx,
        |definition, _| {
            let Some(id) = &params.entity else {
                let mut reference = plane_reference(definition)?;
                if matches!(params.action, Action::Break) {
                    return Err(rejected(
                        "a sketch's plane is not broken: edit the sketch and pick another \
                         plane, or lock the reference",
                    ));
                }
                reference.locked = matches!(params.action, Action::Lock);
                definition.insert("plane".to_owned(), reference.to_json());
                return Ok(Done {});
            };
            let entities = list(definition, "entities")?;
            let (entity, mut reference) = external(entities, id)?;
            match params.action {
                Action::Lock | Action::Unlock => {
                    reference.locked = matches!(params.action, Action::Lock);
                    entity.insert("reference".to_owned(), reference.to_json());
                }
                Action::Break => {
                    let shape = params.shape.ok_or_else(|| {
                        rejected("break needs `shape`: where the entity is in the sketch now")
                    })?;
                    for key in collet_sketch::SHAPES {
                        entity.remove(key);
                    }
                    entity.extend(shape);
                    entity.remove("reference");
                }
            }
            Ok(Done {})
        },
    )
}
