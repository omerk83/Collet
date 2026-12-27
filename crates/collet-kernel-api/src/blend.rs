//! Blends built as a solid of their own, for cases a kernel's blend operation refuses.
//!
//! The cross-section between the two faces and the rolling ball (or the chamfer line) is
//! swept along the edge (a prism for a straight edge, a revolution for a circular one) and
//! then cut from the body (outside corner) or joined to it (inside corner). The blend keeps
//! its size where a face beside the edge is too narrow for it: the surface runs on past the
//! face and is trimmed by whatever lies there.
//!
//! Only cases whose answer is exact are taken: two planes meeting in a straight edge, or a
//! plane and a cylinder meeting in a circle, with ends square to the edge. Everything else is
//! refused. Only [`KernelAdapter`] is used, so this works on every kernel.

mod bent;
mod chain;
mod faces;

pub use chain::blend_edges;
pub use faces::blend_faces;

use crate::geom::{Axis, P2, P3, Plane, V3, cross, dot, sub, unit};
use crate::{
    BodyId, BoolOp, Change, Convexity, Curve, Curve2, EdgeId, EntityTag, Extent, Face, FaceHistory,
    FaceId, KResult, KernelAdapter, KernelError, Loop, Op, OpOutput, Origin, Profile, ResultBody,
    Segment, Surface, Topology,
};

/// What is swept along the edge.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Section {
    /// A rolling ball of this radius.
    Fillet(f64),
    /// A flat from this distance along the first face of the edge to that along the second.
    Chamfer(f64, f64),
}

/// Lengths below this are zero (mm), and directions this close are the same.
const EPS: f64 = 1e-7;

/// The tag of the profile segment that makes the blend surface.
const BLEND: EntityTag = EntityTag(1);

fn refuse<T>(why: &str) -> KResult<T> {
    Err(KernelError::Failed {
        op: Op::Fillet,
        message: why.to_owned(),
    })
}

fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn scale(a: V3, s: f64) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}

fn norm(a: V3) -> f64 {
    dot(a, a).sqrt()
}

fn parallel(a: V3, b: V3) -> bool {
    norm(cross(a, b)) < 1e-6
}

/// The edge as seen from its midpoint.
struct Corner {
    /// The midpoint of the edge.
    at: P3,
    /// Along the edge.
    along: V3,
    /// Into each face, square to the edge, in the order of `Edge::faces`.
    into: [V3; 2],
    faces: [FaceId; 2],
    convex: bool,
    /// The axis and radius of a circular edge.
    circle: Option<(Axis, f64)>,
    /// The circle one side follows, for a straight edge along a cylinder.
    bend: Option<bent::Bend>,
}

fn plane_normal(face: &Face) -> Option<V3> {
    match face.surface {
        Surface::Plane { normal, .. } => Some(normal),
        _ => None,
    }
}

