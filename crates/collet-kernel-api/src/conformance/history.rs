//! Tier 4: history. The reported origins are checked against the construction.
//!
//! These cases run for operations whose history the adapter claims, exact or derived, and
//! hold both to the same answers. They are the guard for persistent naming: a kernel that
//! passes them names faces by where they came from. A result must say the level its adapter
//! claims for the operation.

use std::collections::BTreeSet;

use super::helpers::*;
use super::{Case, CaseResult, Needs};
use crate::adapter::{BoolOp, KernelAdapter, ResultBody};
use crate::caps::{HistoryLevel, Op};
use crate::geom::{Axis, P2, Plane, Transform, dot};
use crate::history::{CapEnd, Change, Origin};
use crate::profile::{Curve2, Extent, Loop, Profile};
use crate::topology::{EdgeId, FaceId, Surface, Topology};

pub(super) fn cases() -> Vec<Case> {
    let extrude = Needs {
        ops: &[Op::Extrude],
        history: &[Op::Extrude],
        ..Needs::default()
    };
    let transform = Needs {
        ops: &[Op::Extrude, Op::Transform],
        history: &[Op::Transform],
        ..Needs::default()
    };
    let boolean = Needs {
        ops: &[Op::Extrude, Op::Boolean],
        history: &[Op::Boolean],
        ..Needs::default()
    };
    let fillet = Needs {
        ops: &[Op::Extrude, Op::Fillet],
        history: &[Op::Fillet],
        ..Needs::default()
    };
    vec![
        Case {
            name: "history-extrude",
            tier: 4,
            needs: extrude,
            run: extrude_ccw,
        },
        Case {
            name: "history-extrude-clockwise",
            tier: 4,
            needs: extrude,
            run: extrude_cw,
        },
        Case {
            name: "history-transform",
            tier: 4,
            needs: transform,
            run: transform_keeps,
        },
        Case {
            name: "history-boolean-subtract",
            tier: 4,
            needs: boolean,
            run: boolean_subtract,
        },
        Case {
            name: "history-fillet",
            tier: 4,
            needs: fillet,
            run: fillet_names_edges,
        },
    ]
}

/// Every result face has a history entry with at least one origin, at the level `claimed`
/// for the operation.
fn complete(body: &ResultBody, topology: &Topology, claimed: HistoryLevel) -> CaseResult {
    ensure(body.history.level == claimed, || {
        format!(
            "the adapter claims {claimed:?} history but the result says {:?}",
            body.history.level
        )
    })?;
    ensure(body.history.faces.len() == topology.faces.len(), || {
        format!(
            "{} history entries for {} faces",
            body.history.faces.len(),
            topology.faces.len()
        )
    })?;
    match body.history.faces.iter().position(|f| f.origins.is_empty()) {
        Some(i) => Err(format!("face {i} has no origin")),
        None => Ok(()),
    }
}

