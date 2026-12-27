//! Kernel stress table: every operation on a fixed set of shapes, checked against closed
//! forms. A case is `exact`, `refused` (the kernel said no, with a reason), `WRONG` (a solid
//! with another volume) or `INVALID`. The test fails on `WRONG` and `INVALID`, and on any
//! change of the list of refusals, so a fixed limit is recorded and a new one is caught.
//! `cargo test -p collet-kernel-occt --test stress -- --nocapture` prints the table.
#![cfg(occt)]

use std::f64::consts::PI;

use collet_kernel_api::blend::{Section, blend_edge, blend_edges, blend_faces};
use collet_kernel_api::geom::unit;
use collet_kernel_api::profile::{Loop, Region};
use collet_kernel_api::{
    Axis, BodyId, BoolOp, ChamferSpec, Curve, EdgeId, Extent, FaceId, KResult, KernelAdapter,
    OpOutput, PathSegment, Plane, Profile, Surface, SweepPath, Transform,
};
use collet_kernel_occt::OcctKernel;

/// Cases the kernel refuses today. Shrink it when a limit is fixed.
const REFUSED: &[&str] = &[
    // Both rims of the overhang at once: the two blends meet at a corner.
    "fillet: boss against the plate side, runs off",
    // A correct refusal: a 6 mm wall does not fit in a 10 mm box.
    "shell: wall thicker than the part",
    // A correct refusal: the blend would also cut the next step.
    "swept: would cut another feature",
    // A correct refusal: the blend would cross a gap and cut the other ledge.
    "swept: would cross a gap to another ledge",
    // A correct refusal: the radius would reach the far side of a slot.
    "fillet: would reach across a slot",
    // A correct refusal: the round would leave part of the chamfer.
    "face fillet: chamfer deeper than the round",
];

fn one(out: KResult<OpOutput>) -> KResult<BodyId> {
    out.map(|o| o.bodies[0].id)
}

fn plane_z(z: f64) -> Plane {
    Plane {
        origin: [0.0, 0.0, z],
        ..Plane::XY
    }
}

/// The XZ plane: sketch X along X, sketch Y along Z, normal -Y.
const XZ: Plane = Plane {
    origin: [0.0; 3],
    x: [1.0, 0.0, 0.0],
    normal: [0.0, -1.0, 0.0],
};

fn boxed(k: &mut OcctKernel, at: [f64; 3], size: [f64; 3]) -> BodyId {
    let [x, y, z] = at;
    let [a, b, c] = size;
    let outline = Loop::polygon(&[[x, y], [x + a, y], [x + a, y + b], [x, y + b]], 0);
    one(k.extrude(&Profile::of(outline), &plane_z(z), &Extent::blind(c))).expect("box")
}

fn cylinder(k: &mut OcctKernel, center: [f64; 2], z: f64, r: f64, h: f64) -> BodyId {
    let outline = Loop::circle(center, r, 1);
    one(k.extrude(&Profile::of(outline), &plane_z(z), &Extent::blind(h))).expect("cylinder")
}

/// A polygon in the XZ plane (x, z), extruded `depth` towards -Y.
fn prism_xz(k: &mut OcctKernel, points: &[[f64; 2]], depth: f64) -> BodyId {
    let outline = Loop::polygon(points, 0);
    one(k.extrude(&Profile::of(outline), &XZ, &Extent::blind(depth))).expect("prism")
}

/// The edge whose midpoint is nearest `p`.
fn edge_near(k: &OcctKernel, body: BodyId, p: [f64; 3]) -> EdgeId {
    let t = k.topology(body).expect("topology");
    let d = |i: usize| {
        let m = t.edges[i].midpoint;
        (0..3).map(|a| (m[a] - p[a]).powi(2)).sum::<f64>()
    };
    let best = (0..t.edges.len())
        .min_by(|a, b| d(*a).total_cmp(&d(*b)))
        .expect("edges");
    EdgeId(best as u32)
}

fn all_edges(k: &OcctKernel, body: BodyId) -> Vec<EdgeId> {
    let t = k.topology(body).expect("topology");
    (0..t.edges.len() as u32).map(EdgeId).collect()
}

fn circles_at(k: &OcctKernel, body: BodyId, z: f64) -> Vec<EdgeId> {
    let t = k.topology(body).expect("topology");
    all_edges(k, body)
        .into_iter()
        .filter(|e| {
            let edge = &t.edges[e.0 as usize];
            matches!(edge.curve, Curve::Circle { .. }) && (edge.midpoint[2] - z).abs() < 1e-6
        })
        .collect()
}

