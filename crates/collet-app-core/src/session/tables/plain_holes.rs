//! Round holes that no hole feature made: cuts, imported bodies, patterns of either. Read from
//! the faces, so a hole table lists them as SolidWorks does.

use std::f64::consts::TAU;

use collet_features::HoleFacts;
use collet_kernel_api::geom::{V3, dot, norm, scale, sub, unit};
use collet_kernel_api::{Convexity, Curve, FaceId, LineSource, Surface};

use super::Hole;
use crate::drawing::{ModelBody, SIDE_MESH, outward};
use crate::modeling::Modeler;
use crate::session::dimensions::{DimensionView, holes_in, origin};

/// Lengths that are the same, millimetres.
const SAME: f64 = 1e-6;

/// One end of a cylinder: the arcs there, and whether a floor closes it.
struct End {
    along: f64,
    arcs: f64,
    closed: bool,
}

/// The inside faces of one radius round one axis.
struct Bore {
    /// The point of the axis nearest the body's origin, and its direction there.
    foot: V3,
    axis: V3,
    radius: f64,
    faces: Vec<FaceId>,
    ends: Vec<End>,
}

impl Bore {
    /// True if it goes all the way round somewhere: not a slot's end or a rounded corner.
    fn is_round(&self) -> bool {
        self.ends.iter().any(|e| e.arcs >= TAU * self.radius - 1e-4)
    }

    fn span(&self) -> (f64, f64) {
        self.ends
            .iter()
            .fold((f64::MAX, f64::MIN), |(low, high), e| {
                (low.min(e.along), high.max(e.along))
            })
    }

    fn length(&self) -> f64 {
        let (low, high) = self.span();
        (high - low).max(0.0)
    }

    fn same_axis(&self, other: &Bore) -> bool {
        norm(sub(self.foot, other.foot)) < SAME && dot(self.axis, other.axis).abs() > 1.0 - 1e-9
    }

    fn abuts(&self, other: &Bore) -> bool {
        // The two axes may point opposite ways.
        let turn = dot(self.axis, other.axis).signum();
        self.ends.iter().any(|a| {
            other
                .ends
                .iter()
                .any(|b| (a.along - turn * b.along).abs() < SAME)
        })
    }
}

/// The inside cylinders of `body` the view looks along.
fn bores(
    body: &ModelBody,
    toward: V3,
    modeler: &mut Modeler,
    is_hole_face: &dyn Fn(FaceId) -> bool,
) -> Vec<Bore> {
    let topology = &body.body.topology;
    let mut out: Vec<Bore> = Vec::new();
    let mut mesh = None;
    for id in body.body.names.face_ids() {
        let Some(face) = topology.face(id) else {
            continue;
        };
        let Surface::Cylinder {
            origin,
            axis,
            radius,
        } = face.surface
        else {
            continue;
        };
        let Some(axis) = unit(axis) else { continue };
        let placed = body.placement.map_or(axis, |m| m.direction(axis));
        if dot(placed, toward).abs() < 1.0 - 1e-9 || is_hole_face(id) {
            continue;
        }
        if mesh.is_none() {
            mesh = Some(
                modeler
                    .kernel_mut()
                    .tessellate(body.body.kernel, &SIDE_MESH)
                    .ok(),
            );
        }
        let inside = mesh
            .as_ref()
            .and_then(Option::as_ref)
            .and_then(|m| outward(m, id, face.surface));
        if inside != Some(false) {
            continue;
        }
        let foot = sub(origin, scale(axis, dot(origin, axis)));
        let at = out.iter().position(|b| {
            norm(sub(b.foot, foot)) < SAME
                && dot(b.axis, axis).abs() > 1.0 - 1e-9
                && (b.radius - radius).abs() < SAME
        });
        let at = at.unwrap_or_else(|| {
            out.push(Bore {
                foot,
                axis,
                radius,
                faces: Vec::new(),
                ends: Vec::new(),
            });
            out.len() - 1
        });
        let bore = &mut out[at];
        bore.faces.push(id);
        for edge in face
            .loops
            .iter()
            .flatten()
            .filter_map(|&e| topology.edge(e))
        {
            let Curve::Circle {
                center, radius: r, ..
            } = edge.curve
            else {
                continue;
            };
            if (r - radius).abs() > SAME {
                continue;
            }
            let along = dot(center, bore.axis);
            let closed = edge.convexity == Some(Convexity::Concave);
            match bore
                .ends
                .iter_mut()
                .find(|e| (e.along - along).abs() < SAME)
            {
                Some(end) => {
                    end.arcs += edge.length;
                    end.closed |= closed;
                }
                None => bore.ends.push(End {
                    along,
                    arcs: edge.length,
                    closed,
                }),
            }
        }
    }
    out.retain(Bore::is_round);
    out
}

/// The plain round holes of `view` whose axes it looks along and whose edges it shows.
pub(super) fn of(view: &DimensionView<'_>, modeler: &mut Modeler) -> Vec<Hole> {
    let toward = view.projected.view.toward;
    let mut out = Vec::new();
    for (index, body) in view.projected.model.bodies.iter().enumerate() {
        let Some(lines) = view.projected.lines(index) else {
            continue;
        };
        let part = view
            .parts
            .parts
            .iter()
            .find(|(component, _, _)| *component == body.component);
        let is_hole_face = |id: FaceId| {
            part.is_some_and(|(_, project, part)| {
                let is_hole = holes_in(project, part);
                let name = body.body.names.face_name(id);
                name.is_some_and(|n| origin(n, &is_hole).is_some())
            })
        };
        let bores = bores(body, toward, modeler, &is_hole_face);
        let shown: Vec<FaceId> = view
            .projected
            .projection
            .curves
            .iter()
            .filter(|c| c.part == index && c.visible)
            .filter_map(|c| match c.source {
                LineSource::Edge(e) => body.body.topology.edge(e),
                LineSource::Outline(_) => None,
            })
            .flat_map(|e| e.faces.iter().copied())
            .collect();
        for (n, bore) in bores.iter().enumerate() {
            let coaxial = || {
                let others = bores.iter().enumerate().filter(move |(m, _)| *m != n);
                others.map(|(_, b)| b).filter(|b| b.same_axis(bore))
            };
            // A wider step on the same axis is the counterbore of the narrowest.
            if coaxial().any(|b| b.radius < bore.radius && b.abuts(bore)) {
                continue;
            }
            let wider = coaxial()
                .filter(|b| b.radius > bore.radius && b.abuts(bore))
                .min_by(|a, b| a.radius.total_cmp(&b.radius));
            let mut faces = bore.faces.iter().chain(wider.iter().flat_map(|w| &w.faces));
            if !faces.any(|f| shown.contains(f)) {
                continue;
            }
            let depth = bore.ends.iter().any(|e| e.closed).then(|| bore.length());
            out.push(Hole {
                at: lines.at(bore.foot),
                facts: HoleFacts {
                    diameter: 2.0 * bore.radius,
                    depth,
                    end: None,
                    bore: wider.map(|w| (2.0 * w.radius, w.length())),
                    sink: None,
                    far_sink: None,
                    thread: None,
                    pem: None,
                },
            });
        }
    }
    out
}