/// Extrudes the polygon `points` and checks that each side face names the segment it was
/// swept from (the face's plane contains that segment at both ends of the sweep) and that the
/// caps name their ends.
fn extrude_polygon(k: &mut dyn KernelAdapter, points: &[P2]) -> CaseResult {
    let plane = Plane {
        origin: [3.0, 4.0, 5.0],
        ..Plane::XY
    };
    let extent = Extent {
        from: -2.0,
        to: 8.0,
    };
    // Tags that are not 0..n, so an adapter cannot pass by returning positions.
    let profile = Profile::of(Loop::polygon(points, 100));
    let body = one(
        "extrude",
        ok("extrude", k.extrude(&profile, &plane, &extent))?,
    )?;
    let topology = topology(k, body.id)?;
    complete(&body, &topology, k.capabilities().history(Op::Extrude))?;

    let mut seen_tags = BTreeSet::new();
    let mut caps = BTreeSet::new();
    for (i, (history, face)) in body.history.faces.iter().zip(&topology.faces).enumerate() {
        ensure(history.change == Change::Generated, || {
            format!("face {i} of a sweep is new")
        })?;
        let [origin] = history.origins.as_slice() else {
            return Err(format!(
                "face {i} of a plain extrude has exactly one origin"
            ));
        };
        match origin {
            Origin::ProfileSegment { tag } => {
                ensure(seen_tags.insert(*tag), || {
                    format!("tag {} names two faces", tag.0)
                })?;
                let segment = profile.regions[0]
                    .outer
                    .segments
                    .iter()
                    .find(|s| s.tag == *tag)
                    .ok_or_else(|| format!("face {i} names tag {} which was not given", tag.0))?;
                let Curve2::Line { from, to } = segment.curve else {
                    continue;
                };
                for (p, height) in [
                    (from, extent.from),
                    (to, extent.from),
                    (from, extent.to),
                    (to, extent.to),
                ] {
                    let distance = plane_distance(&face.surface, plane.point(p, height))
                        .ok_or_else(|| format!("the side face {i} of a line is not a plane"))?;
                    close(
                        &format!("face {i} contains its segment"),
                        distance,
                        0.0,
                        1e-6,
                    )?;
                }
            }
            Origin::Cap { end } => {
                ensure(caps.insert(*end), || format!("two faces claim cap {end:?}"))?;
                let height = if *end == CapEnd::Start {
                    extent.from
                } else {
                    extent.to
                };
                let on_cap = plane.point(points[0], height);
                let distance = plane_distance(&face.surface, on_cap)
                    .ok_or_else(|| format!("cap {i} is not a plane"))?;
                close(
                    &format!("cap {end:?} is at its end of the sweep"),
                    distance,
                    0.0,
                    1e-6,
                )?;
                if let Surface::Plane { normal, .. } = face.surface {
                    let outward = if *end == CapEnd::Start { -1.0 } else { 1.0 };
                    close("cap normal", dot(normal, plane.normal), outward, 1e-9)?;
                }
            }
            other => return Err(format!("face {i} of an extrude cannot come from {other:?}")),
        }
    }
    ensure(seen_tags.len() == points.len() && caps.len() == 2, || {
        format!(
            "expected {} side faces and 2 caps, got {} and {}",
            points.len(),
            seen_tags.len(),
            caps.len()
        )
    })
}

fn extrude_ccw(k: &mut dyn KernelAdapter) -> CaseResult {
    extrude_polygon(k, &L_POINTS)
}

fn extrude_cw(k: &mut dyn KernelAdapter) -> CaseResult {
    let mut clockwise = L_POINTS;
    clockwise.reverse();
    extrude_polygon(k, &clockwise)
}

fn transform_keeps(k: &mut dyn KernelAdapter) -> CaseResult {
    let source = standard_block(k)?.id;
    let before = topology(k, source)?;
    let axis = Axis {
        origin: [5.0, 0.0, 0.0],
        dir: [0.0, 1.0, 1.0],
    };
    let mut motion = Transform::rotation(&axis, 0.7).ok_or("could not build the rotation")?;
    motion.translation = crate::geom::add(motion.translation, [10.0, -20.0, 30.0]);
    let moved = one("transform", ok("transform", k.transform(source, &motion))?)?;
    let after = topology(k, moved.id)?;
    complete(&moved, &after, k.capabilities().history(Op::Transform))?;
    let mut used = BTreeSet::new();
    for (i, (history, face)) in moved.history.faces.iter().zip(&after.faces).enumerate() {
        let [
            Origin::InputFace {
                operand: 0,
                face: from,
            },
        ] = history.origins.as_slice()
        else {
            return Err(format!(
                "moved face {i} must come from exactly one face of the input"
            ));
        };
        ensure(history.change == Change::Kept, || {
            format!("moved face {i} is kept, not changed")
        })?;
        ensure(used.insert(*from), || {
            format!("input face {} is named twice", from.0)
        })?;
        let original = before.face(*from).ok_or("the origin face does not exist")?;
        close(&format!("face {i} area"), face.area, original.area, 1e-9)?;
        // The face is where the motion takes its origin.
        close_point(
            &format!("face {i} position"),
            face.point,
            motion.point(original.point),
            1e-6,
        )?;
    }
    Ok(())
}

/// The plane of `face`, if it is one, as `(normal, offset)` with a canonical sign, so that two
/// faces on the same plane compare equal whichever way they point.
fn plane_key(topology: &Topology, face: FaceId) -> Option<[i64; 4]> {
    let Surface::Plane { origin, normal } = topology.face(face)?.surface else {
        return None;
    };
    let offset = dot(origin, normal);
    let first = normal
        .iter()
        .find(|c| c.abs() > 1e-9)
        .copied()
        .unwrap_or(1.0);
    let sign = if first < 0.0 { -1.0 } else { 1.0 };
    let q = |x: f64| (x * sign * 1e6).round() as i64;
    Some([q(normal[0]), q(normal[1]), q(normal[2]), q(offset)])
}