fn faces_where(k: &OcctKernel, body: BodyId, keep: impl Fn([f64; 3]) -> bool) -> Vec<FaceId> {
    let t = k.topology(body).expect("topology");
    (0..t.faces.len() as u32)
        .map(FaceId)
        .filter(|f| match t.faces[f.0 as usize].surface {
            Surface::Plane { normal, .. } => keep(normal),
            _ => false,
        })
        .collect()
}

fn fillet_at(k: &mut OcctKernel, body: BodyId, points: &[[f64; 3]], r: f64) -> KResult<OpOutput> {
    let edges: Vec<_> = points.iter().map(|p| (edge_near(k, body, *p), r)).collect();
    k.fillet(body, &edges)
}

/// Area between a square corner and the quarter circle of radius `r` tangent to its sides,
/// counted only up to `w` from the corner along one side (the face ends there).
fn corner_area(r: f64, w: f64) -> f64 {
    let w = w.min(r);
    // ∫ sqrt(r² − u²) du from r − w to r.
    let f = |u: f64| 0.5 * (u * (r * r - u * u).max(0.0).sqrt() + r * r * (u / r).asin());
    r * w - (f(r) - f(r - w))
}

/// How far the centroid of the full corner area is from either side.
fn corner_centroid(r: f64) -> f64 {
    r * (10.0 - 3.0 * PI) / (12.0 - 3.0 * PI)
}

type Build = Box<dyn Fn(&mut OcctKernel) -> KResult<OpOutput>>;

struct Case {
    name: &'static str,
    /// The volume of all resulting bodies together; `None` when only validity can be said.
    volume: Option<f64>,
    build: Build,
}

fn case(
    name: &'static str,
    volume: impl Into<Option<f64>>,
    build: impl Fn(&mut OcctKernel) -> KResult<OpOutput> + 'static,
) -> Case {
    Case {
        name,
        volume: volume.into(),
        build: Box::new(build),
    }
}

fn basic_cases() -> Vec<Case> {
    let holed = || Profile {
        regions: vec![Region {
            outer: Loop::polygon(&[[0.0, 0.0], [20.0, 0.0], [20.0, 20.0], [0.0, 20.0]], 0),
            holes: vec![Loop::circle([10.0, 10.0], 5.0, 9)],
        }],
    };
    let ring = Profile::of(Loop::polygon(
        &[[5.0, 0.0], [8.0, 0.0], [8.0, 4.0], [5.0, 4.0]],
        0,
    ));
    let axis = Axis {
        origin: [0.0; 3],
        dir: [0.0, 0.0, 1.0],
    };
    let (ring2, axis2) = (ring.clone(), axis);
    vec![
        case(
            "extrude: plate with a round hole",
            (400.0 - 25.0 * PI) * 3.0,
            move |k| k.extrude(&holed(), &Plane::XY, &Extent::blind(3.0)),
        ),
        case("boolean: overlapping boxes, join", 1875.0, |k| {
            let a = boxed(k, [0.0; 3], [10.0; 3]);
            let b = boxed(k, [5.0; 3], [10.0; 3]);
            k.boolean(BoolOp::Union, a, &[b])
        }),
        case("boolean: overlapping boxes, cut", 875.0, |k| {
            let a = boxed(k, [0.0; 3], [10.0; 3]);
            let b = boxed(k, [5.0; 3], [10.0; 3]);
            k.boolean(BoolOp::Subtract, a, &[b])
        }),
        case("boolean: overlapping boxes, common", 125.0, |k| {
            let a = boxed(k, [0.0; 3], [10.0; 3]);
            let b = boxed(k, [5.0; 3], [10.0; 3]);
            k.boolean(BoolOp::Intersect, a, &[b])
        }),
        case("boolean: coplanar faces, join", 2000.0, |k| {
            let a = boxed(k, [0.0; 3], [10.0; 3]);
            let b = boxed(k, [10.0, 0.0, 0.0], [10.0; 3]);
            k.boolean(BoolOp::Union, a, &[b])
        }),
        case(
            "boolean: crossed equal cylinders, common",
            16.0 * 125.0 / 3.0,
            |k| {
                let a = cylinder(k, [0.0, 0.0], -10.0, 5.0, 20.0);
                let circle = Profile::of(Loop::circle([0.0, 0.0], 5.0, 1));
                let across = Plane {
                    origin: [0.0, 10.0, 0.0],
                    ..XZ
                };
                let b = one(k.extrude(&circle, &across, &Extent::blind(20.0)))?;
                k.boolean(BoolOp::Intersect, a, &[b])
            },
        ),
        case(
            "boolean: hole tangent to a side",
            1000.0 - 25.0 * PI * 10.0,
            |k| {
                let a = boxed(k, [0.0; 3], [10.0; 3]);
                let b = cylinder(k, [5.0, 5.0], 0.0, 5.0, 10.0);
                k.boolean(BoolOp::Subtract, a, &[b])
            },
        ),
        case("revolve: full ring", PI * 39.0 * 4.0, move |k| {
            k.revolve(&ring, &XZ, &axis, 2.0 * PI)
        }),
        case("revolve: quarter ring", PI * 39.0, move |k| {
            k.revolve(&ring2, &XZ, &axis2, PI / 2.0)
        }),
        case("sweep: quarter elbow", PI * PI * 25.0 * 30.0 / 2.0, |k| {
            let circle = Profile::of(Loop::circle([0.0, 0.0], 5.0, 1));
            let c = (PI / 4.0).cos();
            let path = SweepPath {
                from: [0.0, 0.0, 0.0],
                segments: vec![PathSegment::Arc {
                    via: [30.0 - 30.0 * c, 0.0, 30.0 * c],
                    to: [30.0, 0.0, 30.0],
                }],
            };
            k.sweep(&circle, &Plane::XY, &path)
        }),
        case(
            "loft: square frustum",
            10.0 / 3.0 * (100.0 + 50.0 + 25.0),
            |k| {
                let square = |half: f64| {
                    Profile::of(Loop::polygon(
                        &[[-half, -half], [half, -half], [half, half], [-half, half]],
                        0,
                    ))
                };
                k.loft(
                    &[(square(5.0), Plane::XY), (square(2.5), plane_z(10.0))],
                    true,
                )
            },
        ),
        case("split: block at x = 15", 8000.0, |k| {
            let a = boxed(k, [0.0; 3], [40.0, 10.0, 20.0]);
            let plane = Plane {
                origin: [15.0, 0.0, 0.0],
                x: [0.0, 1.0, 0.0],
                normal: [1.0, 0.0, 0.0],
            };
            k.split(a, &plane)
        }),
        case("mirror: block", 6000.0, |k| {
            let a = boxed(k, [1.0, 0.0, 0.0], [10.0, 20.0, 30.0]);
            let mirror = Transform::mirror([0.0; 3], [1.0, 0.0, 0.0]).expect("mirror");
            k.transform(a, &mirror)
        }),
    ]
}

