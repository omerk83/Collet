//! `builtin/sketch`: entities on a plane.
//!
//! ```json
//! {
//!   "plane": {"datum": "XY"},
//!   "entities": [{"id": "e_a1", "line": {"from": [0, 0], "to": [40, 0]}}],
//!   "constraints": [],
//!   "dimensions": [{"id": "c_d1", "distance": {"of": ["e_a1"]}, "value": "width"}]
//! }
//! ```
//!
//! `plane` is a datum plane (`XY`, `XZ`, `YZ`) or a selection of one planar face
//! (`{"face": "f_p03hz1vd/cap-end"}`), or a reference plane feature (`{"plane": "f_k2m9xq4a"}`,
//! ADR-0029), or a neighbour's flat face in an assembly (`{"external": ...}`, ADR-0052).
//!
//! An entity may carry `"reference": <selection of a model edge or vertex>`: it then follows
//! that edge or vertex, projected into the plane (see `reference.rs`), and nothing in the
//! sketch moves it. `{"on_edge": ["e_a1", "e_r1"]}` ties an ordinary entity to such a
//! reference (Convert Entities). `"reference": {"external": ...}` follows a neighbour in an
//! assembly, from the shape stored in it (ADR-0052).
//!
//! `constraints` holds the geometric constraints and `dimensions` the driving dimensions
//! (see `collet_sketch` for both). The stored positions of the entities are where the solve
//! starts: the sketch that comes out is the one nearest to them that meets everything. A
//! sketch whose constraints contradict each other fails and names the constraint; one that
//! is not fully defined builds, and reports what can still move.

use collet_core::FeatureId;
use collet_doc::external::{CapturedShape, ExternalReference};
use collet_doc::{Feature, Object, Selection};
use collet_rebuild::{FeatureError, FeatureKind, Freedom, ModelingApi, Plane};
use collet_sketch::{
    Constraint, Entity, Rule, State, constraints_from_json, entities_from_json, solve,
};
use serde_json::Value;

use crate::fields::{object, only, ordered};

/// The sketch feature.
#[derive(Debug, Clone, Copy, Default)]
pub struct SketchFeature;

const KEYS: [&str; 4] = ["plane", "entities", "constraints", "dimensions"];

enum Where {
    Datum(Plane),
    Face(Selection),
    /// A reference plane, or another sketch's plane (ADR-0029).
    Feature(FeatureId),
    /// A neighbour's face, captured (ADR-0052).
    External(Plane),
}

/// The plane of a datum, by its name.
pub(crate) fn datum(name: &str) -> Option<Plane> {
    // Sketch X and Y are the two named axes, in that order.
    let (x, normal) = match name {
        "XY" => ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
        "XZ" => ([1.0, 0.0, 0.0], [0.0, -1.0, 0.0]),
        "YZ" => ([0.0, 1.0, 0.0], [1.0, 0.0, 0.0]),
        _ => return None,
    };
    Plane::new([0.0; 3], x, normal)
}

fn plane(definition: &Object) -> Result<Where, String> {
    let plane = object(definition, "plane")?;
    match plane.get("datum") {
        Some(Value::String(name)) => {
            only(plane, &["datum"], "plane: ")?;
            datum(name)
                .map(Where::Datum)
                .ok_or_else(|| "plane.datum: expected XY, XZ or YZ".to_owned())
        }
        Some(_) => Err("plane.datum: expected XY, XZ or YZ".to_owned()),
        None if plane.contains_key("plane") => {
            only(plane, &["plane"], "plane: ")?;
            let id = plane
                .get("plane")
                .and_then(Value::as_str)
                .ok_or("plane.plane: expected a feature id")?;
            FeatureId::parse(id)
                .map(Where::Feature)
                .map_err(|e| format!("plane.plane: {e}"))
        }
        None if plane.contains_key("external") => {
            only(plane, &["external"], "plane: ")?;
            external(&Value::Object(plane.clone())).map(Where::External)
        }
        None => Selection::from_json(&Value::Object(plane.clone()))
            .map(Where::Face)
            .map_err(|e| format!("plane: {e}")),
    }
}

/// The plane of a captured face: the part's origin projected onto it, X horizontal, as for a
/// face of the part itself.
fn external(value: &Value) -> Result<Plane, String> {
    let reference = ExternalReference::read(value)
        .ok_or("plane: not an external reference")?
        .map_err(|e| format!("plane: {e}"))?;
    let CapturedShape::Plane { origin, normal } = reference.shape else {
        return Err("plane: the captured shape is not a flat face".to_owned());
    };
    Plane::facing(origin, normal).ok_or_else(|| "plane: the face has no normal".to_owned())
}