fn corner(topology: &Topology, edge: EdgeId) -> KResult<Corner> {
    let Some(e) = topology.edge(edge) else {
        return Err(KernelError::StaleHandle);
    };
    let [a, b] = e.faces[..] else {
        return refuse("the edge is not between two faces");
    };
    let convex = match e.convexity {
        Some(Convexity::Convex) => true,
        Some(Convexity::Concave) => false,
        _ => return refuse("the two faces meet smoothly, so there is no corner to blend"),
    };
    let sign = if convex { -1.0 } else { 1.0 };
    let faces = [a, b];
    let pair = [&topology.faces[a.0 as usize], &topology.faces[b.0 as usize]];
    let at = e.midpoint;
    match e.curve {
        Curve::Line { dir } => {
            let (n0, n1) = match (plane_normal(pair[0]), plane_normal(pair[1])) {
                (Some(n0), Some(n1)) => (n0, n1),
                (Some(n), None) | (None, Some(n)) => {
                    let side = usize::from(plane_normal(pair[0]).is_some());
                    let (into, bend) = bent::bent_corner(topology, pair, at, dir, n, convex, side)?;
                    return Ok(Corner {
                        at,
                        along: dir,
                        into,
                        faces,
                        convex,
                        circle: None,
                        bend: Some(bend),
                    });
                }
                (None, None) => {
                    return refuse("a straight edge needs a flat face on one side");
                }
            };
            // Into one face goes away from the other's outward side at an outside corner,
            // and towards it at an inside corner.
            let into = |own: V3, other: V3| {
                let t = unit(cross(own, dir)).unwrap_or(own);
                if dot(t, other) * sign < 0.0 {
                    scale(t, -1.0)
                } else {
                    t
                }
            };
            Ok(Corner {
                at,
                along: dir,
                into: [into(n0, n1), into(n1, n0)],
                faces,
                convex,
                circle: None,
                bend: None,
            })
        }
        Curve::Circle {
            center,
            axis,
            radius,
        } => {
            let flat = |f: &Face| plane_normal(f).is_some_and(|n| parallel(n, axis));
            let round = |f: &Face| {
                matches!(f.surface, Surface::Cylinder { origin, axis: a, radius: r }
                    if parallel(a, axis) && (r - radius).abs() < EPS
                        && norm(cross(sub(origin, center), axis)) < EPS)
            };
            let plane = if flat(pair[0]) && round(pair[1]) {
                0
            } else if flat(pair[1]) && round(pair[0]) {
                1
            } else {
                return refuse("a round edge must join a flat face to a cylinder on its axis");
            };
            let from_axis = |p: P3| {
                let d = sub(p, center);
                sub(d, scale(axis, dot(d, axis)))
            };
            let Some(out) = unit(from_axis(at)) else {
                return refuse("the round edge has no radius");
            };
            // The flat face lies inside or outside the circle; a point on it says which.
            let inside = norm(from_axis(pair[plane].point)) < radius;
            let radial = scale(out, if inside { -1.0 } else { 1.0 });
            let Some(n) = plane_normal(pair[plane]) else {
                return refuse("the face is not flat");
            };
            let axial = scale(n, sign);
            let mut into = [radial, axial];
            if plane == 1 {
                into.swap(0, 1);
            }
            Ok(Corner {
                at,
                along: unit(cross(axis, out)).unwrap_or(axis),
                into,
                faces,
                convex,
                circle: Some((
                    Axis {
                        origin: center,
                        dir: axis,
                    },
                    radius,
                )),
                bend: None,
            })
        }
        Curve::Other => refuse("the edge is neither straight nor round"),
    }
}

/// How far face `side` of the corner reaches from the edge, and the face found there.
fn reach(topology: &Topology, c: &Corner, side: usize) -> (f64, Vec<FaceId>) {
    let t = c.into[side];
    let face = &topology.faces[c.faces[side].0 as usize];
    let edges = face.loops.iter().flatten();
    let mut far = 0.0_f64;
    for id in edges.clone() {
        for v in &topology.edges[id.0 as usize].vertices {
            far = far.max(dot(sub(topology.vertices[v.0 as usize].point, c.at), t));
        }
    }
    let across = edges
        .filter(|id| {
            let vertices = &topology.edges[id.0 as usize].vertices;
            !vertices.is_empty()
                && vertices.iter().all(|v| {
                    (dot(sub(topology.vertices[v.0 as usize].point, c.at), t) - far).abs() < EPS
                })
        })
        .flat_map(|id| topology.edges[id.0 as usize].faces.iter().copied())
        .filter(|f| *f != c.faces[side])
        .collect();
    (far, across)
}

/// Both ends of the edge must be flat and square to it, so that the swept solid ends flush.
fn check_ends(topology: &Topology, edge: EdgeId, c: &Corner) -> KResult<()> {
    for v in &topology.edges[edge.0 as usize].vertices {
        let vertex = &topology.vertices[v.0 as usize];
        for id in &vertex.edges {
            for f in &topology.edges[id.0 as usize].faces {
                if c.faces.contains(f) {
                    continue;
                }
                let normal = plane_normal(&topology.faces[f.0 as usize]);
                let square = match (&c.circle, normal) {
                    (None, Some(n)) => parallel(n, c.along),
                    // A flat end of a partial ring holds the axis.
                    (Some((axis, _)), Some(n)) => {
                        dot(n, axis.dir).abs() < EPS
                            && dot(sub(vertex.point, axis.origin), n).abs() < EPS
                    }
                    (_, None) => false,
                };
                if !square {
                    return refuse("the faces at the ends of the edge are not square to it");
                }
            }
        }
    }
    Ok(())
}

