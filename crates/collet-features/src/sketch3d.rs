//! `builtin/sketch3d`: points, lines and arcs in space (ADR-0072).
//!
//! ```json
//! {
//!   "entities": [{"id": "e_a1", "line": {"from": [0, 0, 0], "to": [400, 0, 0]}}],
//!   "constraints": [{"id": "c_x", "along_x": ["e_a1"]}],
//!   "dimensions": [{"id": "c_d1", "distance": {"of": ["e_a1"]}, "value": "width"}]
//! }
//! ```
//!
//! See `collet_sketch::space` for the entities and relations. As in a 2D sketch, the stored
//! positions are where the solve starts.

use collet_doc::{Feature, Object};
use collet_rebuild::{FeatureError, FeatureKind, Freedom, ModelingApi};
use collet_sketch::State;
use collet_sketch::space::{
    Constraint3, Entity3, Rule3, constraints_from_json, entities_from_json, solve,
};

use crate::fields::{only, ordered};

/// The 3D sketch feature.
#[derive(Debug, Clone, Copy, Default)]
pub struct Sketch3dFeature;

const KEYS: [&str; 3] = ["entities", "constraints", "dimensions"];

/// The entities, then the constraints followed by the dimensions, the order the solver takes.
fn parts(definition: &Object) -> Result<(Vec<Entity3>, Vec<Constraint3>), String> {
    let entities = match definition.get("entities") {
        None => Vec::new(),
        Some(list) => entities_from_json(list).map_err(|e| e.to_string())?,
    };
    let mut all: Vec<Constraint3> = Vec::new();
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
                let other = if dimensions {
                    "constraints"
                } else {
                    "dimensions"
                };
                return Err(format!(
                    "{key}[{i}]: `{}` belongs in `{other}`",
                    item.rule.key()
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

impl FeatureKind for Sketch3dFeature {
    fn type_name(&self) -> &str {
        "builtin/sketch3d"
    }

    fn label(&self) -> &str {
        "3D Sketch"
    }

    fn check(&self, definition: Object) -> Result<Object, String> {
        only(&definition, &KEYS, "")?;
        parts(&definition)?;
        Ok(ordered(definition, &KEYS))
    }

    fn build(&self, feature: &Feature, api: &mut dyn ModelingApi) -> Result<(), FeatureError> {
        let (entities, constraints) = parts(&feature.definition).map_err(FeatureError::invalid)?;
        // The first failure of an expression, kept whole so that its kind survives.
        let mut failed: Option<FeatureError> = None;
        let solved = solve(&entities, &constraints, &mut |dimension| {
            let expr = dimension.value.as_deref().unwrap_or_default();
            let value = match dimension.rule {
                Rule3::Angle => api.angle(expr),
                _ => api.length(expr),
            };
            value.map_err(|error| {
                let message = error.message.clone();
                failed.get_or_insert(error);
                message
            })
        });
        if let Some(error) = failed {
            return Err(FeatureError::new(
                error.kind,
                format!("dimensions: {}", error.message),
            ));
        }
        let solution = solved.map_err(|e| FeatureError::invalid(e.to_string()))?;
        if !solution.converged {
            return Err(FeatureError::invalid(if solution.conflicting.is_empty() {
                "the 3D sketch cannot be solved from where its entities are; move them nearer \
                 to the intended shape or change the dimensions in smaller steps"
                    .to_owned()
            } else {
                format!(
                    "the 3D sketch cannot be solved: {} cannot be met together with the \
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
                "the sketch could only be solved by turning a line round or an arc over; \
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
        api.publish_space_sketch(
            solution.entities,
            Freedom {
                dof: solution.dof,
                free,
                lost: Vec::new(),
            },
        );
        Ok(())
    }
}
