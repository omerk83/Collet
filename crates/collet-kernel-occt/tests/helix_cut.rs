//! A helical groove cut into a rod that it runs out of at both ends (the thread's cut).
//! OpenCASCADE's boolean used to hand such a cut back unchanged or empty, depending on the angle
//! the helix starts at.
#![allow(clippy::unwrap_used)]

use collet_kernel_api::{
    BoolOp, Extent, Loop, Plane, Profile, TessTol,
    geom::{Axis, Helix},
};

#[test]
fn a_groove_cuts_from_any_start_angle() {
    let Some(mut k) = collet_kernel_occt::open() else {
        return;
    };
    // An M10 x 1.5 groove, its mouth a little outside the rod.
    let p = 1.5_f64;
    let (depth, over) = (0.541_265_877 * p, 0.05 * p);
    let wide = 7.0 / 8.0 * p + 2.0 * over / 3f64.sqrt();
    let (outer, deep) = (5.0 + over, 5.0 - depth);
    let mid = -1.5 + wide / 2.0;
    let profile = Profile::of(Loop::polygon(
        &[
            [outer, mid - wide / 2.0],
            [deep, mid - p / 8.0],
            [deep, mid + p / 8.0],
            [outer, mid + wide / 2.0],
        ],
        0,
    ));
    let axis = Axis {
        origin: [0.0; 3],
        dir: [0.0, 0.0, 1.0],
    };
    let base = Plane::new([0.0, 0.0, 2.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]).unwrap();
    let mut volumes = Vec::new();
    for angle in [0.0_f64, 45.0, 90.0, 225.0] {
        let (s, c) = angle.to_radians().sin_cos();
        let plane = Plane::new([0.0; 3], [c, s, 0.0], [s, -c, 0.0]).unwrap();
        let helix = Helix {
            pitch: p,
            turns: 15.0,
            left: false,
        };
        let tool = k.helix(&profile, &plane, &axis, &helix).unwrap().bodies[0].id;
        let circle = Profile::of(Loop::circle([0.0, 0.0], 5.0, 0));
        let rod = k
            .extrude(&circle, &base, &Extent::blind(15.0))
            .unwrap()
            .bodies[0]
            .id;
        let cut = k.boolean(BoolOp::Subtract, rod, &[tool]).unwrap();
        assert_eq!(cut.bodies.len(), 1, "angle {angle}");
        let id = cut.bodies[0].id;
        assert!(k.check(id).unwrap().valid);
        volumes.push(k.mass_properties(id).unwrap().volume);
        // Every face of the result is meshed.
        let faces = k.topology(id).unwrap().faces.len();
        let mesh = k.tessellate(id, &TessTol::default()).unwrap();
        assert!((0..faces).all(|f| mesh.triangle_face.iter().any(|t| t.0 as usize == f)));
    }
    // The groove takes about 0.71 mm2 round a circle of radius 4.65, over 10 turns of rod.
    let full = std::f64::consts::PI * 25.0 * 15.0;
    for v in volumes {
        assert!((full - v - 201.0).abs() < 2.0, "{}", full - v);
    }
}