/// The flat faces at the ends of the edge that the blend runs into: a point on each and its
/// outward normal. `None` if a face there is not flat.
fn end_planes(topology: &Topology, edge: EdgeId, c: &Corner) -> Option<Vec<(P3, V3)>> {
    let beside: Vec<V3> = c
        .faces
        .iter()
        .filter_map(|f| plane_normal(&topology.faces[f.0 as usize]))
        .collect();
    let mut planes: Vec<(P3, V3)> = Vec::new();
    for v in &topology.edges[edge.0 as usize].vertices {
        let at = topology.vertices[v.0 as usize].point;
        for id in &topology.vertices[v.0 as usize].edges {
            for f in &topology.edges[id.0 as usize].faces {
                if c.faces.contains(f) {
                    continue;
                }
                let normal = plane_normal(&topology.faces[f.0 as usize])?;
                // A face level with one beside the edge does not end the blend.
                let level = beside.iter().any(|n| parallel(*n, normal));
                let known = planes
                    .iter()
                    .any(|(o, n)| parallel(*n, normal) && dot(sub(at, *o), normal).abs() < EPS);
                if !level && !known {
                    planes.push((at, normal));
                }
            }
        }
    }
    Some(planes)
}

/// `swept` without what lies on the outer side of a plane, keeping track of which face is
/// which.
fn trim(
    kernel: &mut dyn KernelAdapter,
    swept: ResultBody,
    origin: P3,
    normal: V3,
    size: f64,
) -> KResult<ResultBody> {
    let across = if normal[0].abs() < 0.9 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let x = unit(cross(normal, across)).unwrap_or([0.0, 0.0, 1.0]);
    let square = Loop::polygon(
        &[[-size, -size], [size, -size], [size, size], [-size, size]],
        0,
    );
    let plane = Plane { origin, x, normal };
    let beyond = kernel.extrude(&Profile::of(square), &plane, &Extent::blind(size));
    let cut = beyond.and_then(|beyond| {
        let id = beyond.bodies[0].id;
        let cut = kernel.boolean(BoolOp::Subtract, swept.id, &[id]);
        kernel.release(id);
        cut
    });
    kernel.release(swept.id);
    let cut = cut?;
    let [body] = <[ResultBody; 1]>::try_from(cut.bodies).or_else(|bodies| {
        for b in bodies {
            kernel.release(b.id);
        }
        refuse("the blend solid came apart")
    })?;
    let mut history = body.history.clone();
    for face in &mut history.faces {
        face.origins = face
            .origins
            .iter()
            .filter_map(|o| match o {
                Origin::InputFace { operand: 0, face } => swept.history.faces.get(face.0 as usize),
                _ => None,
            })
            .flat_map(|h| h.origins.iter().copied())
            .collect();
    }
    Ok(ResultBody {
        id: body.id,
        history,
    })
}

/// Whether every edge between a face of the corner and a face at an end of the edge is an
/// outside corner.
fn ends_turn_out(topology: &Topology, edge: EdgeId, c: &Corner) -> bool {
    topology.edges[edge.0 as usize].vertices.iter().all(|v| {
        topology.vertices[v.0 as usize].edges.iter().all(|id| {
            let other = &topology.edges[id.0 as usize];
            *id == edge
                || !other.faces.iter().any(|f| c.faces.contains(f))
                || other.convexity == Some(Convexity::Convex)
        })
    })
}

