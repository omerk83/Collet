//! The model's own dimensions, as dimensions of a view (SolidWorks' Model Items): hole
//! callouts, the sizes of round faces, the driving dimensions of the sketches of extrudes,
//! revolves and sweeps, and the depths of extrudes. What is picked is picked by name; a value is only used to leave out
//! a line that does not show the model's dimension at its true size.

use std::collections::BTreeSet;

use collet_commands::builtin::drawing_dimension::NewDimension;
use collet_core::{Dim, EntityId, Expr, FeatureId};
use collet_doc::{DimensionText, Part, Project, Source, TopoName, ViewAnchor, parameter_values};
use collet_drawing::{Anchor, HoleNote};
use collet_kernel_api::geom::{V3, add, cross, norm, sub};
use collet_kernel_api::{Curve, Edge, Surface};
use collet_naming::resolve_edge;
use collet_rebuild::Body;
use collet_sketch::{Constraint, Ref, Rule, constraints_from_json};
use serde_json::Value;

use crate::drawing::ModelBody;

use super::{DimensionView, ViewTarget, hole_of, measure, view_targets};

const EXTRUDE: &str = "builtin/extrude";
const REVOLVE: &str = "builtin/revolve";
const SWEEP: &str = "builtin/sweep";

/// A straight line of the view: a model edge, or the outline of a round face.
struct Line<'t> {
    target: &'t ViewTarget,
    /// The faces it is between, or the one face it is the outline of.
    faces: Vec<TopoName>,
    outline: bool,
}

/// Which dimension of the model one is, the same in every view that can show it.
pub(super) type ModelKey = (Vec<collet_core::ComponentId>, String);

/// What can be offered for `view`, each with which of the model's dimensions it is.
pub(super) fn suggestions(
    view: &DimensionView<'_>,
    unit: collet_core::Unit,
) -> Vec<(ModelKey, NewDimension)> {
    // A flat pattern is not the model as drawn: its own dimensions do not belong on it.
    if view.projected.flat.is_some() {
        return Vec::new();
    }
    let targets = view_targets(view);
    let mut out = round(view, &targets);
    let lines: Vec<Line<'_>> = targets
        .iter()
        .filter(|t| t.shape == "line")
        .filter_map(|target| match target.anchor.anchor.parse() {
            Ok(Anchor::Edge(edge)) => Some(Line {
                target,
                faces: edge.faces().to_vec(),
                outline: false,
            }),
            Ok(Anchor::Outline { face, .. }) => Some(Line {
                target,
                faces: vec![face],
                outline: true,
            }),
            _ => None,
        })
        .collect();
    for (component, project, part) in &view.parts.parts {
        let Some(document) = project.part(part) else {
            continue;
        };
        let own: Vec<&Line<'_>> = lines
            .iter()
            .filter(|l| &l.target.anchor.component == component)
            .collect();
        swept(view, unit, project, document, &own, component, &mut out);
    }
    out
}

fn dimension(kind: &str, anchors: Vec<ViewAnchor>) -> NewDimension {
    NewDimension {
        measured: None,
        kind: kind.to_owned(),
        anchors,
        position: None,
        text: DimensionText::default(),
        view: None,
    }
}

/// Hole callouts, one for each kind of hole, and the sizes of other round faces: a diameter
/// for each cylinder, a radius for each size of arc a feature made.
fn round(view: &DimensionView<'_>, targets: &[ViewTarget]) -> Vec<(ModelKey, NewDimension)> {
    let mut out = Vec::new();
    let mut holes: Vec<(&[collet_core::ComponentId], HoleNote)> = Vec::new();
    let mut seen = BTreeSet::new();
    for target in targets.iter().filter(|t| t.shape == "circle") {
        let Ok(held @ Anchor::Edge(_)) = target.anchor.anchor.parse() else {
            continue;
        };
        let component = target.anchor.component.as_slice();
        // Only a circle seen face on says its size here.
        let facing = |axis| norm(cross(axis, view.projected.view.toward)) < 1e-6;
        if !circle_of(view, &target.anchor, &held).is_some_and(|c| facing(c.0)) {
            continue;
        }
        if let Some(note) = hole_of(&target.anchor, &held, view) {
            if !holes.iter().any(|(c, n)| *c == component && *n == note) {
                let key = (component.to_vec(), format!("hole {note:?}"));
                holes.push((component, note));
                out.push((key, dimension("hole_callout", vec![target.anchor.clone()])));
            }
            continue;
        }
        let Some((_, radius, body, edge)) = circle_of(view, &target.anchor, &held) else {
            continue;
        };
        // The round face the edge bounds, by name.
        let Some(face) = edge.faces.iter().find(|f| {
            matches!(
                body.topology.face(**f).map(|f| f.surface),
                Some(Surface::Cylinder { radius: r, .. }) if (r - radius).abs() < 1e-6
            )
        }) else {
            continue;
        };
        let Some(face) = body.names.face_name(*face) else {
            continue;
        };
        let full = edge.length > std::f64::consts::TAU * radius * (1.0 - 1e-6);
        let (kind, of) = if full {
            ("diameter", format!("round {face}"))
        } else {
            ("radius", format!("arc {} {radius:.6}", face.feature))
        };
        let key = (component.to_vec(), of);
        if seen.insert(key.clone()) {
            out.push((key, dimension(kind, vec![target.anchor.clone()])));
        }
    }
    out
}

