//! The sketch tools against closed forms: areas of the regions they leave, lengths, radii;
//! which entity keeps which id; and that every result solves without moving.

use std::f64::consts::PI;

use collet_core::expr::EmptyScope;
use collet_core::{Dim, EntityId, Expr, IdSource};
use collet_sketch::tools::{self, Amount, Edited, Sketch};
use collet_sketch::{
    Constraint, Entity, Geom, Ref, Rule, Which, constraints_from_json, entities_from_json, regions,
    solve,
};
use proptest::prelude::*;
use serde_json::{Value, json};

/// Ids `n1`, `n2`, ... so that tests are reproducible.
struct Counter(u32);

impl IdSource for Counter {
    fn suffix(&mut self) -> String {
        self.0 += 1;
        format!("n{}", self.0)
    }
}

fn id(text: &str) -> EntityId {
    EntityId::parse(text).expect("id")
}

fn sketch(entities: Value, constraints: Value, dimensions: Value) -> Sketch {
    Sketch {
        entities: entities_from_json(&entities).expect("entities"),
        constraints: constraints_from_json(&constraints, "constraints").expect("constraints"),
        dimensions: constraints_from_json(&dimensions, "dimensions").expect("dimensions"),
    }
}

/// A 40 by 20 rectangle from the origin, counter-clockwise, held by relations and two
/// length dimensions.
fn rectangle() -> Sketch {
    sketch(
        json!([
            {"id": "e_b", "line": {"from": [0, 0], "to": [40, 0]}},
            {"id": "e_r", "line": {"from": [40, 0], "to": [40, 20]}},
            {"id": "e_t", "line": {"from": [40, 20], "to": [0, 20]}},
            {"id": "e_l", "line": {"from": [0, 20], "to": [0, 0]}}
        ]),
        json!([
            {"id": "c_1", "coincident": ["e_b.end", "e_r.start"]},
            {"id": "c_2", "coincident": ["e_r.end", "e_t.start"]},
            {"id": "c_3", "coincident": ["e_t.end", "e_l.start"]},
            {"id": "c_4", "coincident": ["e_l.end", "e_b.start"]},
            {"id": "c_5", "horizontal": ["e_b"]},
            {"id": "c_6", "vertical": ["e_r"]},
            {"id": "c_7", "horizontal": ["e_t"]},
            {"id": "c_8", "vertical": ["e_l"]},
            {"id": "c_9", "coincident": ["e_b.start", "origin"]}
        ]),
        json!([
            {"id": "c_w", "distance": {"of": ["e_b"]}, "value": "40 mm"},
            {"id": "c_h", "distance": {"of": ["e_r"]}, "value": "20 mm"}
        ]),
    )
}

fn length_of(expr: &str) -> Result<f64, String> {
    let q = Expr::parse(expr)
        .map_err(|e| e.to_string())?
        .eval(&EmptyScope)
        .map_err(|e| e.to_string())?;
    // Lengths in millimetres; the tests write every dimension with its unit.
    debug_assert!(q.dim == Dim::LENGTH || q.dim == Dim::ANGLE);
    Ok(q.value)
}

/// Solves the sketch and checks that nothing moved, nothing conflicts and nothing is
/// redundant. Returns the degrees of freedom left.
fn solves_in_place(s: &Sketch) -> usize {
    let all: Vec<Constraint> = s.constraints.iter().chain(&s.dimensions).cloned().collect();
    let solution = solve(&s.entities, &all, &mut |c| {
        length_of(c.value.as_deref().unwrap_or_default())
    })
    .expect("solves");
    assert!(solution.converged, "converges: {:?}", solution.conflicting);
    assert!(
        solution.conflicting.is_empty(),
        "{:?}",
        solution.conflicting
    );
    assert!(
        solution.redundant.is_empty(),
        "redundant: {:?}",
        solution.redundant
    );
    assert!(!solution.flipped);
    for (before, after) in s.entities.iter().zip(&solution.entities) {
        assert!(
            same(&before.geom, &after.geom, 1e-6),
            "{} moved: {:?} -> {:?}",
            before.id,
            before.geom,
            after.geom
        );
    }
    solution.dof
}

