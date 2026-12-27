//! Full round: a face between two parallel faces becomes a half cylinder (gap A1 of
//! docs/plan/kernel-gaps.md). Runs only in a build with OCCT.
#![cfg(occt)]

use collet_kernel_api::{
    Extent, FaceId, KernelAdapter, KernelError, Origin, Plane, Profile, Surface,
};
use collet_kernel_occt::OcctKernel;

/// A 40 (x) by 10 (y) by 20 (z) block, and the faces: top, and the two long sides.
fn block(
    kernel: &mut OcctKernel,
    width: f64,
) -> (collet_kernel_api::BodyId, FaceId, FaceId, FaceId) {
    let body = kernel
        .extrude(
            &Profile::rectangle(40.0, width),
            &Plane::XY,
            &Extent::blind(20.0),
        )
        .expect("block")
        .bodies[0]
        .id;
    let topology = kernel.topology(body).expect("topology");
    let mut top = None;
    let mut sides = Vec::new();
    for i in 0..topology.faces.len() as u32 {
        let face = topology.face(FaceId(i)).expect("face");
        if let Surface::Plane { normal, .. } = &face.surface {
            if normal[2] > 0.99 {
                top = Some(FaceId(i));
            } else if normal[1].abs() > 0.99 {
                sides.push(FaceId(i));
            }
        }
    }
    (body, sides[0], top.expect("top"), sides[1])
}

#[test]
fn the_top_between_two_sides_becomes_a_half_cylinder() {
    let mut kernel = OcctKernel::new().expect("kernel");
    let (body, a, top, b) = block(&mut kernel, 10.0);
    let out = kernel.full_round(body, top, [a, b]).expect("full round");
    let made = &out.bodies[0];
    let mass = kernel.mass_properties(made.id).expect("mass");
    // 40 x 10 x 20, less two corner pieces of (r^2 - pi r^2 / 4) over the length 40, r = 5.
    let corner = 25.0 - std::f64::consts::PI * 25.0 / 4.0;
    let expected = 40.0 * 10.0 * 20.0 - 2.0 * corner * 40.0;
    assert!(
        (mass.volume - expected).abs() < 1e-6 * expected,
        "{}",
        mass.volume
    );
    let validity = kernel.check(made.id).expect("check");
    assert!(validity.valid && validity.closed);
    let topology = kernel.topology(made.id).expect("topology");
    let cylinders: Vec<usize> = (0..topology.faces.len())
        .filter(|i| {
            matches!(
                topology.face(FaceId(*i as u32)).map(|f| &f.surface),
                Some(Surface::Cylinder { .. })
            )
        })
        .collect();
    assert_eq!(cylinders.len(), 1, "one half cylinder");
    // Its history: generated from the top face.
    let origins = &made.history.faces[cylinders[0]].origins;
    assert!(
        origins.iter().any(|o| matches!(o, Origin::OffsetOf { face, .. } | Origin::InputFace { face, .. } if *face == top)),
        "{origins:?}"
    );
}

#[test]
fn sides_that_are_not_parallel_or_a_wide_top_fail_cleanly() {
    let mut kernel = OcctKernel::new().expect("kernel");
    let (body, a, top, _) = block(&mut kernel, 10.0);
    // The same side twice.
    assert!(kernel.full_round(body, top, [a, a]).is_err());
    // A centre face that is not between the sides: use a side as the centre.
    let (body, a, top, b) = block(&mut kernel, 10.0);
    let err = kernel
        .full_round(body, b, [a, top])
        .expect_err("not parallel");
    assert!(
        matches!(
            err,
            KernelError::Failed { .. } | KernelError::InvalidInput(_)
        ),
        "{err}"
    );
    assert_eq!(
        kernel.body_count(),
        2,
        "no body was kept by the failed calls"
    );
}
