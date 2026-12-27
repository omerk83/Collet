//! In-context references (ADR-0052): reading a neighbour's edge or vertex in an assembly and
//! putting it in the coordinates of the part that will follow it.

use std::collections::HashMap;

use collet_commands::{BusError, CommandError, Snapshot};
use collet_core::{ComponentId, DocId, EntityId, FeatureId};
use collet_doc::Part;
use collet_doc::external::{CapturedShape, ExternalReference};
use collet_kernel_api::Surface;
use collet_rebuild::{Entity as Named, ModelShape, PartState, model_shape};
use serde_json::Value;

use super::assembly::{Instance, pruned_part};
use super::solve::transform_of;
use super::{Session, SessionError};
use crate::modeling::DisplayBody;

/// The newer shapes of a part's references into an assembly.
#[derive(Debug, Clone, Default)]
pub struct ContextUpdates {
    /// `updates` of `sketch.update_external_references`: only what moved.
    pub updates: Vec<Value>,
    /// References whose neighbour or edge is gone, with why; they keep their last shape.
    pub lost: Vec<(EntityId, String)>,
    /// The same for sketches whose plane is a neighbour's face.
    pub lost_planes: Vec<(FeatureId, String)>,
}

/// A component's part as built: its states and what they draw.
type Neighbour = (Vec<PartState>, Vec<DisplayBody>);

fn rejected(message: String) -> SessionError {
    SessionError::Bus(BusError::Command(CommandError::Rejected(message)))
}

fn placed(instances: &[Instance], path: &[ComponentId]) -> Result<Instance, String> {
    instances
        .iter()
        .find(|i| i.path == path)
        .cloned()
        .ok_or_else(|| "its component is not there".to_owned())
}

impl Session {
    /// The shape of `element` (an edge, vertex or flat face, as ADR-0049 writes it) of the component
    /// `component`, in the part coordinates of the component `own`, both of `assembly` as it
    /// is now.
    pub fn context_shape(
        &mut self,
        assembly: &DocId,
        own: &[ComponentId],
        component: &[ComponentId],
        element: &Value,
    ) -> Result<CapturedShape, SessionError> {
        let instances = self.assembly_display(assembly)?.state.instances;
        self.captured(&instances, own, component, element, &mut HashMap::new())
            .map_err(rejected)
    }

    /// What moved for the references `part` has into `assembly`. Locked ones are not read.
    pub fn context_updates(
        &mut self,
        assembly: &DocId,
        part: &Part,
    ) -> Result<ContextUpdates, SessionError> {
        let instances = self.assembly_display(assembly)?.state.instances;
        let mut cache = HashMap::new();
        let mut out = ContextUpdates::default();
        for (sketch, entity, reference) in external_references(part) {
            if reference.assembly != *assembly || reference.locked {
                continue;
            }
            match self.captured(
                &instances,
                &reference.own,
                &reference.component,
                &reference.element,
                &mut cache,
            ) {
                Ok(shape) if same(&shape, &reference.shape) => {}
                Ok(shape) => out.updates.push(serde_json::json!({
                    "sketch": sketch, "entity": entity, "shape": shape,
                })),
                Err(why) => out.lost.push((entity, why)),
            }
        }
        for (sketch, reference) in external_planes(part) {
            if reference.assembly != *assembly || reference.locked {
                continue;
            }
            match self.captured(
                &instances,
                &reference.own,
                &reference.component,
                &reference.element,
                &mut cache,
            ) {
                Ok(shape) if same(&shape, &reference.shape) => {}
                Ok(shape) => out
                    .updates
                    .push(serde_json::json!({"sketch": sketch, "shape": shape})),
                Err(why) => out.lost_planes.push((sketch, why)),
            }
        }
        Ok(out)
    }

    fn captured(
        &mut self,
        instances: &[Instance],
        own: &[ComponentId],
        component: &[ComponentId],
        element: &Value,
        cache: &mut HashMap<Vec<ComponentId>, Neighbour>,
    ) -> Result<CapturedShape, String> {
        let mine = placed(instances, own)?;
        let other = placed(instances, component)?;
        if own == component {
            return Err("a part cannot reference itself this way".to_owned());
        }
        let (states, bodies) = cache.entry(component.to_vec()).or_insert_with(|| {
            let mut snapshot = Snapshot::new(pruned_part(&other.project, &other.part));
            if let Some(configuration) = &other.configuration {
                snapshot
                    .active
                    .insert(other.part.clone(), configuration.clone());
            }
            let states = self.modeler.rebuild(&snapshot);
            let mut bodies = self.modeler.display(&states);
            let part = other.part.to_string();
            bodies.retain(|b| b.part == part);
            (states, bodies)
        });
        let shape = find(states, bodies, &other.part, element)?;
        let to = transform_of(&mine.pose.relative(&other.pose));
        if let Found::Plane { origin, normal } = shape {
            return Ok(CapturedShape::Plane {
                origin: to.point(origin),
                normal: to.direction(normal),
            });
        }
        let Found::Shape(shape) = shape else {
            return Err("only flat faces can be referenced".to_owned());
        };
        let p = |p| to.point(p);
        let d = |d| to.direction(d);
        Ok(match shape {
            ModelShape::Point(at) => CapturedShape::Point(p(at)),
            ModelShape::Line { from, to } => CapturedShape::Line {
                from: p(from),
                to: p(to),
            },
            ModelShape::Arc {
                center,
                axis,
                from,
                to,
            } => CapturedShape::Arc {
                center: p(center),
                axis: d(axis),
                from: p(from),
                to: p(to),
            },
            ModelShape::Circle {
                center,
                axis,
                radius,
            } => CapturedShape::Circle {
                center: p(center),
                axis: d(axis),
                radius,
            },
            ModelShape::Other if element.get("face").is_some() => {
                return Err("only flat faces can be referenced".to_owned());
            }
            ModelShape::Other => {
                return Err("only straight edges, arcs, circles and vertices can be \
                            referenced"
                    .to_owned());
            }
        })
    }
}

