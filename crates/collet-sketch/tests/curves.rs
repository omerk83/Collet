//! Ellipses and splines through the solver, dragging, mirroring and regions.

use collet_core::{EntityId, IdSource};
use collet_sketch::tools::{Sketch, mirror, trim};
use collet_sketch::{
    Constraint, Entity, Geom, P2, ProfileError, Ref, constraints_from_json, drag,
    entities_from_json, regions, solve,
};
use serde_json::{Value, json};

/// Ids `n1`, `n2`, ... so that tests are reproducible.
struct Counter(u32);

impl IdSource for Counter {
    fn suffix(&mut self) -> String {
        self.0 += 1;
        format!("n{}", self.0)
    }
}

fn entities(value: Value) -> Vec<Entity> {
    entities_from_json(&value).expect("valid entities")
}

fn constraints(value: Value) -> Vec<Constraint> {
    constraints_from_json(&value, "constraints").expect("valid constraints")
}

fn value(c: &Constraint) -> Result<f64, String> {
    c.value
        .as_deref()
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| "no value".to_owned())
}

fn dist(a: P2, b: P2) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn axes(e: &Entity) -> (P2, P2, P2) {
    match e.geom {
        Geom::Ellipse {
            center,
            major,
            minor,
            ..
        } => (center, major, minor),
        ref other => panic!("not an ellipse: {other:?}"),
    }
}

fn right_angle(c: P2, a: P2, b: P2) -> bool {
    let (u, v) = ([a[0] - c[0], a[1] - c[1]], [b[0] - c[0], b[1] - c[1]]);
    ((u[0] * v[0] + u[1] * v[1]) / (dist(a, c) * dist(b, c))).abs() < 1e-9
}

#[test]
fn a_dimensioned_ellipse_is_fully_defined() {
    let e = entities(json!([
        {"id": "e_a", "ellipse": {"center": [0, 0], "major": [19, 0], "minor": [0, 7]}}
    ]));
    // The axes here are not quite at a right angle: the solver puts them right.
    let mut e = e;
    e[0].geom = Geom::Ellipse {
        trim: None,
        center: [0.0, 0.0],
        major: [19.0, 1.0],
        minor: [0.0, 7.0],
    };
    let c = constraints(json!([
        {"id": "c_1", "coincident": ["e_a.center", "origin"]},
        {"id": "c_2", "horizontal": ["origin", "e_a.major"]},
        {"id": "c_3", "distance": {"of": ["e_a.center", "e_a.major"]}, "value": "20"},
        {"id": "c_4", "distance": {"of": ["e_a.center", "e_a.minor"]}, "value": "8"},
    ]));
    let solved = solve(&e, &c, &mut value).expect("solves");
    assert!(solved.converged, "{solved:?}");
    assert_eq!(solved.dof, 0);
    let (center, major, minor) = axes(&solved.entities[0]);
    assert!(dist(center, [0.0, 0.0]) < 1e-9);
    assert!(dist(major, [20.0, 0.0]) < 1e-8, "{major:?}");
    assert!(dist(minor, [0.0, 8.0]) < 1e-8, "{minor:?}");
}

#[test]
fn a_free_ellipse_has_five_degrees_of_freedom_and_a_spline_two_a_point() {
    let e = entities(json!([
        {"id": "e_a", "ellipse": {"center": [0, 0], "major": [8, 0], "minor": [0, 4]}},
        {"id": "e_s", "spline": {"points": [[20, 0], [25, 5], [30, 0]]}}
    ]));
    let solved = solve(&e, &[], &mut value).expect("solves");
    assert_eq!(solved.dof, 5 + 6);
}

#[test]
fn points_lie_on_an_ellipse() {
    let e = entities(json!([
        {"id": "e_a", "ellipse": {"center": [0, 0], "major": [10, 0], "minor": [0, 5]}},
        {"id": "e_p", "point": {"at": [6, 6]}}
    ]));
    let c = constraints(json!([
        {"id": "c_1", "fix": ["e_a.center"], "at": [0, 0]},
        {"id": "c_2", "fix": ["e_a.major"], "at": [10, 0]},
        {"id": "c_3", "fix": ["e_a.minor"], "at": [0, 5]},
        {"id": "c_4", "on": ["e_p", "e_a"]},
    ]));
    let solved = solve(&e, &c, &mut value).expect("solves");
    assert!(solved.converged);
    assert_eq!(solved.dof, 1);
    let Geom::Point { at } = solved.entities[1].geom else {
        panic!("a point");
    };
    assert!(((at[0] / 10.0).powi(2) + (at[1] / 5.0).powi(2) - 1.0).abs() < 1e-8);
}

