//! An offset of an ellipse or spline stays with its source (ADR-0041).

use collet_core::{EntityId, IdSource};
use collet_sketch::tools::{self, Sketch};
use collet_sketch::{
    Constraint, Entity, Geom, Ref, State, drag, entities_from_json, entities_to_json, solve,
};
use serde_json::{Value, json};

struct Count(u32);

impl IdSource for Count {
    fn suffix(&mut self) -> String {
        self.0 += 1;
        format!("n{}", self.0)
    }
}

fn id(text: &str) -> EntityId {
    EntityId::parse(text).expect("id")
}

fn offset_of(source: Value, distance: f64) -> Sketch {
    let s = Sketch {
        entities: entities_from_json(&json!([source])).expect("entities"),
        ..Sketch::default()
    };
    let first = s.entities[0].id.clone();
    tools::offset(
        &s,
        &[first],
        &tools::Amount::mm(distance),
        false,
        &mut Count(0),
    )
    .expect("offsets")
    .sketch
}

fn ellipse() -> Value {
    json!({"id": "e_o", "ellipse": {"center": [0, 0], "major": [20, 0], "minor": [0, 10]}})
}

fn solved(entities: &[Entity], dimensions: &[Constraint], d: f64) -> collet_sketch::Solution {
    let out = solve(entities, dimensions, &mut |_| Ok(d)).expect("solves");
    assert!(out.converged, "{:?}", out.conflicting);
    out
}

/// The largest x of the points of the offset curve.
fn reach(entities: &[Entity]) -> f64 {
    let Geom::Spline { ref points, .. } = entities[1].geom else {
        panic!("a spline")
    };
    points.iter().map(|p| p[0]).fold(f64::MIN, f64::max)
}

#[test]
fn the_offset_follows_its_distance_and_its_source() {
    let s = offset_of(ellipse(), 2.0);
    assert_eq!(s.dimensions.len(), 1);
    assert!((reach(&s.entities) - 22.0).abs() < 1e-9);
    // A new distance.
    let out = solved(&s.entities, &s.dimensions, 5.0);
    assert!((reach(&out.entities) - 25.0).abs() < 1e-9);
    assert_eq!(out.states[0], out.states[1]);
    assert_eq!(out.dof, 5);
    // A changed source.
    let mut moved = out.entities.clone();
    moved[0].geom = entities_from_json(&json!([{"id": "e_o", "ellipse":
        {"center": [1, 0], "major": [31, 0], "minor": [1, 10]}}]))
    .expect("entities")[0]
        .geom
        .clone();
    let out = solved(&moved, &s.dimensions, 5.0);
    assert!((reach(&out.entities) - 36.0).abs() < 1e-9);
    // It is stored as what it is.
    let text = entities_to_json(&out.entities);
    assert_eq!(entities_from_json(&text).expect("reads"), out.entities);
}

#[test]
fn an_inward_offset_stays_inward_and_refuses_too_much() {
    let s = Sketch {
        entities: entities_from_json(&json!([ellipse()])).expect("entities"),
        ..Sketch::default()
    };
    let s = tools::offset(
        &s,
        &[id("e_o")],
        &tools::Amount::mm(2.0),
        true,
        &mut Count(0),
    )
    .expect("offsets")
    .sketch;
    let out = solved(&s.entities, &s.dimensions, 3.0);
    assert!((reach(&out.entities) - 17.0).abs() < 1e-9);
    // The tightest bend of this ellipse has radius 5.
    assert!(solve(&s.entities, &s.dimensions, &mut |_| Ok(6.0)).is_err());
    assert!(solve(&s.entities, &s.dimensions, &mut |_| Ok(0.0)).is_err());
}

#[test]
fn a_line_joined_to_its_end_and_a_drag_of_the_source_go_along() {
    let spline = json!({"id": "e_s", "spline": {"points": [[0, 0], [20, 10], [40, 0]]}});
    let mut s = offset_of(spline, 2.0);
    let copy = s.entities[1].id.to_string();
    s.entities.extend(
        entities_from_json(&json!([{"id": "e_l", "line": {"from": [0, 0], "to": [0, -10]}}]))
            .expect("entities"),
    );
    s.dimensions.extend(
        collet_sketch::constraints_from_json(
            &json!([{"id": "c_j", "coincident": ["e_l.start", format!("{copy}.start")]}]),
            "constraints",
        )
        .expect("reads"),
    );
    let out = solved(&s.entities, &s.dimensions, 2.0);
    let joined = |e: &[Entity]| {
        let (Geom::Spline { points, .. }, Geom::Line { from, .. }) = (&e[1].geom, &e[2].geom)
        else {
            panic!("a spline and a line")
        };
        (from[0] - points[0][0]).hypot(from[1] - points[0][1])
    };
    assert!(joined(&out.entities) < 1e-9);
    assert_eq!(out.states[1], State::Free);

    let held: Ref = "e_s.start".parse().expect("ref");
    let dragged = drag(
        &out.entities,
        &s.dimensions,
        &mut |_| Ok(2.0),
        &held,
        [0.0, 0.0],
        [-5.0, 3.0],
    )
    .expect("drags");
    let again = solved(&dragged.entities, &s.dimensions, 2.0);
    assert!(joined(&again.entities) < 1e-9);
}

#[test]
fn trimming_the_offset_makes_it_an_ordinary_spline() {
    let s = offset_of(ellipse(), 2.0);
    let copy = s.entities[1].id.clone();
    let out = tools::trim(&s, &copy, [22.0, 0.0], &mut Count(10)).expect("trims");
    assert!(out.sketch.dimensions.is_empty());
    assert!(out.sketch.entities.iter().all(|e| e.follows.is_none()));
}
