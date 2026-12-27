//! Cutting a model open for a section or a broken-out view (task 21-2).
//!
//! The cut is a feature added after the part's own, in the copy the view is built from and
//! never in the document. So the faces and edges it leaves are named like any others, and a
//! dimension can hold on to them.

use std::sync::Arc;

use std::collections::BTreeMap;

use collet_core::{ComponentId, EntityId, FeatureId, ViewId};
use collet_doc::names::Source;
use collet_doc::{Feature, FeatureType, Object};
use collet_drawing::up;
use collet_kernel_api::geom::{P2, P3, V3, add, cross, dot, norm, scale, sub, unit};
use collet_kernel_api::{
    Axis, BoolOp, Extent, FaceId, LineSource, Plane, Projection, Surface, TessTol, Transform, View,
};
use collet_rebuild::{FeatureError, FeatureKind, ModelingApi, Sketch};
use collet_sketch::{Loop, Path, Region, Segment};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::drawing::{DrawingModel, ModelBody};
use crate::modeling::Modeler;

const TYPE: &str = "drawing/section-cut";

/// A prism to take away from a model: `outline` on a plane, from `from` to `to` along its
/// normal.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Cut {
    origin: P3,
    x: V3,
    normal: V3,
    outline: Vec<P2>,
    from: f64,
    to: f64,
    /// The outline that applies to a component left whole, which an aligned section still
    /// has to divide between its two legs; none if such a component is not cut at all.
    #[serde(skip)]
    whole: Option<Vec<P2>>,
}

/// One cut plane of a section: what it takes away, which way it is looked at, and, for the
/// second leg of an aligned section, the turn that brings it in line with the first.
#[derive(Debug, Clone)]
pub(crate) struct Leg {
    pub(crate) cut: Cut,
    pub(crate) toward: V3,
    pub(crate) turn: Option<Transform>,
}

impl Cut {
    /// The way its cutting line runs, in space.
    pub(crate) fn along(&self) -> V3 {
        self.x
    }

    /// What is taken from a component that is left whole.
    pub(crate) fn for_whole(&self) -> Option<Cut> {
        let outline = self.whole.clone()?;
        Some(Cut {
            outline,
            ..self.clone()
        })
    }

    /// The cut in the frame of a part that stands at `placement`.
    fn within(&self, placement: Option<Transform>) -> Cut {
        let Some(back) = placement.map(|p| p.inverse()) else {
            return self.clone();
        };
        Cut {
            origin: back.point(self.origin),
            x: back.direction(self.x),
            normal: back.direction(self.normal),
            ..self.clone()
        }
    }

    /// The feature that makes it, the `number`th of view `view`.
    pub(crate) fn feature(
        &self,
        view: &ViewId,
        number: usize,
        placement: Option<Transform>,
    ) -> Result<Feature, String> {
        // The same every time, so that the names of what it leaves hold.
        let id = view.to_string().replacen("vw_", "f_", 1);
        let id = match number {
            0 => id,
            n => format!("{id}{n}"),
        };
        let definition = json!(self.within(placement));
        let definition: Object = definition.as_object().cloned().unwrap_or_default();
        let mut feature = Feature::new(FeatureType(TYPE.to_owned()), "Section cut", definition);
        feature.id = id.parse().map_err(|_| format!("`{view}` is no view id"))?;
        Ok(feature)
    }
}

/// The feature type of a cut.
#[derive(Debug)]
pub(crate) struct SectionCut;

impl FeatureKind for SectionCut {
    fn type_name(&self) -> &str {
        TYPE
    }

    fn check(&self, definition: Object) -> Result<Object, String> {
        Ok(definition)
    }

