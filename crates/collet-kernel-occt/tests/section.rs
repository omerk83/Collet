//! Faces cut by planes: the lines, circles and arcs of intersection curves.
#![allow(clippy::unwrap_used)]

use collet_kernel_api::{
    Extent, FaceId, KernelAdapter, Loop, Plane, Profile, SectionCurve, Surface,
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

fn plane(origin: [f64; 3], x: [f64; 3], normal: [f64; 3]) -> Plane {
    Plane::new(origin, x, normal).unwrap()
}

#[test]
fn faces_cut_by_planes() {
    let Some(mut k) = open() else {
        return;
    };
    // A cylinder of radius 5 along Z, 10 high.
    let body = k
        .extrude(
            &Profile::of(Loop::circle([0.0, 0.0], 5.0, 0)),
            &Plane::XY,
            &Extent::blind(10.0),
        )
        .unwrap()
        .bodies[0]
        .id;
    let topology = k.topology(body).unwrap();
    let side = (0..topology.faces.len())
        .map(|i| FaceId(i as u32))
        .find(|f| {
            matches!(
                topology.faces[f.0 as usize].surface,
                Surface::Cylinder { .. }
            )
        })
        .unwrap();

    // Square to the axis: one full circle, though the face has a seam.
    let cut = k
        .section(
            body,
            side,
            &plane([0.0, 0.0, 4.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
        )
        .unwrap();
    let [SectionCurve::Circle { center, radius, .. }] = cut[..] else {
        panic!("{cut:?}");
    };
    assert!((radius - 5.0).abs() < 1e-9 && (center[2] - 4.0).abs() < 1e-9);

    // Along the axis, 3 from it: two lines 10 long, 8 apart.
    let cut = k
        .section(
            body,
            side,
            &plane([3.0, 0.0, 0.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]),
        )
        .unwrap();
    assert_eq!(cut.len(), 2, "{cut:?}");
    for curve in &cut {
        let SectionCurve::Line { from, to } = curve else {
            panic!("{cut:?}");
        };
        assert!(((from[2] - to[2]).abs() - 10.0).abs() < 1e-9);
        assert!((from[1].abs() - 4.0).abs() < 1e-9);
    }

    // At an angle: an ellipse, which is not one of the three.
    let tilted = plane([0.0, 0.0, 5.0], [1.0, 0.0, 0.0], [0.0, -0.6, 0.8]);
    let cut = k.section(body, side, &tilted).unwrap();
    assert!(
        !cut.is_empty() && cut.iter().all(|c| *c == SectionCurve::Other),
        "{cut:?}"
    );

    // A plane that misses the face.
    let cut = k
        .section(
            body,
            side,
            &plane([0.0, 0.0, 20.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
        )
        .unwrap();
    assert!(cut.is_empty(), "{cut:?}");
}
