//! The swept-section blend against OpenCASCADE's own, over many shapes, edges and sizes:
//! wherever both build a solid, the two volumes must be the same. Runs only with OCCT.
#![cfg(occt)]

use collet_kernel_api::blend::{Section, blend_edge};
use collet_kernel_api::profile::Loop;
use collet_kernel_api::{
    BodyId, BoolOp, ChamferSpec, Curve2, EdgeId, EntityTag, Extent, KernelAdapter, Plane, Profile,
    Segment,
};
use collet_kernel_occt::OcctKernel;

fn polygon(k: &mut OcctKernel, points: &[[f64; 2]], depth: f64) -> BodyId {
    let outline = Profile::of(Loop::polygon(points, 0));
    let out = k.extrude(&outline, &Plane::XY, &Extent::blind(depth));
    out.expect("prism").bodies[0].id
}

fn boss(k: &mut OcctKernel, at: f64) -> BodyId {
    let plate = polygon(
        k,
        &[[-20.0, -15.0], [20.0, -15.0], [20.0, 15.0], [-20.0, 15.0]],
        6.0,
    );
    let circle = Profile::of(Loop::circle([at, 0.0], 6.0, 1));
    let top = Plane {
        origin: [0.0, 0.0, 6.0],
        ..Plane::XY
    };
    let tab = k
        .extrude(&circle, &top, &Extent::blind(8.0))
        .expect("tab")
        .bodies[0]
        .id;
    let joined = k.boolean(BoolOp::Union, plate, &[tab]).expect("union");
    joined.bodies[0].id
}

type Shape = fn(&mut OcctKernel) -> BodyId;

/// A prism of lines and arcs, for edges where a flat face meets a cylinder.
fn curved(k: &mut OcctKernel, curves: &[Curve2]) -> BodyId {
    let segments = curves
        .iter()
        .enumerate()
        .map(|(i, curve)| Segment {
            tag: EntityTag(i as u32),
            curve: curve.clone(),
        })
        .collect();
    let outline = Profile::of(Loop { segments });
    let out = k.extrude(&outline, &Plane::XY, &Extent::blind(8.0));
    out.expect("prism").bodies[0].id
}

fn line(from: [f64; 2], to: [f64; 2]) -> Curve2 {
    Curve2::Line { from, to }
}

fn arc(from: [f64; 2], to: [f64; 2], center: [f64; 2], ccw: bool) -> Curve2 {
    Curve2::Arc {
        from,
        to,
        center,
        ccw,
    }
}

const CURVED: &[&str] = &[
    "half disk",
    "segment of a disk",
    "rib on a disk",
    "bite out of a block",
];

const SHAPES: &[(&str, Shape)] = &[
    ("half disk", |k| {
        curved(
            k,
            &[
                line([-10.0, 0.0], [10.0, 0.0]),
                arc([10.0, 0.0], [-10.0, 0.0], [0.0, 0.0], true),
            ],
        )
    }),
    ("segment of a disk", |k| {
        curved(
            k,
            &[
                line([-8.0, 6.0], [8.0, 6.0]),
                arc([8.0, 6.0], [-8.0, 6.0], [0.0, 0.0], true),
            ],
        )
    }),
    ("rib on a disk", |k| {
        curved(
            k,
            &[
                arc([3.0, 4.0], [-3.0, 4.0], [0.0, 0.0], false),
                line([-3.0, 4.0], [-3.0, 14.0]),
                line([-3.0, 14.0], [3.0, 14.0]),
                line([3.0, 14.0], [3.0, 4.0]),
            ],
        )
    }),
    ("bite out of a block", |k| {
        curved(
            k,
            &[
                line([0.0, 0.0], [20.0, 0.0]),
                line([20.0, 0.0], [20.0, 12.0]),
                line([20.0, 12.0], [15.0, 12.0]),
                arc([15.0, 12.0], [5.0, 12.0], [10.0, 12.0], false),
                line([5.0, 12.0], [0.0, 12.0]),
                line([0.0, 12.0], [0.0, 0.0]),
            ],
        )
    }),
    ("box", |k| {
        polygon(k, &[[0.0, 0.0], [12.0, 0.0], [12.0, 7.0], [0.0, 7.0]], 5.0)
    }),
    ("ell", |k| {
        let points = [
            [0.0, 0.0],
            [20.0, 0.0],
            [20.0, 6.0],
            [8.0, 6.0],
            [8.0, 18.0],
            [0.0, 18.0],
        ];
        polygon(k, &points, 9.0)
    }),
    ("slanted", |k| {
        let points = [
            [0.0, 0.0],
            [20.0, 0.0],
            [14.0, 8.0],
            [6.0, 11.0],
            [-3.0, 7.0],
        ];
        polygon(k, &points, 6.0)
    }),
    ("steps", |k| {
        let points = [
            [0.0, 0.0],
            [30.0, 0.0],
            [30.0, 12.0],
            [20.0, 12.0],
            [20.0, 4.0],
            [8.0, 4.0],
            [8.0, 6.0],
            [0.0, 6.0],
        ];
        polygon(k, &points, 7.0)
    }),
    ("boss", |k| boss(k, 0.0)),
    ("boss near a side", |k| boss(k, 12.0)),
];

#[test]
fn a_swept_blend_is_the_kernels_blend() {
    let (mut both, mut only_swept, mut only_kernel) = (0, 0, 0);
    let mut differ = Vec::new();
    for (name, shape) in SHAPES {
        let mut probe = OcctKernel::new().expect("kernel");
        let body = shape(&mut probe);
        let edges = probe.topology(body).expect("topology").edges.len() as u32;
        for edge in (0..edges).map(EdgeId) {
            for size in [0.4, 1.5, 3.0, 6.5, 11.0] {
                for chamfer in [false, true] {
                    let mut k = OcctKernel::new().expect("kernel").without_own_blends();
                    let body = shape(&mut k);
                    let section = if chamfer {
                        Section::Chamfer(size, size)
                    } else {
                        Section::Fillet(size)
                    };
                    let native = if chamfer {
                        k.chamfer(body, &[(edge, ChamferSpec::Distance(size))])
                    } else {
                        k.fillet(body, &[(edge, size)])
                    };
                    let swept = blend_edge(&mut k, body, edge, section);
                    let volume = |out: &collet_kernel_api::OpOutput| {
                        let id = out.bodies[0].id;
                        let valid = k.check(id).expect("check");
                        assert!(valid.valid && valid.closed, "{name} {edge:?} {size}");
                        k.mass_properties(id).expect("mass").volume
                    };
                    // Where a blend meets a cylinder the volumes are integrated over a
                    // fitted curve, good to a few millionths.
                    let tolerance = if CURVED.contains(name) { 1e-5 } else { 1e-6 };
                    match (native, swept) {
                        (Ok(a), Ok(b)) => {
                            both += 1;
                            let (a, b) = (volume(&a), volume(&b));
                            if (a - b).abs() > tolerance * a {
                                differ.push(format!(
                                    "{name} {edge:?} size {size} chamfer {chamfer}: {a} {b}"
                                ));
                            }
                        }
                        (Err(_), Ok(b)) => {
                            only_swept += 1;
                            volume(&b);
                        }
                        (Ok(_), Err(_)) => only_kernel += 1,
                        (Err(_), Err(_)) => {}
                    }
                }
            }
        }
    }
    println!("both {both}, only swept {only_swept}, only the kernel {only_kernel}");
    for line in &differ {
        println!("{line}");
    }
    assert!(differ.is_empty(), "{} blends differ", differ.len());
    assert!(both > 100 && only_swept > 20, "{both} {only_swept}");
}