fn same(a: &Geom, b: &Geom, tol: f64) -> bool {
    let near = |p: [f64; 2], q: [f64; 2]| (p[0] - q[0]).abs() < tol && (p[1] - q[1]).abs() < tol;
    match (a, b) {
        (Geom::Point { at: p }, Geom::Point { at: q }) => near(*p, *q),
        (Geom::Line { from: a, to: b }, Geom::Line { from: c, to: d }) => {
            near(*a, *c) && near(*b, *d)
        }
        (
            Geom::Arc {
                center: a,
                from: b,
                to: c,
            },
            Geom::Arc {
                center: d,
                from: e,
                to: f,
            },
        ) => near(*a, *d) && near(*b, *e) && near(*c, *f),
        (
            Geom::Circle {
                center: a,
                radius: r,
            },
            Geom::Circle {
                center: b,
                radius: s,
            },
        ) => near(*a, *b) && (r - s).abs() < tol,
        _ => false,
    }
}

fn geom(s: &Sketch, e: &str) -> Geom {
    s.entity(&id(e)).expect("entity").geom.clone()
}

fn area(s: &Sketch) -> f64 {
    regions(&s.entities, 1e-6)
        .expect("regions")
        .iter()
        .filter(|r| r.depth == 0)
        .map(|r| r.area())
        .sum()
}

fn close(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-6, "{a} != {b}");
}

fn has(s: &Sketch, rule: Rule, of: &[&str]) -> bool {
    let of: Vec<Ref> = of.iter().map(|r| r.parse().expect("ref")).collect();
    s.constraints
        .iter()
        .chain(&s.dimensions)
        .any(|c| c.rule == rule && c.of == of)
}

fn ids() -> Counter {
    Counter(0)
}

#[test]
fn trim_cuts_back_to_the_crossings_and_removes_what_is_left_free() {
    // A rectangle crossed by a vertical line at x = 10 that sticks out at both ends.
    let mut s = rectangle();
    s.entities.extend(
        entities_from_json(&json!([
            {"id": "e_v", "line": {"from": [10, -5], "to": [10, 25]}}
        ]))
        .expect("entity"),
    );
    let mut source = ids();
    let mut step = |s: &Sketch, e: &str, at: [f64; 2]| -> Edited {
        tools::trim(s, &id(e), at, &mut source).expect("trims")
    };
    // The stubs outside the rectangle: the line keeps its id and is joined to the sides.
    let e = step(&s, "e_v", [10.0, -2.0]);
    assert_eq!(e.changed, ["e_v"]);
    assert!(has(&e.sketch, Rule::On, &["e_v.start", "e_b"]));
    let e = step(&e.sketch, "e_v", [10.0, 23.0]);
    assert!(same(
        &geom(&e.sketch, "e_v"),
        &Geom::Line {
            from: [10.0, 0.0],
            to: [10.0, 20.0]
        },
        1e-9
    ));
    // The left part of the rectangle: top and bottom are cut back, the left side goes.
    let e = step(&e.sketch, "e_t", [5.0, 20.0]);
    assert!(
        e.removed.contains(&"c_3".to_owned()),
        "the relation on the cut end goes"
    );
    let e = step(&e.sketch, "e_b", [5.0, 0.0]);
    assert!(
        e.removed.contains(&"c_w".to_owned()),
        "the width dimension no longer measures the width"
    );
    let e = step(&e.sketch, "e_l", [0.0, 10.0]);
    assert!(e.removed.contains(&"e_l".to_owned()));
    assert!(e.sketch.entity(&id("e_l")).is_none());
    close(area(&e.sketch), 30.0 * 20.0);
    // Free: where the cut stands (its two ends), the width and, with the corner at the
    // origin cut away, the height above the origin.
    assert_eq!(solves_in_place(&e.sketch), 4);
}