/// The cross-section: from the corner along the first face, over the blend, back along the
/// second. `limit` cuts it off where an inside corner's face ends.
fn section(c: &Corner, size: Section, limit: [Option<f64>; 2]) -> KResult<(Plane, Profile)> {
    let [t0, t1] = c.into;
    let cos = dot(t0, t1).clamp(-1.0, 1.0);
    let sin = norm(cross(t0, t1));
    if sin < 1e-6 {
        return refuse("the two faces are too nearly in line");
    }
    let Some(plane_normal) = unit(cross(t0, t1)) else {
        return refuse("the two faces are too nearly in line");
    };
    let plane = Plane {
        origin: c.at,
        x: t0,
        normal: plane_normal,
    };
    // In the section plane the first face runs along +x, the second at angle acos(cos) above.
    let first = [1.0, 0.0];
    let second = [cos, sin];
    let along = |d: P2, s: f64| [d[0] * s, d[1] * s];
    let (d0, d1) = match size {
        Section::Fillet(r) => {
            let d = r * (1.0 + cos) / sin;
            (d, d)
        }
        Section::Chamfer(a, b) => (a, b),
    };
    if !(d0 > EPS && d1 > EPS && d0.is_finite() && d1.is_finite()) {
        return refuse("the size must be above zero");
    }
    let start = along(first, d0);
    let end = along(second, d1);
    // Where the face stops short of the blend, the section stops with it: a straight piece
    // square to that face, up to where it meets the blend.
    let cut = |limit: Option<f64>, d: f64| limit.filter(|w| *w < d - EPS);
    let (short0, short1) = (cut(limit[0], d0), cut(limit[1], d1));
    let centre = match size {
        Section::Fillet(r) => Some([d0, r]),
        Section::Chamfer(..) => None,
    };
    // The point of the blend whose distance along `face` is `w`, on the branch near the corner.
    let on_blend = |face: P2, w: f64| -> KResult<P2> {
        let side = [-face[1], face[0]];
        match (size, centre) {
            (Section::Fillet(r), Some(o)) => {
                let base = o[0] * face[0] + o[1] * face[1];
                let lift = o[0] * side[0] + o[1] * side[1];
                let h2 = r * r - (w - base) * (w - base);
                if h2 < 0.0 {
                    return refuse("the face is too narrow for this blend");
                }
                // Towards the face's own line (side offset zero) from the centre.
                let h = lift - lift.signum() * h2.sqrt();
                Ok([face[0] * w + side[0] * h, face[1] * w + side[1] * h])
            }
            _ => {
                let run = end[0] - start[0];
                let rise = end[1] - start[1];
                let at = start[0] * face[0] + start[1] * face[1];
                let rate = run * face[0] + rise * face[1];
                if rate.abs() < EPS {
                    return refuse("the face is too narrow for this chamfer");
                }
                let s = (w - at) / rate;
                Ok([start[0] + run * s, start[1] + rise * s])
            }
        }
    };
    let mut points: Vec<(P2, EntityTag)> = vec![([0.0, 0.0], EntityTag(2))];
    let from = match short0 {
        Some(w) => {
            let p = on_blend(first, w)?;
            points.push((along(first, w), EntityTag(3)));
            p
        }
        None => start,
    };
    points.push((from, BLEND));
    let to = match short1 {
        Some(w) => {
            let p = on_blend(second, w)?;
            points.push((p, EntityTag(4)));
            points.push((along(second, w), EntityTag(5)));
            p
        }
        None => {
            points.push((end, EntityTag(5)));
            end
        }
    };
    let segments = (0..points.len())
        .map(|i| {
            let (a, tag) = points[i];
            let b = points[(i + 1) % points.len()].0;
            let curve = match centre {
                Some(o) if tag == BLEND => Curve2::Arc {
                    from,
                    to,
                    center: o,
                    ccw: (from[0] - o[0]) * (to[1] - o[1]) - (from[1] - o[1]) * (to[0] - o[0])
                        > 0.0,
                },
                _ => Curve2::Line { from: a, to: b },
            };
            Segment { tag, curve }
        })
        .collect();
    Ok((plane, Profile::of(Loop { segments })))
}

/// The section of corner `c` swept `length` each way along a straight edge, or `length`
/// radians each way about the axis of a round one (the full turn from zero).
fn sweep_section(
    kernel: &mut dyn KernelAdapter,
    c: &Corner,
    profile: &Profile,
    plane: Plane,
    length: f64,
) -> KResult<ResultBody> {
    let out = match &c.circle {
        None => kernel.extrude(
            profile,
            &plane,
            &Extent {
                from: -length,
                to: length,
            },
        )?,
        Some((axis, _)) => {
            let full = length >= std::f64::consts::PI - EPS;
            // A revolution starts at its plane, so start half the turn before the midpoint.
            let spin = if full { 0.0 } else { -length };
            let plane = Plane {
                origin: rotate(plane.origin, axis, spin),
                x: rotate_direction(plane.x, axis.dir, spin),
                normal: rotate_direction(plane.normal, axis.dir, spin),
            };
            let turn = if full {
                std::f64::consts::TAU
            } else {
                2.0 * length
            };
            kernel.revolve(profile, &plane, axis, turn)?
        }
    };
    let [body] = <[ResultBody; 1]>::try_from(out.bodies).or_else(|bodies| {
        for b in bodies {
            kernel.release(b.id);
        }
        refuse("the blend solid came apart")
    })?;
    Ok(body)
}

