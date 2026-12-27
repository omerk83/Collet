//! The solver on whole sketches, through the JSON forms.

use collet_sketch::{
    Constraint, Entity, Geom, Solution, State, constraints_from_json, entities_from_json, solve,
};
use serde_json::{Value, json};

fn entities(value: Value) -> Vec<Entity> {
    entities_from_json(&value).expect("entities")
}

fn constraints(value: Value) -> Vec<Constraint> {
    constraints_from_json(&value, "constraints").expect("constraints")
}

/// Dimension values are plain numbers in these tests.
fn run(entities: &[Entity], constraints: &[Constraint]) -> Solution {
    solve(entities, constraints, &mut |c| {
        c.value
            .as_deref()
            .unwrap_or_default()
            .parse::<f64>()
            .map_err(|e| e.to_string())
    })
    .expect("solves")
}

fn line(solution: &Solution, i: usize) -> ([f64; 2], [f64; 2]) {
    match solution.entities[i].geom {
        Geom::Line { from, to } => (from, to),
        ref other => panic!("not a line: {other:?}"),
    }
}

fn near(a: [f64; 2], b: [f64; 2]) -> bool {
    (a[0] - b[0]).abs() < 1e-7 && (a[1] - b[1]).abs() < 1e-7
}

/// A rectangle drawn roughly, anticlockwise from the origin.
fn rough_rectangle() -> Vec<Entity> {
    entities(json!([
        {"id": "e_a1", "line": {"from": [0.5, -0.3], "to": [38, 1]}},
        {"id": "e_a2", "line": {"from": [38, 1], "to": [41, 22]}},
        {"id": "e_a3", "line": {"from": [41, 22], "to": [-1, 19]}},
        {"id": "e_a4", "line": {"from": [-1, 19], "to": [0.5, -0.3]}}
    ]))
}

fn rectangle_rules(width: Option<f64>, height: f64) -> Vec<Constraint> {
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
        json!({"id": "c_h", "distance": {"of": ["e_a2"]}, "value": height}),
    ];
    if let Some(width) = width {
        list.push(json!({"id": "c_w", "distance": {"of": ["e_a1"]}, "value": width}));
    }
    constraints(Value::Array(list))
}

#[test]
fn a_dimensioned_rectangle_is_fully_defined() {
    let solution = run(&rough_rectangle(), &rectangle_rules(Some(40.0), 20.0));
    assert!(solution.converged);
    assert_eq!(solution.dof, 0);
    assert!(solution.states.iter().all(|s| *s == State::Defined));
    assert!(solution.redundant.is_empty() && solution.conflicting.is_empty());
    assert!(!solution.flipped);
    let corners = [[0.0, 0.0], [40.0, 0.0], [40.0, 20.0], [0.0, 20.0]];
    for i in 0..4 {
        let (from, to) = line(&solution, i);
        assert!(near(from, corners[i]), "{from:?}");
        assert!(near(to, corners[(i + 1) % 4]), "{to:?}");
    }
}

#[test]
fn changing_a_dimension_moves_the_sketch_without_turning_it_over() {
    let first = run(&rough_rectangle(), &rectangle_rules(Some(40.0), 20.0));
    for (width, height) in [(60.0, 20.0), (5.0, 300.0), (4000.0, 0.01)] {
        let next = run(&first.entities, &rectangle_rules(Some(width), height));
        assert!(next.converged && !next.flipped, "{width} x {height}");
        assert_eq!(next.dof, 0);
        let (_, corner) = line(&next, 1);
        assert!(near(corner, [width, height]), "{corner:?}");
    }
}

#[test]
fn a_missing_dimension_leaves_one_freedom_and_says_where() {
    let start = run(&rough_rectangle(), &rectangle_rules(Some(40.0), 20.0));
    let solution = run(&start.entities, &rectangle_rules(None, 20.0));
    assert!(solution.converged);
    assert_eq!(solution.dof, 1);
    // The left side is held by the origin; the other three can still move with the width.
    assert_eq!(
        solution.states,
        [State::Free, State::Free, State::Free, State::Defined]
    );
    // Nothing asked the sketch to move, so it did not.
    assert_eq!(solution.entities, start.entities);
}

#[test]
fn a_contradiction_names_the_later_constraint() {
    let mut rules = rectangle_rules(Some(40.0), 20.0);
    rules.extend(constraints(json!([
        {"id": "c_x", "distance": {"of": ["e_a3"]}, "value": 55}
    ])));
    let solution = run(&rough_rectangle(), &rules);
    assert!(!solution.converged);
    assert_eq!(
        solution
            .conflicting
            .iter()
            .map(|c| c.as_str())
            .collect::<Vec<_>>(),
        ["c_x"]
    );
    assert_eq!(solution.states[2], State::Conflict);
    assert_eq!(solution.states[1], State::Defined);
}

