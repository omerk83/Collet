//! `on` and `tangent` with ellipses and splines, checked against the curves themselves.

use collet_sketch::curve::spline_beziers;
use collet_sketch::{
    Constraint, Entity, Geom, P2, Solution, constraints_from_json, entities_from_json, solve,
};
use serde_json::{Value, json};

fn entities(value: Value) -> Vec<Entity> {
    entities_from_json(&value).expect("valid entities")
}

fn solved(e: &[Entity], c: Value) -> Solution {
    let c: Vec<Constraint> = constraints_from_json(&c, "constraints").expect("valid");
    let s = solve(e, &c, &mut |_| Err("no dimensions".to_owned())).expect("solves");
    assert!(s.converged, "{s:?}");
    s
}

fn line(e: &Entity) -> (P2, P2) {
    match e.geom {
        Geom::Line { from, to } => (from, to),
        ref other => panic!("not a line: {other:?}"),
    }
}

fn beziers(e: &Entity) -> Vec<[P2; 4]> {
    match e.geom {
        Geom::Spline {
            ref points, closed, ..
        } => spline_beziers(points, closed),
        ref other => panic!("not a spline: {other:?}"),
    }
}

fn sine(a: P2, b: P2) -> f64 {
    (a[0] * b[1] - a[1] * b[0]) / (a[0].hypot(a[1]) * b[0].hypot(b[1]))
}

fn sub(a: P2, b: P2) -> P2 {
    [a[0] - b[0], a[1] - b[1]]
}

const ELLIPSE: &str =
    r#"{"id": "e_a", "ellipse": {"center": [0, 0], "major": [10, 0], "minor": [0, 5]}}"#;

fn held_ellipse() -> Vec<Value> {
    [("center", [0, 0]), ("major", [10, 0]), ("minor", [0, 5])]
        .iter()
        .enumerate()
        .map(|(i, (w, at))| json!({"id": format!("c_f{i}"), "fix": [format!("e_a.{w}")], "at": at}))
        .collect()
}

#[test]
fn a_line_touches_an_ellipse_anywhere() {
    let ellipse: Value = serde_json::from_str(ELLIPSE).expect("json");
    let e = entities(json!([ellipse,
        {"id": "e_l", "line": {"from": [-12, 8], "to": [12, 7]}}]));
    let mut c = held_ellipse();
    c.push(json!({"id": "c_1", "tangent": ["e_l", "e_a"]}));
    c.push(json!({"id": "c_2", "horizontal": ["e_l"]}));
    let s = solved(&e, Value::Array(c));
    let (from, to) = line(&s.entities[1]);
    // The top of the ellipse.
    assert!(
        (from[1] - 5.0).abs() < 1e-8 && (to[1] - 5.0).abs() < 1e-8,
        "{from:?} {to:?}"
    );
}

#[test]
fn a_line_touches_an_ellipse_at_its_own_end() {
    let ellipse: Value = serde_json::from_str(ELLIPSE).expect("json");
    let e = entities(json!([ellipse,
        {"id": "e_l", "line": {"from": [6, 4], "to": [14, 0]}}]));
    let mut c = held_ellipse();
    c.push(json!({"id": "c_1", "on": ["e_l.start", "e_a"]}));
    c.push(json!({"id": "c_2", "tangent": ["e_a", "e_l"]}));
    let s = solved(&e, Value::Array(c));
    let (p, q) = line(&s.entities[1]);
    assert!(((p[0] / 10.0).powi(2) + (p[1] / 5.0).powi(2) - 1.0).abs() < 1e-8);
    let normal = [p[0] / 100.0, p[1] / 25.0];
    let d = sub(q, p);
    assert!((d[0] * normal[0] + d[1] * normal[1]).abs() < 1e-8);
    // One freedom for where it touches, one for how long it is.
    assert_eq!(s.dof, 2);
}