    fn build(&self, feature: &Feature, api: &mut dyn ModelingApi) -> Result<(), FeatureError> {
        let cut: Cut = serde_json::from_value(feature.definition.clone().into())
            .map_err(|e| FeatureError::invalid(e.to_string()))?;
        let sketch = Sketch {
            feature: feature.id.clone(),
            plane: Plane {
                origin: cut.origin,
                x: cut.x,
                normal: cut.normal,
            },
            entities: Vec::new(),
            freedom: Default::default(),
            space: None,
        };
        let mut segments = Vec::new();
        for (i, from) in cut.outline.iter().enumerate() {
            let entity: EntityId = format!("e_cut{i}")
                .parse()
                .map_err(|_| FeatureError::invalid("a cut with too many corners"))?;
            let to = cut.outline[(i + 1) % cut.outline.len()];
            segments.push(Segment {
                entity,
                path: Path::Line { from: *from, to },
            });
        }
        let region = Region {
            outer: Loop { segments },
            holes: Vec::new(),
            depth: 0,
        };
        let extent = Extent {
            from: cut.from,
            to: cut.to,
        };
        let tools = api.extrude(&sketch, &[region], extent)?;
        for target in api.bodies() {
            api.boolean(BoolOp::Subtract, target, &tools)?;
        }
        Ok(())
    }
}

/// Twice the area, positive when the corners go anticlockwise.
fn turn(outline: &[P2]) -> f64 {
    (0..outline.len())
        .map(|i| {
            let (a, b) = (outline[i], outline[(i + 1) % outline.len()]);
            a[0] * b[1] - b[0] * a[1]
        })
        .sum()
}

/// Further than any point of `model` is from the origin.
fn reach(model: &DrawingModel, modeler: &mut Modeler) -> Result<f64, String> {
    let mut far = 0.0f64;
    for body in &model.bodies {
        let (low, high) = modeler
            .kernel_mut()
            .bounds(body.body.kernel)
            .map_err(|e| e.to_string())?;
        for n in 0..8 {
            let corner = std::array::from_fn(|i| if n >> i & 1 == 0 { low[i] } else { high[i] });
            let p = body.placement.map_or(corner, |m| m.point(corner));
            far = far.max(norm(p));
        }
    }
    Ok(2.0 * far + 10.0)
}

/// The furthest the surface of `model` comes along `toward`: from its mesh, since the corners
/// of a box round a part can stand well in front of it.
fn front(model: &DrawingModel, modeler: &mut Modeler, toward: V3) -> Result<f64, String> {
    let mut front = f64::MIN;
    for body in &model.bodies {
        let mesh = modeler
            .kernel_mut()
            .tessellate(body.body.kernel, &HATCH_MESH)
            .map_err(|e| e.to_string())?;
        for p in mesh.positions {
            let p = body.placement.map_or(p, |m| m.point(p));
            front = front.max(dot(p, toward));
        }
    }
    Ok(front)
}

pub(crate) fn world(view: &View, p: P2) -> V3 {
    add(scale(view.right, p[0]), scale(up(view), p[1]))
}

/// Where the second leg of an aligned section is turned: what an auxiliary view folded from
/// an edge on that leg has to turn the edge by. `at` is a point of the edge in the model, and
/// `direction` its direction.
pub(crate) fn turned(parent: &View, line: &[P2], at: P3, direction: V3) -> V3 {
    let [a, b, c] = line else {
        return direction;
    };
    let (first, second) = ([b[0] - a[0], b[1] - a[1]], [c[0] - b[0], c[1] - b[1]]);
    let along = first[0] * second[0] + first[1] * second[1];
    let across = first[0] * second[1] - first[1] * second[0];
    let size = first[0].hypot(first[1]) * second[0].hypot(second[1]);
    if along <= 1e-6 * size {
        return direction;
    }
    let out = sub(at, world(parent, *b));
    let on_second = dot(out, world(parent, first)) > 0.0 && dot(out, world(parent, second)) > 0.0;
    let axis = Axis {
        origin: [0.0; 3],
        dir: parent.toward,
    };
    match Transform::rotation(&axis, -across.atan2(along)) {
        Some(back) if on_second => back.direction(direction),
        _ => direction,
    }
}

