//! Draft, mirror and the chamfer by distance and angle (block 4, R9-2).
//!
//! Each case runs only when the adapter claims the operation (and, for mirror, the
//! `mirror` capability). Numbers are closed forms.

use super::helpers::*;
use super::{Case, CaseResult, Needs};
use crate::adapter::{ChamferSpec, KernelAdapter, ResultBody};
use crate::caps::Op;
use crate::geom::{Plane, Transform, V3, dot};
use crate::history::{Change, Origin};
use crate::topology::{FaceId, Surface, Topology};

pub(super) fn cases() -> Vec<Case> {
    let draft = Needs {
        ops: &[Op::Extrude, Op::Draft, Op::MassProperties, Op::Check],
        history: &[Op::Draft],
        ..Needs::default()
    };
    vec![
        Case {
            name: "draft-box-sides",
            tier: 3,
            needs: draft,
            run: draft_box_sides,
        },
        Case {
            name: "draft-refuses-bad-input",
            tier: 3,
            needs: draft,
            run: draft_refuses,
        },
        Case {
            name: "mirror-box",
            tier: 3,
            needs: Needs {
                ops: &[Op::Extrude, Op::Transform, Op::MassProperties, Op::Check],
                history: &[Op::Transform],
                mirror: true,
                ..Needs::default()
            },
            run: mirror_box,
        },
        Case {
            name: "chamfer-distance-angle",
            tier: 3,
            needs: Needs {
                ops: &[Op::Extrude, Op::Chamfer, Op::MassProperties, Op::Check],
                ..Needs::default()
            },
            run: chamfer_distance_angle,
        },
    ]
}

fn normal(topology: &Topology, face: FaceId) -> Option<V3> {
    match topology.face(face)?.surface {
        Surface::Plane { normal, .. } => Some(normal),
        _ => None,
    }
}

/// The faces whose outward normal is square to Z: the sides of an extruded box.
fn sides(topology: &Topology) -> Vec<FaceId> {
    (0..topology.faces.len() as u32)
        .map(FaceId)
        .filter(|f| normal(topology, *f).is_some_and(|n| n[2].abs() < 1e-9))
        .collect()
}

/// Every face of `body` comes from exactly one input face; `moved` lists those whose change
/// must be `Modified`.
fn one_to_one(body: &ResultBody, inputs: usize, moved: &[FaceId]) -> CaseResult {
    let mut seen = vec![0usize; inputs];
    for (index, history) in body.history.faces.iter().enumerate() {
        let [Origin::InputFace { operand: 0, face }] = history.origins.as_slice() else {
            return Err(format!(
                "face {index} has history {:?}, not one input face",
                history.origins
            ));
        };
        seen[face.0 as usize] += 1;
        if moved.contains(face) {
            ensure(history.change == Change::Modified, || {
                format!(
                    "drafted face {face:?} is {:?}, not modified",
                    history.change
                )
            })?;
        }
    }
    ensure(seen.iter().all(|n| *n == 1), || {
        format!("input faces are continued {seen:?} times, not once each")
    })
}

fn draft_box_sides(k: &mut dyn KernelAdapter) -> CaseResult {
    let body = block(k, [0.0; 3], [40.0, 30.0, 20.0])?;
    let before = topology(k, body.id)?;
    let walls = sides(&before);
    ensure(walls.len() == 4, || format!("{} side faces", walls.len()))?;
    let angle = 3f64.to_radians();
    let drafted = one(
        "draft",
        ok("draft", k.draft(body.id, &walls, &Plane::XY, angle))?,
    )?;
    // Each side moves in by z·tan(angle) at height z: the cross-section is
    // (40 − 2zt)(30 − 2zt), integrated from 0 to 20.
    let t = angle.tan();
    let h = 20.0;
    let expected = 40.0 * 30.0 * h - (40.0 + 30.0) * t * h * h + 4.0 * t * t * h * h * h / 3.0;
    solid(k, drafted.id, expected, 1e-9)?;
    let after = topology(k, drafted.id)?;
    expect_classes(&after, &[("plane", 6)])?;
    // Every face that is neither top nor bottom leans by the draft angle.
    let mut leaning = 0;
    for index in 0..after.faces.len() as u32 {
        let n = normal(&after, FaceId(index)).ok_or("a face is not a plane")?;
        if n[2].abs() > 0.999 {
            continue;
        }
        close("sine of the lean", n[2], angle.sin(), 1e-9)?;
        leaning += 1;
    }
    ensure(leaning == 4, || format!("{leaning} faces lean, not 4"))?;
    one_to_one(&drafted, before.faces.len(), &walls)
}

