#![allow(clippy::unwrap_used)]

use serde_json::{Value, json};

use super::*;
use crate::State;

fn run(entities: Value, constraints: Value) -> Solution3 {
    let entities = entities_from_json(&entities).unwrap();
    let constraints = constraints_from_json(&constraints, "constraints").unwrap();
    solve(&entities, &constraints, &mut |c| {
        let v: f64 = c.value.as_deref().unwrap().parse().unwrap();
        Ok(if c.rule == Rule3::Angle {
            v.to_radians()
        } else {
            v
        })
    })
    .unwrap()
}

fn line(solution: &Solution3, i: usize) -> (P3, P3) {
    match solution.entities[i].geom {
        Geom3::Line { from, to } => (from, to),
        _ => panic!("not a line"),
    }
}

fn length(a: P3, b: P3) -> f64 {
    (0..3).map(|i| (b[i] - a[i]).powi(2)).sum::<f64>().sqrt()
}

fn near(a: P3, b: P3) {
    assert!(length(a, b) < 1e-7, "{a:?} is not {b:?}");
}

fn cube_corner() -> (Value, Value) {
    let entities = json!([
        {"id": "e_x", "line": {"from": [1, 2, -1], "to": [90, 4, 3]}},
        {"id": "e_y", "line": {"from": [92, 1, 2], "to": [95, 55, -2]}},
        {"id": "e_z", "line": {"from": [88, 52, 1], "to": [93, 47, 70]}},
    ]);
    let constraints = json!([
        {"id": "c_f", "fix": ["e_x.start"], "at": [0, 0, 0]},
        {"id": "c_1", "along_x": ["e_x"]},
        {"id": "c_2", "coincident": ["e_x.end", "e_y.start"]},
        {"id": "c_3", "along_y": ["e_y"]},
        {"id": "c_4", "coincident": ["e_y.end", "e_z.start"]},
        {"id": "c_5", "along_z": ["e_z"]},
        {"id": "c_d1", "distance": {"of": ["e_x"]}, "value": "100"},
        {"id": "c_d2", "distance": {"of": ["e_y"]}, "value": "60"},
        {"id": "c_d3", "distance": {"of": ["e_z"]}, "value": "80"},
    ]);
    (entities, constraints)
}

#[test]
fn three_lines_along_the_axes_are_fully_defined() {
    let (entities, constraints) = cube_corner();
    let s = run(entities, constraints);
    assert!(s.converged && !s.flipped, "{s:?}");
    assert_eq!(s.dof, 0);
    assert!(s.redundant.is_empty() && s.conflicting.is_empty());
    assert!(s.states.iter().all(|st| *st == State::Defined));
    near(line(&s, 0).1, [100.0, 0.0, 0.0]);
    near(line(&s, 1).1, [100.0, 60.0, 0.0]);
    near(line(&s, 2).1, [100.0, 60.0, 80.0]);
}

#[test]
fn the_same_sketch_gives_the_same_numbers() {
    let (entities, constraints) = cube_corner();
    assert_eq!(
        run(entities.clone(), constraints.clone()),
        run(entities, constraints)
    );
}

#[test]
fn free_entities_stay_where_they_are() {
    let s = run(
        json!([{"id": "e_a", "line": {"from": [1, 2, 3], "to": [4, 6, 3]}}]),
        json!([]),
    );
    assert_eq!(s.dof, 6);
    assert_eq!(line(&s, 0), ([1.0, 2.0, 3.0], [4.0, 6.0, 3.0]));
}

#[test]
fn a_line_turned_to_an_axis_keeps_its_length() {
    let s = run(
        json!([{"id": "e_a", "line": {"from": [0, 0, 0], "to": [30, 40, 0]}}]),
        json!([{"id": "c_1", "along_x": ["e_a"]}]),
    );
    let (from, to) = line(&s, 0);
    assert!((length(from, to) - 50.0).abs() < 1e-7, "{from:?} {to:?}");
    assert_eq!(s.dof, 4);
}

#[test]
fn a_dimension_in_conflict_is_named_and_one_that_adds_nothing_is_redundant() {
    let (entities, mut constraints) = cube_corner();
    constraints
        .as_array_mut()
        .unwrap()
        .push(json!({"id": "c_bad", "distance": {"of": ["origin", "e_y.end"]}, "value": "500"}));
    let s = run(entities.clone(), constraints);
    assert!(!s.converged || !s.conflicting.is_empty(), "{s:?}");
    let (entities2, mut constraints) = cube_corner();
    constraints
        .as_array_mut()
        .unwrap()
        .push(json!({"id": "c_again", "parallel_xy": ["e_x"]}));
    let s = run(entities2, constraints);
    assert_eq!(s.redundant.len(), 1);
    assert_eq!(s.redundant[0].to_string(), "c_again");
    assert!(s.conflicting.is_empty());
}

