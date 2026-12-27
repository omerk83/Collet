//! The layout sketch of an assembly (19-7): a part that holds sketches and no body, placed
//! like any component. Its sketch entities are drawn as edges and vertices, and a part
//! edited in the assembly references them as it does a neighbour's edges (ADR-0052). A
//! sketch entity is a name already: `{"sketch": feature, "entity": id}`, with
//! `"point": "from" | "to" | "center"` for a point of one.

use collet_commands::Snapshot;
use collet_core::{ComponentId, DocId, FeatureId};
use collet_kernel_api::{EdgeId, Mesh, P3, Plane, Polyline};
use collet_rebuild::{ModelShape, PartState, Sketch};
use collet_sketch::{Entity as Drawn, Geom};
use serde_json::{Value, json};

use super::assembly::pruned_part;
use super::{Session, SessionError};
use crate::measure::{Curve, Shape};
use crate::modeling::{DisplayBody, Entity};

/// Segments a circle is drawn with.
const ROUND: usize = 96;

fn at(plane: &Plane, p: [f64; 2]) -> P3 {
    let (o, x, n) = (plane.origin, plane.x, plane.normal);
    let y = [
        n[1] * x[2] - n[2] * x[1],
        n[2] * x[0] - n[0] * x[2],
        n[0] * x[1] - n[1] * x[0],
    ];
    std::array::from_fn(|i| o[i] + x[i] * p[0] + y[i] * p[1])
}

/// The model shape of a sketch entity, in part coordinates.
fn shape_of(plane: &Plane, geom: &Geom) -> Option<ModelShape> {
    Some(match geom {
        Geom::Point { at: p } => ModelShape::Point(at(plane, *p)),
        Geom::Line { from, to } => ModelShape::Line {
            from: at(plane, *from),
            to: at(plane, *to),
        },
        Geom::Arc { center, from, to } => ModelShape::Arc {
            center: at(plane, *center),
            axis: plane.normal,
            from: at(plane, *from),
            to: at(plane, *to),
        },
        Geom::Circle { center, radius } => ModelShape::Circle {
            center: at(plane, *center),
            axis: plane.normal,
            radius: *radius,
        },
        _ => return None,
    })
}

/// The points of an entity that can be referenced, by name.
fn points(geom: &Geom) -> Vec<(&'static str, [f64; 2])> {
    match geom {
        Geom::Line { from, to } => vec![("from", *from), ("to", *to)],
        Geom::Arc { center, .. } | Geom::Circle { center, .. } => vec![("center", *center)],
        _ => Vec::new(),
    }
}

/// The points along a circle or arc and its length.
fn around(plane: &Plane, center: [f64; 2], from: [f64; 2], sweep: f64) -> (Vec<P3>, f64) {
    let d = [from[0] - center[0], from[1] - center[1]];
    let radius = d[0].hypot(d[1]);
    let start = d[1].atan2(d[0]);
    let steps = ((sweep / std::f64::consts::TAU * ROUND as f64).ceil() as usize).max(2);
    let line = (0..=steps)
        .map(|i| {
            let a = start + sweep * i as f64 / steps as f64;
            let p = [center[0] + radius * a.cos(), center[1] + radius * a.sin()];
            at(plane, p)
        })
        .collect();
    (line, radius * sweep)
}

/// The line that draws an entity and what it measures as; `None` for one that is no edge.
fn edge_of(plane: &Plane, entity: &Drawn) -> Option<(Vec<P3>, f64, Curve)> {
    use std::f64::consts::TAU;
    let circle = |center: [f64; 2], radius: f64| Curve::Circle {
        center: at(plane, center),
        axis: plane.normal,
        radius,
    };
    match &entity.geom {
        Geom::Line { from, to } => {
            let (a, b) = (at(plane, *from), at(plane, *to));
            let length = (to[0] - from[0]).hypot(to[1] - from[1]);
            let dir = std::array::from_fn(|i| (b[i] - a[i]) / length);
            (length > 1e-9).then(|| (vec![a, b], length, Curve::Line { dir }))
        }
        Geom::Circle { center, radius } => {
            let from = [center[0] + radius, center[1]];
            let (line, length) = around(plane, *center, from, TAU);
            Some((line, length, circle(*center, *radius)))
        }
        Geom::Arc { center, from, to } => {
            let angle = |p: &[f64; 2]| (p[1] - center[1]).atan2(p[0] - center[0]);
            let sweep = (angle(to) - angle(from)).rem_euclid(TAU);
            let (line, length) = around(plane, *center, *from, sweep);
            let radius = (from[0] - center[0]).hypot(from[1] - center[1]);
            Some((line, length, circle(*center, radius)))
        }
        _ => None,
    }
}

