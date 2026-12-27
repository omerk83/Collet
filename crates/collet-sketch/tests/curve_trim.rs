//! Trimming and extending ellipses and splines themselves.

use collet_core::{EntityId, IdSource};
use collet_sketch::tools::{self, Edited, Sketch};
use collet_sketch::{
    Entity, Geom, Ref, Which, drag, entities_from_json, entities_to_json, regions, solve,
};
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

fn line(name: &str, from: [f64; 2], to: [f64; 2]) -> Value {
    json!({"id": name, "line": {"from": from, "to": to}})
}

fn entity<'a>(out: &'a Edited, name: &str) -> &'a Entity {
    out.sketch.entity(&id(name)).expect("there")
}

fn ends(out: &Edited, name: &str) -> [[f64; 2]; 2] {
    entity(out, name).geom.trimmed_ends().expect("trimmed")
}

fn near(a: [f64; 2], b: [f64; 2]) -> bool {
    (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-7
}

/// The edit's sketch solves without moving anything, and reads back as written.
fn holds(out: &Edited) {
    let s = &out.sketch;
    let all: Vec<_> = s.constraints.iter().chain(&s.dimensions).cloned().collect();
    let solved = solve(&s.entities, &all, &mut |_| Ok(0.0)).expect("solves");
    assert!(solved.converged, "{:?}", solved.conflicting);
    for (before, after) in s.entities.iter().zip(&solved.entities) {
        let (a, b) = (before.geom.trimmed_ends(), after.geom.trimmed_ends());
        match (a, b) {
            (Some(a), Some(b)) => assert!(near(a[0], b[0]) && near(a[1], b[1]), "{a:?} {b:?}"),
            _ => assert_eq!(a.is_some(), b.is_some()),
        }
    }
    let text = entities_to_json(&s.entities);
    assert_eq!(entities_from_json(&text).expect("reads"), s.entities);
}

#[test]
fn an_ellipse_keeps_the_side_not_clicked_and_extrudes() {
    let s = sketch(json!([ellipse(), line("e_l", [12.0, -30.0], [12.0, 30.0])]));
    let out = tools::trim(&s, &id("e_o"), [20.0, 0.0], &mut Count(0)).expect("trims");
    let [a, b] = ends(&out, "e_o");
    assert!(near(a, [12.0, 8.0]) && near(b, [12.0, -8.0]), "{a:?} {b:?}");
    holds(&out);

    // The line cut back to the arc's ends closes a loop.
    let mut s = out.sketch.clone();
    for p in [[12.0, 20.0], [12.0, -20.0]] {
        let out = tools::trim(&s, &id("e_l"), p, &mut Count(10 + p[1] as u32)).expect("trims");
        holds(&out);
        s = out.sketch;
    }
    let found = regions(&s.entities, 1e-6).expect("a region");
    assert_eq!(found.len(), 1);
}

#[test]
fn a_spline_cut_in_the_middle_becomes_two_pieces_of_the_same_curve() {
    let spline = json!({"id": "e_s", "spline": {"points": [[0, 0], [20, 15], [45, 10], [60, -5]]}});
    let s = sketch(json!([
        spline,
        line("e_a", [15.0, -20.0], [15.0, 40.0]),
        line("e_b", [40.0, -20.0], [40.0, 40.0])
    ]));
    let out = tools::trim(&s, &id("e_s"), [28.0, 15.0], &mut Count(0)).expect("trims");
    let far = out.added[0].clone();
    let [a, b] = ends(&out, "e_s");
    assert!(
        near(a, [0.0, 0.0]) && (b[0] - 15.0).abs() < 1e-7,
        "{a:?} {b:?}"
    );
    let [c, d] = ends(&out, &far);
    assert!(
        (c[0] - 40.0).abs() < 1e-7 && near(d, [60.0, -5.0]),
        "{c:?} {d:?}"
    );
    holds(&out);

    // Extending the first piece takes it back to the next line.
    let again =
        tools::extend(&out.sketch, &id("e_s"), Which::End, &mut Count(100)).expect("extends");
    let [_, b] = ends(&again, "e_s");
    assert!((b[0] - 40.0).abs() < 1e-7, "{b:?}");
}

#[test]
fn a_trimmed_end_can_be_trimmed_again_and_a_closed_spline_opens() {
    let loop_ = json!({"id": "e_s", "spline": {"points": [[0, 0], [30, 0], [30, 20], [0, 20]], "closed": true}});
    let s = sketch(json!([
        loop_,
        line("e_a", [10.0, -20.0], [10.0, 40.0]),
        line("e_b", [20.0, -20.0], [20.0, 40.0])
    ]));
    let out = tools::trim(&s, &id("e_s"), [15.0, -3.0], &mut Count(0)).expect("trims");
    let [a, b] = ends(&out, "e_s");
    assert!(
        (a[0] - 20.0).abs() < 1e-7 && (b[0] - 10.0).abs() < 1e-7,
        "{a:?} {b:?}"
    );
    assert!(a[1] < 0.0 && b[1] < 0.0);
    holds(&out);
    // The top goes too, leaving two pieces.
    let two = tools::trim(&out.sketch, &id("e_s"), [15.0, 23.0], &mut Count(50)).expect("trims");
    assert_eq!(two.sketch.entities.len(), 4);
    holds(&two);
}

#[test]
fn two_ellipses_cut_each_other() {
    let other =
        json!({"id": "e_p", "ellipse": {"center": [0, 0], "major": [0, 20], "minor": [-10, 0]}});
    let s = sketch(json!([ellipse(), other]));
    let out = tools::trim(&s, &id("e_o"), [20.0, 0.0], &mut Count(0)).expect("trims");
    let [a, b] = ends(&out, "e_o");
    let k = 20.0 / 5.0f64.sqrt();
    assert!(near(a, [k, k]) && near(b, [k, -k]), "{a:?} {b:?}");
    holds(&out);
    assert!(matches!(
        entity(&out, "e_o").geom,
        Geom::Ellipse { trim: Some(_), .. }
    ));
}

#[test]
fn a_trimmed_spline_offsets() {
    let s = sketch(
        json!([{"id": "e_s", "spline": {"points": [[0, 0], [20, 15], [45, 10], [60, -5]], "trim": [0.5, 2.5]}}]),
    );
    let out = tools::offset(
        &s,
        &[id("e_s")],
        &tools::Amount::mm(2.0),
        false,
        &mut Count(0),
    )
    .expect("offsets");
    eprintln!("{:?}", out.notes);
}

#[test]
fn a_trimmed_end_drags_along_its_curve() {
    let s = sketch(
        json!([{"id": "e_o", "ellipse": {"center": [0, 0], "major": [20, 0], "minor": [0, 10], "trim": [0.0, 1.5]}}]),
    );
    let from = s.entities[0].geom.trimmed_ends().expect("ends")[1];
    let held: Ref = "e_o.end".parse().expect("ref");
    let out = drag(
        &s.entities,
        &[],
        &mut |_| Ok(0.0),
        &held,
        from,
        [-15.0, 8.0],
    )
    .expect("drags");
    let Geom::Ellipse {
        trim: Some([a, b]), ..
    } = out.entities[0].geom
    else {
        panic!("an arc")
    };
    let end = out.entities[0].geom.trimmed_ends().expect("ends")[1];
    assert!(a.abs() < 0.2 && b > 1.8, "{a} {b}");
    assert!((end[0] + 15.0).hypot(end[1] - 8.0) < 2.0, "{end:?}");
}
