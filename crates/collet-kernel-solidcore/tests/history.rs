//! Derived history on blends where edges meet: every new face must be tied to exactly one
//! edge or corner, or the adapter must say that it does not know.
#![cfg(feature = "solidcore")]
#![allow(clippy::unwrap_used)]

use std::collections::BTreeSet;

use collet_kernel_api::{
    Axis, ChamferSpec, EdgeId, Extent, HistoryLevel, KernelAdapter, KernelError, Loop, Op, Origin,
    Plane, Profile, ResultBody, Surface, Topology,
};
use collet_kernel_solidcore::SolidcoreKernel;

fn block(k: &mut SolidcoreKernel) -> (ResultBody, Topology) {
    let out = k
        .extrude(
            &Profile::rectangle(40.0, 20.0),
            &Plane::XY,
            &Extent::blind(10.0),
        )
        .unwrap();
    let body = out.bodies.into_iter().next().unwrap();
    let topology = k.topology(body.id).unwrap();
    (body, topology)
}

/// How many faces come from an input face, an edge and a vertex, with the edges and vertices
/// named.
fn origins(body: &ResultBody) -> (usize, BTreeSet<EdgeId>, usize) {
    assert_eq!(body.history.level, HistoryLevel::Derived);
    let (mut faces, mut edges, mut corners) = (0, BTreeSet::new(), BTreeSet::new());
    for face in &body.history.faces {
        match face.origins.as_slice() {
            [Origin::InputFace { .. }] => faces += 1,
            [Origin::InputEdge { edge, .. }] => assert!(edges.insert(*edge), "{edge:?} twice"),
            [Origin::InputVertex { vertex, .. }] => {
                assert!(corners.insert(*vertex), "{vertex:?} twice");
            }
            other => panic!("unexpected origins {other:?}"),
        }
    }
    (faces, edges, corners.len())
}

#[test]
fn every_edge_of_a_block_rounded() {
    let mut k = SolidcoreKernel::new();
    let (body, topology) = block(&mut k);
    let all: Vec<(EdgeId, f64)> = (0..topology.edges.len())
        .map(|i| (EdgeId(i as u32), 1.0))
        .collect();
    assert_eq!(all.len(), 12);
    let out = k.fillet(body.id, &all).unwrap();
    let (faces, edges, corners) = origins(&out.bodies[0]);
    assert_eq!((faces, edges.len(), corners), (6, 12, 8));
    // Closed form: the block less 12 edge strips and 8 corners, plus the rounds.
    let (a, b, c, r) = (40.0, 20.0, 10.0, 1.0_f64);
    let pi = std::f64::consts::PI;
    let expected = a * b * c
        - (4.0 - pi) * r * r * ((a - 2.0 * r) + (b - 2.0 * r) + (c - 2.0 * r))
        - (8.0 - 4.0 / 3.0 * pi) * r.powi(3);
    let volume = k.mass_properties(out.bodies[0].id).unwrap().volume;
    assert!((volume - expected).abs() < 1e-6, "{volume} vs {expected}");
    assert!(k.check(out.bodies[0].id).unwrap().valid);
}

#[test]
fn two_rounds_that_share_a_face() {
    let mut k = SolidcoreKernel::new();
    let (body, topology) = block(&mut k);
    // An upright edge and an edge of the top that meets it.
    let upright = topology
        .edges
        .iter()
        .position(|e| (e.length - 10.0).abs() < 1e-9)
        .unwrap();
    let corner = topology.edges[upright]
        .vertices
        .iter()
        .find(|v| topology.vertices[v.0 as usize].point[2] > 5.0)
        .unwrap();
    let top = topology.vertices[corner.0 as usize]
        .edges
        .iter()
        .find(|e| e.0 as usize != upright)
        .unwrap();
    let picked = [(EdgeId(upright as u32), 2.0), (*top, 2.0)];
    let out = k.fillet(body.id, &picked).unwrap();
    let (_, edges, corners) = origins(&out.bodies[0]);
    assert_eq!(edges, picked.iter().map(|(e, _)| *e).collect());
    assert_eq!(corners, 0);
    assert!(k.check(out.bodies[0].id).unwrap().valid);
}

#[test]
fn a_chamfer_with_two_distances() {
    let mut k = SolidcoreKernel::new();
    let (body, topology) = block(&mut k);
    let upright = topology
        .edges
        .iter()
        .position(|e| (e.length - 10.0).abs() < 1e-9)
        .unwrap();
    let out = k
        .chamfer(
            body.id,
            &[(EdgeId(upright as u32), ChamferSpec::TwoDistances(1.0, 3.0))],
        )
        .unwrap();
    let (faces, edges, corners) = origins(&out.bodies[0]);
    assert_eq!((faces, edges.len(), corners), (6, 1, 0));
    let volume = k.mass_properties(out.bodies[0].id).unwrap().volume;
    assert!(
        (volume - (8000.0 - 0.5 * 1.0 * 3.0 * 10.0)).abs() < 1e-6,
        "{volume}"
    );
    // Mixed distances in one call are refused, not approximated.
    let other = topology
        .edges
        .iter()
        .rposition(|e| (e.length - 10.0).abs() < 1e-9)
        .unwrap();
    assert!(
        k.chamfer(
            body.id,
            &[
                (EdgeId(upright as u32), ChamferSpec::TwoDistances(1.0, 3.0)),
                (EdgeId(other as u32), ChamferSpec::Distance(1.0)),
            ],
        )
        .is_err()
    );
}

#[test]
fn turned_shaft_concave_fillet_is_refused_as_unsupported() {
    let mut k = SolidcoreKernel::new();
    let profile = Profile::of(Loop::polygon(
        &[
            [0.0, 0.0],
            [15.0, 0.0],
            [15.0, 6.0],
            [8.0, 6.0],
            [8.0, 40.0],
            [0.0, 40.0],
        ],
        0,
    ));
    let axis = Axis {
        origin: [0.0; 3],
        dir: Plane::XY.y(),
    };
    let shaft = k
        .revolve(&profile, &Plane::XY, &axis, std::f64::consts::TAU)
        .unwrap()
        .bodies
        .into_iter()
        .next()
        .unwrap();
    let topology = k.topology(shaft.id).unwrap();
    // The concave circular edge where the y = 6 shoulder plane meets the r = 8 cylinder.
    let step_edge = topology
        .edges
        .iter()
        .enumerate()
        .find_map(|(i, e)| {
            let [a, b] = e.faces.as_slice() else {
                return None;
            };
            let sa = &topology.faces[a.0 as usize].surface;
            let sb = &topology.faces[b.0 as usize].surface;
            let is_shoulder = |s: &Surface| {
                matches!(s, Surface::Plane { origin, .. } if (origin[1] - 6.0).abs() < 1e-6)
            };
            let is_shaft = |s: &Surface| {
                matches!(s, Surface::Cylinder { radius, .. } if (radius - 8.0).abs() < 1e-6)
            };
            ((is_shoulder(sa) && is_shaft(sb)) || (is_shoulder(sb) && is_shaft(sa)))
                .then_some(EdgeId(i as u32))
        })
        .expect("the concave shoulder edge of the turned shaft");
    let err = k
        .fillet(shaft.id, &[(step_edge, 2.0)])
        .expect_err("solidcore must refuse rather than return the unfilleted shaft");
    assert!(
        matches!(err, KernelError::Unsupported { op: Op::Fillet, .. }),
        "expected KernelError::Unsupported for Fillet, got {err:?}"
    );
}