fn blend_cases() -> Vec<Case> {
    let notch = 1.0 - PI / 4.0;
    // An L: a floor 20 wide and 5 high with a wall on x in [0, 10] up to z = 20.
    let ell = |floor_end: f64| {
        move |k: &mut OcctKernel| {
            prism_xz(
                k,
                &[
                    [0.0, 0.0],
                    [floor_end, 0.0],
                    [floor_end, 5.0],
                    [10.0, 5.0],
                    [10.0, 20.0],
                    [0.0, 20.0],
                ],
                10.0,
            )
        }
    };
    let ell_volume = |floor_end: f64| (floor_end * 5.0 + 150.0) * 10.0;
    let boss = |k: &mut OcctKernel, offset: f64| {
        let plate = boxed(k, [-20.0, -20.0, 0.0], [40.0, 40.0, 10.0]);
        let tab = cylinder(k, [offset, 0.0], 10.0, 8.0, 10.0);
        one(k.boolean(BoolOp::Union, plate, &[tab]))
    };
    let rounded = {
        let (a, b, c, r) = (30.0 - 6.0, 20.0 - 6.0, 10.0 - 6.0, 3.0);
        a * b * c
            + 2.0 * r * (a * b + a * c + b * c)
            + PI * r * r * (a + b + c)
            + 4.0 / 3.0 * PI * r * r * r
    };
    let mut cases = vec![
        case("fillet: one box edge", 1000.0 - notch * 4.0 * 10.0, |k| {
            let a = boxed(k, [0.0; 3], [10.0; 3]);
            fillet_at(k, a, &[[0.0, 0.0, 5.0]], 2.0)
        }),
        case("fillet: all 12 box edges", rounded, |k| {
            let a = boxed(k, [0.0; 3], [30.0, 20.0, 10.0]);
            let edges: Vec<_> = all_edges(k, a).into_iter().map(|e| (e, 3.0)).collect();
            k.fillet(a, &edges)
        }),
        case(
            "fillet: cylinder rim",
            PI * 100.0 * 10.0 - 2.0 * PI * (10.0 - corner_centroid(2.0)) * notch * 4.0,
            |k| {
                let a = cylinder(k, [0.0, 0.0], 0.0, 10.0, 10.0);
                let rim: Vec<_> = circles_at(k, a, 10.0)
                    .into_iter()
                    .map(|e| (e, 2.0))
                    .collect();
                k.fillet(a, &rim)
            },
        ),
        case(
            "fillet: boss on a plate, concave circle",
            16000.0 + PI * 640.0 + 2.0 * PI * (8.0 + corner_centroid(3.0)) * notch * 9.0,
            move |k| {
                let a = boss(k, 0.0)?;
                let base: Vec<_> = circles_at(k, a, 10.0)
                    .into_iter()
                    .map(|e| (e, 3.0))
                    .collect();
                k.fillet(a, &base)
            },
        ),
        case(
            "fillet: boss against the plate side, runs off",
            None,
            move |k| {
                let a = boss(k, 14.0)?;
                let base: Vec<_> = circles_at(k, a, 10.0)
                    .into_iter()
                    .map(|e| (e, 7.0))
                    .collect();
                k.fillet(a, &base)
            },
        ),
        case(
            "fillet: concave straight edge",
            ell_volume(20.0) + notch * 9.0 * 10.0,
            move |k| {
                let a = ell(20.0)(k);
                fillet_at(k, a, &[[10.0, -5.0, 5.0]], 3.0)
            },
        ),
        case(
            "fillet: concave, floor narrower than the radius",
            ell_volume(12.0) + corner_area(5.0, 2.0) * 10.0,
            move |k| {
                let a = ell(12.0)(k);
                fillet_at(k, a, &[[10.0, -5.0, 5.0]], 5.0)
            },
        ),
        case(
            "fillet: convex, side lower than the radius",
            400.0 - corner_area(5.0, 2.0) * 10.0,
            |k| {
                let a = boxed(k, [0.0; 3], [20.0, 10.0, 2.0]);
                let edge = [0.0, 5.0, 2.0];
                fillet_at(k, a, &[edge], 5.0)
            },
        ),
        case(
            "fillet: radius equal to the face",
            1000.0 - notch * 1000.0,
            |k| {
                let a = boxed(k, [0.0; 3], [10.0; 3]);
                fillet_at(k, a, &[[0.0, 0.0, 5.0]], 10.0)
            },
        ),
        case(
            "fillet: two edges of a 4 thick wall at r = 2 (full round)",
            40.0 * 4.0 * 20.0 - notch * 4.0 * 80.0,
            |k| {
                let a = boxed(k, [0.0; 3], [40.0, 4.0, 20.0]);
                fillet_at(k, a, &[[20.0, 0.0, 20.0], [20.0, 4.0, 20.0]], 2.0)
            },
        ),
        case(
            "full round: 4 thick wall",
            40.0 * 4.0 * 20.0 - notch * 4.0 * 80.0,
            |k| {
                let a = boxed(k, [0.0; 3], [40.0, 4.0, 20.0]);
                let top = faces_where(k, a, |n| n[2] > 0.5)[0];
                let sides = faces_where(k, a, |n| n[1].abs() > 0.5);
                k.full_round(a, top, [sides[0], sides[1]])
            },
        ),
        case("chamfer: one box edge", 1000.0 - 20.0, |k| {
            let a = boxed(k, [0.0; 3], [10.0; 3]);
            let e = edge_near(k, a, [0.0, 0.0, 5.0]);
            k.chamfer(a, &[(e, ChamferSpec::Distance(2.0))])
        }),
        case(
            "chamfer: cylinder rim",
            PI * 1000.0 - 2.0 * PI * (10.0 - 2.0 / 3.0) * 2.0,
            |k| {
                let a = cylinder(k, [0.0, 0.0], 0.0, 10.0, 10.0);
                let rim: Vec<_> = circles_at(k, a, 10.0)
                    .into_iter()
                    .map(|e| (e, ChamferSpec::Distance(2.0)))
                    .collect();
                k.chamfer(a, &rim)
            },
        ),
        case("chamfer: wider than the face", 1000.0 - 500.0, |k| {
            let a = boxed(k, [0.0; 3], [10.0; 3]);
            let e = edge_near(k, a, [0.0, 0.0, 5.0]);
            k.chamfer(a, &[(e, ChamferSpec::Distance(10.0))])
        }),
    ];
    // the owner's round 6 note 7: two parallel cylinders, the edge ends on a flat face.
    for (name, offset, r) in [
        ("fillet: two cylinders, small inside", 0.0, 1.0),
        ("fillet: two cylinders, crossing rim", 9.0, 1.0),
        ("fillet: two cylinders, tangent rim", 10.0, 1.0),
    ] {
        cases.push(case(name, None, move |k| {
            let big = cylinder(k, [0.0, 0.0], 0.0, 10.0, 10.0);
            let small = cylinder(k, [offset, 0.0], 8.0, 4.0, 12.0);
            let a = one(k.boolean(BoolOp::Union, big, &[small]))?;
            let rim: Vec<_> = circles_at(k, a, 10.0).into_iter().map(|e| (e, r)).collect();
            k.fillet(a, &rim)
        }));
    }
    cases
}