/// The sketches of a part that has no body, as a body of edges and vertices only; `None`
/// if it has a body or nothing to draw.
fn wires(states: &[PartState], part: &DocId) -> Option<DisplayBody> {
    let state = states.iter().find(|s| &s.part == part)?;
    if !state.bodies().is_empty() {
        return None;
    }
    let mut out = DisplayBody {
        part: part.to_string(),
        feature: String::new(),
        slot: 0,
        colour: None,
        face_colours: Vec::new(),
        hidden: false,
        mesh: Mesh {
            positions: Vec::new(),
            triangles: Vec::new(),
            triangle_face: Vec::new(),
            edges: Vec::new(),
        },
        faces: Vec::new(),
        edges: Vec::new(),
        vertices: Vec::new(),
    };
    for sketch in state.features.iter().filter_map(|f| f.sketch.as_deref()) {
        out.feature = sketch.feature.to_string();
        add(&mut out, sketch);
    }
    (!out.edges.is_empty() || !out.vertices.is_empty()).then_some(out)
}

fn add(out: &mut DisplayBody, sketch: &Sketch) {
    let feature = sketch.feature.to_string();
    let plane = &sketch.plane;
    for entity in &sketch.entities {
        let id = entity.id.to_string();
        let reference = json!({"sketch": feature, "entity": id});
        if let Some((line, length, curve)) = edge_of(plane, entity) {
            let point = line[line.len() / 2];
            out.mesh.edges.push(Polyline {
                edge: EdgeId(out.edges.len() as u32),
                points: line,
            });
            out.edges.push(Entity {
                name: format!("{feature}/{id}"),
                reference: reference.clone(),
                shape: Shape::Edge {
                    curve,
                    length,
                    point,
                    round: None,
                },
            });
        }
        let alone = match entity.geom {
            Geom::Point { at } => Some(("", at)),
            _ => None,
        };
        for (which, p) in alone.into_iter().chain(points(&entity.geom)) {
            let mut reference = reference.clone();
            if !which.is_empty() {
                reference["point"] = json!(which);
            }
            let position = at(plane, p);
            out.vertices.push((
                Entity {
                    name: format!("{feature}/{id}/{which}"),
                    reference,
                    shape: Shape::Point(position),
                },
                position,
            ));
        }
    }
}

/// The shape of the sketch element `element` among the states of a component's part.
pub(super) fn sketch_shape(
    states: &[PartState],
    part: &DocId,
    element: &Value,
) -> Result<ModelShape, String> {
    let feature = element["sketch"]
        .as_str()
        .and_then(|id| FeatureId::parse(id).ok())
        .ok_or_else(|| "it names no sketch".to_owned())?;
    let sketch = states
        .iter()
        .find(|s| &s.part == part)
        .and_then(|s| s.feature(&feature))
        .and_then(|f| f.sketch.as_deref())
        .ok_or_else(|| "the sketch is not there or did not build".to_owned())?;
    let entity = sketch
        .entities
        .iter()
        .find(|e| element["entity"].as_str() == Some(e.id.to_string().as_str()))
        .ok_or_else(|| "the entity is no longer in the sketch".to_owned())?;
    let found = match element["point"].as_str() {
        Some(which) => points(&entity.geom)
            .into_iter()
            .find(|(name, _)| *name == which)
            .map(|(_, p)| ModelShape::Point(at(&sketch.plane, p))),
        None => shape_of(&sketch.plane, &entity.geom),
    };
    found.ok_or_else(|| "only lines, arcs, circles and points can be referenced".to_owned())
}

impl Session {
    /// What the components of `assembly` that have no body draw: their sketches, each in
    /// the component's own part coordinates, by the component's chain of ids.
    pub fn assembly_layouts(
        &mut self,
        assembly: &DocId,
    ) -> Result<Vec<(Vec<ComponentId>, DisplayBody)>, SessionError> {
        let instances = self.assembly_state(assembly)?.instances;
        let mut out = Vec::new();
        for instance in instances {
            let has_solid = instance.project.part(&instance.part).is_some_and(|part| {
                part.features
                    .iter()
                    .any(|f| !collet_doc::is_sketch(&f.feature_type.0))
            });
            if has_solid || instance.hidden {
                continue;
            }
            let snapshot = Snapshot::new(pruned_part(&instance.project, &instance.part));
            let states = self.modeler.rebuild(&snapshot);
            if let Some(body) = wires(&states, &instance.part) {
                out.push((instance.path, body));
            }
        }
        Ok(out)
    }
}