/// The swept section for an edge.
fn tool(
    kernel: &mut dyn KernelAdapter,
    topology: &Topology,
    edge: EdgeId,
    size: Section,
) -> KResult<(Corner, ResultBody)> {
    let c = corner(topology, edge)?;
    // Where the ends are not square, the section is swept on past them. A blend that is cut
    // away runs out into the air, if the body also turns outward there. One that is added is
    // trimmed by the flat faces it runs into.
    let mut trims = Vec::new();
    let run_past = match check_ends(topology, edge, &c) {
        Ok(()) => false,
        Err(_) if c.convex && c.circle.is_none() && ends_turn_out(topology, edge, &c) => true,
        Err(error) if !c.convex => {
            trims = end_planes(topology, edge, &c).ok_or(error)?;
            true
        }
        Err(error) => return Err(error),
    };
    let e = &topology.edges[edge.0 as usize];
    let mut limit = [None, None];
    let wanted = match size {
        Section::Fillet(r) => {
            let cos = dot(c.into[0], c.into[1]);
            let sin = norm(cross(c.into[0], c.into[1]));
            [r * (1.0 + cos) / sin.max(EPS); 2]
        }
        Section::Chamfer(a, b) => [a, b],
    };
    if !c.convex && c.bend.is_none() {
        // Past the end of a face an inside blend would hang in the air. It can stop at the
        // face found there, if that is flat and square to the narrow face.
        for side in 0..2 {
            if c.circle.is_some() {
                if circle_reach(topology, edge, &c, side, &trims) < wanted[side] - EPS {
                    return refuse("a face beside the round edge is too narrow for the blend");
                }
                continue;
            }
            let (far, across) = reach(topology, &c, side);
            if far >= wanted[side] - EPS {
                continue;
            }
            let square = !across.is_empty()
                && across.iter().all(|f| {
                    plane_normal(&topology.faces[f.0 as usize])
                        .is_some_and(|n| parallel(n, c.into[side]))
                });
            if !square {
                return refuse("a face beside the edge ends before the blend does");
            }
            limit[side] = Some(far);
        }
    }
    if let Some((axis, radius)) = &c.circle {
        let from_axis = |p: P3| {
            let d = sub(p, axis.origin);
            sub(d, scale(axis.dir, dot(d, axis.dir)))
        };
        let crosses = c.into.iter().zip(wanted).any(|(t, d)| {
            dot(*t, from_axis(c.at)) < 0.0 && dot(*t, axis.dir).abs() < 0.5 && d >= *radius - EPS
        });
        if crosses {
            return refuse("the blend would cross the axis of the round edge");
        }
    }
    let margin = if run_past {
        8.0 * wanted[0].max(wanted[1])
    } else {
        0.0
    };
    let length = match &c.circle {
        None => e.length / 2.0 + margin,
        Some(_) if e.vertices.is_empty() => std::f64::consts::PI,
        Some((_, radius)) => ((e.length / 2.0 + margin) / radius).min(std::f64::consts::PI),
    };
    // A blend that would be tangent to neither face is not a fillet of this edge any more.
    if c.convex
        && c.circle.is_none()
        && c.bend.is_none()
        && (0..2).all(|side| reach(topology, &c, side).0 < wanted[side] - EPS)
    {
        return refuse("the size is larger than both faces beside the edge");
    }
    let (plane, profile) = match (c.bend, size) {
        (None, _) => section(&c, size, limit)?,
        (Some(bend), Section::Fillet(r)) => {
            let (plane, profile, reached) = bent::bent_section(&c, bend, r)?;
            // Past the end of a face only a cut is right; see the flat case above.
            let short = (0..2).any(|s| reach(topology, &c, s).0 < reached[s] - EPS);
            if !c.convex && short {
                return refuse("a face beside the edge ends before the blend does");
            }
            (plane, profile)
        }
        (Some(_), Section::Chamfer(..)) => {
            return refuse("a chamfer beside a curved face is not built this way");
        }
    };
    let mut body = sweep_section(kernel, &c, &profile, plane, length)?;
    let size = 4.0 * (e.length + margin + c.circle.map_or(0.0, |(_, radius)| radius));
    for (origin, normal) in trims {
        body = trim(kernel, body, origin, normal, size)?;
    }
    Ok((c, body))
}

