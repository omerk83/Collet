//! Face fillets: the corner two faces would make, and the blend between them.

use crate::geom::{Axis, P3, cross, dot, sub, unit};
use crate::{
    BodyId, Curve, FaceId, KResult, KernelAdapter, KernelError, OpOutput, Origin, Surface, Topology,
};

use super::{
    Corner, EPS, Section, add, adjacent, combine, norm, parallel, plane_normal, refuse, scale,
    section, share_a_vertex, sweep_section, vertices_of,
};

/// The corner two flat faces would make where their planes cross, and half the length of
/// that line beside them.
fn virtual_corner(topology: &Topology, faces: [FaceId; 2]) -> KResult<(Corner, f64)> {
    let mut planes = Vec::new();
    for f in faces {
        match topology.face(f).map(|f| &f.surface) {
            Some(Surface::Plane { origin, normal }) => planes.push((*origin, *normal)),
            Some(_) => return refuse("a face fillet is built between flat faces only"),
            None => return Err(KernelError::StaleHandle),
        }
    }
    let [(o0, n0), (o1, n1)] = [planes[0], planes[1]];
    let Some(along) = unit(cross(n0, n1)) else {
        return refuse("the two faces are parallel; use a full round between them");
    };
    let det = dot(n0, cross(n1, along));
    let on_line = scale(
        add(
            scale(cross(n1, along), dot(n0, o0)),
            scale(cross(along, n0), dot(n1, o1)),
        ),
        1.0 / det,
    );
    let mut into = [[0.0; 3]; 2];
    let mut span = [(0.0, 0.0); 2];
    for side in 0..2 {
        let points = vertices_of(topology, faces[side]);
        if points.is_empty() {
            return refuse("the faces need straight sides");
        }
        let normal = [n0, n1][side];
        let t = unit(cross(along, normal)).unwrap_or(normal);
        let sum: f64 = points.iter().map(|p| dot(sub(*p, on_line), t)).sum();
        into[side] = if sum < 0.0 { scale(t, -1.0) } else { t };
        span[side] = points.iter().fold((f64::MAX, f64::MIN), |(lo, hi), p| {
            let s = dot(sub(*p, on_line), along);
            (lo.min(s), hi.max(s))
        });
    }
    if (span[0].0 - span[1].0).abs() > EPS || (span[0].1 - span[1].1).abs() > EPS {
        return refuse("the two faces are not the same length along the blend");
    }
    let outside = [dot(into[0], n1), dot(into[1], n0)];
    if outside[0] * outside[1] <= 0.0 {
        return refuse("the two faces do not bound the same corner");
    }
    let (lo, hi) = span[0];
    Ok((
        Corner {
            at: add(on_line, scale(along, (lo + hi) / 2.0)),
            along,
            into,
            faces,
            convex: outside[0] < 0.0,
            circle: None,
            bend: None,
        },
        (hi - lo) / 2.0,
    ))
}

/// The corner a flat face and a cylinder square to it would make, when they need not meet,
/// with the range each face covers from it.
fn virtual_round_corner(
    topology: &Topology,
    faces: [FaceId; 2],
) -> KResult<(Corner, [(f64, f64); 2])> {
    let pair = faces.map(|f| &topology.faces[f.0 as usize]);
    let flat = usize::from(plane_normal(pair[0]).is_none());
    let (
        Some(n),
        Surface::Cylinder {
            origin,
            axis,
            radius,
        },
    ) = (plane_normal(pair[flat]), &pair[1 - flat].surface)
    else {
        return refuse("a face fillet is built between flat faces, or a flat face and a cylinder");
    };
    let (origin, axis, radius) = (*origin, *axis, *radius);
    if !parallel(n, axis) {
        return refuse("the flat face must be square to the cylinder's axis");
    }
    for face in pair {
        for id in face.loops.iter().flatten() {
            let e = &topology.edges[id.0 as usize];
            if let Curve::Circle { radius: r, .. } = e.curve
                && (e.length - std::f64::consts::TAU * r).abs() > 1e-6 * r
            {
                return refuse("the faces must run all the way round");
            }
        }
    }
    let Surface::Plane {
        origin: on_plane, ..
    } = pair[flat].surface
    else {
        return refuse("the face is not flat");
    };
    let centre = add(origin, scale(axis, dot(sub(on_plane, origin), axis)));
    let from_axis = |p: P3| {
        let d = sub(p, centre);
        sub(d, scale(axis, dot(d, axis)))
    };
    let Some(out) = unit(from_axis(pair[1 - flat].point)) else {
        return refuse("the cylinder has no radius");
    };
    let up = dot(sub(pair[1 - flat].point, centre), n);
    let inside = norm(from_axis(pair[flat].point)) < radius;
    let radial = scale(out, if inside { -1.0 } else { 1.0 });
    let axial = scale(n, up.signum());
    let mut into = [radial, axial];
    if flat == 1 {
        into.swap(0, 1);
    }
    let at = add(centre, scale(out, radius));
    let mut range = [(f64::MAX, f64::MIN); 2];
    for side in 0..2 {
        let is_flat = side == flat;
        let mut take = |d: f64| {
            range[side] = (range[side].0.min(d), range[side].1.max(d));
        };
        for id in topology.faces[faces[side].0 as usize]
            .loops
            .iter()
            .flatten()
        {
            if let Curve::Circle {
                center, radius: r, ..
            } = topology.edges[id.0 as usize].curve
            {
                if norm(from_axis(center)) > EPS {
                    return refuse("something else lies on one of the faces");
                }
                if is_flat {
                    take(if inside { radius - r } else { r - radius });
                } else {
                    take(dot(sub(center, centre), axial));
                }
            }
        }
        // A disk has one circle and reaches to its centre.
        if is_flat && inside && range[side].0 >= range[side].1 {
            range[side].1 = radius;
        }
    }
    Ok((
        Corner {
            at,
            along: unit(cross(axis, out)).unwrap_or(axis),
            into,
            faces,
            convex: up < 0.0,
            circle: Some((
                Axis {
                    origin: centre,
                    dir: axis,
                },
                radius,
            )),
            bend: None,
        },
        range,
    ))
}