/// The cuts of the section whose cutting line is `line` on the view `parent`, looked at
/// from `toward`: one for a full or half section, and two for an aligned one, whose second
/// leg is turned about the corner into line with the first (ASME Y14.3).
pub(crate) fn section(
    model: &DrawingModel,
    modeler: &mut Modeler,
    parent: &View,
    toward: V3,
    line: &[P2],
) -> Result<Vec<Leg>, String> {
    let bad = || "the cutting line is not one this version can follow".to_owned();
    let (a, b) = match line {
        [a, b] | [a, b, _] => (*a, *b),
        _ => return Err(bad()),
    };
    let x = unit(world(parent, [b[0] - a[0], b[1] - a[1]])).ok_or_else(bad)?;
    // The angle the line turns by at its corner, anticlockwise on the parent view.
    let mut turns = None;
    if let [_, _, c] = line {
        let (first, second) = ([b[0] - a[0], b[1] - a[1]], [c[0] - b[0], c[1] - b[1]]);
        let along = first[0] * second[0] + first[1] * second[1];
        let across = first[0] * second[1] - first[1] * second[0];
        let size = first[0].hypot(first[1]) * second[0].hypot(second[1]);
        if along < -1e-6 * size {
            return Err("a cutting line turns by a right angle at most".to_owned());
        }
        turns = Some((across.atan2(along), along <= 1e-6 * size, c));
    }
    let big = reach(model, modeler)?;
    // The line may run far past the model: the prism is measured from its corner.
    let big = big + 2.0 * norm(world(parent, b));
    let side = dot(toward, cross(parent.toward, x)).signum() * big;
    let cut = |x: V3, mut outline: Vec<P2>, whole: Option<Vec<P2>>| {
        if turn(&outline) < 0.0 {
            outline.reverse();
        }
        Cut {
            // The corner of a half or aligned section.
            origin: world(parent, b),
            x,
            normal: parent.toward,
            outline,
            from: -big,
            to: big,
            whole,
        }
    };
    let one = |outline| {
        vec![Leg {
            cut: cut(x, outline, None),
            toward,
            turn: None,
        }]
    };
    match turns {
        None => Ok(one(vec![
            [-big, 0.0],
            [big, 0.0],
            [big, side],
            [-big, side],
        ])),
        // A half section.
        Some((_, true, c)) => {
            // The second leg bounds what goes, so it lies on the side that is seen from.
            if dot(world(parent, [c[0] - b[0], c[1] - b[1]]), toward) <= 0.0 {
                return Err(
                    "the second leg of a half section points the other way from where it is \
                     seen; flip the view or draw the leg to the other side"
                        .to_owned(),
                );
            }
            Ok(one(vec![
                [-big, 0.0],
                [0.0, 0.0],
                [0.0, side],
                [-big, side],
            ]))
        }
        Some((angle, false, c)) => {
            let axis = Axis {
                origin: world(parent, b),
                dir: parent.toward,
            };
            let out = Transform::rotation(&axis, angle).ok_or_else(bad)?;
            let back = out.inverse();
            let second = unit(world(parent, [c[0] - b[0], c[1] - b[1]])).ok_or_else(bad)?;
            // Each leg keeps its own side of the corner, behind its plane: the rest goes.
            // `end` is the side of the corner that goes.
            let keep = |end: f64| {
                let far = end * big;
                vec![
                    [-far, 0.0],
                    [0.0, 0.0],
                    [0.0, -side],
                    [far, -side],
                    [far, side],
                    [-far, side],
                ]
            };
            let half = |end: f64| {
                let far = end * big;
                vec![[0.0, -big], [far, -big], [far, big], [0.0, big]]
            };
            Ok(vec![
                Leg {
                    cut: cut(x, keep(1.0), Some(half(1.0))),
                    toward,
                    turn: None,
                },
                Leg {
                    cut: cut(second, keep(-1.0), Some(half(-1.0))),
                    toward: out.direction(toward),
                    turn: Some(back),
                },
            ])
        }
    }
}