#[test]
fn a_brace_takes_its_length_from_the_corner_points() {
    // A diagonal brace from the foot of one post to the top of the other: sqrt(300^2+400^2).
    let s = run(
        json!([
            {"id": "e_p", "line": {"from": [0, 0, 0], "to": [0, 0, 390]}},
            {"id": "e_b", "line": {"from": [280, 5, 2], "to": [3, 1, 395]}},
        ]),
        json!([
            {"id": "c_f", "fix": ["e_p.start"], "at": [0, 0, 0]},
            {"id": "c_1", "along_z": ["e_p"]},
            {"id": "c_d1", "distance": {"of": ["e_p"]}, "value": "400"},
            {"id": "c_2", "coincident": ["e_p.end", "e_b.end"]},
            {"id": "c_3", "on_xy": ["e_b.start"]},
            {"id": "c_4", "on_zx": ["e_b.start"]},
            {"id": "c_d2", "distance": {"of": ["origin", "e_b.start"], "direction": "x"}, "value": "300"},
        ]),
    );
    assert!(s.converged, "{s:?}");
    assert_eq!(s.dof, 0);
    let (from, to) = line(&s, 1);
    near(from, [300.0, 0.0, 0.0]);
    assert!((length(from, to) - 500.0).abs() < 1e-7);
}

#[test]
fn angle_parallel_perpendicular_equal_midpoint_and_collinear() {
    let s = run(
        json!([
            {"id": "e_a", "line": {"from": [0, 0, 0], "to": [100, 0, 0]}},
            {"id": "e_b", "line": {"from": [0, 0, 0], "to": [50, 0, 0]}},
            {"id": "e_c", "line": {"from": [10, 30, 0], "to": [100, 35, 4]}},
            {"id": "e_d", "line": {"from": [1, 1, 1], "to": [3, 4, 60]}},
            {"id": "e_m", "point": {"at": [40, 1, 1]}},
        ]),
        json!([
            {"id": "c_f", "fix": ["e_a.start"], "at": [0, 0, 0]},
            {"id": "c_g", "fix": ["e_a.end"], "at": [100, 0, 0]},
            {"id": "c_h", "coincident": ["e_b.start", "origin"]},
            {"id": "c_d1", "angle": {"of": ["e_a", "e_b"]}, "value": "60"},
            {"id": "c_1", "parallel": ["e_a", "e_c"]},
            {"id": "c_2", "equal": ["e_a", "e_c"]},
            {"id": "c_3", "perpendicular": ["e_a", "e_d"]},
            {"id": "c_4", "midpoint": ["e_m", "e_a"]},
        ]),
    );
    assert!(s.converged && s.conflicting.is_empty(), "{s:?}");
    let (from, to) = line(&s, 1);
    near(from, [0.0; 3]);
    let cos = to[0] / length(from, to);
    assert!((cos - 0.5).abs() < 1e-7, "{to:?}");
    let (from, to) = line(&s, 2);
    assert!((to[1] - from[1]).abs() < 1e-7 && (to[2] - from[2]).abs() < 1e-7);
    assert!((length(from, to) - 100.0).abs() < 1e-6);
    let (from, to) = line(&s, 3);
    assert!((to[0] - from[0]).abs() < 1e-7);
    match s.entities[4].geom {
        Geom3::Point { at } => near(at, [50.0, 0.0, 0.0]),
        _ => panic!("not a point"),
    }
}

#[test]
fn a_bend_is_tangent_to_both_runs() {
    // Two runs joined by a quarter bend of radius 50, rising out of the XY plane.
    let s = run(
        json!([
            {"id": "e_a", "line": {"from": [0, 0, 0], "to": [95, 2, 0]}},
            {"id": "e_r", "arc": {"center": [96, 1, 49], "from": [95, 2, 0], "to": [148, 1, 52], "normal": [0.02, -1, 0.01]}},
            {"id": "e_b", "line": {"from": [148, 1, 52], "to": [151, 0, 150]}},
        ]),
        json!([
            {"id": "c_f", "fix": ["e_a.start"], "at": [0, 0, 0]},
            {"id": "c_1", "along_x": ["e_a"]},
            {"id": "c_2", "coincident": ["e_a.end", "e_r.start"]},
            {"id": "c_3", "coincident": ["e_r.end", "e_b.start"]},
            {"id": "c_4", "tangent": ["e_a", "e_r"]},
            {"id": "c_5", "tangent": ["e_r", "e_b"]},
            {"id": "c_6", "along_z": ["e_b"]},
            {"id": "c_7", "on_zx": ["e_r.center"]},
            {"id": "c_d1", "distance": {"of": ["e_a"]}, "value": "100"},
            {"id": "c_d2", "radius": {"of": ["e_r"]}, "value": "50"},
            {"id": "c_d3", "distance": {"of": ["e_b"]}, "value": "70"},
        ]),
    );
    assert!(s.converged && s.conflicting.is_empty(), "{s:?}");
    assert_eq!(s.dof, 0, "{s:?}");
    near(line(&s, 0).1, [100.0, 0.0, 0.0]);
    near(line(&s, 2).0, [150.0, 0.0, 50.0]);
    near(line(&s, 2).1, [150.0, 0.0, 120.0]);
}

