//! The flat pattern DXF, read back.

#![allow(clippy::unwrap_used)]

use std::f64::consts::PI;

use collet_core::units::Unit;
use collet_export::{flat_bounds, flat_dxf};
use collet_kernel_api::{EdgeId, FaceId, FlatBend, FlatBoundary, FlatCurve, FlatEdge, FlatPattern};
use dxf::Drawing;
use dxf::entities::EntityType;

fn edge(curve: FlatCurve) -> FlatEdge {
    FlatEdge {
        curve,
        source: EdgeId(0),
        boundary: FlatBoundary::Outline,
    }
}

fn line(from: [f64; 2], to: [f64; 2]) -> FlatEdge {
    edge(FlatCurve::Line { from, to })
}

/// A 101.6 x 50.8 mm blank standing off the origin, with a hole and a bend each way.
fn blank() -> FlatPattern {
    let bend = |x: f64, angle: f64| FlatBend {
        face: FaceId(0),
        angle,
        radius: 2.0,
        allowance: 4.0,
        line: [[x, -10.0], [x, 40.8]],
    };
    FlatPattern {
        thickness: 1.5,
        edges: vec![
            line([-50.8, -10.0], [50.8, -10.0]),
            line([50.8, -10.0], [50.8, 40.8]),
            line([50.8, 40.8], [-50.8, 40.8]),
            line([-50.8, 40.8], [-50.8, -10.0]),
            edge(FlatCurve::Arc {
                center: [0.0, 0.0],
                radius: 5.08,
                start: 0.0,
                sweep: 2.0 * PI,
            }),
        ],
        bends: vec![bend(-20.0, PI / 2.0), bend(20.0, -PI / 2.0)],
    }
}

fn read(bytes: &[u8]) -> Drawing {
    Drawing::load(&mut std::io::Cursor::new(bytes)).unwrap()
}

#[test]
fn measures_true_in_inches_with_bends_on_their_own_layers() {
    let drawing = read(&flat_dxf(&blank(), Unit::In).unwrap());
    let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-9, "{a} != {b}");
    let mut most = [0.0_f64, 0.0];
    let mut layers = Vec::new();
    for e in drawing.entities() {
        layers.push(e.common.layer.clone());
        match &e.specific {
            EntityType::Line(l) => {
                for p in [&l.p1, &l.p2] {
                    assert!(p.x > -1e-9 && p.y > -1e-9);
                    most = [most[0].max(p.x), most[1].max(p.y)];
                }
            }
            EntityType::Circle(c) => {
                near(c.radius, 0.2);
                near(c.center.x, 2.0);
                near(c.center.y, 10.0 / 25.4);
            }
            other => panic!("unexpected {other:?}"),
        }
    }
    near(most[0], 4.0);
    near(most[1], 2.0);
    let count = |name: &str| layers.iter().filter(|l| *l == name).count();
    assert_eq!(count("OUTLINE"), 5);
    assert_eq!(count("BEND_UP"), 1);
    assert_eq!(count("BEND_DOWN"), 1);
}

#[test]
fn bounds_take_the_bulge_of_an_arc() {
    let mut pattern = blank();
    // A half round off the right hand side.
    pattern.edges.push(edge(FlatCurve::Arc {
        center: [50.8, 15.0],
        radius: 25.4,
        start: -PI / 2.0,
        sweep: PI,
    }));
    let (low, high) = flat_bounds(&pattern).unwrap();
    assert!((high[0] - 76.2).abs() < 1e-9 && (low[0] + 50.8).abs() < 1e-9);
}
