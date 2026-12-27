//! The box around a body, from its surfaces.
#![allow(clippy::unwrap_used)]

use collet_kernel_api::{Extent, KernelAdapter, Loop, Plane, Profile, shuffle::Shuffled};

#[test]
fn a_cylinder_has_a_tight_box() {
    let Some(kernel) = collet_kernel_occt::open() else {
        let required = std::env::var("COLLET_REQUIRE_KERNELS").unwrap_or_default();
        assert!(
            !required.split(',').any(|k| k.trim() == "occt"),
            "COLLET_REQUIRE_KERNELS names occt, but this build does not have it"
        );
        return;
    };
    let mut kernel = Shuffled::new(kernel, 1);
    let profile = Profile::of(Loop::circle([3.0, -2.0], 5.0, 0));
    let out = kernel
        .extrude(&profile, &Plane::XY, &Extent::blind(10.0))
        .unwrap();
    let (low, high) = kernel.bounds(out.bodies[0].id).unwrap();
    for (got, want) in low.iter().zip([-2.0, -7.0, 0.0]) {
        assert!((got - want).abs() < 1e-6, "{low:?}");
    }
    for (got, want) in high.iter().zip([8.0, 3.0, 10.0]) {
        assert!((got - want).abs() < 1e-6, "{high:?}");
    }
}
