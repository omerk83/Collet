//! Shared checks for the conformance cases.

use std::collections::BTreeMap;

use crate::adapter::{BodyId, KResult, KernelAdapter, KernelError, OpOutput, ResultBody};
use crate::conformance::CaseResult;
use crate::geom::{P2, P3, Plane, V3, dot, norm, sub};
use crate::profile::{Extent, Loop, Profile};
use crate::topology::{Curve, EdgeId, Surface, Topology};

/// Turns a kernel error into a case failure that says what was being done.
pub(super) fn ok<T>(what: &str, result: KResult<T>) -> Result<T, String> {
    result.map_err(|e| match e {
        KernelError::Unsupported { .. } => {
            format!("{what}: a claimed operation answered unsupported ({e})")
        }
        other => format!("{what}: {other}"),
    })
}

pub(super) fn ensure(condition: bool, message: impl FnOnce() -> String) -> CaseResult {
    if condition { Ok(()) } else { Err(message()) }
}

/// `actual` within `relative` of `expected` (or absolutely, near zero).
pub(super) fn close(what: &str, actual: f64, expected: f64, relative: f64) -> CaseResult {
    let allowed = relative * expected.abs().max(1.0);
    ensure((actual - expected).abs() <= allowed, || {
        format!("{what}: expected {expected}, got {actual} (allowed error {allowed:e})")
    })
}

pub(super) fn close_point(what: &str, actual: P3, expected: P3, tolerance: f64) -> CaseResult {
    ensure(norm(sub(actual, expected)) <= tolerance, || {
        format!("{what}: expected {expected:?}, got {actual:?}")
    })
}

/// The single body of an output.
pub(super) fn one(what: &str, output: OpOutput) -> Result<ResultBody, String> {
    let count = output.bodies.len();
    let mut bodies = output.bodies.into_iter();
    match (bodies.next(), bodies.next()) {
        (Some(body), None) => Ok(body),
        _ => Err(format!("{what}: expected one body, got {count}")),
    }
}

/// Extrudes `profile` on the XY plane from 0 to `height` and returns the one body.
pub(super) fn extrude(
    k: &mut dyn KernelAdapter,
    profile: &Profile,
    height: f64,
) -> Result<ResultBody, String> {
    one(
        "extrude",
        ok(
            "extrude",
            k.extrude(profile, &Plane::XY, &Extent::blind(height)),
        )?,
    )
}

/// A box from `min` to `max`, as an extrude along Z of a rectangle on a plane at `min[2]`.
pub(super) fn block(k: &mut dyn KernelAdapter, min: P3, max: P3) -> Result<ResultBody, String> {
    let rectangle = Loop::polygon(
        &[
            [min[0], min[1]],
            [max[0], min[1]],
            [max[0], max[1]],
            [min[0], max[1]],
        ],
        0,
    );
    let plane = Plane {
        origin: [0.0, 0.0, min[2]],
        ..Plane::XY
    };
    let extent = Extent::blind(max[2] - min[2]);
    one(
        "extrude",
        ok(
            "extrude",
            k.extrude(&Profile::of(rectangle), &plane, &extent),
        )?,
    )
}

/// The 40 x 20 x 10 block most cases start from. Volume 8000.
pub(super) fn standard_block(k: &mut dyn KernelAdapter) -> Result<ResultBody, String> {
    extrude(k, &Profile::rectangle(40.0, 20.0), 10.0)
}

/// An L: 30 x 10 foot and 10 x 30 leg. Area 500. One concave corner at (10, 10).
pub(super) const L_POINTS: [P2; 6] = [
    [0.0, 0.0],
    [30.0, 0.0],
    [30.0, 10.0],
    [10.0, 10.0],
    [10.0, 30.0],
    [0.0, 30.0],
];

pub(super) fn volume(k: &dyn KernelAdapter, body: BodyId) -> Result<f64, String> {
    ok("mass properties", k.mass_properties(body)).map(|m| m.volume)
}

/// Checks volume and validity in one go.
pub(super) fn solid(
    k: &dyn KernelAdapter,
    body: BodyId,
    expected_volume: f64,
    relative: f64,
) -> CaseResult {
    close("volume", volume(k, body)?, expected_volume, relative)?;
    let validity = ok("check", k.check(body))?;
    ensure(validity.valid && validity.closed, || {
        format!(
            "the body is not a valid closed solid: {:?}",
            validity.issues
        )
    })
}

/// The topology, checked for internal consistency.
pub(super) fn topology(k: &dyn KernelAdapter, body: BodyId) -> Result<Topology, String> {
    let topology = ok("topology", k.topology(body))?;
    topology.check_consistency()?;
    Ok(topology)
}

/// How many faces of each surface class.
pub(super) fn classes(topology: &Topology) -> BTreeMap<&'static str, usize> {
    let mut counts = BTreeMap::new();
    for face in &topology.faces {
        *counts.entry(face.surface.class()).or_insert(0) += 1;
    }
    counts
}

/// Fails unless the faces are exactly `expected`, such as `[("plane", 6), ("cylinder", 1)]`.
pub(super) fn expect_classes(
    topology: &Topology,
    expected: &[(&'static str, usize)],
) -> CaseResult {
    let wanted: BTreeMap<&'static str, usize> = expected.iter().copied().collect();
    let found = classes(topology);
    ensure(found == wanted, || {
        format!("face classes: expected {wanted:?}, got {found:?}")
    })
}

/// The straight edges that run along `direction` (either way).
pub(super) fn edges_along(topology: &Topology, direction: V3) -> Vec<EdgeId> {
    topology
        .edges
        .iter()
        .enumerate()
        .filter(|(_, e)| matches!(e.curve, Curve::Line { dir } if dot(dir, direction).abs() > 1.0 - 1e-9))
        .map(|(i, _)| EdgeId(i as u32))
        .collect()
}

/// Distance of `point` from the plane of `surface`; `None` if the surface is not a plane.
pub(super) fn plane_distance(surface: &Surface, point: P3) -> Option<f64> {
    match surface {
        Surface::Plane { origin, normal } => Some(dot(sub(point, *origin), *normal).abs()),
        _ => None,
    }
}

/// Compares two topology descriptions index by index, with a tolerance on numbers.
pub(super) fn same_topology(a: &Topology, b: &Topology, tolerance: f64) -> CaseResult {
    ensure(
        (a.faces.len(), a.edges.len(), a.vertices.len())
            == (b.faces.len(), b.edges.len(), b.vertices.len()),
        || "the numbers of faces, edges or vertices differ".to_owned(),
    )?;
    for (i, (x, y)) in a.faces.iter().zip(&b.faces).enumerate() {
        ensure(
            x.surface.class() == y.surface.class() && x.loops == y.loops,
            || format!("face {i} differs in class or boundary"),
        )?;
        close(&format!("face {i} area"), x.area, y.area, tolerance)?;
        close_point(
            &format!("face {i} point"),
            x.point,
            y.point,
            tolerance.max(1e-9) * 1e3,
        )?;
    }
    for (i, (x, y)) in a.edges.iter().zip(&b.edges).enumerate() {
        ensure(x.faces == y.faces && x.vertices == y.vertices, || {
            format!("edge {i} differs in its faces or vertices")
        })?;
        close(&format!("edge {i} length"), x.length, y.length, tolerance)?;
    }
    for (i, (x, y)) in a.vertices.iter().zip(&b.vertices).enumerate() {
        close_point(
            &format!("vertex {i}"),
            x.point,
            y.point,
            tolerance.max(1e-9) * 1e3,
        )?;
    }
    Ok(())
}
