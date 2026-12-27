//! Trimming and extending lines, arcs and circles against ellipses and splines.

use collet_core::{EntityId, IdSource};
use collet_sketch::tools::{self, Edited, Sketch};
use collet_sketch::{Geom, Which, entities_from_json, solve};
use serde_json::{Value, json};

struct Count(u32);

impl IdSource for Count {
    fn suffix(&mut self) -> String {
        self.0 += 1;
        format!("n{}", self.0)
    }
}

fn sketch(entities: Value) -> Sketch {
    Sketch {
        entities: entities_from_json(&entities).expect("entities"),
        ..Sketch::default()
    }
}

fn id(text: &str) -> EntityId {
    EntityId::parse(text).expect("id")
}

fn ellipse() -> Value {
    json!({"id": "e_o", "ellipse": {"center": [0, 0], "major": [20, 0], "minor": [0, 10]}})
}

/// The edit's sketch solves without moving anything.
fn holds(out: &Edited) {
    let s = &out.sketch;
    let all: Vec<_> = s.constraints.iter().chain(&s.dimensions).cloned().collect();
    let solved = solve(&s.entities, &all, &mut |_| Ok(2.0)).expect("solves");
    assert!(solved.converged, "{:?}", solved.conflicting);
    for (before, after) in s.entities.iter().zip(&solved.entities) {
        assert_eq!(format!("{:?}", before.geom), format!("{:?}", after.geom));
    }
}

#[test]
fn a_line_is_trimmed_at_an_ellipse() {
    let s = sketch(json!([ellipse(), {"id": "e_l", "line": {"from": [12, 0], "to": [12, 30]}}]));
    let out = tools::trim(&s, &id("e_l"), [12.0, 20.0], &mut Count(0)).expect("trims");
    let line = out.sketch.entity(&id("e_l")).expect("kept");
    let Geom::Line { to, .. } = line.geom else {
        panic!("a line")
    };
    assert!((to[1] - 8.0).abs() < 1e-9, "{to:?}");
    assert_eq!(out.sketch.constraints.len(), 1);
    holds(&out);
}

#[test]
fn a_line_is_extended_to_a_spline_and_to_its_end() {
    let spline = json!({"id": "e_s", "spline": {"points": [[30, -10], [32, 0], [30, 10]]}});
    let s = sketch(json!([spline, {"id": "e_l", "line": {"from": [0, 0], "to": [10, 0]}}]));
    let out = tools::extend(&s, &id("e_l"), Which::End, &mut Count(0)).expect("extends");
    let Geom::Line { to, .. } = out.sketch.entity(&id("e_l")).expect("kept").geom else {
        panic!("a line")
    };
    assert!((to[0] - 32.0).abs() < 1e-9, "{to:?}");
    holds(&out);

    let s = sketch(json!([spline, {"id": "e_l", "line": {"from": [0, 10], "to": [10, 10]}}]));
    let out = tools::extend(&s, &id("e_l"), Which::End, &mut Count(0)).expect("extends");
    let of: Vec<String> = out.sketch.constraints[0]
        .of
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(of, ["e_l.end", "e_s.end"]);
    holds(&out);
}

#[test]
fn a_circle_crossed_by_an_ellipse_becomes_an_arc() {
    let s = sketch(json!([ellipse(), {"id": "e_c", "circle": {"center": [0, 0], "radius": 15}}]));
    let out = tools::trim(&s, &id("e_c"), [0.0, 15.0], &mut Count(0)).expect("trims");
    let Geom::Arc { from, to, .. } = out.sketch.entity(&id("e_c")).expect("kept").geom else {
        panic!("an arc")
    };
    for p in [from, to] {
        assert!((p[0].hypot(p[1]) - 15.0).abs() < 1e-8, "{p:?}");
        assert!(((p[0] / 20.0).powi(2) + (p[1] / 10.0).powi(2) - 1.0).abs() < 1e-8);
        assert!(p[1] > 0.0);
    }
    holds(&out);
}

#[test]
fn an_ellipse_offsets_to_a_spline_that_says_how_close_it_is() {
    let s = sketch(json!([ellipse()]));
    let out = tools::offset(
        &s,
        &[id("e_o")],
        &tools::Amount::mm(2.0),
        false,
        &mut Count(0),
    )
    .expect("offsets");
    // The copy and its distance dimension.
    assert_eq!(out.added.len(), 2);
    assert!(
        out.notes[0].contains("of the true offset"),
        "{:?}",
        out.notes
    );
    let Geom::Spline {
        ref points, closed, ..
    } = out.sketch.entities[1].geom
    else {
        panic!("a spline")
    };
    assert!(closed);
    // Outward: the ends of the axes move out by the distance.
    assert!(
        points
            .iter()
            .any(|p| (p[0] - 22.0).abs() < 1e-9 && p[1].abs() < 1e-9)
    );
    assert!(
        points
            .iter()
            .any(|p| (p[1] - 12.0).abs() < 1e-9 && p[0].abs() < 1e-9)
    );
    holds(&out);
}
