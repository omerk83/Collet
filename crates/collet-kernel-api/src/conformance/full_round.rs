//! Full round (`Op::FullRound`): a 40 x 10 x 20 block (x, y, z) with the top face rounded
//! between the two 40 x 20 side faces at y = 0 and y = 10 (t = 10, r = 5), the refusals, and
//! the history of the new cylindrical face.

use std::f64::consts::PI;

use super::helpers::*;
use super::{Case, CaseResult, Needs};
use crate::adapter::{BodyId, KernelAdapter};
use crate::caps::Op;
use crate::geom::{V3, dot};
use crate::history::{Change, Origin};
use crate::profile::{Loop, Profile};
use crate::topology::{FaceId, Surface, Topology};

pub(super) fn cases() -> (Vec<Case>, Vec<Case>) {
    let needs = Needs {
        ops: &[Op::Extrude, Op::FullRound, Op::MassProperties, Op::Check],
        history: &[Op::FullRound],
        ..Needs::default()
    };
    let mut all = vec![
        Case {
            name: "full-round-parallel-walls",
            tier: 3,
            needs,
            run: parallel_walls,
        },
        Case {
            name: "full-round-refuses-bad-faces",
            tier: 3,
            needs,
            run: refuses,
        },
        Case {
            name: "history-full-round",
            tier: 4,
            needs,
            run: history,
        },
    ];
    let history = all.split_off(2);
    (all, history)
}

/// The plane face with outward normal `normal` whose plane is `offset` along it from the origin.
fn plane_face(topology: &Topology, normal: V3, offset: f64) -> Result<FaceId, String> {
    let mut found = None;
    for (index, face) in topology.faces.iter().enumerate() {
        if let Surface::Plane { origin, normal: n } = face.surface
            && dot(n, normal) > 0.999
            && (dot(origin, normal) - offset).abs() < 1e-6
        {
            ensure(found.is_none(), || {
                format!("two faces lie at {offset} along {normal:?}")
            })?;
            found = Some(FaceId(index as u32));
        }
    }
    found.ok_or_else(|| format!("no face lies at {offset} along {normal:?}"))
}

/// The 40 x 10 x 20 block and its top and side faces.
fn block(k: &mut dyn KernelAdapter) -> Result<(BodyId, Topology, [FaceId; 3]), String> {
    let body = extrude(k, &Profile::rectangle(40.0, 10.0), 20.0)?.id;
    let topology = topology(k, body)?;
    let faces = [
        plane_face(&topology, [0.0, 0.0, 1.0], 20.0)?,
        plane_face(&topology, [0.0, -1.0, 0.0], 0.0)?,
        plane_face(&topology, [0.0, 1.0, 0.0], 10.0)?,
    ];
    Ok((body, topology, faces))
}

fn parallel_walls(k: &mut dyn KernelAdapter) -> CaseResult {
    let (body, _, [top, side1, side2]) = block(k)?;
    let made = one(
        "full round",
        ok("full round", k.full_round(body, top, [side1, side2]))?,
    )?;
    // Two corner wedges of r^2 - pi r^2 / 4 each, along the 40 mm length, are removed.
    let wedges = 2.0 * 40.0 * (25.0 - PI * 25.0 / 4.0);
    solid(k, made.id, 8000.0 - wedges, 1e-6)?;
    let after = topology(k, made.id)?;
    expect_classes(&after, &[("plane", 5), ("cylinder", 1)])?;
    // Two ends (a 10 x 15 rectangle and a half disc each), two sides, the bottom, the arc.
    let ends = 2.0 * (10.0 * 15.0 + PI * 25.0 / 2.0);
    let area = ends + 2.0 * 40.0 * 15.0 + 40.0 * 10.0 + PI * 5.0 * 40.0;
    close(
        "area",
        ok("mass", k.mass_properties(made.id))?.area,
        area,
        1e-6,
    )
}

fn refuses(k: &mut dyn KernelAdapter) -> CaseResult {
    let (body, faces_of, [top, side1, side2]) = block(k)?;
    let end = plane_face(&faces_of, [1.0, 0.0, 0.0], 40.0)?;
    // Side faces that are not parallel.
    ensure(k.full_round(body, top, [side1, end]).is_err(), || {
        "a full round between non-parallel faces was accepted".to_owned()
    })?;
    // A curved (here: a missing, non-square) centre: the side faces as centre and side.
    ensure(k.full_round(body, side1, [side2, top]).is_err(), || {
        "a full round with a centre face that is not square to the sides was accepted".to_owned()
    })?;
    // A centre face narrower than the gap: the 10 mm wide end of an L whose sides are 30 apart.
    let corners: [[f64; 2]; 6] = [
        [0.0, 0.0],
        [30.0, 0.0],
        [30.0, 10.0],
        [10.0, 10.0],
        [10.0, 30.0],
        [0.0, 30.0],
    ];
    let l = extrude(k, &Profile::of(Loop::polygon(&corners, 0)), 10.0)?.id;
    let l_topology = topology(k, l)?;
    let narrow = plane_face(&l_topology, [1.0, 0.0, 0.0], 30.0)?;
    let low = plane_face(&l_topology, [0.0, -1.0, 0.0], 0.0)?;
    let high = plane_face(&l_topology, [0.0, 1.0, 0.0], 30.0)?;
    ensure(k.full_round(l, narrow, [low, high]).is_err(), || {
        "a full round with a centre face narrower than the gap was accepted".to_owned()
    })?;
    // Nothing was left behind: the block is still the block.
    close("volume", volume(k, body)?, 8000.0, 1e-9)
}

fn history(k: &mut dyn KernelAdapter) -> CaseResult {
    let (body, _, [top, side1, side2]) = block(k)?;
    let made = one(
        "full round",
        ok("full round", k.full_round(body, top, [side1, side2]))?,
    )?;
    let after = topology(k, made.id)?;
    ensure(made.history.faces.len() == after.faces.len(), || {
        "history and topology list different numbers of faces".to_owned()
    })?;
    let mut rounded = 0;
    for (index, face) in made.history.faces.iter().enumerate() {
        let from_top = face
            .origins
            .iter()
            .any(|o| matches!(o, Origin::InputFace { operand: 0, face } if *face == top));
        let cylinder = after.faces[index].surface.class() == "cylinder";
        ensure(from_top == cylinder, || {
            format!("face {index}: only the cylinder may come from the centre face")
        })?;
        if cylinder {
            rounded += 1;
            ensure(face.change == Change::Modified, || {
                format!("the rounded face is {:?}, not modified", face.change)
            })?;
        }
    }
    ensure(rounded == 1, || {
        format!("expected one rounded face, got {rounded}")
    })?;
    Ok(())
}