#[test]
fn a_repeated_constraint_is_redundant_not_wrong() {
    let mut rules = rectangle_rules(Some(40.0), 20.0);
    rules.extend(constraints(json!([
        {"id": "c_x", "distance": {"of": ["e_a3"]}, "value": 40},
        {"id": "c_y", "parallel": ["e_a1", "e_a3"]}
    ])));
    let solution = run(&rough_rectangle(), &rules);
    assert!(solution.converged);
    assert_eq!(solution.dof, 0);
    assert!(solution.conflicting.is_empty());
    assert_eq!(
        solution
            .redundant
            .iter()
            .map(|c| c.as_str())
            .collect::<Vec<_>>(),
        ["c_x", "c_y"]
    );
}

#[test]
fn groups_fail_alone() {
    // Two separate sketches in one: a contradiction in the second leaves the first solved.
    let mut all = rough_rectangle();
    all.extend(entities(json!([
        {"id": "e_b1", "line": {"from": [100, 0], "to": [110, 1]}}
    ])));
    let mut rules = rectangle_rules(Some(40.0), 20.0);
    rules.extend(constraints(json!([
        {"id": "c_b1", "distance": {"of": ["e_b1"]}, "value": 10},
        {"id": "c_b2", "distance": {"of": ["e_b1"]}, "value": 12}
    ])));
    let solution = run(&all, &rules);
    assert!(!solution.converged);
    assert_eq!(solution.conflicting.len(), 1);
    assert_eq!(&solution.states[..4], [State::Defined; 4]);
    assert_eq!(solution.states[4], State::Conflict);
    let (_, corner) = line(&solution, 1);
    assert!(near(corner, [40.0, 20.0]));
}

#[test]
fn a_slot_with_tangent_arcs() {
    // Two lines joined by two half circles, 30 between centres, radius 4.
    // Drawn roughly: an arc in a file must be a true arc, so its end is placed by angle.
    let end = |center: [f64; 2], from: [f64; 2], degrees: f64| {
        let r = (from[0] - center[0]).hypot(from[1] - center[1]);
        let a = degrees.to_radians();
        [center[0] + r * a.cos(), center[1] + r * a.sin()]
    };
    let right = end([30.5, 0.2], [29.0, -3.8], 80.0);
    let left = end([0.1, -0.1], [0.3, 4.0], 265.0);
    let sketch = entities(json!([
        {"id": "e_a1", "line": {"from": [0, -4.2], "to": [29, -3.8]}},
        {"id": "e_a2", "arc": {"center": [30.5, 0.2], "from": [29, -3.8], "to": right}},
        {"id": "e_a3", "line": {"from": [31, 4.1], "to": [0.3, 4]}},
        {"id": "e_a4", "arc": {"center": [0.1, -0.1], "from": [0.3, 4], "to": left}}
    ]));
    let rules = constraints(json!([
        {"id": "c_1", "coincident": ["e_a1.end", "e_a2.start"]},
        {"id": "c_2", "coincident": ["e_a2.end", "e_a3.start"]},
        {"id": "c_3", "coincident": ["e_a3.end", "e_a4.start"]},
        {"id": "c_4", "coincident": ["e_a4.end", "e_a1.start"]},
        {"id": "c_5", "tangent": ["e_a1", "e_a2"]},
        {"id": "c_6", "tangent": ["e_a2", "e_a3"]},
        {"id": "c_7", "tangent": ["e_a3", "e_a4"]},
        {"id": "c_8", "tangent": ["e_a4", "e_a1"]},
        {"id": "c_9", "horizontal": ["e_a1"]},
        {"id": "c_10", "coincident": ["e_a4.center", "origin"]},
        {"id": "c_13", "horizontal": ["e_a4.center", "e_a2.center"]},
        {"id": "c_11", "radius": {"of": ["e_a4"]}, "value": 4},
        {"id": "c_12", "distance": {"of": ["e_a4.center", "e_a2.center"]}, "value": 30}
    ]));
    let solution = run(&sketch, &rules);
    assert!(solution.converged, "{solution:?}");
    assert_eq!(solution.dof, 0, "{:?}", solution.states);
    let (from, to) = line(&solution, 0);
    assert!(
        near(from, [0.0, -4.0]) && near(to, [30.0, -4.0]),
        "{from:?} {to:?}"
    );
    let Geom::Arc { center, from, to } = solution.entities[1].geom else {
        panic!("arc")
    };
    assert!(near(center, [30.0, 0.0]) && near(from, [30.0, -4.0]) && near(to, [30.0, 4.0]));
    // The area the slot encloses: a 30 x 8 rectangle and a circle of radius 4.
    let regions = collet_sketch::regions(&solution.entities, 1e-6).expect("closed");
    assert_eq!(regions.len(), 1);
}