/// Rounds between two faces that need not meet (a face fillet): two flat faces, or a flat
/// face and a cylinder square to it. The faces between them are consumed. History: the round face is generated from both faces.
pub fn blend_faces(
    kernel: &mut dyn KernelAdapter,
    body: BodyId,
    faces: [FaceId; 2],
    radius: f64,
) -> KResult<OpOutput> {
    let topology = kernel.topology(body)?;
    if faces.iter().any(|f| topology.face(*f).is_none()) {
        return Err(KernelError::StaleHandle);
    }
    let round = faces.iter().any(|f| {
        matches!(
            topology.faces[f.0 as usize].surface,
            Surface::Cylinder { .. }
        )
    });
    let (c, half, range) = if round {
        let (c, range) = virtual_round_corner(&topology, faces)?;
        (c, std::f64::consts::PI, range)
    } else {
        let (c, half) = virtual_corner(&topology, faces)?;
        let range = [0, 1].map(|side| {
            vertices_of(&topology, faces[side])
                .iter()
                .fold((f64::MAX, f64::MIN), |(lo, hi), p| {
                    let s = dot(sub(*p, c.at), c.into[side]);
                    (lo.min(s), hi.max(s))
                })
        });
        (c, half, range)
    };
    let cos = dot(c.into[0], c.into[1]);
    let sin = norm(cross(c.into[0], c.into[1]));
    let touch = radius * (1.0 + cos) / sin.max(EPS);
    if range
        .iter()
        .any(|(near, far)| touch < near - EPS || touch > far + EPS)
    {
        return refuse("at this radius the ball does not touch both faces");
    }
    let (plane, profile) = section(&c, Section::Fillet(radius), [None, None])?;
    let swept = sweep_section(kernel, &c, &profile, plane, half)?;
    let all = (0..topology.faces.len() as u32).map(FaceId);
    let beside: Vec<FaceId> = all
        .clone()
        .filter(|f| {
            faces
                .iter()
                .any(|own| own == f || share_a_vertex(&topology, *own, *f))
        })
        .collect();
    // Gone with the blend: a face between the two, touching both.
    let between: Vec<FaceId> = all
        .filter(|f| faces.contains(f) || faces.iter().all(|own| adjacent(&topology, *own, *f)))
        .filter(|f| {
            faces.contains(f)
                || plane_normal(&topology.faces[f.0 as usize]).is_none_or(|n| !parallel(n, c.along))
        })
        .collect();
    let from = faces.map(|face| Origin::InputFace { operand: 0, face });
    let out = combine(
        kernel, body, &topology, c.convex, swept, &from, &beside, &between,
    )?;
    // What lies between must be gone altogether. A piece of it left over (a chamfer that
    // cuts deeper than the round) means no ball of this radius rests on the two faces.
    let left = between.iter().filter(|f| !faces.contains(f)).any(|f| {
        let origin = Origin::InputFace {
            operand: 0,
            face: *f,
        };
        out.bodies
            .iter()
            .any(|b| b.history.faces.iter().any(|h| h.origins.contains(&origin)))
    });
    if left {
        for b in &out.bodies {
            kernel.release(b.id);
        }
        return refuse("what lies between the faces reaches past the round; use a larger radius");
    }
    Ok(out)
}
