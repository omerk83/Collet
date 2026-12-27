//! Tier 3: fillets and chamfers with closed-form volumes.

use std::f64::consts::PI;

use super::helpers::*;
use super::{Case, CaseResult, Needs};
use crate::adapter::{ChamferSpec, KernelAdapter};
use crate::caps::Op;
use crate::topology::Surface;

pub(super) fn cases() -> Vec<Case> {
    let fillet = Needs {
        ops: &[Op::Extrude, Op::Fillet, Op::MassProperties, Op::Check],
        ..Needs::default()
    };
    let chamfer = Needs {
        ops: &[Op::Extrude, Op::Chamfer, Op::MassProperties, Op::Check],
        ..Needs::default()
    };
    vec![
        Case {
            name: "fillet-upright-edges",
            tier: 3,
            needs: fillet,
            run: fillet_upright_edges,
        },
        Case {
            name: "chamfer-upright-edges",
            tier: 3,
            needs: chamfer,
            run: chamfer_upright_edges,
        },
    ]
}

fn fillet_upright_edges(k: &mut dyn KernelAdapter) -> CaseResult {
    let body = standard_block(k)?.id;
    let edges = edges_along(&topology(k, body)?, [0.0, 0.0, 1.0]);
    ensure(edges.len() == 4, || {
        format!("a block has 4 upright edges, found {}", edges.len())
    })?;
    let radius = 2.0;
    let request: Vec<_> = edges.iter().map(|e| (*e, radius)).collect();
    let result = one("fillet", ok("fillet", k.fillet(body, &request))?)?;
    // Each corner loses a square minus a quarter disc, over the full height.
    let removed = 4.0 * (radius * radius - PI * radius * radius / 4.0) * 10.0;
    solid(k, result.id, 8000.0 - removed, 1e-9)?;
    let topology = topology(k, result.id)?;
    expect_classes(&topology, &[("plane", 6), ("cylinder", 4)])?;
    for face in &topology.faces {
        if let Surface::Cylinder { radius: r, .. } = face.surface {
            close("fillet radius", r, radius, 1e-9)?;
        }
    }
    Ok(())
}

fn chamfer_upright_edges(k: &mut dyn KernelAdapter) -> CaseResult {
    let body = standard_block(k)?.id;
    let edges = edges_along(&topology(k, body)?, [0.0, 0.0, 1.0]);
    let request: Vec<_> = edges
        .iter()
        .map(|e| (*e, ChamferSpec::Distance(2.0)))
        .collect();
    let result = one("chamfer", ok("chamfer", k.chamfer(body, &request))?)?;
    // Each corner loses a right triangle with legs of 2, over the full height.
    solid(k, result.id, 8000.0 - 4.0 * 2.0 * 10.0, 1e-9)?;
    expect_classes(&topology(k, result.id)?, &[("plane", 10)])
}