#[test]
fn trim_in_the_middle_keeps_the_id_on_the_start_side() {
    let s = sketch(
        json!([
            {"id": "e_a", "line": {"from": [0, 0], "to": [30, 0]}},
            {"id": "e_x", "line": {"from": [10, -5], "to": [10, 5]}},
            {"id": "e_y", "line": {"from": [20, -5], "to": [20, 5]}},
            {"id": "e_z", "line": {"from": [30, 0], "to": [30, 8]}}
        ]),
        json!([
            {"id": "c_1", "coincident": ["e_a.end", "e_z.start"]},
            {"id": "c_2", "horizontal": ["e_a"]}
        ]),
        json!([]),
    );
    let e = tools::trim(&s, &id("e_a"), [15.0, 0.0], &mut ids()).expect("trims");
    assert_eq!(e.added[0], "e_n1", "the far piece is new");
    assert!(same(
        &geom(&e.sketch, "e_a"),
        &Geom::Line {
            from: [0.0, 0.0],
            to: [10.0, 0.0]
        },
        1e-9
    ));
    assert!(same(
        &geom(&e.sketch, "e_n1"),
        &Geom::Line {
            from: [20.0, 0.0],
            to: [30.0, 0.0]
        },
        1e-9
    ));
    assert!(has(&e.sketch, Rule::Coincident, &["e_n1.end", "e_z.start"]));
    assert!(has(&e.sketch, Rule::On, &["e_n1.start", "e_a"]));
    assert!(has(&e.sketch, Rule::On, &["e_n1.end", "e_a"]));
    assert!(has(&e.sketch, Rule::On, &["e_a.end", "e_x"]));
    assert!(has(&e.sketch, Rule::On, &["e_n1.start", "e_y"]));
    assert!(e.changed.contains(&"c_1".to_owned()));
    solves_in_place(&e.sketch);
}

#[test]
fn trim_makes_a_circle_an_arc_with_the_same_id() {
    let s = sketch(
        json!([
            {"id": "e_c", "circle": {"center": [0, 0], "radius": 10}},
            {"id": "e_d", "line": {"from": [-20, 0], "to": [20, 0]}}
        ]),
        json!([{"id": "c_1", "horizontal": ["e_d"]}]),
        json!([{"id": "c_r", "radius": {"of": ["e_c"]}, "value": "10 mm"}]),
    );
    let mut source = ids();
    let e = tools::trim(&s, &id("e_c"), [0.0, -10.0], &mut source).expect("trims");
    assert!(same(
        &geom(&e.sketch, "e_c"),
        &Geom::Arc {
            center: [0.0, 0.0],
            from: [10.0, 0.0],
            to: [-10.0, 0.0]
        },
        1e-9
    ));
    let e = tools::trim(&e.sketch, &id("e_d"), [15.0, 0.0], &mut source).expect("trims");
    let e = tools::trim(&e.sketch, &id("e_d"), [-15.0, 0.0], &mut source).expect("trims");
    close(area(&e.sketch), PI * 100.0 / 2.0);
    assert!(has(&e.sketch, Rule::Coincident, &["e_d.start", "e_c.end"]));
    solves_in_place(&e.sketch);
}

#[test]
fn extend_reaches_the_next_entity() {
    let s = sketch(
        json!([
            {"id": "e_a", "line": {"from": [0, 0], "to": [5, 0]}},
            {"id": "e_w", "line": {"from": [10, -5], "to": [10, 5]}},
            {"id": "e_f", "line": {"from": [20, -5], "to": [20, 5]}},
            {"id": "e_k", "arc": {"center": [0, 0], "from": [10, 0], "to": [0, 10]}}
        ]),
        json!([{"id": "c_1", "horizontal": ["e_a"]}]),
        json!([{"id": "c_l", "distance": {"of": ["e_a"]}, "value": "5 mm"}]),
    );
    let e = tools::extend(&s, &id("e_a"), Which::End, &mut ids()).expect("extends");
    assert!(same(
        &geom(&e.sketch, "e_a"),
        &Geom::Line {
            from: [0.0, 0.0],
            to: [10.0, 0.0]
        },
        1e-9
    ));
    assert_eq!(e.removed, ["c_l"]);
    // The arc's end at (10, 0) is there: the new end is coincident with it, not `on`.
    assert!(has(&e.sketch, Rule::Coincident, &["e_a.end", "e_k.start"]));
    solves_in_place(&e.sketch);
    let error = tools::extend(&s, &id("e_a"), Which::Start, &mut ids()).expect_err("nothing");
    assert!(error.to_string().contains("nothing lies beyond"));
    // An arc extends round its circle, to the line y = 6 at (-8, 6).
    let mut s = s;
    s.entities.extend(
        entities_from_json(&json!([{"id": "e_g", "line": {"from": [-12, 6], "to": [0, 6]}}]))
            .expect("entity"),
    );
    let e = tools::extend(&s, &id("e_k"), Which::End, &mut ids()).expect("extends");
    assert!(same(
        &geom(&e.sketch, "e_k"),
        &Geom::Arc {
            center: [0.0, 0.0],
            from: [10.0, 0.0],
            to: [-8.0, 6.0]
        },
        1e-9
    ));
    assert!(has(&e.sketch, Rule::On, &["e_k.end", "e_g"]));
}