#[test]
fn circles_angles_and_offsets() {
    let sketch = entities(json!([
        {"id": "e_a1", "circle": {"center": [18, 11], "radius": 4}},
        {"id": "e_a2", "line": {"from": [0, 0], "to": [10, 1]}},
        {"id": "e_a3", "line": {"from": [0, 0], "to": [8, 5]}},
        {"id": "e_a4", "point": {"at": [4, 7]}}
    ]));
    let rules = constraints(json!([
        {"id": "c_1", "coincident": ["e_a2.start", "origin"]},
        {"id": "c_2", "coincident": ["e_a3.start", "origin"]},
        {"id": "c_3", "horizontal": ["e_a2"]},
        {"id": "c_4", "midpoint": ["e_a4", "e_a3"]},
        {"id": "c_d1", "distance": {"of": ["origin", "e_a1.center"], "direction": "horizontal"}, "value": 20},
        {"id": "c_d2", "distance": {"of": ["origin", "e_a1.center"], "direction": "vertical"}, "value": 10},
        {"id": "c_d3", "diameter": {"of": ["e_a1"]}, "value": 10},
        {"id": "c_d4", "distance": {"of": ["e_a2"]}, "value": 10},
        {"id": "c_d5", "distance": {"of": ["e_a3"]}, "value": 10},
        {"id": "c_d6", "angle": {"of": ["e_a2", "e_a3"]}, "value": std::f64::consts::FRAC_PI_6}
    ]));
    let solution = run(&sketch, &rules);
    assert!(solution.converged);
    assert_eq!(solution.dof, 0);
    let Geom::Circle { center, radius } = solution.entities[0].geom else {
        panic!("circle")
    };
    assert!(near(center, [20.0, 10.0]) && (radius - 5.0).abs() < 1e-7);
    let (_, tip) = line(&solution, 2);
    assert!(near(tip, [75f64.sqrt(), 5.0]), "{tip:?}");
    let Geom::Point { at } = solution.entities[3].geom else {
        panic!("point")
    };
    assert!(near(at, [75f64.sqrt() / 2.0, 2.5]));
}

#[test]
fn the_same_sketch_solves_to_the_same_numbers() {
    let a = run(&rough_rectangle(), &rectangle_rules(Some(40.0), 20.0));
    let b = run(&rough_rectangle(), &rectangle_rules(Some(40.0), 20.0));
    assert_eq!(a, b);
}

#[test]
fn nonsense_is_an_error_that_names_the_constraint() {
    let sketch = rough_rectangle();
    for (rule, expect) in [
        (json!({"id": "c_x", "tangent": ["e_a1", "e_a2"]}), "tangent"),
        (
            json!({"id": "c_x", "coincident": ["e_a1", "e_a2.start"]}),
            "e_a1.start",
        ),
        (json!({"id": "c_x", "parallel": ["e_a1", "e_zz"]}), "e_zz"),
        (
            json!({"id": "c_x", "radius": {"of": ["e_a1"]}, "value": 3}),
            "not an arc",
        ),
        (
            json!({"id": "c_x", "distance": {"of": ["e_a1"]}, "value": -3}),
            "more than zero",
        ),
        (
            json!({"id": "c_x", "distance": {"of": ["e_a1"]}, "value": "wide"}),
            "wide",
        ),
    ] {
        let rules = constraints(json!([rule]));
        let error = solve(&sketch, &rules, &mut |c| {
            c.value
                .as_deref()
                .unwrap_or_default()
                .parse::<f64>()
                .map_err(|e| e.to_string())
        })
        .expect_err("refused");
        assert_eq!(error.constraint.as_str(), "c_x");
        assert!(error.message.contains(expect), "{}", error.message);
    }
}