#[test]
fn entities_round_trip_and_reading_is_strict() {
    let text = json!([
        {"id": "e_a", "line": {"from": [0, 0, 0], "to": [1.5, 0, 2]}},
        {"id": "e_b", "arc": {"center": [0, 0, 0], "from": [1, 0, 0], "to": [0, 1, 0], "normal": [0, 0, 1]}},
        {"id": "e_c", "point": {"at": [1, 2, 3]}, "construction": true},
    ]);
    assert_eq!(entities_to_json(&entities_from_json(&text).unwrap()), text);
    for bad in [
        json!([{"id": "e_a", "line": {"from": [0, 0], "to": [1, 0]}}]),
        json!([{"id": "e_a", "circle": {"center": [0, 0, 0], "radius": 1}}]),
        json!([{"id": "e_a", "arc": {"center": [0, 0, 0], "from": [1, 0, 0], "to": [0, 1, 0], "normal": [0, 0, 0]}}]),
    ] {
        assert!(entities_from_json(&bad).is_err(), "{bad}");
    }
    assert!(constraints_from_json(&json!([{"id": "c_1", "horizontal": ["e_a"]}]), "c").is_err());
}

#[test]
fn a_dragged_point_takes_what_is_joined_to_it_and_keeps_the_dimensions() {
    let (entities, constraints) = cube_corner();
    let start = run(entities, constraints.clone()).entities;
    let constraints = constraints_from_json(&constraints, "c").unwrap();
    // Without the length of the post, its top can be pulled up, and only up.
    let free: Vec<_> = constraints
        .iter()
        .filter(|c| c.id.to_string() != "c_d3")
        .cloned()
        .collect();
    let grabbed: crate::Ref = "e_z.end".parse().unwrap();
    let out = drag(&start, &free, &[(grabbed.clone(), [130.0, 90.0, 150.0])]);
    near(point_of(&out, &grabbed).unwrap(), [100.0, 60.0, 150.0]);
    // Fully defined, nothing moves.
    let out = drag(
        &start,
        &constraints,
        &[(grabbed.clone(), [130.0, 90.0, 150.0])],
    );
    near(point_of(&out, &grabbed).unwrap(), [100.0, 60.0, 80.0]);
}

#[test]
fn a_dragged_corner_stretches_the_line_and_takes_the_post() {
    let entities = entities_from_json(&json!([
        {"id": "e_a", "line": {"from": [0, 0, 0], "to": [30, 0, 0]}},
        {"id": "e_p", "line": {"from": [30, 0, 0], "to": [30, 0, 20]}},
    ]))
    .unwrap();
    let constraints = constraints_from_json(
        &json!([
            {"id": "c_o", "coincident": ["e_a.start", "origin"]},
            {"id": "c_x", "along_x": ["e_a"]},
            {"id": "c_j", "coincident": ["e_p.start", "e_a.end"]},
            {"id": "c_z", "along_z": ["e_p"]},
        ]),
        "c",
    )
    .unwrap();
    let grabbed: crate::Ref = "e_a.end".parse().unwrap();
    // The pointer is a little off the axis, as a hand is.
    let out = drag(
        &entities,
        &constraints,
        &[(grabbed.clone(), [40.0, 0.3, 0.0])],
    );
    near(point_of(&out, &grabbed).unwrap(), [40.0, 0.0, 0.0]);
    near(line_of(&out[1]).1, [40.0, 0.0, 20.0]);
}

fn line_of(entity: &Entity3) -> (P3, P3) {
    match entity.geom {
        Geom3::Line { from, to } => (from, to),
        _ => panic!("not a line"),
    }
}

#[test]
fn a_relation_that_would_shrink_a_line_to_nothing_is_in_conflict() {
    let entities = json!([
        {"id": "e_z", "line": {"from": [0, 0, 0], "to": [0, 0, 40]}},
    ]);
    let constraints = json!([
        {"id": "c_z", "along_z": ["e_z"]},
        {"id": "c_x", "along_x": ["e_z"]},
    ]);
    let s = run(entities, constraints);
    assert!(!s.converged, "{s:?}");
    assert_eq!(s.conflicting, ["c_x".parse().unwrap()]);
    near(line(&s, 0).1, [0.0, 0.0, 40.0]);
}