/// The blends OpenCASCADE's own builder refuses, built as a swept section instead.
fn swept_cases() -> Vec<Case> {
    let notch = 1.0 - PI / 4.0;
    let ell = |floor_end: f64| {
        move |k: &mut OcctKernel| {
            let points = [
                [0.0, 0.0],
                [floor_end, 0.0],
                [floor_end, 5.0],
                [10.0, 5.0],
                [10.0, 20.0],
                [0.0, 20.0],
            ];
            prism_xz(k, &points, 10.0)
        }
    };
    let swept = |k: &mut OcctKernel, body: BodyId, at: [f64; 3], size: Section| {
        let edge = edge_near(k, body, at);
        blend_edge(k, body, edge, size)
    };
    let mut cases = vec![
        case(
            "swept: one box edge",
            1000.0 - notch * 4.0 * 10.0,
            move |k| {
                let a = boxed(k, [0.0; 3], [10.0; 3]);
                swept(k, a, [0.0, 0.0, 5.0], Section::Fillet(2.0))
            },
        ),
        case(
            "swept: concave straight edge",
            3500.0 - 1000.0 + notch * 9.0 * 10.0,
            move |k| {
                let a = ell(20.0)(k);
                swept(k, a, [10.0, -5.0, 5.0], Section::Fillet(3.0))
            },
        ),
        case(
            "swept: concave, floor narrower than the radius",
            2100.0 + corner_area(5.0, 2.0) * 10.0,
            move |k| {
                let a = ell(12.0)(k);
                swept(k, a, [10.0, -5.0, 5.0], Section::Fillet(5.0))
            },
        ),
        case(
            "swept: convex, side lower than the radius",
            400.0 - corner_area(5.0, 2.0) * 10.0,
            move |k| {
                let a = boxed(k, [0.0; 3], [20.0, 10.0, 2.0]);
                swept(k, a, [0.0, 5.0, 2.0], Section::Fillet(5.0))
            },
        ),
        case(
            "swept: radius equal to the face",
            1000.0 - notch * 1000.0,
            move |k| {
                let a = boxed(k, [0.0; 3], [10.0; 3]);
                swept(k, a, [0.0, 0.0, 5.0], Section::Fillet(10.0))
            },
        ),
        case("swept: chamfer as wide as the face", 500.0, move |k| {
            let a = boxed(k, [0.0; 3], [10.0; 3]);
            swept(k, a, [0.0, 0.0, 5.0], Section::Chamfer(10.0, 10.0))
        }),
        case("swept: chamfer 2 by 3", 1000.0 - 30.0, move |k| {
            let a = boxed(k, [0.0; 3], [10.0; 3]);
            swept(k, a, [0.0, 0.0, 5.0], Section::Chamfer(2.0, 3.0))
        }),
        case(
            "swept: cylinder rim",
            PI * 1000.0 - 2.0 * PI * (10.0 - corner_centroid(2.0)) * notch * 4.0,
            |k| {
                let a = cylinder(k, [0.0, 0.0], 0.0, 10.0, 10.0);
                let rim = circles_at(k, a, 10.0)[0];
                blend_edge(k, a, rim, Section::Fillet(2.0))
            },
        ),
        case(
            "swept: boss on a plate, concave circle",
            16000.0 + PI * 640.0 + 2.0 * PI * (8.0 + corner_centroid(3.0)) * notch * 9.0,
            |k| {
                let plate = boxed(k, [-20.0, -20.0, 0.0], [40.0, 40.0, 10.0]);
                let tab = cylinder(k, [0.0, 0.0], 10.0, 8.0, 10.0);
                let a = one(k.boolean(BoolOp::Union, plate, &[tab]))?;
                let base = circles_at(k, a, 10.0)[0];
                blend_edge(k, a, base, Section::Fillet(3.0))
            },
        ),
        case(
            "swept: hole rim",
            8000.0 - PI * 25.0 * 20.0 - 2.0 * PI * (5.0 + corner_centroid(2.0)) * notch * 4.0,
            |k| {
                let plate = boxed(k, [-10.0, -10.0, 0.0], [20.0, 20.0, 20.0]);
                let hole = cylinder(k, [0.0, 0.0], 0.0, 5.0, 20.0);
                let a = one(k.boolean(BoolOp::Subtract, plate, &[hole]))?;
                let rim = circles_at(k, a, 20.0)[0];
                blend_edge(k, a, rim, Section::Fillet(2.0))
            },
        ),
    ];
    // A step lower than the radius beside a second step: the swept solid would eat into it.
    cases.push(case("swept: would cut another feature", None, move |k| {
        let points = [
            [0.0, 0.0],
            [30.0, 0.0],
            [30.0, 8.0],
            [20.0, 8.0],
            [20.0, 2.8],
            [8.0, 2.8],
            [8.0, 3.0],
            [0.0, 3.0],
        ];
        let a = prism_xz(k, &points, 10.0);
        swept(k, a, [0.0, -5.0, 3.0], Section::Fillet(12.0))
    }));
    // Face fillets: the two faces do not meet, a chamfer lies between them.
    let cut_corner: [[f64; 2]; 5] = [
        [0.0, 0.0],
        [10.0, 0.0],
        [10.0, 8.0],
        [8.0, 10.0],
        [0.0, 10.0],
    ];
    cases.push(case(
        "face fillet: across a chamfer",
        1000.0 - notch * 16.0 * 10.0,
        move |k| {
            let a = prism_xz(k, &cut_corner, 10.0);
            let top = faces_where(k, a, |n| n[2] > 0.9)[0];
            let side = faces_where(k, a, |n| n[0] > 0.9)[0];
            blend_faces(k, a, [top, side], 4.0)
        },
    ));
    cases.push(case(
        "face fillet: across an inside chamfer",
        2500.0 + notch * 16.0 * 10.0,
        |k| {
            let points = [
                [0.0, 0.0],
                [20.0, 0.0],
                [20.0, 5.0],
                [12.0, 5.0],
                [10.0, 7.0],
                [10.0, 20.0],
                [0.0, 20.0],
            ];
            let a = prism_xz(k, &points, 10.0);
            let t = k.topology(a)?;
            let flat = |want: [f64; 3], at: f64, axis: usize| {
                (0..t.faces.len() as u32)
                    .map(FaceId)
                    .find(|f| {
                        matches!(t.faces[f.0 as usize].surface, Surface::Plane { origin, normal }
                            if (normal[axis] - want[axis]).abs() < 1e-6
                                && (origin[axis] - at).abs() < 1e-6)
                    })
                    .expect("face")
            };
            let floor = flat([0.0, 0.0, 1.0], 5.0, 2);
            let wall = flat([1.0, 0.0, 0.0], 10.0, 0);
            blend_faces(k, a, [floor, wall], 4.0)
        },
    ));
    // The top front edge of a wedge ends on a slanted face.
    cases.push(case(
        "swept: edge ending on a slanted face",
        1200.0 - notch * 4.0 * (14.0 - 0.4 * corner_centroid(2.0)),
        move |k| {
            let points = [[0.0, 0.0], [10.0, 0.0], [14.0, 10.0], [0.0, 10.0]];
            let a = prism_xz(k, &points, 10.0);
            swept(k, a, [7.0, 0.0, 10.0], Section::Fillet(2.0))
        },
    ));
    cases.push(case(
        "swept: both edges of a wall at half its thickness",
        3200.0 - notch * 4.0 * 80.0,
        |k| {
            let a = boxed(k, [0.0; 3], [40.0, 4.0, 20.0]);
            let edges = [[20.0, 0.0, 20.0], [20.0, 4.0, 20.0]]
                .map(|p| (edge_near(k, a, p), Section::Fillet(2.0)));
            blend_edges(k, a, &edges)
        },
    ));
    cases.push(case(
        "swept: two run-off edges at once",
        400.0 - 2.0 * corner_area(5.0, 2.0) * 10.0,
        |k| {
            let a = boxed(k, [0.0; 3], [20.0, 10.0, 2.0]);
            let edges = [[0.0, 5.0, 2.0], [20.0, 5.0, 2.0]]
                .map(|p| (edge_near(k, a, p), Section::Fillet(5.0)));
            blend_edges(k, a, &edges)
        },
    ));
    // A boss that hangs over the side of its plate: the round edge ends on that side, and
    // the blend, 7 wide beyond the boss of radius 8, is trimmed by it.
    let added = {
        let (r, n) = (7.0_f64, 400_000);
        let step = r / f64::from(n);
        (0..n)
            .map(|i| {
                let x = (f64::from(i) + 0.5) * step;
                let height = r - (r * r - (r - x) * (r - x)).sqrt();
                let radius = 8.0 + x;
                height * radius * (2.0 * PI - 2.0 * (6.0 / radius).acos()) * step
            })
            .sum::<f64>()
    };
    cases.push(case(
        "swept: round edge running off a side",
        16000.0 + PI * 640.0 + added,
        |k| {
            let plate = boxed(k, [-20.0, -20.0, 0.0], [40.0, 40.0, 10.0]);
            let tab = cylinder(k, [14.0, 0.0], 10.0, 8.0, 10.0);
            let a = one(k.boolean(BoolOp::Union, plate, &[tab]))?;
            let edge = edge_near(k, a, [6.0, 0.0, 10.0]);
            blend_edge(k, a, edge, Section::Fillet(7.0))
        },
    ));
    // An inside corner whose end face leans: the blend's length grows across the section.
    cases.push(case(
        "swept: inside corner ending on a slanted face",
        // The body keeps y from -(6 + 0.3 (x - 10)) to 0; its floor and wall are 100 and
        // 150 in section, centred at x = 10 and x = 5.
        100.0 * 6.0 + 150.0 * 4.5 + notch * 9.0 * (6.0 + 0.3 * corner_centroid(3.0)),
        move |k| {
            let a = ell(20.0)(k);
            let cut = Plane {
                origin: [10.0, -6.0, 0.0],
                x: [0.0, 0.0, 1.0],
                normal: unit([-0.3, -1.0, 0.0]).expect("normal"),
            };
            let pieces = k.split(a, &cut)?;
            let kept = pieces
                .bodies
                .iter()
                .map(|b| b.id)
                .find(|b| {
                    let c = k.mass_properties(*b).expect("mass").centroid;
                    c[1] > -5.0
                })
                .expect("piece");
            swept(k, kept, [10.0, -3.0, 5.0], Section::Fillet(3.0))
        },
    ));
    // A flat face and a cylinder with a chamfer between them.
    let turned = |k: &mut OcctKernel, points: &[[f64; 2]]| {
        let outline = Profile::of(Loop::polygon(points, 0));
        let axis = Axis {
            origin: [0.0; 3],
            dir: [0.0, 0.0, 1.0],
        };
        one(k.revolve(&outline, &XZ, &axis, 2.0 * PI))
    };
    let flat_and_round = |k: &mut OcctKernel, body: BodyId, z: f64, r: f64, radius: f64| {
        let t = k.topology(body)?;
        let find = |want: &dyn Fn(&Surface) -> bool| {
            (0..t.faces.len() as u32)
                .map(FaceId)
                .find(|f| want(&t.faces[f.0 as usize].surface))
                .expect("face")
        };
        let top = find(&|s| {
            matches!(s, Surface::Plane { origin, normal }
                if normal[2] > 0.9 && (origin[2] - z).abs() < 1e-6)
        });
        let side =
            find(&|s| matches!(s, Surface::Cylinder { radius: got, .. } if (got - r).abs() < 1e-6));
        blend_faces(k, body, [top, side], radius)
    };
    cases.push(case(
        "face fillet: flat and round across a chamfer",
        PI * 1000.0 - 2.0 * PI * (10.0 - corner_centroid(4.0)) * notch * 16.0,
        move |k| {
            let points = [
                [0.0, 0.0],
                [10.0, 0.0],
                [10.0, 8.0],
                [8.0, 10.0],
                [0.0, 10.0],
            ];
            let a = turned(k, &points)?;
            flat_and_round(k, a, 10.0, 10.0, 4.0)
        },
    ));
    cases.push(case(
        "face fillet: boss base across a chamfer",
        PI * 400.0 * 5.0
            + PI * 64.0 * 10.0
            + 2.0 * PI * (8.0 + corner_centroid(4.0)) * notch * 16.0,
        move |k| {
            let points = [
                [0.0, 0.0],
                [20.0, 0.0],
                [20.0, 5.0],
                [10.0, 5.0],
                [8.0, 7.0],
                [8.0, 15.0],
                [0.0, 15.0],
            ];
            let a = turned(k, &points)?;
            flat_and_round(k, a, 5.0, 8.0, 4.0)
        },
    ));
    // Two ledges with a half-round bite between them: a blend run past the end of one ledge
    // would cross the gap and cut the other.
    cases.push(case(
        "swept: would cross a gap to another ledge",
        None,
        |k| {
            let block = boxed(k, [0.0, 0.0, 0.0], [20.0, 8.0, 12.0]);
            let bite = Profile::of(Loop::circle([10.0, 12.0], 5.0, 1));
            let across = Plane {
                origin: [0.0, 8.0, 0.0],
                ..XZ
            };
            let bite = one(k.extrude(&bite, &across, &Extent::blind(8.0)))?;
            let a = one(k.boolean(BoolOp::Subtract, block, &[bite]))?;
            let edge = edge_near(k, a, [17.5, 0.0, 12.0]);
            blend_edge(k, a, edge, Section::Chamfer(3.0, 3.0))
        },
    ));
    // A slot in the top: a radius that would reach across it must not cut the far ledge.
    cases.push(case("fillet: would reach across a slot", None, |k| {
        let points = [
            [0.0, 0.0],
            [20.0, 0.0],
            [20.0, 12.0],
            [15.0, 12.0],
            [15.0, 2.0],
            [5.0, 2.0],
            [5.0, 12.0],
            [0.0, 12.0],
        ];
        let a = prism_xz(k, &points, 8.0);
        fillet_at(k, a, &[[0.0, -4.0, 12.0]], 19.0)
    }));
    cases.push(case(
        "face fillet: chamfer deeper than the round",
        None,
        move |k| {
            let points = [
                [0.0, 0.0],
                [10.0, 0.0],
                [10.0, 7.0],
                [7.0, 10.0],
                [0.0, 10.0],
            ];
            let a = prism_xz(k, &points, 10.0);
            let top = faces_where(k, a, |n| n[2] > 0.9)[0];
            let side = faces_where(k, a, |n| n[0] > 0.9)[0];
            blend_faces(k, a, [top, side], 4.0)
        },
    ));
    cases
}

