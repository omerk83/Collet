//! Sweep and loft (gaps D1 and D2 of docs/plan/kernel-gaps.md), against closed forms. Runs only
//! in a build with OCCT.
#![cfg(occt)]

use std::f64::consts::PI;

use collet_kernel_api::profile::Loop;
use collet_kernel_api::{
    FaceId, KernelAdapter, KernelError, PathSegment, Plane, Profile, Surface, SweepPath,
};
use collet_kernel_occt::OcctKernel;

fn count(kernel: &OcctKernel, body: collet_kernel_api::BodyId, name: &str) -> usize {
    let topology = kernel.topology(body).expect("topology");
    (0..topology.faces.len() as u32)
        .filter(|i| {
            topology
                .face(FaceId(*i))
                .is_some_and(|f| f.surface.class() == name)
        })
        .count()
}

fn near(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() <= 1e-4 * expected,
        "{actual} is not {expected}"
    );
}

/// The plane of a profile that starts a path heading along +x from the origin: sketch X is
/// world Y, sketch Y is world Z.
fn square_to_x() -> Plane {
    Plane {
        origin: [0.0; 3],
        x: [0.0, 1.0, 0.0],
        normal: [1.0, 0.0, 0.0],
    }
}

#[test]
fn a_circle_along_a_quarter_arc_is_a_quarter_torus() {
    let mut kernel = OcctKernel::new().expect("kernel");
    let (r, big) = (5.0, 30.0);
    let c = std::f64::consts::FRAC_1_SQRT_2;
    let path = SweepPath {
        from: [0.0, 0.0, 0.0],
        segments: vec![PathSegment::Arc {
            via: [big * c, big - big * c, 0.0],
            to: [big, big, 0.0],
        }],
    };
    let out = kernel
        .sweep(
            &Profile::of(Loop::circle([0.0, 0.0], r, 1)),
            &square_to_x(),
            &path,
        )
        .expect("sweep");
    let body = out.bodies[0].id;
    near(
        kernel.mass_properties(body).expect("mass").volume,
        PI * PI * r * r * big / 2.0,
    );
    assert_eq!(count(&kernel, body, "torus"), 1);
    assert_eq!(count(&kernel, body, "plane"), 2);
    let validity = kernel.check(body).expect("check");
    assert!(validity.valid && validity.closed);
    assert!(matches!(
        kernel
            .topology(body)
            .expect("topology")
            .face(FaceId(0))
            .map(|f| &f.surface),
        Some(Surface::Plane { .. } | Surface::Torus { .. })
    ));
}

#[test]
fn a_square_along_two_lines_and_a_tangent_arc() {
    let mut kernel = OcctKernel::new().expect("kernel");
    let c = std::f64::consts::FRAC_1_SQRT_2;
    let path = SweepPath {
        from: [0.0, 0.0, 0.0],
        segments: vec![
            PathSegment::Line {
                to: [20.0, 0.0, 0.0],
            },
            PathSegment::Arc {
                via: [20.0 + 15.0 * c, 15.0 - 15.0 * c, 0.0],
                to: [35.0, 15.0, 0.0],
            },
            PathSegment::Line {
                to: [35.0, 35.0, 0.0],
            },
        ],
    };
    let square = Profile::of(Loop::polygon(
        &[[-5.0, -5.0], [5.0, -5.0], [5.0, 5.0], [-5.0, 5.0]],
        0,
    ));
    let out = kernel.sweep(&square, &square_to_x(), &path).expect("sweep");
    let body = out.bodies[0].id;
    near(
        kernel.mass_properties(body).expect("mass").volume,
        100.0 * (40.0 + 15.0 * PI / 2.0),
    );
    // Four sides on each of three path pieces and two caps: the arc's sides are two
    // cylinders and two flat rings.
    assert_eq!(count(&kernel, body, "cylinder"), 2);
    assert_eq!(count(&kernel, body, "plane"), 12);
    assert!(kernel.check(body).expect("check").valid);
}

#[test]
fn a_bend_tighter_than_the_profile_fails_cleanly() {
    let mut kernel = OcctKernel::new().expect("kernel");
    let c = std::f64::consts::FRAC_1_SQRT_2;
    let big = 8.0;
    let path = SweepPath {
        from: [0.0, 0.0, 0.0],
        segments: vec![PathSegment::Arc {
            via: [big * c, big - big * c, 0.0],
            to: [big, big, 0.0],
        }],
    };
    let result = kernel.sweep(
        &Profile::of(Loop::circle([0.0, 0.0], 10.0, 1)),
        &square_to_x(),
        &path,
    );
    assert!(
        matches!(result, Err(KernelError::Failed { .. })),
        "{result:?}"
    );
    assert_eq!(kernel.body_count(), 0);
}

fn at_height(z: f64) -> Plane {
    Plane {
        origin: [0.0, 0.0, z],
        ..Plane::XY
    }
}

#[test]
fn a_ruled_loft_between_circles_is_a_cone_frustum() {
    let mut kernel = OcctKernel::new().expect("kernel");
    let disc = |r: f64| Profile::of(Loop::circle([0.0, 0.0], r, 1));
    let out = kernel
        .loft(
            &[(disc(20.0), at_height(0.0)), (disc(10.0), at_height(30.0))],
            true,
        )
        .expect("loft");
    let body = out.bodies[0].id;
    near(
        kernel.mass_properties(body).expect("mass").volume,
        PI * 30.0 / 3.0 * (400.0 + 200.0 + 100.0),
    );
    assert_eq!(count(&kernel, body, "cone"), 1);
    assert!(kernel.check(body).expect("check").valid);
}

#[test]
fn a_loft_between_squares_is_a_prismoid_and_coincident_sections_fail() {
    let mut kernel = OcctKernel::new().expect("kernel");
    let square = |h: f64| Profile::of(Loop::polygon(&[[-h, -h], [h, -h], [h, h], [-h, h]], 0));
    let out = kernel
        .loft(
            &[
                (square(20.0), at_height(0.0)),
                (square(10.0), at_height(30.0)),
            ],
            true,
        )
        .expect("loft");
    // Areas 1600 and 400, mean-proportional 800.
    near(
        kernel
            .mass_properties(out.bodies[0].id)
            .expect("mass")
            .volume,
        30.0 / 3.0 * (1600.0 + 400.0 + 800.0),
    );
    let flat = kernel.loft(
        &[
            (square(20.0), at_height(0.0)),
            (square(10.0), at_height(0.0)),
        ],
        true,
    );
    assert!(flat.is_err(), "sections in one plane make no solid");
}