fn boolean_subtract(k: &mut dyn KernelAdapter) -> CaseResult {
    let target = standard_block(k)?.id;
    let tool = block(k, [15.0, 5.0, -5.0], [25.0, 15.0, 15.0])?.id;
    let inputs = [topology(k, target)?, topology(k, tool)?];
    let result = one(
        "subtract",
        ok("subtract", k.boolean(BoolOp::Subtract, target, &[tool]))?,
    )?;
    let topology = topology(k, result.id)?;
    complete(&result, &topology, k.capabilities().history(Op::Boolean))?;

    let (mut from_target, mut from_tool) = (0, 0);
    for (i, history) in result.history.faces.iter().enumerate() {
        ensure(history.change != Change::Generated, || {
            format!("a boolean makes no new surfaces, but face {i} is reported as generated")
        })?;
        for origin in &history.origins {
            let Origin::InputFace { operand, face } = origin else {
                return Err(format!(
                    "face {i} of a boolean must come from input faces, not {origin:?}"
                ));
            };
            let input = inputs
                .get(*operand as usize)
                .ok_or("operand out of range")?;
            // A face lies on the surface of the face it came from.
            ensure(
                plane_key(input, *face) == plane_key(&topology, FaceId(i as u32)),
                || {
                    format!(
                        "face {i} is not on the plane of its origin (operand {operand}, face {})",
                        face.0
                    )
                },
            )?;
            if *operand == 0 {
                from_target += 1
            } else {
                from_tool += 1
            }
        }
    }
    // Six faces of the block survive; the four walls of the pocket come from the tool, whose
    // two end caps lie outside the block and leave nothing.
    ensure((from_target, from_tool) == (6, 4), || {
        format!(
            "expected 6 faces from the target and 4 from the tool, got {from_target} and {from_tool}"
        )
    })?;
    let through: Vec<Change> = result.history.faces.iter().map(|h| h.change).collect();
    let modified = through.iter().filter(|c| **c == Change::Modified).count();
    ensure(modified >= 2, || {
        "the two faces the pocket opens into must be reported as modified".to_owned()
    })
}

fn fillet_names_edges(k: &mut dyn KernelAdapter) -> CaseResult {
    let body = standard_block(k)?.id;
    let before = topology(k, body)?;
    let edges = edges_along(&before, [0.0, 0.0, 1.0]);
    let request: Vec<_> = edges.iter().map(|e| (*e, 2.0)).collect();
    let result = one("fillet", ok("fillet", k.fillet(body, &request))?)?;
    let after = topology(k, result.id)?;
    complete(&result, &after, k.capabilities().history(Op::Fillet))?;

    let mut blended: BTreeSet<EdgeId> = BTreeSet::new();
    let mut continued: BTreeSet<FaceId> = BTreeSet::new();
    for (i, (history, face)) in result.history.faces.iter().zip(&after.faces).enumerate() {
        match history.origins.as_slice() {
            [Origin::InputEdge { operand: 0, edge }] => {
                ensure(history.change == Change::Generated, || {
                    format!("blend face {i} is new")
                })?;
                ensure(matches!(face.surface, Surface::Cylinder { .. }), || {
                    format!("blend face {i} of a straight edge is a cylinder")
                })?;
                ensure(edges.contains(edge), || {
                    format!("face {i} names an edge that was not filleted")
                })?;
                ensure(blended.insert(*edge), || {
                    format!("edge {} has two blend faces", edge.0)
                })?;
            }
            [
                Origin::InputFace {
                    operand: 0,
                    face: from,
                },
            ] => {
                ensure(history.change != Change::Generated, || {
                    format!("face {i} continues an input face and is not new")
                })?;
                ensure(
                    plane_key(&before, *from) == plane_key(&after, FaceId(i as u32)),
                    || format!("face {i} is not on the plane of its origin"),
                )?;
                continued.insert(*from);
            }
            other => return Err(format!("face {i} has unexpected origins {other:?}")),
        }
    }
    ensure(blended.len() == 4 && continued.len() == 6, || {
        format!(
            "expected 4 blends and 6 continued faces, got {} and {}",
            blended.len(),
            continued.len()
        )
    })
}