#[test]
fn a_spline_point_takes_relations_and_dimensions() {
    let e = entities(json!([
        {"id": "e_s", "spline": {"points": [[1, 1], [10, 8], [25, 3]]}}
    ]));
    let c = constraints(json!([
        {"id": "c_1", "coincident": ["e_s.start", "origin"]},
        {"id": "c_2", "horizontal": ["e_s.p1", "e_s.end"]},
        {"id": "c_3", "distance": {"of": ["e_s.p1", "e_s.p3"]}, "value": "30"},
    ]));
    let solved = solve(&e, &c, &mut value).expect("solves");
    assert!(solved.converged);
    let Geom::Spline { ref points, .. } = solved.entities[0].geom else {
        panic!("a spline");
    };
    assert!(dist(points[2], [30.0, 0.0]) < 1e-8, "{points:?}");
    let missing = constraints(json!([{"id": "c_1", "horizontal": ["e_s.p4", "origin"]}]));
    assert!(solve(&e, &missing, &mut value).is_err());
}

#[test]
fn dragging_an_axis_end_keeps_the_right_angle() {
    let e = entities(json!([
        {"id": "e_a", "ellipse": {"center": [0, 0], "major": [10, 0], "minor": [0, 5]}}
    ]));
    let held: Ref = "e_a.major".parse().expect("a ref");
    let out = drag(&e, &[], &mut value, &held, [10.0, 0.0], [8.0, 6.0]).expect("drags");
    let (center, major, minor) = axes(&out.entities[0]);
    assert!(dist(major, [8.0, 6.0]) < 1e-3, "{major:?}");
    assert!(right_angle(center, major, minor));
    let whole: Ref = "e_a".parse().expect("a ref");
    let out = drag(&e, &[], &mut value, &whole, [0.0, 0.0], [3.0, 4.0]).expect("drags");
    assert_eq!(axes(&out.entities[0]).0, [3.0, 4.0]);
}

#[test]
fn a_mirrored_curve_is_symmetric_and_solves_without_moving() {
    let sketch = Sketch {
        entities: entities(json!([
            {"id": "e_m", "line": {"from": [0, -10], "to": [0, 10]}, "construction": true},
            {"id": "e_a", "ellipse": {"center": [8, 0], "major": [12, 0], "minor": [8, 2]}},
            {"id": "e_s", "spline": {"points": [[2, 4], [5, 8], [9, 5]]}}
        ])),
        ..Sketch::default()
    };
    let id = |s: &str| EntityId::parse(s).expect("an id");
    let edited = mirror(
        &sketch,
        &[id("e_a"), id("e_s")],
        &id("e_m"),
        &mut Counter(0),
    )
    .expect("mirrors");
    let s = &edited.sketch;
    let solved = solve(&s.entities, &s.constraints, &mut value).expect("solves");
    assert!(solved.converged);
    for (a, b) in solved.entities.iter().zip(&s.entities) {
        assert_eq!(a.geom, b.geom);
    }
    // Nothing crosses the ellipse, so trimming it removes it.
    let trimmed = trim(&sketch, &id("e_a"), [12.0, 0.0], &mut Counter(0)).expect("trims");
    assert_eq!(trimmed.removed, ["e_a"]);
}

#[test]
fn ellipses_and_splines_bound_regions() {
    let mut e = entities(json!([
        {"id": "e_c", "circle": {"center": [0, 0], "radius": 5}},
        {"id": "e_a", "ellipse": {"center": [20, 0], "major": [28, 0], "minor": [20, -4]}},
        {"id": "e_s", "spline": {"points": [[0, 20], [10, 26], [20, 20]]}},
        {"id": "e_l", "line": {"from": [20, 20], "to": [0, 20]}}
    ]));
    let found = regions(&e, 1e-7).expect("closed");
    assert_eq!(found.len(), 3);
    let pi = std::f64::consts::PI;
    assert!((found[0].area() - 25.0 * pi).abs() < 1e-9);
    // An ellipse drawn clockwise is still a region, of area pi a b.
    assert!(
        (found[1].area() - 32.0 * pi).abs() < 1e-9,
        "{}",
        found[1].area()
    );
    // The area between the line and the spline, from a fine sampling of the spline.
    let fine = collet_sketch::curve::spline_polyline(
        &[[0.0, 20.0], [10.0, 26.0], [20.0, 20.0]],
        false,
        4000,
    );
    let under: f64 = fine
        .windows(2)
        .map(|w| (w[1][0] - w[0][0]) * (w[0][1] + w[1][1] - 40.0) / 2.0)
        .sum();
    assert!(
        (found[2].area() - under).abs() < 1e-5,
        "{}",
        found[2].area()
    );

    // A line across the ellipse is refused: ellipses are not split.
    e.extend(entities(
        json!([{"id": "e_x", "line": {"from": [20, -8], "to": [20, 8]}}]),
    ));
    assert!(matches!(
        regions(&e, 1e-7),
        Err(ProfileError::Crossing { .. })
    ));
}
