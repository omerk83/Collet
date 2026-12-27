//! Sweeps with a twist or a guide curve, against closed forms.
#![allow(clippy::unwrap_used)]

use std::f64::consts::PI;

use collet_kernel_api::{
    KernelAdapter, Loop, PathSegment, Plane, Profile, SweepOptions, SweepPath,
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

/// Volume and face count of the one body, checked for validity.
fn sweep(
    k: &mut Box<dyn KernelAdapter>,
    profile: &Profile,
    path: Vec<PathSegment>,
    options: &SweepOptions,
) -> (f64, usize) {
    let out = k
        .sweep_with(
            profile,
            &Plane::XY,
            &SweepPath {
                from: [0.0, 0.0, 0.0],
                segments: path,
            },
            options,
        )
        .unwrap();
    assert_eq!(out.bodies.len(), 1);
    let id = out.bodies[0].id;
    let validity = k.check(id).unwrap();
    assert!(validity.valid && validity.closed, "{validity:?}");
    (
        k.mass_properties(id).unwrap().volume,
        k.topology(id).unwrap().faces.len(),
    )
}

fn close(got: f64, want: f64, relative: f64) {
    assert!(
        (got - want).abs() <= relative * want,
        "volume {got}, not {want}"
    );
}

fn square(half: f64) -> Profile {
    Profile::of(Loop::polygon(
        &[[-half, -half], [half, -half], [half, half], [-half, half]],
        0,
    ))
}

#[test]
fn twisted_sweeps_keep_their_cross_section() {
    let Some(mut k) = open() else {
        return;
    };
    // A 4 x 4 square, centred on the path: every cross-section is the square, so the volume
    // is 16 times the path's length, whatever the twist.
    let up = vec![PathSegment::Line {
        to: [0.0, 0.0, 20.0],
    }];
    for twist in [PI / 2.0, -PI / 2.0, 3.0 * PI] {
        let options = SweepOptions { twist, guide: None };
        let (volume, faces) = sweep(&mut k, &square(2.0), up.clone(), &options);
        close(volume, 320.0, 1e-5);
        assert_eq!(faces, 6, "twist {twist}");
    }
    // Along a quarter of a circle of radius 30 (by Pappus, for a centred section).
    let bend = vec![PathSegment::Arc {
        via: [30.0 - 30.0 * (PI / 4.0).cos(), 0.0, 30.0 * (PI / 4.0).sin()],
        to: [30.0, 0.0, 30.0],
    }];
    let options = SweepOptions {
        twist: PI / 2.0,
        guide: None,
    };
    let (volume, _) = sweep(&mut k, &square(2.0), bend, &options);
    close(volume, 16.0 * 30.0 * PI / 2.0, 1e-5);
}

#[test]
fn a_guide_curve_grows_the_profile() {
    let Some(mut k) = open() else {
        return;
    };
    // A circle of radius 2 along 20, with a guide that moves from 2 to 4 from the path: a
    // cone's frustum.
    let up = vec![PathSegment::Line {
        to: [0.0, 0.0, 20.0],
    }];
    let guide = SweepPath {
        from: [2.0, 0.0, 0.0],
        segments: vec![PathSegment::Line {
            to: [4.0, 0.0, 20.0],
        }],
    };
    let options = SweepOptions {
        twist: 0.0,
        guide: Some(guide),
    };
    let (volume, faces) = sweep(
        &mut k,
        &Profile::of(Loop::circle([0.0, 0.0], 2.0, 0)),
        up.clone(),
        &options,
    );
    close(volume, PI * 20.0 * (4.0 + 8.0 + 16.0) / 3.0, 1e-5);
    assert_eq!(faces, 3);

    // A guide that stops half way is refused.
    let short = SweepOptions {
        twist: 0.0,
        guide: Some(SweepPath {
            from: [2.0, 0.0, 0.0],
            segments: vec![PathSegment::Line {
                to: [3.0, 0.0, 10.0],
            }],
        }),
    };
    let profile = Profile::of(Loop::circle([0.0, 0.0], 2.0, 0));
    assert!(
        k.sweep_with(
            &profile,
            &Plane::XY,
            &SweepPath {
                from: [0.0, 0.0, 0.0],
                segments: up
            },
            &short
        )
        .is_err()
    );
}

#[test]
fn a_path_away_from_the_plane_origin_is_followed_where_it_is() {
    let Some(mut k) = open() else {
        return;
    };
    let profile = Profile::of(Loop::circle([40.0, 0.0], 2.0, 0));
    let path = SweepPath {
        from: [40.0, 0.0, 0.0],
        segments: vec![PathSegment::Line {
            to: [40.0, 0.0, 20.0],
        }],
    };
    let out = k.sweep(&profile, &Plane::XY, &path).unwrap();
    let mass = k.mass_properties(out.bodies[0].id).unwrap();
    close(mass.volume, PI * 4.0 * 20.0, 1e-6);
}

#[test]
fn a_centreline_loft_follows_its_path() {
    let Some(mut k) = open() else {
        return;
    };
    let circle = |x: f64, r: f64| Profile::of(Loop::circle([x, 0.0], r, 0));
    let top = |z: f64| Plane::new([0.0, 0.0, z], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]).unwrap();
    // Straight: a frustum.
    let up = SweepPath {
        from: [0.0, 0.0, 0.0],
        segments: vec![PathSegment::Line {
            to: [0.0, 0.0, 20.0],
        }],
    };
    let sections = [(circle(0.0, 2.0), Plane::XY), (circle(0.0, 4.0), top(20.0))];
    let out = k.loft_along(&sections, &up).unwrap();
    let id = out.bodies[0].id;
    let v = k.mass_properties(id).unwrap().volume;
    close(v, PI * 20.0 * 28.0 / 3.0, 1e-6);
    assert_eq!(k.topology(id).unwrap().faces.len(), 3);
    // A quarter circle of radius 30, from +Z to +X.
    let bend = SweepPath {
        from: [0.0, 0.0, 0.0],
        segments: vec![PathSegment::Arc {
            via: [30.0 - 30.0 * (PI / 4.0).cos(), 0.0, 30.0 * (PI / 4.0).sin()],
            to: [30.0, 0.0, 30.0],
        }],
    };
    let end = Plane::new([30.0, 0.0, 30.0], [0.0, 0.0, -1.0], [1.0, 0.0, 0.0]).unwrap();
    for r in [2.0, 4.0] {
        let sections = [(circle(0.0, 2.0), Plane::XY), (circle(0.0, r), end)];
        let out = k.loft_along(&sections, &bend).unwrap();
        let id = out.bodies[0].id;
        let validity = k.check(id).unwrap();
        assert!(validity.valid && validity.closed, "{validity:?}");
        let v = k.mass_properties(id).unwrap().volume;
        // A centred section of radius 2 to r, linearly along the arc (by Pappus).
        let want = PI * 30.0 * PI / 2.0 * (4.0 + 2.0 * r + r * r) / 3.0;
        close(v, want, 1e-5);
    }
}