#[test]
fn fillet_rounds_a_corner_and_keeps_the_dimensions_on_a_virtual_sharp() {
    let s = rectangle();
    let e =
        tools::fillet(&s, &id("e_b"), &id("e_r"), &Amount::mm(5.0), &mut ids()).expect("fillets");
    // The lines keep their ids; the arc and the corner point are new.
    assert!(e.changed.contains(&"e_b".to_owned()) && e.changed.contains(&"e_r".to_owned()));
    assert!(same(
        &geom(&e.sketch, "e_b"),
        &Geom::Line {
            from: [0.0, 0.0],
            to: [35.0, 0.0]
        },
        1e-9
    ));
    let arc = e
        .sketch
        .entities
        .iter()
        .find(|x| matches!(x.geom, Geom::Arc { .. }))
        .expect("arc");
    assert!(same(
        &arc.geom,
        &Geom::Arc {
            center: [35.0, 5.0],
            from: [35.0, 0.0],
            to: [40.0, 5.0]
        },
        1e-9
    ));
    close(area(&e.sketch), 800.0 - 25.0 + 25.0 * PI / 4.0);
    // The width is now measured to the corner point; the rectangle is still fully defined.
    let sharp = e
        .sketch
        .entities
        .iter()
        .find(|x| matches!(x.geom, Geom::Point { .. }))
        .expect("virtual sharp");
    assert!(sharp.construction);
    let width = e
        .sketch
        .dimensions
        .iter()
        .find(|d| d.id.as_str() == "c_w")
        .expect("c_w");
    assert_eq!(width.of[1], Ref::Entity(sharp.id.clone()));
    assert_eq!(solves_in_place(&e.sketch), 0);
}

#[test]
fn fillet_refuses_a_radius_that_does_not_fit() {
    let error = tools::fillet(
        &rectangle(),
        &id("e_b"),
        &id("e_r"),
        &Amount::mm(25.0),
        &mut ids(),
    )
    .expect_err("too big");
    assert!(error.to_string().contains("does not fit"), "{error}");
}

#[test]
fn offset_of_a_rectangle_both_ways() {
    let s = rectangle();
    let all = ["e_b", "e_r", "e_t", "e_l"].map(id);
    let out = tools::offset(&s, &all, &Amount::mm(2.0), false, &mut ids()).expect("offsets");
    assert_eq!(out.added.iter().filter(|a| a.starts_with("e_")).count(), 4);
    let new: Vec<Entity> = out
        .sketch
        .entities
        .iter()
        .filter(|e| out.added.contains(&e.id.to_string()))
        .cloned()
        .collect();
    close(regions(&new, 1e-6).expect("regions")[0].area(), 44.0 * 24.0);
    assert_eq!(
        solves_in_place(&out.sketch),
        0,
        "the offset follows the original"
    );
    let inside = tools::offset(&s, &all, &Amount::mm(2.0), true, &mut ids()).expect("offsets");
    let new: Vec<Entity> = inside
        .sketch
        .entities
        .iter()
        .filter(|e| inside.added.contains(&e.id.to_string()))
        .cloned()
        .collect();
    close(regions(&new, 1e-6).expect("regions")[0].area(), 36.0 * 16.0);
    solves_in_place(&inside.sketch);
}

#[test]
fn offset_of_a_rounded_outline_follows_steiner() {
    // Rectangle with one corner rounded (r = 5), offset outward by d = 2: the area grows by
    // perimeter * d + 3 d^2 (mitred right-angle corners) + pi d^2 / 4 (the arc).
    let rounded = tools::fillet(
        &rectangle(),
        &id("e_b"),
        &id("e_r"),
        &Amount::mm(5.0),
        &mut ids(),
    )
    .expect("fillets")
    .sketch;
    let chain: Vec<EntityId> = rounded
        .entities
        .iter()
        .filter(|e| !matches!(e.geom, Geom::Point { .. }))
        .map(|e| e.id.clone())
        .collect();
    let mut source = Counter(100);
    let e = tools::offset(&rounded, &chain, &Amount::mm(2.0), false, &mut source).expect("offsets");
    let a = 800.0 - 25.0 + 25.0 * PI / 4.0;
    let p = 110.0 + 2.5 * PI;
    let d = 2.0;
    let new: Vec<Entity> = e
        .sketch
        .entities
        .iter()
        .filter(|x| e.added.contains(&x.id.to_string()))
        .cloned()
        .collect();
    close(
        regions(&new, 1e-6).expect("regions")[0].area(),
        a + p * d + 3.0 * d * d + PI * d * d / 4.0,
    );
    assert!(e.notes.is_empty(), "{:?}", e.notes);
    assert_eq!(solves_in_place(&e.sketch), 0);
}

