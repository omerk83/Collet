//! Split a body by a plane (`Op::Split`, tier 2 and tier 4 history): 40x20x10 block split at
//! x = 10 (volumes 2000 & 6000) and x = 15 (volumes 3000 & 5000), each with a 200 mm^2 planar cut
//! face; missing plane refused cleanly; history preserved.

use super::helpers::*;
use super::{Case, CaseResult, Needs};
use crate::adapter::KernelAdapter;
use crate::caps::Op;
use crate::geom::Plane;
use crate::history::{CapEnd, Origin};
use crate::profile::{Extent, Profile};

/// The tier 2 cases, then the tier 4 ones.
pub(super) fn cases() -> (Vec<Case>, Vec<Case>) {
    let measure = Needs {
        ops: &[Op::Extrude, Op::Split, Op::MassProperties, Op::Check],
        ..Needs::default()
    };
    let history = Needs {
        ops: &[Op::Extrude, Op::Split],
        history: &[Op::Split],
        ..Needs::default()
    };
    let mut all = vec![
        Case {
            name: "split-block-by-plane",
            tier: 2,
            needs: measure,
            run: split_block_by_plane,
        },
        Case {
            name: "split-refuses-missing-plane",
            tier: 2,
            needs: measure,
            run: refuses_missing_plane,
        },
        Case {
            name: "history-split-block",
            tier: 4,
            needs: history,
            run: history_split_block,
        },
    ];
    let history = all.split_off(2);
    (all, history)
}

fn plane_at_x(x: f64) -> Plane {
    Plane::new([x, 0.0, 0.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]).expect("valid plane")
}

/// 40x20x10 block split at x = 10 (volumes 2000 & 6000) and x = 15 (volumes 3000 & 5000).
/// Each half is valid, closed, has 6 planar faces, and matches its exact surface area
/// (including the 20x10 = 200 mm^2 cut face).
fn split_block_by_plane(k: &mut dyn KernelAdapter) -> CaseResult {
    for (cut_x, want_small, want_large) in [(10.0, 2000.0, 6000.0), (15.0, 3000.0, 5000.0)] {
        let box_out = ok(
            "extrude",
            k.extrude(
                &Profile::rectangle(40.0, 20.0),
                &Plane::XY,
                &Extent::blind(10.0),
            ),
        )?;
        let target = one("extrude", box_out)?.id;
        let out = ok("split", k.split(target, &plane_at_x(cut_x)))?;
        if out.bodies.len() != 2 {
            return Err(format!(
                "split at x={cut_x}: expected 2 bodies, got {}",
                out.bodies.len()
            ));
        }
        let mut vols = Vec::new();
        for made in &out.bodies {
            let v = ok("check", k.check(made.id))?;
            if !(v.valid && v.closed) {
                return Err(format!("split body not valid/closed: {v:?}"));
            }
            let mass = ok("mass", k.mass_properties(made.id))?;
            vols.push((mass.volume, mass.area));
            let topo = topology(k, made.id)?;
            expect_classes(&topo, &[("plane", 6)])?;
        }
        vols.sort_by(|a, b| a.0.total_cmp(&b.0));
        close("small volume", vols[0].0, want_small, 1e-6)?;
        close("large volume", vols[1].0, want_large, 1e-6)?;
        // Surface area of each half confirms the 20x10 = 200 mm^2 cut face.
        let small_len = cut_x;
        let large_len = 40.0 - cut_x;
        let want_area_small = 2.0 * (small_len * 20.0 + small_len * 10.0 + 20.0 * 10.0);
        let want_area_large = 2.0 * (large_len * 20.0 + large_len * 10.0 + 20.0 * 10.0);
        close("small area", vols[0].1, want_area_small, 1e-6)?;
        close("large area", vols[1].1, want_area_large, 1e-6)?;
    }
    Ok(())
}

/// A plane at x = 50 misses a [0, 40] block and must fail cleanly.
fn refuses_missing_plane(k: &mut dyn KernelAdapter) -> CaseResult {
    let box_out = ok(
        "extrude",
        k.extrude(
            &Profile::rectangle(40.0, 20.0),
            &Plane::XY,
            &Extent::blind(10.0),
        ),
    )?;
    let target = one("extrude", box_out)?.id;
    match k.split(target, &plane_at_x(50.0)) {
        Err(_) => Ok(()),
        Ok(_) => Err("split with missing plane unexpectedly succeeded".to_owned()),
    }
}

/// Each split half has 5 faces continuing from the input body and 1 new cut face (CapEnd::End).
fn history_split_block(k: &mut dyn KernelAdapter) -> CaseResult {
    let box_out = ok(
        "extrude",
        k.extrude(
            &Profile::rectangle(40.0, 20.0),
            &Plane::XY,
            &Extent::blind(10.0),
        ),
    )?;
    let target = one("extrude", box_out)?.id;
    let out = ok("split", k.split(target, &plane_at_x(15.0)))?;
    if out.bodies.len() != 2 {
        return Err(format!("expected 2 bodies, got {}", out.bodies.len()));
    }
    for made in &out.bodies {
        let mut from_input = 0usize;
        let mut cut_caps = 0usize;
        for fh in &made.history.faces {
            for origin in &fh.origins {
                match origin {
                    Origin::InputFace { operand: 0, .. } => from_input += 1,
                    Origin::Cap { end: CapEnd::End } => cut_caps += 1,
                    other => return Err(format!("unexpected origin {other:?}")),
                }
            }
        }
        if (from_input, cut_caps) != (5, 1) {
            return Err(format!(
                "expected (5 input faces, 1 cut cap), got ({from_input}, {cut_caps})"
            ));
        }
    }
    Ok(())
}
