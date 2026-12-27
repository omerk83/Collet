//! Helical sweeps, against Pappus: a profile in a plane through the axis, carried by a screw
//! motion, fills its area times the way its centroid goes round the axis.
#![allow(clippy::unwrap_used)]

use std::f64::consts::PI;

use collet_kernel_api::{
    KernelAdapter, Loop, Plane, Profile,
    geom::{Axis, Helix},
};

fn open() -> Option<Box<dyn KernelAdapter>> {
    let kernel = collet_kernel_occt::open();
    if kernel.is_none() {
        let required = std::env::var("COLLET_REQUIRE_KERNELS").unwrap_or_default();
        assert!(
            !required.split(',').any(|k| k.trim() == "occt"),
            "COLLET_REQUIRE_KERNELS names occt, but this build does not have it"
        );
    }
    kernel
}

/// The plane through the Z axis in which sketch x is world X and sketch y is world Z.
fn meridian() -> Plane {
    Plane::new([0.0; 3], [1.0, 0.0, 0.0], [0.0, -1.0, 0.0]).unwrap()
}

const Z: Axis = Axis {
    origin: [0.0; 3],
    dir: [0.0, 0.0, 1.0],
};

fn volume(profile: &Profile, helix: Helix) -> (f64, usize) {
    let mut k = open().unwrap();
    let out = k.helix(profile, &meridian(), &Z, &helix).unwrap();
    assert_eq!(out.bodies.len(), 1);
    let id = out.bodies[0].id;
    let validity = k.check(id).unwrap();
    assert!(validity.valid && validity.closed, "{validity:?}");
    (
        k.mass_properties(id).unwrap().volume,
        k.topology(id).unwrap().faces.len(),
    )
}

#[test]
fn springs_and_thread_ridges_have_their_volume() {
    if open().is_none() {
        return;
    }
    // A wire of radius 1 on a coil of radius 8, five turns, either hand.
    let wire = Profile::of(Loop::circle([8.0, 0.0], 1.0, 0));
    for left in [false, true] {
        let helix = Helix {
            pitch: 4.0,
            turns: 5.0,
            left,
        };
        let (v, faces) = volume(&wire, helix);
        let want = PI * 2.0 * PI * 8.0 * 5.0;
        assert!((v - want).abs() < 1e-6 * want, "{v}, not {want}");
        assert_eq!(faces, 3);
    }
    // A trapezoid ridge like a thread's.
    let ridge = Profile::of(Loop::polygon(
        &[[5.0, 0.0], [6.0, 0.4], [6.0, 0.6], [5.0, 1.0]],
        0,
    ));
    let helix = Helix {
        pitch: 1.5,
        turns: 8.0,
        left: false,
    };
    let (v, faces) = volume(&ridge, helix);
    // Area 0.6, centroid 5 + (1.0 + 2 * 0.2) / (3 * (1.0 + 0.2)) from the axis.
    let want = 0.6 * 2.0 * PI * (5.0 + 1.4 / 3.6) * 8.0;
    assert!((v - want).abs() < 1e-6 * want, "{v}, not {want}");
    assert_eq!(faces, 6);

    // Turns that would run into each other are refused.
    let tight = Helix {
        pitch: 1.0,
        turns: 2.0,
        left: false,
    };
    let mut k = open().unwrap();
    assert!(k.helix(&ridge, &meridian(), &Z, &tight).is_err());
}