#[test]
fn offset_of_a_circle_and_of_an_open_chain() {
    let s = sketch(
        json!([
            {"id": "e_c", "circle": {"center": [0, 0], "radius": 10}},
            {"id": "e_a", "line": {"from": [0, 20], "to": [10, 20]}},
            {"id": "e_b", "line": {"from": [10, 20], "to": [10, 30]}}
        ]),
        json!([]),
        json!([]),
    );
    let e = tools::offset(&s, &[id("e_c")], &Amount::mm(3.0), false, &mut ids()).expect("ok");
    let Geom::Circle { radius, .. } = e.sketch.entities[3].geom else {
        panic!("circle")
    };
    close(radius, 13.0);
    assert_eq!(e.notes.len(), 1, "the radius is not held");
    // Open chain: to the left of e_a, i.e. up; the corner is trimmed back.
    let e = tools::offset(
        &s,
        &[id("e_b"), id("e_a")],
        &Amount::mm(1.0),
        false,
        &mut ids(),
    )
    .expect("ok");
    let lines: Vec<Geom> = e.sketch.entities[3..]
        .iter()
        .map(|x| x.geom.clone())
        .collect();
    assert!(lines.contains(&Geom::Line {
        from: [9.0, 21.0],
        to: [9.0, 30.0]
    }));
    assert!(lines.contains(&Geom::Line {
        from: [0.0, 21.0],
        to: [9.0, 21.0]
    }));
    solves_in_place(&e.sketch);
}

#[test]
fn mirror_copies_with_symmetric_relations() {
    let s = sketch(
        json!([
            {"id": "e_m", "line": {"from": [0, -10], "to": [0, 10]}, "construction": true},
            {"id": "e_a", "line": {"from": [0, 0], "to": [10, 0]}},
            {"id": "e_k", "arc": {"center": [10, 5], "from": [10, 0], "to": [15, 5]}},
            {"id": "e_p", "point": {"at": [3, 4]}}
        ]),
        json!([
            {"id": "c_1", "vertical": ["e_m"]},
            {"id": "c_2", "coincident": ["e_a.end", "e_k.start"]}
        ]),
        json!([]),
    );
    let e = tools::mirror(
        &s,
        &[id("e_a"), id("e_k"), id("e_p")],
        &id("e_m"),
        &mut ids(),
    )
    .expect("mirrors");
    assert_eq!(&e.added[..2], ["e_n1", "c_n2"]);
    assert!(same(
        &geom(&e.sketch, "e_n1"),
        &Geom::Line {
            from: [0.0, 0.0],
            to: [-10.0, 0.0]
        },
        1e-9
    ));
    let copy_of_arc = e
        .added
        .iter()
        .find(|a| *a != "e_n1" && a.starts_with("e_"))
        .expect("arc");
    assert!(same(
        &geom(&e.sketch, copy_of_arc),
        &Geom::Arc {
            center: [-10.0, 5.0],
            from: [-15.0, 5.0],
            to: [-10.0, 0.0]
        },
        1e-9
    ));
    assert!(has(
        &e.sketch,
        Rule::Symmetric,
        &["e_a.start", "e_n1.start", "e_m"]
    ));
    assert!(has(&e.sketch, Rule::Equal, &["e_k", copy_of_arc]));
    let error = tools::mirror(&s, &[id("e_a")], &id("e_p"), &mut ids()).expect_err("not a line");
    assert!(error.to_string().contains("not a line"));
    solves_in_place(&e.sketch);
}

