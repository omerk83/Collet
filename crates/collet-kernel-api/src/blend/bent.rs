//! Straight edges where a flat face meets a cylinder along its length, and the face fillet
//! of such a pair. The section has one straight side and one that follows the circle.

use crate::geom::{P2, P3, Plane, V3, cross, dot, sub, unit};
use crate::{Curve2, Face, KResult, Loop, Profile, Segment, Surface, Topology};

use super::{BLEND, Corner, EPS, add, norm, parallel, refuse, scale};
use crate::EntityTag;

/// The circle one side of a corner follows.
#[derive(Debug, Clone, Copy)]
pub(super) struct Bend {
    /// Which side of the corner, 0 or 1.
    pub side: usize,
    /// The cylinder's axis, where it crosses the section through the corner.
    pub centre: P3,
    pub radius: f64,
}

/// The corner at `at` on a straight edge along `along` between a flat face with outward
/// normal `flat_normal` (side `1 - side`) and the cylinder.
#[allow(clippy::too_many_arguments)]
pub(super) fn bent_corner(
    topology: &Topology,
    faces: [&Face; 2],
    at: P3,
    along: V3,
    flat_normal: V3,
    convex: bool,
    side: usize,
) -> KResult<([V3; 2], Bend)> {
    let Surface::Cylinder {
        origin,
        axis,
        radius,
    } = faces[side].surface
    else {
        return refuse("the curved face is not a cylinder");
    };
    if !parallel(axis, along) {
        return refuse("the cylinder must run along the edge");
    }
    let centre = add(origin, scale(axis, dot(sub(at, origin), axis)));
    let Some(out) = unit(sub(at, centre)) else {
        return refuse("the cylinder has no radius");
    };
    if (norm(sub(at, centre)) - radius).abs() > 1e-6 {
        return refuse("the edge is not on the cylinder");
    }
    let sign = if convex { -1.0 } else { 1.0 };
    let Some(mut round) = unit(cross(out, along)) else {
        return refuse("the edge has no direction");
    };
    // Into the curved face goes away from the flat face's outward side at an outside
    // corner, towards it at an inside one.
    let lean = dot(round, flat_normal) * sign;
    if lean.abs() < 1e-6 {
        return refuse("the faces meet too nearly in line");
    }
    if lean < 0.0 {
        round = scale(round, -1.0);
    }
    let Some(mut flat) = unit(cross(flat_normal, along)) else {
        return refuse("the edge is not in the flat face");
    };
    // Which way the flat face lies from the edge: towards its own corners.
    let other = faces[1 - side];
    let sum: f64 = other
        .loops
        .iter()
        .flatten()
        .flat_map(|e| &topology.edges[e.0 as usize].vertices)
        .map(|v| dot(sub(topology.vertices[v.0 as usize].point, at), flat))
        .sum();
    if sum < 0.0 {
        flat = scale(flat, -1.0);
    }
    let mut into = [flat, flat];
    into[side] = round;
    Ok((
        into,
        Bend {
            side,
            centre,
            radius,
        },
    ))
}

/// The cross-section of a rounded corner between a line and a circle, and how far from the
/// corner the blend touches each face, measured in the direction into that face.
pub(super) fn bent_section(c: &Corner, bend: Bend, r: f64) -> KResult<(Plane, Profile, [f64; 2])> {
    if !(r > EPS && r.is_finite()) {
        return refuse("the size must be above zero");
    }
    let flat = c.into[1 - bend.side];
    let round = c.into[bend.side];
    // The section's own frame: x into the flat face, y square to it towards the circle.
    let square = sub(round, scale(flat, dot(round, flat)));
    let (Some(up), Some(normal)) = (unit(square), unit(cross(flat, square))) else {
        return refuse("the two faces are too nearly in line");
    };
    let flat_2d = |p: P3| -> P2 { [dot(sub(p, c.at), flat), dot(sub(p, c.at), up)] };
    let c2 = flat_2d(bend.centre);
    let big = bend.radius;
    // The ball is outside the circle when the flat face runs away from the cylinder.
    let outside = -c2[0] > 0.0;
    let reach = if outside { big + r } else { big - r };
    let height = r - c2[1];
    let h2 = reach * reach - height * height;
    if reach <= EPS || h2 < 0.0 {
        return refuse("the blend is too large for the cylinder");
    }
    // The root nearest the corner, on the flat face's side.
    let x = [c2[0] - h2.sqrt(), c2[0] + h2.sqrt()]
        .into_iter()
        .filter(|x| *x > EPS)
        .fold(f64::INFINITY, f64::min);
    if !x.is_finite() {
        return refuse("the blend does not reach from one face to the other");
    }
    let ball = [x, r];
    let from_axis = [ball[0] - c2[0], ball[1] - c2[1]];
    let len = from_axis[0].hypot(from_axis[1]);
    let touch = [
        c2[0] + big * from_axis[0] / len,
        c2[1] + big * from_axis[1] / len,
    ];
    if touch[1] <= EPS {
        return refuse("the blend does not reach the curved face");
    }
    let turns_left =
        |a: P2, b: P2, o: P2| (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0]) > 0.0;
    let origin = [0.0, 0.0];
    let start = [x, 0.0];
    let segments = vec![
        Segment {
            tag: EntityTag(2),
            curve: Curve2::Line {
                from: origin,
                to: start,
            },
        },
        Segment {
            tag: BLEND,
            curve: Curve2::Arc {
                from: start,
                to: touch,
                center: ball,
                ccw: turns_left(start, touch, ball),
            },
        },
        Segment {
            tag: EntityTag(3),
            curve: Curve2::Arc {
                from: touch,
                to: origin,
                center: c2,
                ccw: turns_left(touch, origin, c2),
            },
        },
    ];
    let mut reached = [x, x];
    reached[bend.side] = touch[0] * dot(flat, round) + touch[1] * dot(up, round);
    Ok((
        Plane {
            origin: c.at,
            x: flat,
            normal,
        },
        Profile::of(Loop { segments }),
        reached,
    ))
}
