//! Threads for drawings. A modelled helix takes the hidden-line algorithm a minute a view and
//! is not what a drawing shows, so a view builds its part with the threads left out
//! ([`without_modelled_threads`]) and gets what to draw from [`threads`].

use std::sync::Arc;

use collet_core::{Dim, DocId, Expr, FeatureId};
use collet_doc::{
    AnyName, Document, Feature, Project, Selection, Source, TopoName, parameter_values,
};
use collet_features::{THREAD_DEPTH as DEPTH, TappedHole, coarse_pitch, tapped_holes};
use collet_kernel_api::geom::{P3, V3, add, dot, scale, sub, unit};
use collet_kernel_api::{Curve, FaceId, Surface, Topology};
use collet_naming::{Presence, resolve_face};
use collet_rebuild::{PartState, Status};
use serde_json::Value;

/// Radii closer than this are the same, millimetres.
const SAME: f64 = 1e-6;

const THREAD: &str = "builtin/thread";
const HOLE: &str = "builtin/hole";
const MIRROR: &str = "builtin/mirror";

/// A thread of a built part.
#[derive(Debug, Clone, PartialEq)]
pub struct CosmeticThread {
    /// Which of [`PartState::bodies`].
    pub body: usize,
    /// The threaded face.
    pub face: FaceId,
    /// Where it starts, on the axis.
    pub start: P3,
    /// Where it ends, on the axis.
    pub end: P3,
    /// The radius of the face.
    pub radius: f64,
    /// The radius of the thread's other diameter.
    pub other: f64,
    /// True in a hole.
    pub inside: bool,
    /// True if the face goes on past the end of the thread.
    pub stops: bool,
}