#[test]
fn slot_has_the_closed_form_area_and_four_freedoms() {
    let e = tools::slot(
        &Sketch::default(),
        [0.0, 0.0],
        [20.0, 0.0],
        &Amount::mm(6.0),
        &mut ids(),
    )
    .expect("slot");
    close(area(&e.sketch), 20.0 * 6.0 + PI * 9.0);
    assert!(
        e.sketch.entities[0].construction,
        "the centre line is construction"
    );
    assert_eq!(solves_in_place(&e.sketch), 4);
}

#[test]
fn polygon_has_the_closed_form_area_and_four_freedoms() {
    let e = tools::polygon(
        &Sketch::default(),
        [0.0, 0.0],
        [10.0, 0.0],
        6,
        false,
        &mut ids(),
    )
    .expect("polygon");
    close(area(&e.sketch), 1.5 * 3f64.sqrt() * 100.0);
    assert!(e.sketch.entities[0].construction);
    assert_eq!(solves_in_place(&e.sketch), 4);
    assert!(
        tools::polygon(
            &Sketch::default(),
            [0.0, 0.0],
            [1.0, 0.0],
            2,
            false,
            &mut ids()
        )
        .is_err()
    );
}

#[test]
fn a_polygon_with_its_inside_circle_stays_regular() {
    for sides in [3, 4, 6] {
        let made = tools::polygon(
            &Sketch::default(),
            [1.0, 2.0],
            [11.0, 2.0],
            sides,
            true,
            &mut ids(),
        )
        .expect("polygon");
        assert_eq!(solves_in_place(&made.sketch), 4, "{sides}");
    }
}

#[test]
fn centre_point_slots_have_the_closed_form_area() {
    let e = tools::center_slot(
        &Sketch::default(),
        [5.0, 5.0],
        [15.0, 5.0],
        &Amount::mm(6.0),
        &mut ids(),
    )
    .expect("slot");
    close(area(&e.sketch), 20.0 * 6.0 + PI * 9.0);
    assert_eq!(solves_in_place(&e.sketch), 4);
}

#[test]
fn an_arc_slot_has_the_closed_form_area_either_way_round() {
    // A quarter turn of radius 20, 6 wide: the ring sector and two half discs.
    let ring = 20.0 * PI / 2.0 * 6.0;
    for (from, to, clockwise) in [
        ([20.0, 0.0], [0.0, 20.0], false),
        ([0.0, 20.0], [20.0, 0.0], true),
    ] {
        let e = tools::arc_slot(
            &Sketch::default(),
            [0.0, 0.0],
            from,
            to,
            clockwise,
            &Amount::mm(6.0),
            &mut ids(),
        )
        .expect("slot");
        close(area(&e.sketch), ring + PI * 9.0);
        assert_eq!(solves_in_place(&e.sketch), 5);
    }
    let none = tools::arc_slot(
        &Sketch::default(),
        [0.0, 0.0],
        [20.0, 0.0],
        [20.0, 0.1],
        false,
        &Amount::mm(45.0),
        &mut ids(),
    );
    assert!(none.is_err());
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    /// Every tool's output solves where it stands, for rectangles of any size.
    #[test]
    fn outputs_solve_in_place(
        w in 5.0f64..200.0,
        h in 5.0f64..200.0,
        r_share in 0.05f64..0.45,
        d_share in 0.01f64..0.2,
        sides in 3usize..12,
        cx in -50.0f64..50.0,
        cy in -50.0f64..50.0,
    ) {
        let mut s = rectangle();
        s.dimensions = constraints_from_json(
            &json!([
                {"id": "c_w", "distance": {"of": ["e_b"]}, "value": format!("{w} mm")},
                {"id": "c_h", "distance": {"of": ["e_r"]}, "value": format!("{h} mm")}
            ]),
            "dimensions",
        ).expect("dimensions");
        let all: Vec<Constraint> = s.constraints.iter().chain(&s.dimensions).cloned().collect();
        s.entities = solve(&s.entities, &all, &mut |c| length_of(c.value.as_deref().unwrap_or_default()))
            .expect("solves")
            .entities;
        let r = r_share * w.min(h);
        let rounded = tools::fillet(&s, &id("e_t"), &id("e_l"), &Amount::mm(r), &mut ids())
            .expect("fillets").sketch;
        solves_in_place(&rounded);
        let chain: Vec<EntityId> = rounded.entities.iter()
            .filter(|e| !matches!(e.geom, Geom::Point { .. }))
            .map(|e| e.id.clone()).collect();
        let d = d_share * 4.0 * r; // less than the radius, so the inward offset exists
        for reverse in [false, true] {
            let e = tools::offset(&rounded, &chain, &Amount::mm(d), reverse, &mut Counter(50))
                .expect("offsets");
            solves_in_place(&e.sketch);
        }
        let e = tools::slot(&s, [cx, cy], [cx + w, cy + h], &Amount::mm(d), &mut ids())
            .expect("slot");
        solves_in_place(&e.sketch);
        let e = tools::polygon(&s, [cx, cy], [cx + w, cy], sides, true, &mut ids()).expect("polygon");
        solves_in_place(&e.sketch);
    }
}