#[test]
fn a_circle_tangent_to_two_lines_stays_on_its_side() {
    // A circle in the corner of two fixed lines; it starts above the first and right of
    // the second and must stay there, not jump to one of the three other corners.
    let sketch = entities(json!([
        {"id": "e_a1", "line": {"from": [0, 0], "to": [50, 0]}},
        {"id": "e_a2", "line": {"from": [0, 0], "to": [0, 50]}},
        {"id": "e_a3", "circle": {"center": [9, 12], "radius": 7}}
    ]));
    let rules = |radius: f64| {
        constraints(json!([
            {"id": "c_1", "fix": ["e_a1.start"], "at": [0, 0]},
            {"id": "c_2", "fix": ["e_a1.end"], "at": [50, 0]},
            {"id": "c_3", "fix": ["e_a2.start"], "at": [0, 0]},
            {"id": "c_4", "fix": ["e_a2.end"], "at": [0, 50]},
            {"id": "c_5", "tangent": ["e_a1", "e_a3"]},
            {"id": "c_6", "tangent": ["e_a3", "e_a2"]},
            {"id": "c_7", "radius": {"of": ["e_a3"]}, "value": radius}
        ]))
    };
    let mut sketch = sketch;
    for radius in [6.0, 30.0, 0.5] {
        let solution = run(&sketch, &rules(radius));
        assert!(solution.converged);
        assert_eq!(solution.dof, 0);
        let Geom::Circle { center, .. } = solution.entities[2].geom else {
            panic!("circle")
        };
        assert!(near(center, [radius, radius]), "{center:?}");
        sketch = solution.entities;
    }
}

/// An arc whose end is pulled past its start turns inside out: a quarter circle becomes
/// nearly a full one. Before this was checked, the solve reported nothing.
#[test]
fn an_arc_turned_inside_out_is_reported() {
    let rules = |d: f64| {
        constraints(json!([
            {"id": "c_1", "coincident": ["e_a1.center", "origin"]},
            {"id": "c_2", "fix": ["e_a1.start"], "at": [10, 0]},
            {"id": "c_3", "fix": ["e_p1"], "at": [10, -3]},
            {"id": "c_4", "distance": {"of": ["e_a1.end", "e_p1"]}, "value": d}
        ]))
    };
    let sketch = entities(json!([
        {"id": "e_a1", "arc": {"center": [0, 0], "from": [10, 0], "to": [0, 10]}},
        {"id": "e_p1", "point": {"at": [10, -3]}}
    ]));
    let sweep = |solution: &Solution| {
        let Geom::Arc { center, from, to } = solution.entities[0].geom else {
            panic!("arc")
        };
        let angle = |p: [f64; 2]| (p[1] - center[1]).atan2(p[0] - center[0]);
        (angle(to) - angle(from))
            .rem_euclid(std::f64::consts::TAU)
            .to_degrees()
    };
    // The end stays above its start: a smaller arc, not a flip.
    let kept = run(&sketch, &rules(5.0));
    assert!(kept.converged && !kept.flipped);
    assert!(sweep(&kept) < 90.0);
    // Every point 1 mm from (10, -3) on the circle lies below the start: the only solutions
    // are arcs of more than 340 degrees. Stepping cannot avoid it, so it is reported.
    let turned = run(&sketch, &rules(1.0));
    assert!(turned.converged && turned.flipped);
    assert!(sweep(&turned) > 340.0, "{}", sweep(&turned));
}

fn two_free_lines() -> Vec<Entity> {
    entities(json!([
        {"id": "e_a1", "line": {"from": [0, 0], "to": [10, 1]}},
        {"id": "e_a2", "line": {"from": [20, 5], "to": [30, 3]}}
    ]))
}

#[test]
fn collinear_takes_two_degrees_of_freedom_and_puts_both_lines_on_one() {
    let free = run(&two_free_lines(), &[]);
    assert_eq!(free.dof, 8);
    let rules = constraints(json!([{"id": "c_1", "collinear": ["e_a1", "e_a2"]}]));
    let solution = run(&two_free_lines(), &rules);
    assert!(solution.converged);
    assert_eq!(solution.dof, 6);
    let (a, b) = (line(&solution, 0), line(&solution, 1));
    let u = [a.1[0] - a.0[0], a.1[1] - a.0[1]];
    for p in [b.0, b.1] {
        let cross = u[0] * (p[1] - a.0[1]) - u[1] * (p[0] - a.0[0]);
        assert!(cross.abs() < 1e-7, "{p:?} is off the first line: {cross}");
    }
}

#[test]
fn collinear_with_parallel_is_redundant_not_an_error() {
    let rules = constraints(json!([
        {"id": "c_1", "collinear": ["e_a1", "e_a2"]},
        {"id": "c_2", "parallel": ["e_a1", "e_a2"]}
    ]));
    let solution = run(&two_free_lines(), &rules);
    assert!(solution.converged);
    assert!(solution.conflicting.is_empty());
    assert_eq!(solution.dof, 6);
    assert_eq!(
        solution
            .redundant
            .iter()
            .map(|c| c.as_str())
            .collect::<Vec<_>>(),
        ["c_2"]
    );
}