/// The entities, then the constraints followed by the dimensions: the order in which the
/// solver takes them, so that of two that contradict each other the dimension is named.
fn parts(definition: &Object) -> Result<(Vec<Entity>, Vec<Constraint>), String> {
    let entities = match definition.get("entities") {
        // A new sketch has a plane and nothing drawn yet.
        None => Vec::new(),
        Some(list) => entities_from_json(list).map_err(|e| e.to_string())?,
    };
    for (i, entity) in entities.iter().enumerate() {
        if let Some(reference) = &entity.reference {
            let read = match ExternalReference::read(reference) {
                Some(external) => external.and_then(|r| match r.shape {
                    CapturedShape::Plane { .. } => {
                        Err("an entity cannot follow a face's plane".to_owned())
                    }
                    _ => Ok(()),
                }),
                None => Selection::from_json(reference)
                    .map(|_| ())
                    .map_err(|e| e.to_string()),
            };
            read.map_err(|e| format!("entities[{i}].reference: {e}"))?;
        }
    }
    let mut all: Vec<Constraint> = Vec::new();
    for (key, dimensions) in [("constraints", false), ("dimensions", true)] {
        let Some(list) = definition.get(key) else {
            continue;
        };
        for (i, item) in constraints_from_json(list, key)
            .map_err(|e| e.to_string())?
            .into_iter()
            .enumerate()
        {
            if item.rule.is_dimension() != dimensions {
                return Err(format!(
                    "{key}[{i}]: `{}` belongs in `{}`",
                    item.rule.key(),
                    if dimensions {
                        "constraints"
                    } else {
                        "dimensions"
                    }
                ));
            }
            if all.iter().any(|c| c.id == item.id) {
                return Err(format!("{key}[{i}].id: `{}` is used twice", item.id));
            }
            if let Some(missing) = item
                .of
                .iter()
                .filter_map(|r| r.entity())
                .find(|id| !entities.iter().any(|e| &e.id == *id))
            {
                return Err(format!("{key}[{i}]: there is no entity `{missing}`"));
            }
            all.push(item);
        }
    }
    Ok((entities, all))
}

fn list(ids: &[impl std::fmt::Display]) -> String {
    ids.iter()
        .map(|id| format!("`{id}`"))
        .collect::<Vec<_>>()
        .join(", ")
}

impl FeatureKind for SketchFeature {
    fn type_name(&self) -> &str {
        "builtin/sketch"
    }

    fn label(&self) -> &str {
        "Sketch"
    }

    fn check(&self, definition: Object) -> Result<Object, String> {
        only(&definition, &KEYS, "")?;
        plane(&definition)?;
        parts(&definition)?;
        Ok(ordered(definition, &KEYS))
    }

    fn build(&self, feature: &Feature, api: &mut dyn ModelingApi) -> Result<(), FeatureError> {
        let definition = &feature.definition;
        let (entities, constraints) = parts(definition).map_err(FeatureError::invalid)?;
        let plane = match plane(definition).map_err(FeatureError::invalid)? {
            Where::Datum(plane) | Where::External(plane) => plane,
            Where::Feature(id) => api.feature_plane(&id)?,
            Where::Face(selection) => {
                let selected = api.select(&selection)?;
                match selected.items[..] {
                    [face] => api.plane_of(face)?,
                    [] => return Err(FeatureError::lost("plane: the face no longer exists")),
                    _ => {
                        return Err(FeatureError::lost(
                            "plane: the face is now several faces; pick one of them",
                        ));
                    }
                }
            }
        };
        let mut entities = entities;
        let lost = crate::reference::refresh(api, &plane, &mut entities)?;
        // What follows a model edge starts where the edge now is, so that the stand-in it
        // was stored at is not taken for the shape that was meant.
        for c in constraints.iter().filter(|c| c.rule == Rule::OnEdge) {
            let [mine, theirs] = &c.of[..] else {
                continue;
            };
            let at =
                |r: &collet_sketch::Ref| entities.iter().position(|e| Some(&e.id) == r.entity());
            if let (Some(i), Some(j)) = (at(mine), at(theirs)) {
                let geom = entities[j].geom.clone();
                if std::mem::discriminant(&entities[i].geom) == std::mem::discriminant(&geom) {
                    entities[i].geom = geom;
                }
            }
        }
        if constraints.is_empty() && entities.iter().all(|e| e.follows.is_none()) {
            // A reference follows the model; it has nothing left to define.
            let own = || entities.iter().filter(|e| !e.is_reference());
            let free = own().map(|e| e.id.clone()).collect();
            let dof = own().map(|e| e.geom.unknowns()).sum();
            api.publish_sketch(plane, entities, Freedom { dof, free, lost });
            return Ok(());
        }

        // The first failure of an expression, kept whole so that its kind survives.
        let mut failed: Option<FeatureError> = None;
        let solved = solve(&entities, &constraints, &mut |dimension| {
            let expr = dimension.value.as_deref().unwrap_or_default();
            let value = match dimension.rule {
                Rule::Angle => api.angle(expr),
                _ => api.length(expr),
            };
            value.map_err(|error| {
                let message = error.message.clone();
                failed.get_or_insert(error);
                message
            })
        });
        let solution = match (solved, failed) {
            (_, Some(error)) => {
                return Err(FeatureError::new(
                    error.kind,
                    format!("dimensions: {}", error.message),
                ));
            }
            (Err(error), None) => return Err(FeatureError::invalid(error.to_string())),
            (Ok(solution), None) => solution,
        };
        if !solution.converged {
            return Err(FeatureError::invalid(if solution.conflicting.is_empty() {
                "the sketch cannot be solved from where its entities are; move them nearer \
                 to the intended shape or change the dimensions in smaller steps"
                    .to_owned()
            } else {
                format!(
                    "the sketch cannot be solved: {} cannot be met together with the \
                     constraints before it",
                    list(&solution.conflicting)
                )
            }));
        }
        if !solution.redundant.is_empty() {
            api.warn(format!(
                "{} adds nothing: the sketch is the same without it",
                list(&solution.redundant)
            ));
        }
        if solution.flipped {
            api.warn(
                "the sketch could only be solved by turning a line round or an arc inside out; \
                 check its shape"
                    .to_owned(),
            );
        }
        let free = solution
            .entities
            .iter()
            .zip(&solution.states)
            .filter(|(_, state)| **state == State::Free)
            .map(|(entity, _)| entity.id.clone())
            .collect();
        api.publish_sketch(
            plane,
            solution.entities,
            Freedom {
                dof: solution.dof,
                free,
                lost,
            },
        );
        Ok(())
    }
}