/// A D shape (a half disc of radius 40 on a 100 mm tail), as the bug report #11 drew it.
fn d_shape() -> Sketch {
    sketch(
        json!([
            {"id": "e_b", "line": {"from": [0, -40], "to": [100, -40]}},
            {"id": "e_r", "line": {"from": [100, -40], "to": [100, 40]}},
            {"id": "e_t", "line": {"from": [100, 40], "to": [0, 40]}},
            {"id": "e_a", "arc": {"center": [0, 0], "from": [0, 40], "to": [0, -40]}}
        ]),
        json!([
            {"id": "c_1", "coincident": ["e_b.end", "e_r.start"]},
            {"id": "c_2", "coincident": ["e_r.end", "e_t.start"]},
            {"id": "c_3", "coincident": ["e_t.end", "e_a.start"]},
            {"id": "c_4", "coincident": ["e_a.end", "e_b.start"]},
            {"id": "c_5", "horizontal": ["e_b"]},
            {"id": "c_6", "vertical": ["e_r"]},
            {"id": "c_7", "horizontal": ["e_t"]}
        ]),
        json!([]),
    )
}

#[test]
fn offset_of_a_d_shape_solves_both_ways() {
    let s = d_shape();
    let all: Vec<EntityId> = s.entities.iter().map(|e| e.id.clone()).collect();
    for reverse in [false, true] {
        for d in [5.0, 20.0, 39.0] {
            let e = tools::offset(&s, &all, &Amount::mm(d), reverse, &mut Counter(50))
                .unwrap_or_else(|err| panic!("d={d} reverse={reverse}: {err:?}"));
            let all2: Vec<Constraint> = e
                .sketch
                .constraints
                .iter()
                .chain(&e.sketch.dimensions)
                .cloned()
                .collect();
            let solution = solve(&e.sketch.entities, &all2, &mut |c| {
                length_of(c.value.as_deref().unwrap_or_default())
            })
            .expect("solves");
            assert!(
                solution.converged && !solution.flipped && solution.conflicting.is_empty(),
                "d={d} reverse={reverse}: {solution:?}"
            );
        }
    }
}

/// Bug report #2: the gap between concentric circles (10 and 12 mm across) is a dimension.
#[test]
fn the_gap_between_concentric_circles_can_be_dimensioned() {
    let s = sketch(
        json!([
            {"id": "e_in", "circle": {"center": [0, 0], "radius": 5}},
            {"id": "e_out", "circle": {"center": [0, 0], "radius": 6}}
        ]),
        json!([{"id": "c_1", "concentric": ["e_in", "e_out"]}]),
        json!([
            {"id": "c_r", "radius": {"of": ["e_in"]}, "value": "5 mm"},
            {"id": "c_g", "distance": {"of": ["e_in", "e_out"]}, "value": "2 mm"}
        ]),
    );
    let all: Vec<Constraint> = s.constraints.iter().chain(&s.dimensions).cloned().collect();
    let solution = solve(&s.entities, &all, &mut |c| {
        length_of(c.value.as_deref().unwrap_or_default())
    })
    .expect("solves");
    assert!(solution.converged && solution.conflicting.is_empty());
    assert_eq!(solution.dof, 2, "only the shared centre is free");
    let radii: Vec<f64> = solution
        .entities
        .iter()
        .map(|e| match e.geom {
            Geom::Circle { radius, .. } => radius,
            ref other => panic!("{other:?}"),
        })
        .collect();
    assert!(
        (radii[0] - 5.0).abs() < 1e-9 && (radii[1] - 7.0).abs() < 1e-9,
        "{radii:?}"
    );
}
