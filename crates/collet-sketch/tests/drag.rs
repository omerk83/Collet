//! Dragging, checked against closed forms.

use collet_sketch::{
    Constraint, DragError, Dragged, Entity, Geom, Ref, constraints_from_json, drag,
    entities_from_json,
};
use serde_json::{Value, json};

fn entities(value: Value) -> Vec<Entity> {
    entities_from_json(&value).expect("entities")
}

fn constraints(value: Value) -> Vec<Constraint> {
    constraints_from_json(&value, "constraints").expect("constraints")
}

fn held(text: &str) -> Ref {
    text.parse().expect("a reference")
}

fn pull(
    entities: &[Entity],
    rules: &[Constraint],
    what: &str,
    from: [f64; 2],
    to: [f64; 2],
) -> Dragged {
    drag(
        entities,
        rules,
        &mut |c| {
            c.value
                .as_deref()
                .unwrap_or_default()
                .parse::<f64>()
                .map_err(|e| e.to_string())
        },
        &held(what),
        from,
        to,
    )
    .expect("drags")
}

fn line(entities: &[Entity], i: usize) -> ([f64; 2], [f64; 2]) {
    match entities[i].geom {
        Geom::Line { from, to } => (from, to),
        ref other => panic!("not a line: {other:?}"),
    }
}

