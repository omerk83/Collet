//! Tier 2: booleans, including coincident faces, nothing left and a split body.

use std::f64::consts::PI;

use super::helpers::*;
use super::{Case, CaseResult, Needs};
use crate::adapter::{BoolOp, KernelAdapter};
use crate::caps::Op;
use crate::geom::Plane;
use crate::profile::{Extent, Loop, Profile};

pub(super) fn cases() -> Vec<Case> {
    let needs = Needs {
        ops: &[Op::Extrude, Op::Boolean, Op::MassProperties, Op::Check],
        ..Needs::default()
    };
    let with_arcs = Needs {
        arcs: true,
        ..needs
    };
    vec![
        Case {
            name: "subtract-through",
            tier: 2,
            needs,
            run: subtract_through,
        },
        Case {
            name: "inclusion-exclusion",
            tier: 2,
            needs,
            run: inclusion_exclusion,
        },
        Case {
            name: "union-coincident-face",
            tier: 2,
            needs,
            run: union_coincident_face,
        },
        Case {
            name: "subtract-everything",
            tier: 2,
            needs,
            run: subtract_everything,
        },
        Case {
            name: "subtract-disjoint",
            tier: 2,
            needs,
            run: subtract_disjoint,
        },
        Case {
            name: "subtract-splits-body",
            tier: 2,
            needs,
            run: subtract_splits_body,
        },
        Case {
            name: "cylinder-hole",
            tier: 2,
            needs: with_arcs,
            run: cylinder_hole,
        },
    ]
}

fn subtract_through(k: &mut dyn KernelAdapter) -> CaseResult {
    let target = standard_block(k)?.id;
    let tool = block(k, [15.0, 5.0, -5.0], [25.0, 15.0, 15.0])?.id;
    let result = one(
        "subtract",
        ok("subtract", k.boolean(BoolOp::Subtract, target, &[tool]))?,
    )?;
    solid(k, result.id, 8000.0 - 1000.0, 1e-9)?;
    expect_classes(&topology(k, result.id)?, &[("plane", 10)])
}

fn inclusion_exclusion(k: &mut dyn KernelAdapter) -> CaseResult {
    let a = standard_block(k)?.id;
    let b = block(k, [20.0, 10.0, 5.0], [60.0, 30.0, 15.0])?.id;
    let union = one("union", ok("union", k.boolean(BoolOp::Union, a, &[b]))?)?;
    let common = one(
        "intersect",
        ok("intersect", k.boolean(BoolOp::Intersect, a, &[b]))?,
    )?;
    solid(k, common.id, 20.0 * 10.0 * 5.0, 1e-9)?;
    solid(k, union.id, 8000.0 + 8000.0 - 1000.0, 1e-9)?;
    // |A ∪ B| + |A ∩ B| = |A| + |B|, whatever the shapes.
    close(
        "union + intersection",
        volume(k, union.id)? + volume(k, common.id)?,
        volume(k, a)? + volume(k, b)?,
        1e-9,
    )
}

fn union_coincident_face(k: &mut dyn KernelAdapter) -> CaseResult {
    let a = standard_block(k)?.id;
    let b = block(k, [40.0, 0.0, 0.0], [60.0, 20.0, 10.0])?.id;
    let union = one("union", ok("union", k.boolean(BoolOp::Union, a, &[b]))?)?;
    solid(k, union.id, 12000.0, 1e-9)
}

fn subtract_everything(k: &mut dyn KernelAdapter) -> CaseResult {
    let target = standard_block(k)?.id;
    let tool = block(k, [-1.0, -1.0, -1.0], [41.0, 21.0, 11.0])?.id;
    let output = ok("subtract", k.boolean(BoolOp::Subtract, target, &[tool]))?;
    ensure(output.bodies.is_empty(), || {
        format!(
            "nothing is left, but {} bodies came back",
            output.bodies.len()
        )
    })
}

fn subtract_disjoint(k: &mut dyn KernelAdapter) -> CaseResult {
    let target = standard_block(k)?.id;
    let tool = block(k, [100.0, 100.0, 100.0], [110.0, 110.0, 110.0])?.id;
    let result = one(
        "subtract",
        ok("subtract", k.boolean(BoolOp::Subtract, target, &[tool]))?,
    )?;
    solid(k, result.id, 8000.0, 1e-9)?;
    expect_classes(&topology(k, result.id)?, &[("plane", 6)])
}

fn subtract_splits_body(k: &mut dyn KernelAdapter) -> CaseResult {
    let target = standard_block(k)?.id;
    let slab = block(k, [10.0, -1.0, -1.0], [15.0, 21.0, 11.0])?.id;
    let output = ok("subtract", k.boolean(BoolOp::Subtract, target, &[slab]))?;
    ensure(output.bodies.len() == 2, || {
        format!(
            "cutting the block in two gives two bodies, got {}",
            output.bodies.len()
        )
    })?;
    let mut volumes = Vec::new();
    for body in &output.bodies {
        volumes.push(volume(k, body.id)?);
        ensure(
            body.history.faces.len() == topology(k, body.id)?.faces.len(),
            || "each piece needs one history entry per face".to_owned(),
        )?;
    }
    volumes.sort_by(f64::total_cmp);
    close("smaller piece", volumes[0], 10.0 * 200.0, 1e-9)?;
    close("larger piece", volumes[1], 25.0 * 200.0, 1e-9)
}

fn cylinder_hole(k: &mut dyn KernelAdapter) -> CaseResult {
    let target = standard_block(k)?.id;
    let circle = Profile::of(Loop::circle([20.0, 10.0], 5.0, 0));
    let plane = Plane {
        origin: [0.0, 0.0, -5.0],
        ..Plane::XY
    };
    let tool = one(
        "extrude",
        ok("extrude", k.extrude(&circle, &plane, &Extent::blind(20.0)))?,
    )?;
    let result = one(
        "subtract",
        ok("subtract", k.boolean(BoolOp::Subtract, target, &[tool.id]))?,
    )?;
    solid(k, result.id, (800.0 - 25.0 * PI) * 10.0, 1e-9)?;
    expect_classes(&topology(k, result.id)?, &[("plane", 6), ("cylinder", 1)])
}