fn local_cases() -> Vec<Case> {
    let tan = (3.0_f64.to_radians()).tan();
    // A square frustum: side 10 at the neutral plane z = 0, narrowing by 3° over 10.
    let top = 10.0 - 2.0 * 10.0 * tan;
    let frustum = 10.0 / 3.0 * (100.0 + 10.0 * top + top * top);
    vec![
        case("shell: box, top open", 1000.0 - 8.0 * 8.0 * 9.0, |k| {
            let a = boxed(k, [0.0; 3], [10.0; 3]);
            let open = faces_where(k, a, |n| n[2] > 0.5);
            k.shell(a, &open, 1.0)
        }),
        case(
            "shell: cylinder, top open",
            PI * 1000.0 - PI * 81.0 * 9.0,
            |k| {
                let a = cylinder(k, [0.0, 0.0], 0.0, 10.0, 10.0);
                let open = faces_where(k, a, |n| n[2] > 0.5);
                k.shell(a, &open, 1.0)
            },
        ),
        case("shell: closed box", 1000.0 - 512.0, |k| {
            let a = boxed(k, [0.0; 3], [10.0; 3]);
            k.shell(a, &[], 1.0)
        }),
        case("shell: wall thicker than the part", None, |k| {
            let a = boxed(k, [0.0; 3], [10.0; 3]);
            let open = faces_where(k, a, |n| n[2] > 0.5);
            k.shell(a, &open, 6.0)
        }),
        case("draft: four sides of a box, 3 degrees", frustum, |k| {
            let a = boxed(k, [0.0; 3], [10.0; 3]);
            let sides = faces_where(k, a, |n| n[2].abs() < 0.5);
            k.draft(a, &sides, &Plane::XY, 3.0_f64.to_radians())
        }),
    ]
}

