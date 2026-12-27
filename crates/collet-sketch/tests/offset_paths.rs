//! The offset a thin wall is built from, against a closed form.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use collet_core::EntityId;
use collet_sketch::{Path, Segment, tools::offset_paths};

fn line(id: &str, from: [f64; 2], to: [f64; 2]) -> Segment {
    Segment {
        entity: EntityId::parse(id).expect("id"),
        path: Path::Line { from, to },
    }
}

fn at(segment: &Segment) -> ([f64; 2], [f64; 2]) {
    match segment.path.clone() {
        Path::Line { from, to } => (from, to),
        other => panic!("{other:?}"),
    }
}

fn near(a: [f64; 2], b: [f64; 2]) -> bool {
    (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-9
}

#[test]
fn a_rectangle_offsets_inward_by_one() {
    let rectangle = vec![
        line("e_a1", [0.0, 0.0], [40.0, 0.0]),
        line("e_a2", [40.0, 0.0], [40.0, 30.0]),
        line("e_a3", [40.0, 30.0], [0.0, 30.0]),
        line("e_a4", [0.0, 30.0], [0.0, 0.0]),
    ];
    let inner = offset_paths(&rectangle, 1.0, true).unwrap();
    let (from, to) = at(&inner[0]);
    assert!(near(from, [1.0, 1.0]), "{from:?}");
    assert!(near(to, [39.0, 1.0]), "{to:?}");
    assert_eq!(inner[0].entity.as_str(), "e_a1");

    let outer = offset_paths(&rectangle, -1.0, true).unwrap();
    let (from, to) = at(&outer[0]);
    assert!(near(from, [-1.0, -1.0]), "{from:?}");
    assert!(near(to, [41.0, -1.0]), "{to:?}");
}
