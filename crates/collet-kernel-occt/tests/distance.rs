//! Least distances between faces, edges, vertices and bodies, against what a box and a
//! cylinder give by hand.
#![allow(clippy::unwrap_used)]

use collet_kernel_api::{
    Extent, FaceId, Item, Loop, Plane, Profile, Surface, VertexId, shuffle::Shuffled,
};

#[test]
fn distances_between_items() {
    for seed in [None, Some(3u64)] {
        let Some(mut k) = collet_kernel_occt::open() else {
            return;
        };
        if let Some(seed) = seed {
            k = Box::new(Shuffled::new(k, seed));
        }
        let square = Loop::polygon(&[[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]], 0);
        let boxed = k
            .extrude(&Profile::of(square), &Plane::XY, &Extent::blind(10.0))
            .unwrap()
            .bodies[0]
            .id;
        let circle = Profile::of(Loop::circle([20.0, 5.0], 2.0, 0));
        let pin = k
            .extrude(&circle, &Plane::XY, &Extent::blind(5.0))
            .unwrap()
            .bodies[0]
            .id;

        let topology = k.topology(boxed).unwrap();
        let face = |n: [f64; 3]| {
            let at = topology.faces.iter().position(|f| {
                matches!(f.surface, Surface::Plane { normal, .. }
                    if (0..3).all(|a| (normal[a] - n[a]).abs() < 1e-9))
            });
            Item::Face(FaceId(at.unwrap() as u32))
        };
        let corner = topology
            .vertices
            .iter()
            .position(|v| v.point.iter().all(|c| c.abs() < 1e-9));
        let corner = Item::Vertex(VertexId(corner.unwrap() as u32));
        let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-7, "{a}, not {b}");

        // Parallel faces.
        let d = k
            .distance(
                (boxed, face([1.0, 0.0, 0.0])),
                (boxed, face([-1.0, 0.0, 0.0])),
            )
            .unwrap();
        near(d.value, 10.0);
        // A vertex and a face it is not on.
        let d = k
            .distance((boxed, corner), (boxed, face([0.0, 0.0, 1.0])))
            .unwrap();
        near(d.value, 10.0);
        near(d.b[2], 10.0);
        // Two bodies: the pin's wall is 8 from the box's side.
        let d = k.distance((boxed, Item::Body), (pin, Item::Body)).unwrap();
        near(d.value, 8.0);
        near(d.a[0], 10.0);
        near(d.b[0], 18.0);
    }
}
