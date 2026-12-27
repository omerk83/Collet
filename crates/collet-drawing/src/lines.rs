//! One projected view with its lines named, and finding an anchor in it.

use collet_core::FeatureId;
use collet_doc::TopoName;
use collet_kernel_api::geom::{P2, P3, V3, add, cross, dot, norm, scale, sub, unit};
use collet_kernel_api::{
    Curve, EdgeId, FaceId, FlatCurve, LineSource, Projection, Surface, Topology, Transform, View,
};
use collet_naming::{NameTable, Outcome, Presence, resolve_edge, resolve_face, resolve_vertex};

use crate::anchor::Anchor;
use crate::side::{Match, Side, matches, side_of};

/// Lengths closer than this, millimetres, are the same.
const SAME: f64 = 1e-6;

/// The shape on the sheet of what an anchor stands for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shape {
    /// A point.
    Point(P2),
    /// A straight line, between its furthest ends.
    Line {
        /// One end.
        from: P2,
        /// The other.
        to: P2,
        /// True if it is several pieces with a gap between them.
        broken: bool,
    },
    /// A circle or arc of the model, which may look like an ellipse or a line here.
    Circle {
        /// The centre as drawn.
        center: P2,
        /// The true radius.
        radius: f64,
    },
    /// Some other curve: it can be pointed at, not measured.
    Curve,
}

/// What became of an anchor in a view. Only [`Found::Shown`] may be measured: nothing is ever
/// moved to a line that merely looks close.
#[derive(Debug, Clone, PartialEq)]
pub enum Found {
    /// It is there.
    Shown {
        /// Its shape.
        shape: Shape,
        /// Which of [`Projection::curves`] draw it (none for centres, corners and axes).
        curves: Vec<usize>,
    },
    /// The model still has it but this view shows nothing of it (seen end on).
    NotInView,
    /// The name now stands for several different lines.
    Ambiguous,
    /// A feature it depends on is suppressed or rolled back.
    Suspended,
    /// The model no longer has it.
    Lost,
}

/// The cosine of the furthest a cylinder's axis leans from the view and still reads as
/// round: ten degrees, within which its sections are within 1.6% of circles.
const ALONG_AXIS: f64 = 0.984_807_753;

/// A projection together with one of the bodies it was made from.
#[derive(Clone, Copy)]
pub struct ViewLines<'a> {
    /// The view.
    pub view: View,
    /// Which of the projected bodies this is.
    pub part: usize,
    /// The motion that placed the body in the view, if it was placed.
    pub placement: Option<Transform>,
    /// What the kernel drew.
    pub projection: &'a Projection,
    /// The body.
    pub topology: &'a Topology,
    /// Its names.
    pub names: &'a NameTable,
}

