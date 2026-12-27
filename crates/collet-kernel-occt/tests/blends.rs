//! Fillets and chamfers either give a valid solid or fail with a reason (R8-2). Runs only in a
//! build with OCCT.
#![cfg(occt)]

use collet_kernel_api::profile::Loop;
use collet_kernel_api::{
    BodyId, BoolOp, ChamferSpec, EdgeId, Extent, KernelAdapter, KernelError, Plane, Profile,
};
use collet_kernel_occt::OcctKernel;

fn block_and_tab(kernel: &mut OcctKernel, offset: f64) -> BodyId {
    let block = kernel
        .extrude(
            &Profile::rectangle(40.0, 40.0),
            &Plane::XY,
            &Extent::blind(10.0),
        )
        .expect("block")
        .bodies[0]
        .id;
    let tab = kernel
        .extrude(
            &Profile::of(Loop::circle([offset, 0.0], 8.0, 1)),
            &Plane {
                origin: [0.0, 0.0, 10.0],
                ..Plane::XY
            },
            &Extent::blind(10.0),
        )
        .expect("tab")
        .bodies[0]
        .id;
    kernel
        .boolean(BoolOp::Union, block, &[tab])
        .expect("union")
        .bodies[0]
        .id
}

fn circle_edges(kernel: &OcctKernel, body: BodyId) -> Vec<EdgeId> {
    let topology = kernel.topology(body).expect("topology");
    (0..topology.edges.len() as u32)
        .map(EdgeId)
        .filter(|e| {
            matches!(
                topology.edge(*e).map(|e| &e.curve),
                Some(collet_kernel_api::Curve::Circle { .. })
            )
        })
        .collect()
}

#[test]
fn a_blend_is_valid_or_an_error_with_a_reason() {
    for offset in [0.0, 8.0, 14.0, 16.0, 18.0, 20.0] {
        for radius in [0.2, 1.0, 3.0, 7.0] {
            let mut kernel = OcctKernel::new().expect("kernel");
            let body = block_and_tab(&mut kernel, offset);
            let edges = circle_edges(&kernel, body);
            let request: Vec<_> = edges.iter().map(|e| (*e, radius)).collect();
            match kernel.fillet(body, &request) {
                Ok(out) => {
                    for b in &out.bodies {
                        let v = kernel.check(b.id).expect("check");
                        assert!(
                            v.valid && v.closed,
                            "offset {offset} radius {radius}: {v:?}"
                        );
                    }
                }
                Err(KernelError::Failed { message, .. }) => {
                    println!("offset {offset} radius {radius}: {message}");
                    assert!(!message.contains("radius too large for the edge?"));
                }
                Err(other) => panic!("{other:?}"),
            }
            let chamfer: Vec<_> = edges
                .iter()
                .map(|e| (*e, ChamferSpec::Distance(radius)))
                .collect();
            if let Ok(out) = kernel.chamfer(body, &chamfer) {
                for b in &out.bodies {
                    let v = kernel.check(b.id).expect("check");
                    assert!(v.valid && v.closed, "chamfer {offset} {radius}: {v:?}");
                }
            }
        }
    }
}

/// Two cylinders whose surfaces cross: a big one lying down and a small one standing on its
/// side. The edge where they meet runs off the end of a face (round 6 note 7).
fn two_cylinders(kernel: &mut OcctKernel, offset: f64, below: f64) -> BodyId {
    let big = kernel
        .extrude(
            &Profile::of(Loop::circle([0.0, 0.0], 10.0, 1)),
            &Plane::XY,
            &Extent::blind(10.0),
        )
        .expect("big")
        .bodies[0]
        .id;
    let small = kernel
        .extrude(
            &Profile::of(Loop::circle([offset, 0.0], 4.0, 1)),
            &Plane {
                origin: [0.0, 0.0, 10.0 - below],
                ..Plane::XY
            },
            &Extent::blind(10.0 + below),
        )
        .expect("small")
        .bodies[0]
        .id;
    kernel
        .boolean(BoolOp::Union, big, &[small])
        .expect("union")
        .bodies[0]
        .id
}

#[test]
fn a_fillet_that_runs_off_a_face_is_honest() {
    let mut built = 0;
    let mut refused = 0;
    for offset in [0.0, 5.0, 7.0, 9.0, 10.0, 12.0] {
        for below in [0.0, 2.0] {
            for radius in [0.3, 1.0, 2.0] {
                let mut kernel = OcctKernel::new().expect("kernel");
                let body = two_cylinders(&mut kernel, offset, below);
                let edges = circle_edges(&kernel, body);
                let request: Vec<_> = edges.iter().map(|e| (*e, radius)).collect();
                match kernel.fillet(body, &request) {
                    Ok(out) => {
                        built += 1;
                        for b in &out.bodies {
                            let v = kernel.check(b.id).expect("check");
                            assert!(v.valid && v.closed, "{offset} {below} {radius}: {v:?}");
                        }
                    }
                    Err(KernelError::Failed { message, .. }) => {
                        refused += 1;
                        println!("{offset} {below} {radius}: {message}");
                        assert!(!message.contains("radius too large for the edge?"));
                    }
                    Err(other) => panic!("{other:?}"),
                }
            }
        }
    }
    println!("built {built}, refused {refused}");
}