#[test]
fn the_kernel_never_answers_wrongly() {
    let mut refused = Vec::new();
    let mut bad = Vec::new();
    let mut table = String::from("| Case | Result |\n|---|---|\n");
    let cases = basic_cases()
        .into_iter()
        .chain(blend_cases())
        .chain(local_cases())
        .chain(swept_cases());
    for case in cases {
        let mut kernel = OcctKernel::new().expect("kernel");
        let result = match (case.build)(&mut kernel) {
            Err(error) => {
                refused.push(case.name);
                format!("refused: {error}")
            }
            Ok(out) => {
                let mut volume = 0.0;
                let mut valid = !out.bodies.is_empty();
                for body in &out.bodies {
                    let check = kernel.check(body.id).expect("check");
                    valid &= check.valid && check.closed;
                    volume += kernel.mass_properties(body.id).expect("mass").volume;
                }
                let exact = case
                    .volume
                    .is_none_or(|v| (volume - v).abs() <= 1e-6 * v.max(1.0));
                if !valid {
                    bad.push(case.name);
                    "INVALID".to_owned()
                } else if !exact {
                    bad.push(case.name);
                    format!(
                        "WRONG: {volume:.4}, expected {:.4}",
                        case.volume.unwrap_or(0.0)
                    )
                } else if case.volume.is_some() {
                    "exact".to_owned()
                } else {
                    "valid (no closed form)".to_owned()
                }
            }
        };
        table.push_str(&format!("| {} | {result} |\n", case.name));
    }
    println!("{table}");
    assert!(bad.is_empty(), "wrong or invalid: {bad:?}");
    assert_eq!(refused, REFUSED, "the list of refusals changed");
}