impl ViewLines<'_> {
    /// Where a point of the body (in its own coordinates) is on the sheet.
    pub fn at(&self, p: P3) -> P2 {
        let p = self.placement.map_or(p, |m| m.point(p));
        let up = cross(self.view.toward, self.view.right);
        [dot(p, self.view.right), dot(p, up)]
    }

    /// The view as the body sees it, in its own coordinates.
    pub(crate) fn own_view(&self) -> View {
        let Some(back) = self.placement.map(|m| m.inverse()) else {
            return self.view;
        };
        View {
            toward: back.direction(self.view.toward),
            right: back.direction(self.view.right),
            faceted: self.view.faceted,
        }
    }

    /// A drawn line's middle, in the body's own coordinates.
    fn own(&self, p: P3) -> P3 {
        self.placement.map_or(p, |m| m.inverse().point(p))
    }

    /// The anchor for a drawn line: what a click on it stores. `None` if nothing could find
    /// this line again for certain: no name, a free-form silhouette, or a name shared with a
    /// different line.
    pub fn anchor_of(&self, curve: usize) -> Option<Anchor> {
        let drawn = self.projection.curves.get(curve)?;
        if drawn.part != self.part {
            return None;
        }
        let anchor = match drawn.source {
            LineSource::Edge(e) => Anchor::Edge(self.names.edge_name(e)?.clone()),
            LineSource::Outline(f) => Anchor::Outline {
                face: self.names.face_name(f)?.clone(),
                side: side_of(
                    &self.topology.face(f)?.surface,
                    &self.own_view(),
                    self.own(drawn.middle),
                )?,
            },
        };
        match self.find(&anchor, &|_| Presence::Built) {
            Found::Shown { curves, .. } if curves.contains(&curve) => Some(anchor),
            _ => None,
        }
    }

    /// Finds `anchor` in this view. `presence` says which features are built.
    pub fn find(&self, anchor: &Anchor, presence: &dyn Fn(&FeatureId) -> Presence) -> Found {
        match anchor {
            Anchor::Edge(name) => match Ids::from(resolve_edge(self.names, name, presence)) {
                Ids::Some(edges) => self.edge(&edges),
                Ids::Suspended => Found::Suspended,
                Ids::Lost => Found::Lost,
            },
            Anchor::Centre(name) => match Ids::from(resolve_edge(self.names, name, presence)) {
                Ids::Some(edges) => self.centre(&edges),
                Ids::Suspended => Found::Suspended,
                Ids::Lost => Found::Lost,
            },
            Anchor::Vertex(name) => match Ids::from(resolve_vertex(self.names, name, presence)) {
                Ids::Some(vertices) => one_point(
                    vertices
                        .iter()
                        .filter_map(|v| self.topology.vertices.get(v.0 as usize))
                        // A corner a flat pattern no longer has is nowhere.
                        .filter(|v| v.point[0].is_finite())
                        .map(|v| self.at(v.point)),
                ),
                Ids::Suspended => Found::Suspended,
                Ids::Lost => Found::Lost,
            },
            Anchor::Outline { face, side } => self.faces(face, presence, |faces| {
                let mut curves = Vec::new();
                let mut unclear = false;
                for (i, curve) in self.projection.curves.iter().enumerate() {
                    let LineSource::Outline(f) = curve.source else {
                        continue;
                    };
                    if curve.part != self.part {
                        continue;
                    }
                    let Some(face) = faces.contains(&f).then(|| self.topology.face(f)).flatten()
                    else {
                        continue;
                    };
                    match matches(
                        *side,
                        &face.surface,
                        &self.own_view(),
                        self.own(curve.middle),
                    ) {
                        Match::Same => curves.push(i),
                        Match::Unclear => unclear = true,
                        Match::Other => {}
                    }
                }
                if curves.is_empty() && unclear {
                    return Found::Ambiguous;
                }
                self.outline(&faces, *side, curves)
            }),
            Anchor::Axis(face) => self.faces(face, presence, |faces| self.axis(&faces)),
        }
    }

    fn faces(
        &self,
        name: &TopoName,
        presence: &dyn Fn(&FeatureId) -> Presence,
        then: impl FnOnce(Vec<FaceId>) -> Found,
    ) -> Found {
        match Ids::from(resolve_face(self.names, name, presence)) {
            Ids::Some(faces) => then(faces),
            Ids::Suspended => Found::Suspended,
            Ids::Lost => Found::Lost,
        }
    }

    /// The edges a name stands for, as one line or circle. Several pieces of one straight
    /// line, or of one circle, are one thing; anything else is ambiguous.
    fn edge(&self, edges: &[EdgeId]) -> Found {
        let curves: Vec<usize> =
            self.drawn(|s| matches!(s, LineSource::Edge(e) if edges.contains(&e)));
        let model: Vec<_> = edges
            .iter()
            .filter_map(|e| self.topology.edge(*e))
            .collect();
        let Some(first) = model.first() else {
            return Found::Lost;
        };
        let shape = match first.curve {
            Curve::Line { dir } => {
                let ends = |e: &collet_kernel_api::Edge| -> Vec<P3> {
                    e.vertices
                        .iter()
                        .filter_map(|v| self.topology.vertices.get(v.0 as usize))
                        .map(|v| v.point)
                        .collect()
                };
                let mut points = Vec::new();
                for edge in &model {
                    let Curve::Line { dir: other } = edge.curve else {
                        return Found::Ambiguous;
                    };
                    if !parallel(dir, other) || !on_line(first.midpoint, dir, edge.midpoint) {
                        return Found::Ambiguous;
                    }
                    points.extend(ends(edge).into_iter().map(|p| self.at(p)));
                }
                let spans: Vec<(P2, P2)> = model
                    .iter()
                    .filter_map(|edge| match ends(edge)[..] {
                        [a, b] => Some((self.at(a), self.at(b))),
                        _ => None,
                    })
                    .collect();
                match furthest(&points) {
                    Some((from, to)) => Shape::Line {
                        from,
                        to,
                        broken: gapped(from, to, &spans),
                    },
                    None => return Found::NotInView,
                }
            }
            Curve::Circle {
                center,
                axis,
                radius,
            } => {
                let same = model.iter().all(|edge| {
                    matches!(edge.curve, Curve::Circle { center: c, axis: a, radius: r }
                        if norm(sub(c, center)) < SAME && parallel(a, axis) && (r - radius).abs() < SAME)
                });
                if !same {
                    return Found::Ambiguous;
                }
                Shape::Circle {
                    center: self.at(center),
                    radius,
                }
            }
            Curve::Other if model.len() == 1 => self.round_edge(first).unwrap_or(Shape::Curve),
            Curve::Other => return Found::Ambiguous,
        };
        if curves.is_empty() {
            return Found::NotInView;
        }
        Found::Shown { shape, curves }
    }

    /// An edge on a cylinder, looked at along its axis, reads as a circle of the cylinder's
    /// radius: the fillet between drafted walls meets a flat face in an ellipse, and its
    /// size is still the fillet's.
    fn round_edge(&self, edge: &collet_kernel_api::Edge) -> Option<Shape> {
        let toward = self.own_view().toward;
        edge.faces
            .iter()
            .filter_map(|f| match self.topology.face(*f)?.surface {
                Surface::Cylinder {
                    origin,
                    axis,
                    radius,
                } => Some((origin, unit(axis)?, radius)),
                _ => None,
            })
            .map(|c| (dot(c.1, toward).abs(), c))
            .filter(|(aligned, _)| *aligned >= ALONG_AXIS)
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, (origin, axis, radius))| {
                let t = dot(sub(edge.midpoint, origin), toward) / dot(axis, toward);
                Shape::Circle {
                    center: self.at(add(origin, scale(axis, t))),
                    radius,
                }
            })
    }

    fn centre(&self, edges: &[EdgeId]) -> Found {
        let centres: Vec<P3> = edges
            .iter()
            .filter_map(|e| match self.topology.edge(*e)?.curve {
                Curve::Circle { center, .. } => Some(center),
                _ => None,
            })
            .collect();
        if centres.len() != edges.len() {
            // The edge is no longer round: it has no centre.
            return Found::Lost;
        }
        one_point(centres.into_iter().map(|c| self.at(c)))
    }

    /// The shape of a silhouette, from the surface: the drawn points only say how far along
    /// it reaches.
    fn outline(&self, faces: &[FaceId], side: Side, curves: Vec<usize>) -> Found {
        if curves.is_empty() {
            return Found::NotInView;
        }
        let surface = |f: &FaceId| Some(self.topology.face(*f)?.surface);
        let Some(first) = faces.first().and_then(surface) else {
            return Found::Lost;
        };
        let shape = match (first, side) {
            (Surface::Sphere { center, radius }, Side::Round) => {
                let one = faces.iter().filter_map(surface).all(|s| {
                    matches!(s, Surface::Sphere { center: c, radius: r }
                        if norm(sub(c, center)) < SAME && (r - radius).abs() < SAME)
                });
                if !one {
                    return Found::Ambiguous;
                }
                Shape::Circle {
                    center: self.at(center),
                    radius,
                }
            }
            (
                Surface::Torus {
                    center,
                    major,
                    minor,
                    ..
                },
                Side::Ring(outer),
            ) => {
                if faces.len() != 1 {
                    return Found::Ambiguous;
                }
                Shape::Circle {
                    center: self.at(center),
                    radius: if outer { major + minor } else { major - minor },
                }
            }
            (_, Side::Flank(flank)) => {
                let flank = flank.map(|x| f64::from(x) / 1000.0);
                let Some((point, along)) = self.generator(&first, flank) else {
                    return Found::Ambiguous;
                };
                // Every face of the name must put its silhouette on the same line.
                let same = faces.iter().filter_map(surface).all(|s| {
                    self.generator(&s, flank).is_some_and(|(p, d)| {
                        (d[0] * along[1] - d[1] * along[0]).abs() < 1e-6
                            && off_line(point, along, p) < SAME
                    })
                });
                if !same {
                    return Found::Ambiguous;
                }
                let onto = |p: P2| {
                    let t = (p[0] - point[0]) * along[0] + (p[1] - point[1]) * along[1];
                    [point[0] + along[0] * t, point[1] + along[1] * t]
                };
                let mut spans = Vec::new();
                for i in &curves {
                    match &self.projection.curves[*i].curve {
                        FlatCurve::Line { from, to } => spans.push((onto(*from), onto(*to))),
                        _ => return Found::Ambiguous,
                    }
                }
                let points: Vec<P2> = spans.iter().flat_map(|(a, b)| [*a, *b]).collect();
                let Some((from, to)) = furthest(&points) else {
                    return Found::NotInView;
                };
                Shape::Line {
                    from,
                    to,
                    broken: gapped(from, to, &spans),
                }
            }
            _ => return Found::Lost,
        };
        Found::Shown { shape, curves }
    }

    /// A point and unit direction, on the sheet, of the straight silhouette of a cylinder or
    /// cone on the side `flank` of its axis.
    fn generator(&self, surface: &Surface, flank: V3) -> Option<(P2, P2)> {
        let (origin, axis, radius, half) = match *surface {
            Surface::Cylinder {
                origin,
                axis,
                radius,
            } => (origin, axis, radius, 0.0),
            Surface::Cone {
                apex,
                axis,
                half_angle,
            } => (apex, axis, 0.0, half_angle),
            _ => return None,
        };
        let axis = unit(axis)?;
        let toward = self.own_view().toward;
        let along_view = dot(axis, toward);
        // `u` is square to the axis and the view, `v` square to the axis towards the viewer.
        let v = unit(sub(toward, scale(axis, along_view)))?;
        let u = unit(cross(toward, axis))?;
        let u = if dot(u, flank) < 0.0 {
            scale(u, -1.0)
        } else {
            u
        };
        // Where around the axis the surface normal is square to the view.
        let sine = half.tan() * along_view / dot(v, toward);
        if sine.abs() >= 1.0 {
            return None;
        }
        let out = add(scale(u, (1.0 - sine * sine).sqrt()), scale(v, sine));
        let start = self.at(add(origin, scale(out, radius)));
        let next = self.at(add(
            add(origin, scale(out, radius)),
            add(scale(axis, half.cos()), scale(out, half.sin())),
        ));
        let length = distance(start, next);
        (length > SAME).then(|| {
            let along = [(next[0] - start[0]) / length, (next[1] - start[1]) / length];
            (start, along)
        })
    }

    /// The axis of a cylinder or cone as the view shows it: a line over the face's edges, or
    /// a point when looked at end on.
    pub(crate) fn axis(&self, faces: &[FaceId]) -> Found {
        let mut found: Option<(P3, V3)> = None;
        let mut along = Vec::new();
        let mut square = true;
        for id in faces {
            let Some(face) = self.topology.face(*id) else {
                return Found::Lost;
            };
            let (origin, axis) = match face.surface {
                Surface::Cylinder { origin, axis, .. } => (origin, axis),
                Surface::Cone { apex, axis, .. } => (apex, axis),
                _ => return Found::Lost,
            };
            let (at, dir) = *found.get_or_insert((origin, unit(axis).unwrap_or(axis)));
            if !parallel(dir, axis) || !on_line(at, dir, origin) {
                return Found::Ambiguous;
            }
            for edge in self.topology.edges_of(*id) {
                let Some(edge) = self.topology.edge(edge) else {
                    continue;
                };
                match edge.curve {
                    Curve::Circle {
                        center,
                        axis: normal,
                        ..
                    } if parallel(normal, dir) => along.push(dot(sub(center, at), dir)),
                    Curve::Line { dir: line } if parallel(line, dir) => {
                        along.push(dot(sub(edge.midpoint, at), dir));
                    }
                    _ => {
                        square = false;
                        along.push(dot(sub(edge.midpoint, at), dir));
                    }
                }
            }
        }
        let Some((at, dir)) = found else {
            return Found::Lost;
        };
        let low = along.iter().copied().fold(f64::INFINITY, f64::min);
        let high = along.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        if !low.is_finite() {
            return Found::NotInView;
        }
        let end = |t: f64| self.at([at[0] + dir[0] * t, at[1] + dir[1] * t, at[2] + dir[2] * t]);
        let (from, to) = (end(low), end(high));
        let shape = if parallel(dir, self.own_view().toward) {
            Shape::Point(from)
        } else {
            Shape::Line {
                from,
                to,
                broken: !square,
            }
        };
        Found::Shown {
            shape,
            curves: Vec::new(),
        }
    }

    fn drawn(&self, want: impl Fn(LineSource) -> bool) -> Vec<usize> {
        (0..self.projection.curves.len())
            .filter(|i| {
                let curve = &self.projection.curves[*i];
                curve.part == self.part && want(curve.source)
            })
            .collect()
    }
}