/// `first`, then `then`.
pub(crate) fn placed(then: &Transform, first: Option<Transform>) -> Transform {
    let Some(first) = first else {
        return *then;
    };
    let columns = [0, 1, 2].map(|j| {
        then.direction([
            first.rotation[0][j],
            first.rotation[1][j],
            first.rotation[2][j],
        ])
    });
    Transform {
        rotation: [0, 1, 2].map(|i| [columns[0][i], columns[1][i], columns[2][i]]),
        translation: then.point(first.translation),
    }
}

/// Takes out of an aligned section the lines where its two legs were put together: edges of
/// the faces the cuts left square to the first leg at the corner `corner`, along which it
/// runs in direction `along`.
pub(crate) fn drop_junction(
    projection: &mut Projection,
    model: &DrawingModel,
    made: &[FeatureId],
    corner: P3,
    along: V3,
) {
    let off = |p: P3| dot(sub(p, corner), along).abs();
    projection.curves.retain(|curve| {
        let LineSource::Edge(edge) = curve.source else {
            return true;
        };
        if off(curve.middle) > 1e-5 {
            return true;
        }
        let Some(body) = model.bodies.get(curve.part) else {
            return true;
        };
        let Some(edge) = body.body.topology.edge(edge) else {
            return true;
        };
        !edge.faces.iter().any(|&face| {
            let ours = body
                .body
                .names
                .face_name(face)
                .is_some_and(|n| made.contains(&n.feature));
            let Some(Surface::Plane { origin, normal }) =
                body.body.topology.face(face).map(|f| f.surface)
            else {
                return false;
            };
            let (origin, normal) = body
                .placement
                .map_or((origin, normal), |m| (m.point(origin), m.direction(normal)));
            ours && dot(normal, along).abs() > 1.0 - 1e-9 && off(origin) < 1e-5
        })
    });
}

/// A pocket `depth` deep from the front of the model, seen along `view`.
pub(crate) fn pocket(
    model: &DrawingModel,
    modeler: &mut Modeler,
    view: &View,
    outline: &[P2],
    depth: f64,
) -> Result<Cut, String> {
    let big = reach(model, modeler)?;
    let front = front(model, modeler, view.toward)?;
    if outline.len() < 3 || depth.is_nan() || depth <= 0.0 {
        return Err("a broken-out section needs an outline and a depth".to_owned());
    }
    let mut outline = outline.to_vec();
    if turn(&outline) < 0.0 {
        outline.reverse();
    }
    Ok(Cut {
        origin: [0.0; 3],
        x: view.right,
        normal: view.toward,
        outline,
        whole: None,
        from: front - depth,
        to: front + big,
    })
}

/// How finely the faces to hatch are meshed.
const HATCH_MESH: TessTol = TessTol {
    linear: 0.01,
    angular: 0.1,
};

/// A face a cut left.
#[derive(Debug, Clone)]
pub struct CutFace {
    /// The body of the uncut model it is on.
    pub part: usize,
    /// What the body is made of.
    pub material: Option<String>,
    /// The sides of its outline on the view.
    pub sides: Vec<[[f64; 2]; 2]>,
}