/// The axis, radius, body and edge of the circular edge `held` names.
fn circle_of<'v>(
    view: &DimensionView<'v>,
    stored: &ViewAnchor,
    held: &Anchor,
) -> Option<(V3, f64, &'v Body, &'v Edge)> {
    let Anchor::Edge(name) = held else {
        return None;
    };
    let at = view.body(stored, held)?;
    let ModelBody {
        body, placement, ..
    } = &view.projected.model.bodies[at];
    let found = resolve_edge(&body.names, name, &|_| collet_naming::Presence::Built);
    let edge = body.topology.edge(*found.entities().first()?)?;
    match edge.curve {
        Curve::Circle {
            center,
            axis,
            radius,
        } => {
            // The axis where the component stands.
            let axis = placement.map_or(axis, |m| sub(m.point(add(center, axis)), m.point(center)));
            Some((axis, radius, body, edge))
        }
        _ => None,
    }
}

/// The entities of `feature`'s sketch whose walls the line is on, one for each face.
fn walls<'f>(faces: &'f [TopoName], feature: &FeatureId) -> Vec<&'f EntityId> {
    faces
        .iter()
        .filter(|f| &f.feature == feature)
        .filter_map(|f| {
            f.sources.iter().find_map(|s| match s {
                Source::SketchEntity(id) => Some(id),
                _ => None,
            })
        })
        .collect()
}

/// The driving distance dimensions of the sketch `key` of `definition` names, and that
/// sketch's id.
fn distances<'d>(
    document: &'d Part,
    definition: &collet_doc::Object,
    key: &str,
) -> Option<(&'d FeatureId, Vec<Constraint>)> {
    let id = definition.get(key)?.get("sketch")?.as_str()?;
    let sketch = document.features.iter().find(|f| f.id.as_str() == id)?;
    let dimensions = sketch.definition.get("dimensions")?;
    let mut dimensions = constraints_from_json(dimensions, "dimensions").ok()?;
    dimensions.retain(|d| d.rule == Rule::Distance && !d.driven);
    Some((&sketch.id, dimensions))
}

/// The lines of `sketch` that meet the two ends of its line `entity`.
fn neighbours(
    document: &Part,
    sketch: &FeatureId,
    entity: &EntityId,
) -> Option<(EntityId, EntityId)> {
    let sketch = document.features.iter().find(|f| &f.id == sketch)?;
    let entities = sketch.definition.get("entities")?.as_array()?;
    let ends = |e: &Value| {
        let point = |key| {
            let p = e.get("line")?.get(key)?;
            Some([p.get(0)?.as_f64()?, p.get(1)?.as_f64()?])
        };
        Some([point("from")?, point("to")?])
    };
    let id = |e: &Value| e.get("id")?.as_str()?.parse::<EntityId>().ok();
    let own = entities
        .iter()
        .find(|e| id(e).as_ref() == Some(entity))
        .and_then(ends)?;
    let at = |end: [f64; 2]| {
        entities
            .iter()
            .filter(|e| id(e).as_ref() != Some(entity))
            .find(|e| {
                ends(e).is_some_and(|ends| {
                    ends.iter()
                        .any(|p| (p[0] - end[0]).hypot(p[1] - end[1]) < 1e-6)
                })
            })
            .and_then(id)
    };
    Some((at(own[0])?, at(own[1])?))
}