/// The entities of an outcome.
enum Ids<T> {
    Some(Vec<T>),
    Suspended,
    Lost,
}

impl<T: Clone> From<Outcome<T>> for Ids<T> {
    fn from(outcome: Outcome<T>) -> Self {
        match outcome {
            Outcome::Suspended => Ids::Suspended,
            Outcome::Lost => Ids::Lost,
            found => Ids::Some(found.entities()),
        }
    }
}

fn one_point(mut points: impl Iterator<Item = P2>) -> Found {
    let Some(first) = points.next() else {
        return Found::Lost;
    };
    if points.any(|p| distance(p, first) > SAME) {
        return Found::Ambiguous;
    }
    Found::Shown {
        shape: Shape::Point(first),
        curves: Vec::new(),
    }
}

pub(crate) fn distance(a: P2, b: P2) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// The ends of points along one straight line, ordered so that the answer does not depend
/// on the order they came in. `None` if they are all one.
fn furthest(points: &[P2]) -> Option<(P2, P2)> {
    let from = |p: P2| {
        points
            .iter()
            .copied()
            .max_by(|a, b| distance(p, *a).total_cmp(&distance(p, *b)))
    };
    // The point furthest from any point of a segment is one of its ends.
    let a = from(*points.first()?)?;
    let b = from(a)?;
    (distance(a, b) > SAME).then(|| if a < b { (a, b) } else { (b, a) })
}

/// True if the pieces leave part of the line from `from` to `to` uncovered.
fn gapped(from: P2, to: P2, spans: &[(P2, P2)]) -> bool {
    let length = distance(from, to);
    let along = |p: P2| {
        ((p[0] - from[0]) * (to[0] - from[0]) + (p[1] - from[1]) * (to[1] - from[1])) / length
    };
    let mut spans: Vec<(f64, f64)> = spans
        .iter()
        .map(|(a, b)| (along(*a).min(along(*b)), along(*a).max(along(*b))))
        .collect();
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    // A faceted view's pieces meet only to within its mesh.
    let slack = length * 1e-3;
    let mut reached = 0.0_f64;
    for (start, end) in spans {
        if start > reached + slack {
            return true;
        }
        reached = reached.max(end);
    }
    reached < length - slack
}

fn off_line(point: P2, along: P2, p: P2) -> f64 {
    ((p[0] - point[0]) * along[1] - (p[1] - point[1]) * along[0]).abs()
}

fn parallel(a: V3, b: V3) -> bool {
    norm(cross(a, b)) < 1e-6
}

fn on_line(at: P3, dir: V3, p: P3) -> bool {
    norm(cross(sub(p, at), dir)) < SAME
}