/// The sides, on the view, of each face that the cuts `made` left, with the body it is on.
pub(crate) fn cut_faces(
    model: &Arc<DrawingModel>,
    modeler: &mut Modeler,
    view: &View,
    made: &[FeatureId],
) -> Result<Vec<CutFace>, String> {
    let mut out = Vec::new();
    for body in &model.bodies {
        let cut: Vec<FaceId> = (0..body.body.topology.faces.len())
            .map(|i| FaceId(i as u32))
            .filter(|f| {
                body.body
                    .names
                    .face_name(*f)
                    .is_some_and(|n| made.contains(&n.feature))
            })
            .collect();
        if cut.is_empty() {
            continue;
        }
        let mesh = modeler
            .kernel_mut()
            .tessellate(body.body.kernel, &HATCH_MESH)
            .map_err(|e| e.to_string())?;
        let flat = |p: P3| {
            let p = body.placement.map_or(p, |m| m.point(p));
            [dot(p, view.right), dot(p, up(view))]
        };
        for face in cut {
            // A side of the face is a triangle's side that no other triangle shares.
            let mut sides = std::collections::BTreeMap::new();
            for (triangle, of) in mesh.triangles.iter().zip(&mesh.triangle_face) {
                if *of != face {
                    continue;
                }
                for i in 0..3 {
                    let ends = [triangle[i], triangle[(i + 1) % 3]]
                        .map(|v| flat(mesh.positions[v as usize]));
                    let mut key = ends.map(|p| p.map(|c| (c * 1e5).round() as i64));
                    key.sort_unstable();
                    sides.entry(key).or_insert((0, ends)).0 += 1;
                }
            }
            let sides: Vec<[P2; 2]> = sides
                .into_values()
                .filter(|(times, _)| *times == 1)
                .map(|(_, ends)| ends)
                .collect();
            if !sides.is_empty() {
                out.push(CutFace {
                    part: body.lining,
                    material: body.material.clone(),
                    sides,
                });
            }
        }
    }
    Ok(out)
}

impl Cut {
    /// True if the plane a section looks at passes through `body`, so that leaving it
    /// whole is what drafting asks.
    pub(crate) fn passes_through(
        &self,
        modeler: &mut Modeler,
        body: &ModelBody,
        toward: V3,
    ) -> Result<bool, String> {
        let mesh = modeler
            .kernel_mut()
            .tessellate(body.body.kernel, &HATCH_MESH)
            .map_err(|e| e.to_string())?;
        let (mut behind, mut front) = (false, false);
        for p in &mesh.positions {
            let p = p.map(f64::from);
            let p = body.placement.map_or(p, |m| m.point(p));
            let at = dot(sub(p, self.origin), toward);
            behind |= at < -1e-3;
            front |= at > 1e-3;
        }
        Ok(behind && front)
    }
}

/// True if a standard fastener lies along the cut: its axis, the Z of its own part, is in
/// the plane. Cut across, it is sectioned like anything else.
pub(crate) fn lies_along(body: &ModelBody, toward: V3) -> bool {
    let axis = [0.0, 0.0, 1.0];
    let axis = body.placement.map_or(axis, |m| m.direction(axis));
    dot(axis, toward).abs() < 0.02
}

/// The ribs the cut runs along, each with the component it is in. A wall of a rib is run
/// along when its two sides of the thickness (named after `in` and `out` of one profile
/// entity) are parallel to the cut and lie on either side of it. Drafting does not line
/// those.
pub(crate) fn lengthwise(
    model: &DrawingModel,
    cut: &Cut,
    toward: V3,
    ribs: &[FeatureId],
) -> Vec<(Vec<ComponentId>, FeatureId)> {
    // Per component, rib and profile entity: whether a side is behind the cut and in front.
    let mut walls: BTreeMap<(&[ComponentId], &FeatureId, &str), (bool, bool)> = BTreeMap::new();
    for body in &model.bodies {
        for (i, face) in body.body.topology.faces.iter().enumerate() {
            let Surface::Plane { origin, normal } = face.surface else {
                continue;
            };
            let Some(name) = body.body.names.face_name(FaceId(i as u32)) else {
                continue;
            };
            let Some(rib) = ribs.iter().find(|r| **r == name.feature) else {
                continue;
            };
            let Some(entity) = name.sources.iter().find_map(|s| match s {
                Source::SketchEntity(e) => e
                    .as_str()
                    .strip_suffix("in")
                    .or_else(|| e.as_str().strip_suffix("out")),
                _ => None,
            }) else {
                continue;
            };
            let (origin, normal) = body
                .placement
                .map_or((origin, normal), |m| (m.point(origin), m.direction(normal)));
            if dot(normal, toward).abs() < 1.0 - 1e-9 {
                continue;
            }
            let at = dot(sub(origin, cut.origin), toward);
            let sides = walls.entry((&body.component, rib, entity)).or_default();
            sides.0 |= at < -1e-6;
            sides.1 |= at > 1e-6;
        }
    }
    let mut out: Vec<_> = walls
        .into_iter()
        .filter(|(_, sides)| sides.0 && sides.1)
        .map(|((component, rib, _), _)| (component.to_vec(), rib.clone()))
        .collect();
    out.dedup();
    out
}