/// The sketch dimensions of the extrudes, revolves and sweeps of one part, the depths of
/// the extrudes and the diameters of revolved cylinders seen from the side.
fn swept(
    view: &DimensionView<'_>,
    unit: collet_core::Unit,
    project: &Project,
    document: &Part,
    lines: &[&Line<'_>],
    component: &[collet_core::ComponentId],
    out: &mut Vec<(ModelKey, NewDimension)>,
) {
    let values = parameter_values(project, Some(document));
    let length = |text: &str| {
        let value = Expr::parse(text).ok()?;
        let value = value.eval_in(&values, Dim::LENGTH, Some(project.units.length), None);
        value.ok().map(|q| q.value)
    };
    // Offers it if it reads `value` in this view.
    let offer = |kind: &str,
                 of: &[&Line<'_>],
                 value: f64,
                 key: String,
                 out: &mut Vec<(ModelKey, NewDimension)>| {
        let anchors: Vec<ViewAnchor> = of.iter().map(|l| l.target.anchor.clone()).collect();
        let read = measure(kind, &anchors, &DimensionText::default(), view, unit);
        let fits = read.is_ok_and(|(read, ..)| (read - value).abs() < 1e-6);
        if fits {
            out.push(((component.to_vec(), key), dimension(kind, anchors)));
        }
        fits
    };
    // A sketch used twice is dimensioned once.
    let mut done = BTreeSet::new();
    // One diameter for each revolved cylinder.
    let mut turned = BTreeSet::new();
    for feature in &document.features {
        let kind = feature.feature_type.as_str();
        if ![EXTRUDE, REVOLVE, SWEEP].contains(&kind) {
            continue;
        }
        let definition = &feature.definition;
        if kind == EXTRUDE
            && let Some(depth) = definition
                .get("depth")
                .and_then(Value::as_str)
                .and_then(length)
        {
            // An edge between two walls runs the way of the extrude.
            let _ = lines
                .iter()
                .filter(|l| !l.outline && walls(&l.faces, &feature.id).len() == 2)
                .any(|l| offer("length", &[l], depth, format!("depth {}", feature.id), out));
        }
        if kind == REVOLVE {
            for l in lines
                .iter()
                .filter(|l| l.outline && walls(&l.faces, &feature.id).len() == 1)
            {
                let anchors = vec![l.target.anchor.clone()];
                let read = measure("diameter", &anchors, &DimensionText::default(), view, unit);
                if read.is_ok() && turned.insert(l.faces[0].to_string()) {
                    let key = (component.to_vec(), format!("round {}", l.faces[0]));
                    out.push((key, dimension("diameter", anchors)));
                }
            }
        }
        // The lines a sketch entity made: where its wall meets a cap, or, turned about an
        // axis, its outline; for a distance between two, any edge of its wall.
        let along = |entity: &EntityId, one: bool| {
            lines
                .iter()
                .copied()
                .filter(|l| {
                    let on = walls(&l.faces, &feature.id);
                    match (kind, one) {
                        (REVOLVE, true) => l.outline && on == [entity],
                        (REVOLVE, false) => on.contains(&entity),
                        _ => on == [entity],
                    }
                })
                .collect::<Vec<_>>()
        };
        if let Some((sketch, dimensions)) = distances(document, definition, "profile") {
            for d in &dimensions {
                let key = (sketch.clone(), d.id.clone());
                let Some(value) = d.value.as_deref().and_then(length) else {
                    continue;
                };
                if done.contains(&key) {
                    continue;
                }
                let name = format!("sketch {sketch} {}", d.id);
                let between = |a: &EntityId, b: &EntityId, out: &mut Vec<_>| {
                    let (a, b) = (along(a, false), along(b, false));
                    a.iter().any(|a| {
                        b.iter()
                            .any(|b| offer("distance", &[a, b], value, name.clone(), out))
                    })
                };
                let found = match d.of.as_slice() {
                    // A line whose corners were rounded or cut shows its whole length only
                    // between the walls of the two lines it met.
                    [Ref::Entity(one)] => {
                        along(one, true)
                            .iter()
                            .any(|l| offer("length", &[l], value, name.clone(), out))
                            || neighbours(document, sketch, one)
                                .is_some_and(|(a, b)| between(&a, &b, out))
                    }
                    [Ref::Entity(a), Ref::Entity(b)] => between(a, b, out),
                    _ => false,
                };
                if found {
                    done.insert(key);
                }
            }
        }
        // A sweep's path: an edge that runs the whole of a straight one reads its length.
        if kind == SWEEP
            && let Some((sketch, dimensions)) = distances(document, definition, "path")
        {
            for d in &dimensions {
                let key = (sketch.clone(), d.id.clone());
                let Some(value) = d.value.as_deref().and_then(length) else {
                    continue;
                };
                if matches!(d.of.as_slice(), [Ref::Entity(_)])
                    && !done.contains(&key)
                    && lines
                        .iter()
                        .filter(|l| walls(&l.faces, &feature.id).len() == 2)
                        .any(|l| {
                            offer(
                                "length",
                                &[l],
                                value,
                                format!("path {sketch} {}", d.id),
                                out,
                            )
                        })
                {
                    done.insert(key);
                }
            }
        }
    }
}
