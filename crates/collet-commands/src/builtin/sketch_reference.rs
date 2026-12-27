//! The model in a sketch: reference entities and Convert Entities (ADR-0025).
//!
//! A reference entity follows an edge or vertex of the model, projected into the sketch
//! plane; it takes no degrees of freedom, and dimensions and relations may refer to it.
//! Convert Entities makes ordinary geometry that stays on a reference.

use collet_core::{ConstraintId, DocId, EntityId, FeatureId};
use collet_doc::{AnyName, Object, Selection};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::rejected;
use super::sketch::edit_sketch;
use crate::registry::{Command, CommandError, Ctx};
use crate::snapshot::Snapshot;

pub(super) fn commands() -> Vec<Command> {
    vec![
        Command::mutation(
            "sketch.add_reference",
            "Reference a model edge",
            "Makes an edge or a vertex of the model usable in a sketch: dimensions and \
             relations may refer to the returned entity, and it follows the model when the \
             model changes. `of` is the selection of one edge or vertex, such as \
             `{\"edge\": {\"between\": [\"f_a/side\", \"f_b/cap-end\"]}}`; `kind` is what it \
             becomes in the sketch (`line`, `arc`, `circle` or `point`). A face gives the \
             curve where it crosses the sketch plane (Intersection Curve): it must cross in \
             exactly one line, arc or circle. A reference to the \
             same edge that already exists is returned instead of making another. The \
             reference is placed when the part is rebuilt; `shape` may give where it is now, \
             in the form `sketch.add` takes (`{\"line\": {\"from\": [0, 0], \"to\": [40, 0]}}`).",
            add_reference,
        ),
        Command::mutation(
            "sketch.convert_entities",
            "Convert entities",
            "Makes ordinary sketch geometry (a line, arc, circle or point) from reference \
             entities, each tied to its reference by an `on_edge` relation so that it follows \
             the model. Take the references from `sketch.add_reference`. Returns the new \
             entities and relations.",
            convert_entities,
        ),
    ]
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct AddReference {
    /// The part.
    #[schemars(with = "String")]
    part: DocId,
    /// The sketch feature.
    #[schemars(with = "String")]
    sketch: FeatureId,
    /// The selection of one model edge, vertex or face.
    of: Object,
    /// What it is in the sketch: `line`, `arc`, `circle` or `point`.
    kind: Kind,
    /// Where it is now, as an entity's shape. Leave out to have the rebuild place it.
    #[serde(default)]
    shape: Option<Object>,
}

#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(super) enum Kind {
    Line,
    Arc,
    Circle,
    Point,
}

impl Kind {
    pub(super) fn key(self) -> &'static str {
        match self {
            Kind::Line => "line",
            Kind::Arc => "arc",
            Kind::Circle => "circle",
            Kind::Point => "point",
        }
    }

    /// A shape to stand in until the rebuild places the reference.
    pub(super) fn placeholder(self) -> Value {
        match self {
            Kind::Line => json!({"from": [0, 0], "to": [1, 0]}),
            Kind::Arc => json!({"center": [0, 0], "from": [1, 0], "to": [0, 1]}),
            Kind::Circle => json!({"center": [0, 0], "radius": 1}),
            Kind::Point => json!({"at": [0, 0]}),
        }
    }
}

#[derive(Debug, Serialize, JsonSchema)]
struct Referenced {
    /// The reference entity.
    entity: String,
    /// True if the reference already existed.
    existing: bool,
}