/// What an element of a neighbour is.
enum Found {
    Shape(ModelShape),
    Plane { origin: [f64; 3], normal: [f64; 3] },
}

/// The one edge, vertex or face `element` names among the neighbour's bodies.
fn find(
    states: &[PartState],
    bodies: &[DisplayBody],
    part: &DocId,
    element: &Value,
) -> Result<Found, String> {
    if element.get("sketch").is_some() {
        return super::layout::sketch_shape(states, part, element).map(Found::Shape);
    }
    let (kind, wanted) = ["edge", "vertex", "face"]
        .into_iter()
        .find_map(|k| element.get(k).map(|v| (k, v)))
        .ok_or_else(|| "it names no edge, vertex or face".to_owned())?;
    let state = states
        .iter()
        .find(|s| &s.part == part)
        .ok_or_else(|| "the part did not build".to_owned())?;
    let mut found: Vec<Found> = Vec::new();
    for shown in bodies {
        let pick = serde_json::json!({"feature": shown.feature, "slot": shown.slot});
        if element.get("body").is_some_and(|b| *b != pick) {
            continue;
        }
        let Some(body) = state
            .bodies()
            .iter()
            .find(|b| b.key.feature.to_string() == shown.feature && b.key.slot == shown.slot)
        else {
            continue;
        };
        let count = |n: usize| 0..n as u32;
        if kind == "face" {
            for (i, face) in (0u32..).zip(&shown.faces) {
                if face.reference.get(kind) != Some(wanted) {
                    continue;
                }
                let surface = body.topology.face(collet_kernel_api::FaceId(i));
                found.push(match surface.map(|f| f.surface) {
                    Some(Surface::Plane { origin, normal }) => Found::Plane { origin, normal },
                    _ => Found::Shape(ModelShape::Other),
                });
            }
            continue;
        }
        let items: Vec<Named> = match kind {
            "edge" => count(shown.edges.len())
                .filter(|&i| shown.edges[i as usize].reference.get(kind) == Some(wanted))
                .map(|i| Named::Edge(collet_kernel_api::EdgeId(i)))
                .collect(),
            _ => count(shown.vertices.len())
                .filter(|&i| shown.vertices[i as usize].0.reference.get(kind) == Some(wanted))
                .map(|i| Named::Vertex(collet_kernel_api::VertexId(i)))
                .collect(),
        };
        found.extend(
            items
                .into_iter()
                .map(|i| Found::Shape(model_shape(&body.topology, i))),
        );
    }
    match (found.pop(), found.is_empty()) {
        (Some(one), true) => Ok(one),
        (None, _) => Err(format!("the {kind} is no longer in the neighbour")),
        _ => Err(format!("the {kind} is now several")),
    }
}

/// Every sketch of `part` whose plane is a neighbour's face.
pub fn external_planes(part: &Part) -> Vec<(FeatureId, ExternalReference)> {
    part.features
        .iter()
        .filter_map(|feature| {
            let plane = feature.definition.get("plane")?;
            let reference = ExternalReference::read(plane)?.ok()?;
            Some((feature.id.clone(), reference))
        })
        .collect()
}

/// Every reference of the sketches of `part` to a neighbour.
pub fn external_references(part: &Part) -> Vec<(FeatureId, EntityId, ExternalReference)> {
    let mut out = Vec::new();
    for feature in &part.features {
        let Some(Value::Array(entities)) = feature.definition.get("entities") else {
            continue;
        };
        for entity in entities {
            let reference = entity
                .get("reference")
                .and_then(ExternalReference::read)
                .and_then(Result::ok);
            let id = entity
                .get("id")
                .and_then(Value::as_str)
                .and_then(|t| EntityId::parse(t).ok());
            if let (Some(reference), Some(id)) = (reference, id) {
                out.push((feature.id.clone(), id, reference));
            }
        }
    }
    out
}

/// Equal to within what rounding through a pose leaves.
fn same(a: &CapturedShape, b: &CapturedShape) -> bool {
    fn close(a: &Value, b: &Value) -> bool {
        match (a, b) {
            (Value::Number(a), Value::Number(b)) => a
                .as_f64()
                .zip(b.as_f64())
                .is_some_and(|(a, b)| (a - b).abs() < 1e-7),
            (Value::Array(a), Value::Array(b)) => {
                a.len() == b.len() && a.iter().zip(b).all(|(a, b)| close(a, b))
            }
            (Value::Object(a), Value::Object(b)) => {
                a.len() == b.len() && a.iter().all(|(k, v)| b.get(k).is_some_and(|w| close(v, w)))
            }
            _ => a == b,
        }
    }
    let json = |s: &CapturedShape| serde_json::to_value(s).unwrap_or(Value::Null);
    close(&json(a), &json(b))
}