/// Tells each body of a cut model which body of the uncut one it came from, and gives the
/// pieces a cut split off that body's material. The first piece keeps the body's own key; the
/// others are found by the faces they share with it.
pub(crate) fn trace_pieces(cut: &mut DrawingModel, whole: &DrawingModel, made: &[FeatureId]) {
    for piece in &mut cut.bodies {
        let split = made.contains(&piece.body.key.feature);
        let names = |body: &ModelBody| -> Vec<(FeatureId, String)> {
            (0..body.body.topology.faces.len())
                .filter_map(|i| body.body.names.face_name(FaceId(i as u32)))
                .map(|n| {
                    let mut n = n.clone();
                    n.piece = None;
                    (n.feature.clone(), format!("{n:?}"))
                })
                .collect()
        };
        let mine = if split { names(piece) } else { Vec::new() };
        let from = whole
            .bodies
            .iter()
            .filter(|b| b.component == piece.component)
            .find(|b| {
                if split {
                    names(b).iter().any(|n| mine.contains(n))
                } else {
                    b.body.key == piece.body.key
                }
            });
        if let Some(from) = from {
            piece.lining = from.lining;
            piece.material.clone_from(&from.material);
        }
    }
}

/// The stretches of the sides of the faces `lined` that are not on the outline of the faces
/// `cut`: where the lining of a section stops inside a face.
pub(crate) fn seams(lined: &[CutFace], cut: &[CutFace]) -> Vec<[P2; 2]> {
    let outline: Vec<[P2; 2]> = cut.iter().flat_map(|f| f.sides.iter().copied()).collect();
    let mut out = Vec::new();
    for [a, b] in lined.iter().flat_map(|f| f.sides.iter().copied()) {
        let d = [b[0] - a[0], b[1] - a[1]];
        let long = d[0].hypot(d[1]);
        if long < NEAR {
            continue;
        }
        // Where along the side the outline runs with it, in millimetres from `a`.
        let mut covered: Vec<(f64, f64)> = outline
            .iter()
            .filter_map(|side| {
                let across = |p: P2| ((p[0] - a[0]) * d[1] - (p[1] - a[1]) * d[0]).abs() / long;
                let along = |p: P2| ((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / long;
                if across(side[0]) > NEAR || across(side[1]) > NEAR {
                    return None;
                }
                let (from, to) = (along(side[0]), along(side[1]));
                Some((from.min(to), from.max(to)))
            })
            .collect();
        covered.sort_by(|x, y| x.0.total_cmp(&y.0));
        let point = |s: f64| [a[0] + d[0] * s / long, a[1] + d[1] * s / long];
        let mut at = 0.0;
        for (from, to) in covered.into_iter().chain([(long, long)]) {
            if from.min(long) - at > NEAR {
                out.push([point(at), point(from.min(long))]);
            }
            at = f64::max(at, to);
        }
    }
    out
}

/// How close two lines of an outline are to count as one, in millimetres.
const NEAR: f64 = 0.05;