#[test]
fn a_line_leaves_the_end_of_a_spline_along_it() {
    let e = entities(json!([
        {"id": "e_s", "spline": {"points": [[0, 0], [10, 8], [25, 6]]}},
        {"id": "e_l", "line": {"from": [25, 6], "to": [40, 9]}}]));
    let s = solved(
        &e,
        json!([
            {"id": "c_1", "coincident": ["e_l.start", "e_s.end"]},
            {"id": "c_2", "tangent": ["e_s", "e_l"]},
            {"id": "c_3", "fix": ["e_s.p1"], "at": [0, 0]},
            {"id": "c_4", "fix": ["e_s.p2"], "at": [10, 8]},
        ]),
    );
    let spans = beziers(&s.entities[0]);
    let last = spans[spans.len() - 1];
    let (from, to) = line(&s.entities[1]);
    assert!(sine(sub(last[3], last[2]), sub(to, from)).abs() < 1e-7);
}

#[test]
fn an_arc_and_a_spline_join_tangent_to_a_spline() {
    let e = entities(json!([
        {"id": "e_s", "spline": {"points": [[0, 0], [10, 8], [25, 6]]}},
        {"id": "e_r", "arc": {"center": [25, 0], "from": [31, 0], "to": [25, 6]}},
        {"id": "e_t", "spline": {"points": [[0, 0], [-6, -3], [-14, 0]]}}]));
    let s = solved(
        &e,
        json!([
            {"id": "c_1", "coincident": ["e_r.end", "e_s.end"]},
            {"id": "c_2", "tangent": ["e_r", "e_s"]},
            {"id": "c_3", "coincident": ["e_t.start", "e_s.start"]},
            {"id": "c_4", "tangent": ["e_s", "e_t"]},
        ]),
    );
    let spans = beziers(&s.entities[0]);
    let Geom::Arc { center, to, .. } = s.entities[1].geom else {
        panic!("an arc")
    };
    let last = spans[spans.len() - 1];
    let along = sub(last[3], last[2]);
    let radius = sub(to, center);
    assert!(
        (along[0] * radius[0] + along[1] * radius[1]).abs()
            / (along[0].hypot(along[1]) * radius[0].hypot(radius[1]))
            < 1e-7
    );
    let other = beziers(&s.entities[2]);
    assert!(sine(sub(spans[0][1], spans[0][0]), sub(other[0][1], other[0][0])).abs() < 1e-7);
}

#[test]
fn a_point_lies_on_a_spline() {
    let e = entities(json!([
        {"id": "e_s", "spline": {"points": [[0, 0], [10, 8], [25, 6], [30, -4]]}},
        {"id": "e_p", "point": {"at": [17, 14]}}]));
    let mut c = vec![json!({"id": "c_1", "on": ["e_p", "e_s"]})];
    for (i, at) in [[0, 0], [10, 8], [25, 6], [30, -4]].iter().enumerate() {
        c.push(json!({"id": format!("c_f{i}"), "fix": [format!("e_s.p{}", i + 1)], "at": at}));
    }
    let s = solved(&e, Value::Array(c));
    assert_eq!(s.dof, 1);
    let Geom::Point { at } = s.entities[1].geom else {
        panic!("a point")
    };
    let nearest = beziers(&s.entities[0])
        .iter()
        .flat_map(|b| {
            (0..=20000).map(move |i| collet_sketch::curve::bezier_point(b, i as f64 / 20000.0))
        })
        .map(|q| (q[0] - at[0]).hypot(q[1] - at[1]))
        .fold(f64::INFINITY, f64::min);
    assert!(nearest < 1e-3, "{nearest}");
}

#[test]
fn a_tangent_to_a_spline_needs_the_joint() {
    let e = entities(json!([
        {"id": "e_s", "spline": {"points": [[0, 0], [10, 8], [25, 6]]}},
        {"id": "e_l", "line": {"from": [30, 0], "to": [40, 0]}}]));
    let c = constraints_from_json(
        &json!([{"id": "c_1", "tangent": ["e_l", "e_s"]}]),
        "constraints",
    )
    .expect("valid");
    let error = solve(&e, &c, &mut |_| Ok(0.0)).expect_err("needs a joint");
    assert!(error.to_string().contains("where they join"), "{error}");
}