fn add_reference(
    snapshot: &Snapshot,
    params: AddReference,
    ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Referenced), CommandError> {
    let of = Value::Object(params.of);
    match Selection::from_json(&of) {
        Ok(Selection::Ref {
            name: AnyName::Edge(_) | AnyName::Vertex(_) | AnyName::Face(_),
            ..
        }) => {}
        Ok(_) => {
            return Err(rejected(
                "`of` must name one edge, vertex or face of the model; a query cannot be a \
                 reference",
            ));
        }
        Err(e) => return Err(rejected(format!("of: {e}"))),
    }
    edit_sketch(
        snapshot,
        &params.part,
        &params.sketch,
        ctx,
        |definition, ctx| {
            let entities = super::sketch::list(definition, "entities")?;
            let same = entities.iter().find(|e| e.get("reference") == Some(&of));
            if let Some(id) = same.and_then(super::sketch::id_of) {
                return Ok(Referenced {
                    entity: id.to_owned(),
                    existing: true,
                });
            }
            let id = EntityId::mint_from(ctx.ids)
                .map_err(|e| rejected(e.to_string()))?
                .to_string();
            let mut entity = Object::new();
            entity.insert("id".to_owned(), json!(id));
            match params.shape {
                Some(shape) => entity.extend(shape),
                None => {
                    entity.insert(params.kind.key().to_owned(), params.kind.placeholder());
                }
            }
            entity.insert("construction".to_owned(), json!(true));
            entity.insert("reference".to_owned(), of);
            entities.push(Value::Object(entity));
            Ok(Referenced {
                entity: id,
                existing: false,
            })
        },
    )
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Convert {
    /// The part.
    #[schemars(with = "String")]
    part: DocId,
    /// The sketch feature.
    #[schemars(with = "String")]
    sketch: FeatureId,
    /// Reference entities to convert, from `sketch.add_reference`.
    references: Vec<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
struct Converted {
    /// The new entities, in the order of `references`.
    entities: Vec<String>,
    /// The `on_edge` relations that tie them to the references.
    constraints: Vec<String>,
}

fn convert_entities(
    snapshot: &Snapshot,
    params: Convert,
    ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Converted), CommandError> {
    edit_sketch(
        snapshot,
        &params.part,
        &params.sketch,
        ctx,
        |definition, ctx| {
            let mut made = Vec::new();
            let mut relations = Vec::new();
            let mut new_entities = Vec::new();
            let mut new_constraints = Vec::new();
            let existing: Vec<Value> = super::sketch::list(definition, "constraints")?.clone();
            let items = super::sketch::list(definition, "entities")?.clone();
            for reference in &params.references {
                let source = items
                    .iter()
                    .find(|e| super::sketch::id_of(e) == Some(reference.as_str()))
                    .ok_or_else(|| CommandError::NotFound {
                        what: "sketch entity",
                        id: reference.clone(),
                    })?;
                if source.get("reference").is_none() {
                    return Err(rejected(format!(
                        "`{reference}` is not a reference to a model edge"
                    )));
                }
                let on = |c: &Value| {
                    c.get("on_edge")
                        .and_then(Value::as_array)
                        .is_some_and(|of| of.get(1).and_then(Value::as_str) == Some(reference))
                };
                if let Some(done) = existing.iter().find(|c| on(c)) {
                    return Err(rejected(format!(
                        "`{reference}` is already converted by `{}`",
                        super::sketch::id_of(done).unwrap_or("an entity")
                    )));
                }
                let id = EntityId::mint_from(ctx.ids)
                    .map_err(|e| rejected(e.to_string()))?
                    .to_string();
                let relation = ConstraintId::mint_from(ctx.ids)
                    .map_err(|e| rejected(e.to_string()))?
                    .to_string();
                // The same shape, in the same place, but ordinary geometry.
                let mut entity = Object::new();
                entity.insert("id".to_owned(), json!(id));
                if let Some(source) = source.as_object() {
                    for key in collet_sketch::SHAPES {
                        if let Some(shape) = source.get(key) {
                            entity.insert(key.to_owned(), shape.clone());
                        }
                    }
                }
                new_entities.push(Value::Object(entity));
                new_constraints.push(json!({"id": relation, "on_edge": [id, reference]}));
                made.push(id);
                relations.push(relation);
            }
            super::sketch::list(definition, "entities")?.extend(new_entities);
            super::sketch::list(definition, "constraints")?.extend(new_constraints);
            Ok(Converted {
                entities: made,
                constraints: relations,
            })
        },
    )
}
