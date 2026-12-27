//! Shell: a hollow box with faces removed, and the refusals.
//!
//! Runs only when the adapter claims shell (and, for the measured cases, its history).

use std::collections::BTreeMap;

use super::helpers::*;
use super::{Case, CaseResult, Needs};
use crate::adapter::{KernelAdapter, ResultBody};
use crate::caps::Op;
use crate::geom::{V3, dot};
use crate::history::{Change, Origin};
use crate::topology::{Face, FaceId, Surface, Topology};

/// The measured cases need the wall and a check; the refusal case only needs the call.
pub(super) fn cases() -> Vec<Case> {
    let measure = Needs {
        ops: &[Op::Extrude, Op::Shell, Op::MassProperties, Op::Check],
        history: &[Op::Shell],
        ..Needs::default()
    };
    vec![
        Case {
            name: "shell-box-open-top",
            tier: 1,
            needs: measure,
            run: open_top,
        },
        Case {
            name: "shell-box-open-top-and-side",
            tier: 1,
            needs: measure,
            run: open_top_and_side,
        },
        Case {
            name: "shell-refuses-bad-input",
            tier: 1,
            needs: Needs {
                ops: &[Op::Extrude, Op::Shell, Op::MassProperties, Op::Check],
                ..Needs::default()
            },
            run: refuses,
        },
    ]
}

fn plane_normal(face: &Face) -> Result<V3, String> {
    match face.surface {
        Surface::Plane { normal, .. } => Ok(normal),
        other => Err(format!("expected a plane, got {}", other.class())),
    }
}

/// The one face whose outward normal points along `direction`.
fn face_along(topology: &Topology, direction: V3) -> Result<FaceId, String> {
    let mut found = None;
    for (index, face) in topology.faces.iter().enumerate() {
        if dot(plane_normal(face)?, direction) > 0.9 {
            ensure(found.is_none(), || {
                format!("two faces point along {direction:?}")
            })?;
            found = Some(FaceId(index as u32));
        }
    }
    found.ok_or_else(|| format!("no face points along {direction:?}"))
}

/// Outside faces, including the rim an opening leaves, keep their source normal. Inside
/// faces point the other way and name the outside face they were offset from. Each face
/// that stayed produces one outside face and one inside face; each opened face produces
/// only its rim.
fn walls_match(
    before: &Topology,
    after: &Topology,
    body: &ResultBody,
    open: &[FaceId],
) -> CaseResult {
    ensure(body.history.faces.len() == after.faces.len(), || {
        format!(
            "history has {} faces, the body has {}",
            body.history.faces.len(),
            after.faces.len()
        )
    })?;
    let mut outside: BTreeMap<FaceId, usize> = BTreeMap::new();
    let mut inside: BTreeMap<FaceId, usize> = BTreeMap::new();
    for (index, history) in body.history.faces.iter().enumerate() {
        let result_normal = plane_normal(&after.faces[index])?;
        match history.origins.as_slice() {
            [Origin::InputFace { operand: 0, face }] => {
                let source = plane_normal(before.face(*face).ok_or("the source face is missing")?)?;
                ensure(dot(result_normal, source) > 0.9, || {
                    format!("outside normal {result_normal:?} does not follow {source:?}")
                })?;
                ensure(
                    matches!(history.change, Change::Kept | Change::Modified),
                    || {
                        format!(
                            "an outside face is {:?}, not kept or modified",
                            history.change
                        )
                    },
                )?;
                *outside.entry(*face).or_insert(0) += 1;
            }
            [Origin::OffsetOf { operand: 0, face }] => {
                ensure(!open.contains(face), || {
                    format!("open face {face:?} grew an inside wall")
                })?;
                let source = plane_normal(before.face(*face).ok_or("the source face is missing")?)?;
                ensure(dot(result_normal, source) < -0.9, || {
                    format!("inside normal {result_normal:?} is not opposite {source:?}")
                })?;
                ensure(history.change == Change::Generated, || {
                    format!("an inside face is {:?}, not generated", history.change)
                })?;
                *inside.entry(*face).or_insert(0) += 1;
            }
            other => return Err(format!("unexpected history {other:?}")),
        }
    }
    for (index, _) in before.faces.iter().enumerate() {
        let face = FaceId(index as u32);
        let out = outside.get(&face).copied().unwrap_or(0);
        let inn = inside.get(&face).copied().unwrap_or(0);
        if open.contains(&face) {
            ensure(out == 1 && inn == 0, || {
                format!("open face {face:?} has {out} outside successors and {inn} inside ones")
            })?;
        } else {
            ensure(out == 1 && inn == 1, || {
                format!("face {face:?} has {out} outside successors and {inn} inside ones")
            })?;
        }
    }
    Ok(())
}