/// How far a face beside a round edge is sure to reach from it, towards the blend: radially
/// for the flat face, along the axis for the cylinder. Zero where that cannot be told.
fn circle_reach(
    topology: &Topology,
    edge: EdgeId,
    c: &Corner,
    side: usize,
    trims: &[(P3, V3)],
) -> f64 {
    let Some((axis, radius)) = &c.circle else {
        return 0.0;
    };
    let t = c.into[side];
    let flat = dot(t, axis.dir).abs() < 0.5;
    let from_axis = |p: P3| {
        let d = sub(p, axis.origin);
        sub(d, scale(axis.dir, dot(d, axis.dir)))
    };
    let inward = dot(t, from_axis(c.at)) < 0.0;
    let face = &topology.faces[c.faces[side].0 as usize];
    let mut nearest = f64::INFINITY;
    for id in face.loops.iter().flatten() {
        if *id == edge {
            continue;
        }
        let other = &topology.edges[id.0 as usize];
        // A side lying in a face the blend is trimmed by does not limit it.
        let trimmed = !other.vertices.is_empty()
            && trims.iter().any(|(origin, normal)| {
                other.vertices.iter().all(|v| {
                    let p = topology.vertices[v.0 as usize].point;
                    dot(sub(p, *origin), *normal).abs() < EPS
                })
            });
        if trimmed && matches!(other.curve, Curve::Line { .. }) {
            continue;
        }
        // Nor does the rest of the same circle, such as under a part that overhangs.
        if matches!(other.curve, Curve::Circle { center, radius: r, .. }
            if (r - radius).abs() < EPS && norm(sub(center, axis.origin)) < EPS)
        {
            continue;
        }
        let distance = match other.curve {
            // The distance to the nearest point of the circle.
            Curve::Circle {
                center, radius: r, ..
            } if flat => {
                let off = norm(from_axis(center));
                if inward {
                    radius - off - r
                } else {
                    (off - r).abs() - radius
                }
            }
            Curve::Circle { center, .. } => dot(sub(center, c.at), t),
            Curve::Line { dir } if flat => {
                let Some(v) = other.vertices.first() else {
                    return 0.0;
                };
                // The whole line is at least this far from the axis.
                let d = from_axis(topology.vertices[v.0 as usize].point);
                let d = norm(sub(d, scale(dir, dot(d, dir))));
                if inward { radius - d } else { d - radius }
            }
            // A seam, which runs away from the edge.
            Curve::Line { .. } => continue,
            Curve::Other => return 0.0,
        };
        nearest = nearest.min(distance);
    }
    if nearest.is_finite() {
        nearest.max(0.0)
    } else if flat && inward {
        // A disk reaches to its centre.
        *radius
    } else {
        0.0
    }
}

fn rotate_direction(v: V3, axis: V3, angle: f64) -> V3 {
    let (s, c) = angle.sin_cos();
    add(
        add(scale(v, c), scale(cross(axis, v), s)),
        scale(axis, dot(axis, v) * (1.0 - c)),
    )
}

fn rotate(p: P3, axis: &Axis, angle: f64) -> P3 {
    add(
        axis.origin,
        rotate_direction(sub(p, axis.origin), axis.dir, angle),
    )
}

/// The history of the combined body in terms of the body that was blended: faces of `body`
/// stay what they were, the swept blend surface is generated from the edge.
fn rewrite(
    result: &ResultBody,
    swept: &ResultBody,
    origins: &[Origin],
) -> Option<Vec<FaceHistory>> {
    result
        .history
        .faces
        .iter()
        .map(|face| {
            let kept: Vec<Origin> = face
                .origins
                .iter()
                .filter(|o| matches!(o, Origin::InputFace { operand: 0, .. }))
                .copied()
                .collect();
            if !kept.is_empty() {
                let change = match face.change {
                    Change::Merged if kept.len() == 1 => Change::Modified,
                    other => other,
                };
                return Some(FaceHistory {
                    origins: kept,
                    change,
                });
            }
            let from_blend = face.origins.iter().any(|o| {
                matches!(o, Origin::InputFace { operand: 1, face }
                if swept.history.faces.get(face.0 as usize).is_some_and(|h| {
                    h.origins.contains(&Origin::ProfileSegment { tag: BLEND })
                }))
            });
            from_blend.then(|| FaceHistory {
                origins: origins.to_vec(),
                change: Change::Generated,
            })
        })
        .collect()
}

