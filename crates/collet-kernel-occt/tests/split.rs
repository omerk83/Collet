//! Split: a body cut in two along a plane (gap D3 of docs/plan/kernel-gaps.md). Runs only in
//! a build with OCCT.
#![cfg(occt)]

use collet_kernel_api::{Extent, FaceId, KernelAdapter, KernelError, Origin, Plane, Profile};
use collet_kernel_occt::OcctKernel;

#[test]
fn a_block_cut_in_two_gives_two_valid_pieces() {
    let mut kernel = OcctKernel::new().expect("kernel");
    // 40 (x) by 20 (y) by 10 (z), a corner at the origin.
    let body = kernel
        .extrude(
            &Profile::rectangle(40.0, 20.0),
            &Plane::XY,
            &Extent::blind(10.0),
        )
        .expect("block")
        .bodies[0]
        .id;
    // The plane x = 15 (pieces 15 and 25 across, volumes 3000 and 5000).
    let plane = Plane {
        origin: [15.0, 3.0, 4.0],
        normal: [1.0, 0.0, 0.0],
        ..Plane::XY
    };
    let out = kernel.split(body, &plane).expect("split");
    assert_eq!(out.bodies.len(), 2);
    let mut volumes: Vec<f64> = out
        .bodies
        .iter()
        .map(|b| kernel.mass_properties(b.id).expect("mass").volume)
        .collect();
    volumes.sort_by(f64::total_cmp);
    assert!((volumes[0] - 3000.0).abs() < 1e-6, "{volumes:?}");
    assert!((volumes[1] - 5000.0).abs() < 1e-6, "{volumes:?}");
    for piece in &out.bodies {
        let validity = kernel.check(piece.id).expect("check");
        assert!(validity.valid && validity.closed);
        // One new face of 200 mm2 (20 by 10) from the plane, on each piece.
        let topology = kernel.topology(piece.id).expect("topology");
        let from_plane: Vec<usize> = piece
            .history
            .faces
            .iter()
            .enumerate()
            .filter(|(_, f)| f.origins.iter().any(|o| matches!(o, Origin::Cap { .. })))
            .map(|(i, _)| i)
            .collect();
        assert_eq!(from_plane.len(), 1, "{:?}", piece.history);
        let area = topology
            .face(FaceId(from_plane[0] as u32))
            .expect("face")
            .area;
        assert!((area - 200.0).abs() < 1e-6, "{area}");
    }
}

#[test]
fn a_plane_that_misses_the_body_fails_cleanly() {
    let mut kernel = OcctKernel::new().expect("kernel");
    let body = kernel
        .extrude(
            &Profile::rectangle(40.0, 20.0),
            &Plane::XY,
            &Extent::blind(10.0),
        )
        .expect("block")
        .bodies[0]
        .id;
    let plane = Plane {
        origin: [100.0, 0.0, 0.0],
        normal: [1.0, 0.0, 0.0],
        ..Plane::XY
    };
    let err = kernel.split(body, &plane).expect_err("misses");
    assert!(matches!(err, KernelError::Failed { .. }), "{err}");
    assert_eq!(kernel.body_count(), 1);
}