fn box_40() -> ([f64; 3], [f64; 3]) {
    ([0.0, 0.0, 0.0], [40.0, 30.0, 20.0])
}

fn open_top(k: &mut dyn KernelAdapter) -> CaseResult {
    let (min, max) = box_40();
    let body = block(k, min, max)?;
    let before = topology(k, body.id)?;
    let top = face_along(&before, [0.0, 0.0, 1.0])?;
    let shelled = one("shell", ok("shell", k.shell(body.id, &[top], 2.0))?)?;
    // The void is the box shrunk by the wall on the five faces that stay.
    solid(k, shelled.id, 40.0 * 30.0 * 20.0 - 36.0 * 26.0 * 18.0, 1e-6)?;
    let after = topology(k, shelled.id)?;
    // Five outside walls, five inside walls, and the rim the opened face becomes.
    expect_classes(&after, &[("plane", 11)])?;
    walls_match(&before, &after, &shelled, &[top])
}

fn open_top_and_side(k: &mut dyn KernelAdapter) -> CaseResult {
    let (min, max) = box_40();
    let body = block(k, min, max)?;
    let before = topology(k, body.id)?;
    let top = face_along(&before, [0.0, 0.0, 1.0])?;
    let side = face_along(&before, [1.0, 0.0, 0.0])?;
    let shelled = one("shell", ok("shell", k.shell(body.id, &[top, side], 2.0))?)?;
    // Walls on −X, −Y, +Y and −Z. The void is (40−2) by (30−4) by (20−2).
    solid(k, shelled.id, 40.0 * 30.0 * 20.0 - 38.0 * 26.0 * 18.0, 1e-6)?;
    let after = topology(k, shelled.id)?;
    // Four outside walls, four inside walls, and a rim for each opening.
    expect_classes(&after, &[("plane", 10)])?;
    walls_match(&before, &after, &shelled, &[top, side])
}

fn refuses(k: &mut dyn KernelAdapter) -> CaseResult {
    let (min, max) = box_40();
    let body = block(k, min, max)?;
    let before = topology(k, body.id)?;
    let top = face_along(&before, [0.0, 0.0, 1.0])?;
    ensure(k.shell(body.id, &[top], 0.0).is_err(), || {
        "a wall of thickness 0 was accepted".to_owned()
    })?;
    ensure(k.shell(body.id, &[top], -1.0).is_err(), || {
        "a wall of thickness -1 was accepted".to_owned()
    })?;
    ensure(k.shell(body.id, &[FaceId(50)], 2.0).is_err(), || {
        "a face that is not on the body was accepted".to_owned()
    })?;
    // Nothing was consumed by the refusals.
    solid(k, body.id, 40.0 * 30.0 * 20.0, 1e-6)?;
    // With no face removed a kernel may refuse. If it answers, the body must be hollow and
    // closed, not handed back as it was.
    match k.shell(body.id, &[], 2.0) {
        Err(_) => Ok(()),
        Ok(out) => {
            let hollow = out.bodies.first().ok_or("a closed shell gave no body")?;
            solid(k, hollow.id, 40.0 * 30.0 * 20.0 - 36.0 * 26.0 * 16.0, 1e-6)
        }
    }
}