fn vertices_of(topology: &Topology, face: FaceId) -> Vec<P3> {
    topology.faces[face.0 as usize]
        .loops
        .iter()
        .flatten()
        .flat_map(|e| &topology.edges[e.0 as usize].vertices)
        .map(|v| topology.vertices[v.0 as usize].point)
        .collect()
}

fn adjacent(topology: &Topology, a: FaceId, b: FaceId) -> bool {
    topology
        .edges
        .iter()
        .any(|e| e.faces.contains(&a) && e.faces.contains(&b))
}

fn share_a_vertex(topology: &Topology, a: FaceId, b: FaceId) -> bool {
    let of_b = vertices_of(topology, b);
    vertices_of(topology, a).iter().any(|v| of_b.contains(v))
}

/// Cuts or joins the swept solid and checks the result: only the faces in `may_change` may
/// differ and only those in `may_vanish` may disappear, so a solid that reached another part
/// of the body is refused.
#[allow(clippy::too_many_arguments)]
fn combine(
    kernel: &mut dyn KernelAdapter,
    body: BodyId,
    topology: &Topology,
    convex: bool,
    swept: ResultBody,
    blend_from: &[Origin],
    may_change: &[FaceId],
    may_vanish: &[FaceId],
) -> KResult<OpOutput> {
    let op = if convex {
        BoolOp::Subtract
    } else {
        BoolOp::Union
    };
    let combined = kernel.boolean(op, body, &[swept.id]);
    kernel.release(swept.id);
    let mut combined = combined?;
    let checked = (|| {
        let [result] = &combined.bodies[..] else {
            return refuse("the blend would break the body into pieces");
        };
        let Some(faces) = rewrite(result, &swept, blend_from) else {
            return refuse("the blend left a face that cannot be traced");
        };
        for i in 0..topology.faces.len() as u32 {
            let id = FaceId(i);
            let from = Origin::InputFace {
                operand: 0,
                face: id,
            };
            let first = faces.iter().find(|h| h.origins.contains(&from));
            let gone = first.is_none() && !may_vanish.contains(&id);
            let changed = first.is_some_and(|h| h.change != Change::Kept);
            if gone || (changed && !may_change.contains(&id)) {
                return refuse("the blend would cut into another part of the body");
            }
        }
        if !faces.iter().any(|h| h.origins == blend_from) {
            return refuse("the blend surface is not on the result");
        }
        let valid = kernel.check(result.id)?;
        if !valid.valid || !valid.closed {
            return refuse("the blend would give a solid that is not valid");
        }
        Ok(faces)
    })();
    match checked {
        Ok(faces) => {
            combined.bodies[0].history.faces = faces;
            Ok(combined)
        }
        Err(error) => {
            for b in &combined.bodies {
                kernel.release(b.id);
            }
            Err(error)
        }
    }
}

/// Blends one edge of `body`. History as for [`KernelAdapter::fillet`]; `body` is unchanged.
pub fn blend_edge(
    kernel: &mut dyn KernelAdapter,
    body: BodyId,
    edge: EdgeId,
    size: Section,
) -> KResult<OpOutput> {
    let topology = kernel.topology(body)?;
    let (c, swept) = tool(kernel, &topology, edge, size)?;
    // A cut must take one piece of material: a second piece means it has crossed a gap into
    // another part of the body.
    if c.convex {
        let common = kernel.boolean(BoolOp::Intersect, body, &[swept.id]);
        let pieces = common.map(|out| {
            for b in &out.bodies {
                kernel.release(b.id);
            }
            out.bodies.len()
        });
        if pieces != Ok(1) {
            kernel.release(swept.id);
            pieces?;
            return refuse("the blend would cut into another part of the body");
        }
    }
    let near: Vec<FaceId> = (0..topology.faces.len() as u32)
        .map(FaceId)
        .filter(|f| {
            c.faces.iter().any(|own| {
                own == f || share_a_vertex(&topology, *own, *f) || adjacent(&topology, *own, *f)
            })
        })
        .collect();
    combine(
        kernel,
        body,
        &topology,
        c.convex,
        swept,
        &[Origin::InputEdge { operand: 0, edge }],
        &near,
        &c.faces,
    )
}
