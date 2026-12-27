//! Shell of a box whose top edges were filleted first (issue 267).
#![allow(clippy::unwrap_used)]

use collet_kernel_api::{Extent, FaceId, Loop, Plane, Profile, Surface};
use std::f64::consts::PI;

/// What the fillets of radius `r` take off two top edges of lengths `a` and `b` that meet.
fn taken(r: f64, a: f64, b: f64) -> f64 {
    r * r * (1.0 - PI / 4.0) * (a + b) - r * r * r * (5.0 / 3.0 - PI / 2.0)
}

#[test]
fn shell_after_fillet() {
    let Some(mut k) = collet_kernel_occt::open() else {
        return;
    };
    let outline = Loop::polygon(&[[0.0, 0.0], [40.0, 0.0], [40.0, 30.0], [0.0, 30.0]], 0);
    let body = k
        .extrude(&Profile::of(outline), &Plane::XY, &Extent::blind(10.0))
        .unwrap()
        .bodies[0]
        .id;
    // The top edges at x = 0 and y = 0 (they share a corner).
    let topology = k.topology(body).unwrap();
    let edges: Vec<_> = (0..topology.edges.len())
        .filter(|&i| {
            let m = topology.edges[i].midpoint;
            (m[2] - 10.0).abs() < 1e-9 && (m[0].abs() < 1e-9 || m[1].abs() < 1e-9)
        })
        .map(|i| (collet_kernel_api::EdgeId(i as u32), 2.0))
        .collect();
    assert_eq!(edges.len(), 2);
    let filleted = k.fillet(body, &edges).unwrap().bodies[0].id;
    let whole = 12000.0 - taken(2.0, 40.0, 30.0);

    let topology = k.topology(filleted).unwrap();
    let planar: Vec<(FaceId, [f64; 3])> = topology
        .faces
        .iter()
        .enumerate()
        .filter_map(|(i, f)| match f.surface {
            Surface::Plane { normal, .. } => Some((FaceId(i as u32), normal)),
            _ => None,
        })
        .collect();
    assert_eq!(planar.len(), 6);
    let facing = |n: [f64; 3]| {
        let close = |m: &[f64; 3]| (0..3).all(|a| (m[a] - n[a]).abs() < 1e-9);
        planar.iter().find(|(_, m)| close(m)).unwrap().0
    };
    let mut shell = |open: &[FaceId], t: f64| {
        let id = k.shell(filleted, open, t).ok()?.bodies[0].id;
        assert!(k.check(id).unwrap().valid);
        Some(k.mass_properties(id).unwrap().volume)
    };
    let close = |a: Option<f64>, b: f64| assert!((a.unwrap() - b).abs() < 1e-3, "{a:?} {b}");

    // The inside of a wall of 1: a box with the two edges rounded at radius 1.
    let cavity = 38.0 * 28.0 * 8.0 - taken(1.0, 38.0, 28.0);
    // No opening.
    close(shell(&[], 1.0), whole - cavity);
    // Open underneath, away from the fillets: the cavity runs out through the bottom.
    close(
        shell(&[facing([0.0, 0.0, -1.0])], 1.0),
        whole - cavity - 38.0 * 28.0,
    );
    // Open on top, where the fillets run into the opened face: the hole is the face drawn in
    // by the wall.
    close(
        shell(&[facing([0.0, 0.0, 1.0])], 1.0),
        whole - cavity - 36.0 * 26.0,
    );

    // Every side can be opened, and what comes back is hollow, never the body unchanged.
    for &(face, _) in &planar {
        for t in [1.0, 1.9] {
            let wall = shell(&[face], t).unwrap();
            assert!(wall > 1000.0 && wall < whole - 4000.0, "{wall}");
        }
        // Past the fillet radius there may be no wall; a result is still a hollow one.
        for t in [2.0, 3.0] {
            if let Some(wall) = shell(&[face], t) {
                assert!(wall < whole - 1000.0, "{wall}");
            }
        }
        assert_eq!(shell(&[face], 100.0), None);
    }
}