/// `project` with no thread cut into any solid: thread features suppressed and tapped holes
/// left at their tap size.
pub fn without_modelled_threads(mut project: Project) -> Project {
    for document in &mut project.documents {
        let Document::Part(part) = document else {
            continue;
        };
        for feature in &mut Arc::make_mut(part).features {
            match feature.feature_type.as_str() {
                THREAD => Arc::make_mut(feature).suppressed = true,
                HOLE => {
                    let feature = Arc::make_mut(feature);
                    let definition = &mut feature.definition;
                    if definition.contains_key("thread") {
                        definition.insert("thread".to_owned(), Value::from("no"));
                    }
                    if let Some(Value::Object(overrides)) = definition.get_mut("overrides") {
                        for one in overrides.values_mut() {
                            if let Value::Object(one) = one
                                && one.contains_key("thread")
                            {
                                one.insert("thread".to_owned(), Value::from("no"));
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
    project
}

/// The threads of the features of `part` of `project` (the effective one, as written), found
/// on `state`, which was built from [`without_modelled_threads`] of it. `outward` says of a
/// cylindrical face of a body whether its material is inside the cylinder (a shaft).
pub fn threads(
    project: &Project,
    part: &DocId,
    state: &PartState,
    outward: &mut dyn FnMut(usize, FaceId) -> Option<bool>,
) -> Vec<CosmeticThread> {
    let Some(document) = project.part(part) else {
        return Vec::new();
    };
    let values = parameter_values(project, Some(document));
    let length = |text: &str| -> Option<f64> {
        let expr = Expr::parse(text).ok()?;
        let q = expr.eval_in(&values, Dim::LENGTH, Some(project.units.length), None);
        q.ok().map(|q| q.value)
    };
    let mut out = Vec::new();
    for feature in &document.features {
        let rolled_back = state
            .feature(&feature.id)
            .is_some_and(|f| matches!(f.status, Status::RolledBack));
        if feature.suppressed || rolled_back {
            continue;
        }
        match feature.feature_type.as_str() {
            THREAD => {
                // Copies made later in the tree carry the thread; earlier ones do not.
                let later: Vec<&FeatureId> = document
                    .features
                    .iter()
                    .skip_while(|f| f.id != feature.id)
                    .skip(1)
                    .map(|f| &f.id)
                    .collect();
                shaft_or_bore(feature, state, &later, &length, outward, &mut out);
            }
            HOLE => {
                // Patterns and mirrors of the hole, which name its copies after themselves.
                let id = format!("\"{}\"", feature.id);
                let repeats: Vec<&FeatureId> = document
                    .features
                    .iter()
                    .filter(|f| serde_json::to_string(&f.definition).is_ok_and(|d| d.contains(&id)))
                    .map(|f| &f.id)
                    .collect();
                let mirrors: Vec<&FeatureId> = document
                    .features
                    .iter()
                    .filter(|f| f.feature_type.as_str() == MIRROR)
                    .map(|f| &f.id)
                    .collect();
                holes(feature, state, &repeats, &mirrors, &length, &mut out);
            }
            _ => {}
        }
    }
    out
}

/// The stretch of a cylindrical face along `axis` from `origin`, from its circles and corners.
fn span(topology: &Topology, face: FaceId, origin: P3, axis: V3) -> Option<(f64, f64)> {
    let mut reach = (f64::INFINITY, f64::NEG_INFINITY);
    let mut take = |p: P3| {
        let h = dot(sub(p, origin), axis);
        reach = (reach.0.min(h), reach.1.max(h));
    };
    for edge in topology.edges_of(face) {
        let Some(edge) = topology.edge(edge) else {
            continue;
        };
        if let Curve::Circle { center, .. } = edge.curve {
            take(center);
        }
        for v in &edge.vertices {
            if let Some(v) = topology.vertices.get(v.0 as usize) {
                take(v.point);
            }
        }
    }
    (reach.1 - reach.0 > SAME).then_some(reach)
}

fn cylinder(topology: &Topology, face: FaceId) -> Option<(P3, V3, f64)> {
    let Surface::Cylinder {
        origin,
        axis,
        radius,
    } = topology.face(face)?.surface
    else {
        return None;
    };
    let mut axis = unit(axis)?;
    // The positive way (by Z, then Y, then X), as the thread feature counts its ends.
    let leading = [2, 1, 0].into_iter().find(|&i| axis[i].abs() > 1e-9);
    if leading.is_some_and(|i| axis[i] < 0.0) {
        axis = scale(axis, -1.0);
    }
    Some((origin, axis, radius))
}

/// `builtin/thread`: faces picked by name (a query is not followed).
fn shaft_or_bore(
    feature: &Feature,
    state: &PartState,
    later: &[&FeatureId],
    length: &dyn Fn(&str) -> Option<f64>,
    outward: &mut dyn FnMut(usize, FaceId) -> Option<bool>,
    out: &mut Vec<CosmeticThread>,
) {
    let text = |key: &str| feature.definition.get(key).and_then(Value::as_str);
    let flip = text("flip") == Some("yes");
    let Some(Value::Array(picks)) = feature.definition.get("face") else {
        return;
    };
    for pick in picks {
        let Ok(Selection::Ref {
            name: AnyName::Face(name),
            ..
        }) = Selection::from_json(pick)
        else {
            continue;
        };
        for (body, built) in state.bodies().iter().enumerate() {
            let mut faces = resolve_face(&built.names, &name, &|_| Presence::Built).entities();
            faces.extend((0..built.topology.faces.len()).filter_map(|i| {
                let face = FaceId(i as u32);
                let own = built.names.face_name(face)?;
                (later.contains(&&own.feature) && copies(own, &name)).then_some(face)
            }));
            faces.sort();
            faces.dedup();
            for face in faces {
                let Some((origin, axis, radius)) = cylinder(&built.topology, face) else {
                    continue;
                };
                let Some((low, high)) = span(&built.topology, face, origin, axis) else {
                    continue;
                };
                let Some(shaft) = outward(body, face) else {
                    continue;
                };
                let pitch = text("pitch")
                    .and_then(length)
                    .filter(|p| *p > 0.0)
                    .or_else(|| coarse_pitch(2.0 * radius, shaft));
                let Some(pitch) = pitch else {
                    continue;
                };
                let long = text("length")
                    .and_then(length)
                    .filter(|l| *l > 0.0 && *l < high - low);
                let (from, to) = match long {
                    Some(long) if flip => (high, high - long),
                    Some(long) => (low, low + long),
                    None => (low, high),
                };
                let at = |h: f64| add(origin, scale(axis, h));
                let depth = DEPTH * pitch;
                out.push(CosmeticThread {
                    body,
                    face,
                    start: at(from),
                    end: at(to),
                    radius,
                    other: if shaft {
                        radius - depth
                    } else {
                        radius + depth
                    },
                    inside: !shaft,
                    stops: long.is_some(),
                });
            }
        }
    }
}

/// True if `name` or anything it was copied from was made by `feature`.
fn from(name: &TopoName, feature: &FeatureId) -> bool {
    name.feature == *feature
        || name.sources.iter().any(|s| match s {
            Source::Face(inner) => from(inner, feature),
            _ => false,
        })
}

/// True if `name` is a copy, or a copy of a copy, of the face `of`.
fn copies(name: &TopoName, of: &TopoName) -> bool {
    name.sources.iter().any(|s| match s {
        Source::Face(inner) => **inner == *of || copies(inner, of),
        _ => false,
    })
}

/// The point a hole's face was made at: its sketch entity is the point's id and a letter.
fn point_of(name: &TopoName) -> Option<String> {
    name.sources.iter().find_map(|s| match s {
        Source::SketchEntity(id) => {
            let mut text = id.to_string();
            text.pop();
            Some(text)
        }
        Source::Face(inner) => point_of(inner),
        _ => None,
    })
}

/// True if the end of the hole's cylinder at `rim` is closed: by the drill's tip or a flat
/// bottom. A countersink at the other end widens instead.
fn closed(
    built: &collet_rebuild::Body,
    face: FaceId,
    ours: &dyn Fn(&TopoName) -> bool,
    rim: f64,
    height: impl Fn(P3) -> f64,
    radius: f64,
) -> bool {
    let topology = &built.topology;
    topology
        .edges_of(face)
        .iter()
        .filter_map(|e| topology.edge(*e))
        .filter(|e| {
            matches!(e.curve, Curve::Circle { center, .. } if (height(center) - rim).abs() < SAME)
        })
        .flat_map(|e| e.faces.iter().copied())
        .filter(|f| *f != face && built.names.face_name(*f).is_some_and(ours))
        .any(|other| {
            let narrows = !topology.edges_of(other).iter().any(|e| {
                matches!(topology.edge(*e).map(|e| e.curve),
                    Some(Curve::Circle { radius: r, .. }) if r > radius + SAME)
            });
            matches!(
                topology.face(other).map(|f| f.surface),
                Some(Surface::Cone { .. } | Surface::Plane { .. })
            ) && narrows
        })
}

/// Where the face of `hole` that `name` is the mirror image of stands along this `axis`:
/// the middle of its stretch, measured from `origin`. `None` if it is not there or lies
/// another way. A mirror makes the hole again under its own id, so the original is the face
/// with the copy's role and sources made by `hole`.
fn mirrored_from(
    state: &PartState,
    name: &TopoName,
    hole: &FeatureId,
    origin: P3,
    axis: V3,
) -> Option<f64> {
    let of = name.sources.iter().find_map(|s| match s {
        Source::Face(inner) => Some(&**inner),
        _ => None,
    })?;
    state.bodies().iter().find_map(|built| {
        let face = (0..built.topology.faces.len())
            .map(|i| FaceId(i as u32))
            .find(|f| {
                built.names.face_name(*f).is_some_and(|n| {
                    n.feature == *hole && n.role == of.role && n.sources == of.sources
                })
            })?;
        let (_, other, _) = cylinder(&built.topology, face)?;
        if dot(other, axis) < 1.0 - 1e-9 {
            return None;
        }
        let (low, high) = span(&built.topology, face, origin, axis)?;
        Some((low + high) / 2.0)
    })
}

/// The tapped holes of a `builtin/hole`: every cylinder it made at a tapped radius.
fn holes(
    feature: &Feature,
    state: &PartState,
    repeats: &[&FeatureId],
    mirrors: &[&FeatureId],
    length: &dyn Fn(&str) -> Option<f64>,
    out: &mut Vec<CosmeticThread>,
) {
    let settings = tapped_holes(&feature.definition);
    let radius_of = |set: &TappedHole| match &set.radius {
        Ok(radius) => Some(*radius),
        Err(text) => length(text).map(|d| d / 2.0),
    };
    // The points' sketch: a thread's depth is measured from its plane.
    let sketch = feature
        .definition
        .get("points")
        .and_then(|p| p.get("sketch"))
        .and_then(Value::as_str)
        .and_then(|id| id.parse().ok())
        .and_then(|id| state.feature(&id))
        .and_then(|f| f.sketch.as_ref());
    let plane = sketch.map(|s| s.plane);
    let points: Vec<String> = sketch
        .iter()
        .flat_map(|s| &s.entities)
        .map(|e| e.id.to_string())
        .collect();
    let ours = |name: &TopoName| {
        from(name, &feature.id)
            || repeats.contains(&&name.feature)
                && point_of(name).is_some_and(|p| points.contains(&p))
    };
    for (body, built) in state.bodies().iter().enumerate() {
        for i in 0..built.topology.faces.len() {
            let face = FaceId(i as u32);
            let Some((origin, axis, radius)) = cylinder(&built.topology, face) else {
                continue;
            };
            let Some(name) = built.names.face_name(face).filter(|n| ours(n)) else {
                continue;
            };
            let set = match point_of(name).and_then(|p| settings.own.get(&p)) {
                Some(own) => own.as_ref(),
                None => settings.most.as_ref(),
            };
            let Some(set) = set.filter(|s| radius_of(s).is_some_and(|r| (r - radius).abs() < SAME))
            else {
                continue;
            };
            let Some((low, high)) = span(&built.topology, face, origin, axis) else {
                continue;
            };
            let Some((major, pitch)) = set
                .nominal
                .or_else(|| coarse_pitch(2.0 * radius, false).map(|p| (radius + DEPTH * p, p)))
            else {
                continue;
            };
            let at = |h: f64| add(origin, scale(axis, h));
            let height = |p: P3| dot(sub(p, origin), axis);
            let ends = [low, high].map(|h| closed(built, face, &ours, h, height, radius));
            // A mirror across a plane square to the axis turns the hole end for end: what
            // the points say of an end is then said of its image.
            let image = Some(name)
                .filter(|n| mirrors.contains(&&n.feature))
                .and_then(|n| mirrored_from(state, n, &feature.id, origin, axis))
                .map(|was| was + (low + high) / 2.0)
                .filter(|sum| (sum / 2.0 - (low + high) / 2.0).abs() > SAME);
            let was = |h: f64| image.map_or(h, |sum| sum - h);
            // The thread starts at the open end; of two, at the one nearer the points.
            let off =
                |h: f64| plane.map_or(0.0, |p| dot(sub(at(was(h)), p.origin), p.normal).abs());
            let from_high = match ends {
                [true, false] => true,
                [false, true] => false,
                _ => off(high) < off(low),
            };
            let (start, inward) = if from_high { (high, -1.0) } else { (low, 1.0) };
            let whole = high - low;
            // In a blind hole the last turn stops short of the bottom.
            let most = if set.blind { whole - pitch } else { whole };
            let long = match set.depth.as_deref().and_then(length) {
                Some(depth) => {
                    // The depth counts from the points, which a countersink leaves above the
                    // cylinder's rim. A copy elsewhere counts from its own rim.
                    let above = plane
                        .filter(|p| dot(axis, p.normal).abs() > 1.0 - 1e-9)
                        .map(|p| height(p.origin))
                        .map(|h| (was(start) - h) * if image.is_some() { -inward } else { inward })
                        .filter(|d| (0.0..=2.0 * major).contains(d))
                        .unwrap_or(0.0);
                    (depth - above).min(most)
                }
                None => most,
            };
            if long <= 0.0 {
                continue;
            }
            out.push(CosmeticThread {
                body,
                face,
                start: at(start),
                end: at(start + inward * long),
                radius,
                other: major,
                inside: true,
                stops: long < whole - SAME,
            });
        }
    }
}