fn draft_refuses(k: &mut dyn KernelAdapter) -> CaseResult {
    let body = block(k, [0.0; 3], [40.0, 30.0, 20.0])?;
    let before = topology(k, body.id)?;
    let walls = sides(&before);
    for (angle, what) in [
        (0.0, "an angle of 0"),
        (90f64.to_radians(), "an angle of 90°"),
    ] {
        ensure(k.draft(body.id, &walls, &Plane::XY, angle).is_err(), || {
            format!("{what} was accepted")
        })?;
    }
    ensure(k.draft(body.id, &[], &Plane::XY, 0.05).is_err(), || {
        "a draft of no faces was accepted".to_owned()
    })?;
    ensure(
        k.draft(body.id, &[FaceId(50)], &Plane::XY, 0.05).is_err(),
        || "a face that is not on the body was accepted".to_owned(),
    )?;
    solid(k, body.id, 24000.0, 1e-9)
}

fn mirror_box(k: &mut dyn KernelAdapter) -> CaseResult {
    let body = block(k, [5.0, 0.0, 0.0], [45.0, 30.0, 20.0])?;
    let before = topology(k, body.id)?;
    let mirror = Transform::mirror([0.0; 3], [1.0, 0.0, 0.0]).ok_or("no mirror")?;
    let image = one("transform", ok("transform", k.transform(body.id, &mirror))?)?;
    solid(k, image.id, 24000.0, 1e-9)?;
    let after = topology(k, image.id)?;
    one_to_one(&image, before.faces.len(), &[])?;
    // Each face is the mirror of the face it came from: normals flip in X, and the face at
    // x = 45 is now at x = −45.
    for (index, history) in image.history.faces.iter().enumerate() {
        let [Origin::InputFace { face, .. }] = history.origins.as_slice() else {
            unreachable!("checked by one_to_one");
        };
        let was = normal(&before, *face).ok_or("a face is not a plane")?;
        let now = normal(&after, FaceId(index as u32)).ok_or("a face is not a plane")?;
        let expected = [-was[0], was[1], was[2]];
        ensure(dot(now, expected) > 1.0 - 1e-9, || {
            format!("face {index}: normal {now:?}, expected {expected:?}")
        })?;
        if was[0] > 0.5
            && let Surface::Plane { origin, .. } = after.faces[index].surface
        {
            close("mirrored end", origin[0], -45.0, 1e-9)?;
        }
    }
    // The input is untouched.
    solid(k, body.id, 24000.0, 1e-9)
}

fn chamfer_distance_angle(k: &mut dyn KernelAdapter) -> CaseResult {
    let body = block(k, [0.0; 3], [40.0, 30.0, 20.0])?;
    let before = topology(k, body.id)?;
    let edge = edges_along(&before, [1.0, 0.0, 0.0])
        .into_iter()
        .find(|e| {
            before.edge(*e).is_some_and(|e| {
                (e.midpoint[1] - 30.0).abs() < 1e-9 && (e.midpoint[2] - 20.0).abs() < 1e-9
            })
        })
        .ok_or("no top back edge along X")?;
    let angle = 30f64.to_radians();
    let out = one(
        "chamfer",
        ok(
            "chamfer",
            k.chamfer(body.id, &[(edge, ChamferSpec::DistanceAngle(2.0, angle))]),
        )?,
    )?;
    // The bevel cuts off a right triangle with legs 2 and 2·tan(30°), along 40 mm, whichever
    // face the distance is measured on.
    solid(
        k,
        out.id,
        24000.0 - 0.5 * 2.0 * 2.0 * angle.tan() * 40.0,
        1e-9,
    )?;
    expect_classes(&topology(k, out.id)?, &[("plane", 7)])
}