fn near(a: [f64; 2], b: [f64; 2]) -> bool {
    (a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9
}

/// A 40 x 20 rectangle from the origin, anticlockwise, solved.
fn rectangle() -> Vec<Entity> {
    entities(json!([
        {"id": "e_a1", "line": {"from": [0, 0], "to": [40, 0]}},
        {"id": "e_a2", "line": {"from": [40, 0], "to": [40, 20]}},
        {"id": "e_a3", "line": {"from": [40, 20], "to": [0, 20]}},
        {"id": "e_a4", "line": {"from": [0, 20], "to": [0, 0]}}
    ]))
}

/// Its relations: one corner on the origin, a width dimension, and a height dimension if
/// asked for.
fn rules(height: Option<f64>) -> Vec<Constraint> {
    let mut list = vec![
        json!({"id": "c_1", "coincident": ["e_a1.end", "e_a2.start"]}),
        json!({"id": "c_2", "coincident": ["e_a2.end", "e_a3.start"]}),
        json!({"id": "c_3", "coincident": ["e_a3.end", "e_a4.start"]}),
        json!({"id": "c_4", "coincident": ["e_a4.end", "e_a1.start"]}),
        json!({"id": "c_5", "horizontal": ["e_a1"]}),
        json!({"id": "c_6", "vertical": ["e_a2"]}),
        json!({"id": "c_7", "horizontal": ["e_a3"]}),
        json!({"id": "c_8", "vertical": ["e_a4"]}),
        json!({"id": "c_9", "coincident": ["e_a1.start", "origin"]}),
        json!({"id": "c_w", "distance": {"of": ["e_a1"]}, "value": 40}),
    ];
    if let Some(h) = height {
        list.push(json!({"id": "c_h", "distance": {"of": ["e_a2"]}, "value": h}));
    }
    constraints(Value::Array(list))
}

fn corners(entities: &[Entity]) -> Vec<[f64; 2]> {
    (0..4).map(|i| line(entities, i).0).collect()
}

#[test]
fn dragging_a_corner_keeps_the_width_and_moves_the_height() {
    let rules = rules(None);
    let next = pull(&rectangle(), &rules, "e_a2.end", [40.0, 20.0], [55.0, 33.0]);
    assert!(next.converged && !next.flipped);
    // The width is held by its dimension, so the corner goes as near the pointer as it may:
    // straight above, at the pointer's height. The fixed corner does not move.
    let expected = [[0.0, 0.0], [40.0, 0.0], [40.0, 33.0], [0.0, 33.0]];
    for (got, want) in corners(&next.entities).iter().zip(&expected) {
        assert!(near(*got, *want), "{got:?} against {want:?}");
    }
    // Every line still meets the next one.
    for i in 0..4 {
        assert!(near(
            line(&next.entities, i).1,
            line(&next.entities, (i + 1) % 4).0
        ));
    }
}

#[test]
fn a_fully_defined_sketch_does_not_move() {
    let rules = rules(Some(20.0));
    let before = rectangle();
    for (what, from, to) in [
        ("e_a2.end", [40.0, 20.0], [55.0, 33.0]),
        ("e_a3", [20.0, 20.0], [-80.0, 300.0]),
        ("e_a1.start", [0.0, 0.0], [5.0, 5.0]),
    ] {
        let next = pull(&before, &rules, what, from, to);
        assert!(next.converged);
        for (got, want) in corners(&next.entities).iter().zip(corners(&before)) {
            assert!(near(*got, want), "{what}: {got:?} against {want:?}");
        }
    }
}

#[test]
fn a_dragged_line_moves_without_turning_and_dimensions_hold_throughout() {
    let rules = rules(None);
    let mut sketch = rectangle();
    // The top edge, held at its middle, is pulled up and sideways over many frames.
    let mut at = [20.0, 20.0];
    for k in 1..=30 {
        let to = [20.0 + k as f64, 20.0 + 0.5 * k as f64];
        let next = pull(&sketch, &rules, "e_a3", at, to);
        assert!(next.converged && !next.flipped);
        sketch = next.entities;
        at = to;
        let (from, end) = line(&sketch, 0);
        assert!(
            (end[0] - from[0] - 40.0).abs() < 1e-9,
            "the width holds at frame {k}"
        );
        assert!(near(from, [0.0, 0.0]));
        let (top_from, top_to) = line(&sketch, 2);
        assert!((top_from[1] - to[1]).abs() < 1e-9 && (top_to[1] - to[1]).abs() < 1e-9);
    }
}

#[test]
fn the_same_pointer_path_gives_the_same_sketch() {
    let rules = rules(None);
    let path: Vec<[f64; 2]> = (0..20)
        .map(|k| {
            let t = k as f64 * 0.37;
            [40.0 + 10.0 * t.sin(), 20.0 + 7.0 * t.cos()]
        })
        .collect();
    let run = || {
        let mut sketch = rectangle();
        let mut at = [40.0, 20.0];
        for to in &path {
            sketch = pull(&sketch, &rules, "e_a2.end", at, *to).entities;
            at = *to;
        }
        sketch
    };
    // Bit for bit.
    assert_eq!(run(), run());
}

#[test]
fn a_point_on_a_circle_goes_to_the_nearest_point_of_the_circle() {
    let sketch = entities(json!([
        {"id": "e_c1", "circle": {"center": [0, 0], "radius": 10}},
        {"id": "e_p1", "point": {"at": [10, 0]}}
    ]));
    let rules = constraints(json!([
        {"id": "c_1", "coincident": ["e_c1.center", "origin"]},
        {"id": "c_2", "on": ["e_p1", "e_c1"]},
        {"id": "c_r", "radius": {"of": ["e_c1"]}, "value": 10}
    ]));
    let next = pull(&sketch, &rules, "e_p1", [10.0, 0.0], [12.0, 16.0]);
    let Geom::Point { at } = next.entities[1].geom else {
        panic!("point")
    };
    // The pointer is 20 from the centre; the nearest point of the circle is half way.
    assert!(near(at, [6.0, 8.0]), "{at:?}");
    let Geom::Circle { center, radius } = next.entities[0].geom else {
        panic!("circle")
    };
    assert!(
        near(center, [0.0, 0.0]) && radius == 10.0,
        "the circle does not move"
    );
}

#[test]
fn a_circle_held_by_its_rim_follows_with_its_radius() {
    let sketch = entities(json!([
        {"id": "e_c1", "circle": {"center": [0, 0], "radius": 10}}
    ]));
    let free = constraints(json!([
        {"id": "c_1", "coincident": ["e_c1.center", "origin"]}
    ]));
    // Held on its rim at (10, 0) and pulled 3 mm outwards.
    let next = pull(&sketch, &free, "e_c1", [10.0, 0.0], [13.0, 0.0]);
    let Geom::Circle { center, radius } = next.entities[0].geom else {
        panic!("circle")
    };
    assert!(near(center, [0.0, 0.0]), "{center:?}");
    assert!((radius - 13.0).abs() < 1e-9, "{radius}");
    // With a radius dimension it does not change.
    let fixed = constraints(json!([
        {"id": "c_1", "coincident": ["e_c1.center", "origin"]},
        {"id": "c_r", "radius": {"of": ["e_c1"]}, "value": 10}
    ]));
    let next = pull(&next.entities, &fixed, "e_c1", [13.0, 0.0], [20.0, 0.0]);
    let Geom::Circle { radius, .. } = next.entities[0].geom else {
        panic!("circle")
    };
    assert!((radius - 10.0).abs() < 1e-9, "{radius}");
}

#[test]
fn only_the_held_group_moves_and_the_origin_cannot_be_held() {
    let mut sketch = rectangle();
    sketch.extend(entities(json!([
        {"id": "e_f1", "point": {"at": [100, 100]}},
        {"id": "e_f2", "line": {"from": [200, 0], "to": [210, 0]}}
    ])));
    let rules = rules(None);
    let next = pull(&sketch, &rules, "e_f1", [100.0, 100.0], [90.0, 120.0]);
    assert_eq!(next.entities[4].geom, Geom::Point { at: [90.0, 120.0] });
    assert_eq!(&next.entities[..4], &sketch[..4]);
    assert_eq!(next.entities[5], sketch[5]);

    let err = drag(
        &sketch,
        &rules,
        &mut |_| Ok(40.0),
        &Ref::Origin,
        [0.0; 2],
        [1.0; 2],
    );
    assert!(matches!(err, Err(DragError::Held { .. })), "{err:?}");
    let err = drag(
        &sketch,
        &rules,
        &mut |_| Ok(40.0),
        &held("e_f1.center"),
        [0.0; 2],
        [1.0; 2],
    );
    assert!(matches!(err, Err(DragError::Held { .. })), "{err:?}");
}

#[test]
fn dragging_an_end_across_the_other_is_reported_not_refused() {
    // A free line: its end dragged straight back over its start turns it round. That is
    // what the user did, so it happens, and the frame says so.
    let sketch = entities(json!([
        {"id": "e_l1", "line": {"from": [0, 0], "to": [10, 0]}}
    ]));
    let rules = constraints(json!([
        {"id": "c_1", "coincident": ["e_l1.start", "origin"]},
        {"id": "c_2", "horizontal": ["e_l1"]}
    ]));
    let next = pull(&sketch, &rules, "e_l1.end", [10.0, 0.0], [-5.0, 3.0]);
    assert!(next.converged && next.flipped);
    let (from, to) = line(&next.entities, 0);
    assert!(
        near(from, [0.0, 0.0]) && near(to, [-5.0, 0.0]),
        "{from:?} {to:?}"
    );
}

proptest::proptest! {
    #![proptest_config(proptest::prelude::ProptestConfig::with_cases(64))]

    /// Any pointer path: the rectangle stays a rectangle on the origin with its width, and
    /// the held corner sits at the pointer's height (where nothing stops it).
    #[test]
    fn any_pointer_path_keeps_every_relation(
        path in proptest::collection::vec((-60.0f64..60.0, 1.0f64..60.0), 1..12),
        corner in 0usize..3,
    ) {
        let rules = rules(None);
        let what = ["e_a2.end", "e_a3.end", "e_a3"][corner];
        let mut sketch = rectangle();
        let mut at = match corner { 0 => [40.0, 20.0], 1 => [0.0, 20.0], _ => [20.0, 20.0] };
        for (x, y) in path {
            let next = pull(&sketch, &rules, what, at, [x, y]);
            proptest::prop_assert!(next.converged);
            sketch = next.entities;
            at = [x, y];
            let c = corners(&sketch);
            proptest::prop_assert!(near(c[0], [0.0, 0.0]));
            proptest::prop_assert!(near(c[1], [40.0, 0.0]));
            proptest::prop_assert!((c[2][0] - 40.0).abs() < 1e-9 && c[3][0].abs() < 1e-9);
            proptest::prop_assert!((c[2][1] - c[3][1]).abs() < 1e-9);
            proptest::prop_assert!((c[2][1] - y).abs() < 1e-7, "{:?} against {}", c, y);
        }
    }

    /// Fully defined: no pointer path moves anything.
    #[test]
    fn a_fully_defined_sketch_never_moves(
        path in proptest::collection::vec((-100.0f64..100.0, -100.0f64..100.0), 1..6),
    ) {
        let rules = rules(Some(20.0));
        let start = rectangle();
        let mut sketch = start.clone();
        let mut at = [40.0, 20.0];
        for (x, y) in path {
            sketch = pull(&sketch, &rules, "e_a2.end", at, [x, y]).entities;
            at = [x, y];
        }
        for (got, want) in corners(&sketch).iter().zip(corners(&start)) {
            proptest::prop_assert!(near(*got, want));
        }
    }
}
