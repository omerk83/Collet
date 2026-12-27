//! Reference entities (the model's edges in a sketch) and `on_edge` relations.

use collet_core::{ConstraintId, EntityId};
use collet_sketch::{Constraint, Entity, Geom, Ref, Rule, State, solve};
use serde_json::json;

fn id(text: &str) -> EntityId {
    EntityId::parse(text).expect("valid id")
}

fn entity(name: &str, geom: Geom, reference: bool) -> Entity {
    Entity {
        id: id(name),
        geom,
        construction: reference,
        reference: reference.then(|| json!({"ref": "f_p03hz1vd/cap-end"})),
        follows: None,
    }
}

fn relation(name: &str, rule: Rule, of: &[&str]) -> Constraint {
    Constraint {
        id: ConstraintId::parse(name).expect("valid id"),
        rule,
        of: of
            .iter()
            .map(|r| r.parse::<Ref>().expect("a reference"))
            .collect(),
        at: None,
        along: None,
        value: None,
        driven: false,
        place: None,
        name: None,
    }
}

fn no_values(_: &Constraint) -> Result<f64, String> {
    Err("no dimensions here".to_owned())
}

#[test]
fn a_reference_does_not_move_and_takes_no_freedom() {
    let entities = [
        entity(
            "e_r1",
            Geom::Line {
                from: [0.0, 0.0],
                to: [40.0, 0.0],
            },
            true,
        ),
        entity(
            "e_a1",
            Geom::Line {
                from: [1.0, 1.0],
                to: [30.0, 2.0],
            },
            false,
        ),
    ];
    let solved = solve(&entities, &[], &mut no_values).expect("solves");
    assert_eq!(solved.dof, 4, "only the ordinary line is free");
    assert_eq!(solved.states, [State::Defined, State::Free]);
    assert!(solved.redundant.is_empty());
    assert_eq!(solved.entities[0].geom, entities[0].geom);
    assert!(solved.entities[0].is_reference());
}

#[test]
fn a_converted_line_lies_on_its_edge_and_follows_it() {
    let relations = [relation("c_1", Rule::OnEdge, &["e_a1", "e_r1"])];
    let before = [
        entity(
            "e_r1",
            Geom::Line {
                from: [0.0, 0.0],
                to: [40.0, 0.0],
            },
            true,
        ),
        entity(
            "e_a1",
            Geom::Line {
                from: [0.0, 0.0],
                to: [40.0, 0.0],
            },
            false,
        ),
    ];
    let solved = solve(&before, &relations, &mut no_values).expect("solves");
    assert_eq!(solved.dof, 0, "converted geometry is fully defined");
    assert!(solved.redundant.is_empty() && solved.conflicting.is_empty());

    // The model changes: the reference moves and the converted line follows.
    let after = [
        entity(
            "e_r1",
            Geom::Line {
                from: [0.0, 0.0],
                to: [55.0, 5.0],
            },
            true,
        ),
        before[1].clone(),
    ];
    let solved = solve(&after, &relations, &mut no_values).expect("solves");
    assert!(solved.converged);
    let Geom::Line { from, to } = solved.entities[1].geom else {
        panic!("a line");
    };
    assert!(from[0].abs() < 1e-7 && from[1].abs() < 1e-7);
    assert!((to[0] - 55.0).abs() < 1e-7 && (to[1] - 5.0).abs() < 1e-7);
}

#[test]
fn arcs_and_circles_follow_their_edges() {
    let relations = [
        relation("c_1", Rule::OnEdge, &["e_a1", "e_r1"]),
        relation("c_2", Rule::OnEdge, &["e_a2", "e_r2"]),
    ];
    let entities = [
        entity(
            "e_r1",
            Geom::Arc {
                center: [0.0, 0.0],
                from: [10.0, 0.0],
                to: [0.0, 10.0],
            },
            true,
        ),
        entity(
            "e_a1",
            Geom::Arc {
                center: [1.0, 1.0],
                from: [9.0, 1.0],
                to: [1.0, 9.0],
            },
            false,
        ),
        entity(
            "e_r2",
            Geom::Circle {
                center: [30.0, 5.0],
                radius: 6.0,
            },
            true,
        ),
        entity(
            "e_a2",
            Geom::Circle {
                center: [29.0, 5.0],
                radius: 5.0,
            },
            false,
        ),
    ];
    let solved = solve(&entities, &relations, &mut no_values).expect("solves");
    assert!(solved.converged);
    assert_eq!(solved.dof, 0);
    assert!(solved.redundant.is_empty());
    let Geom::Circle { center, radius } = solved.entities[3].geom else {
        panic!("a circle");
    };
    assert!((center[0] - 30.0).abs() < 1e-7 && (radius - 6.0).abs() < 1e-7);
    let Geom::Arc { center, to, .. } = solved.entities[1].geom else {
        panic!("an arc");
    };
    assert!(center[0].abs() < 1e-7 && (to[1] - 10.0).abs() < 1e-7);
}

#[test]
fn on_edge_needs_a_reference_of_the_same_shape() {
    let entities = [
        entity(
            "e_r1",
            Geom::Line {
                from: [0.0, 0.0],
                to: [40.0, 0.0],
            },
            true,
        ),
        entity(
            "e_a1",
            Geom::Circle {
                center: [0.0, 0.0],
                radius: 2.0,
            },
            false,
        ),
        entity(
            "e_a2",
            Geom::Line {
                from: [0.0, 0.0],
                to: [4.0, 0.0],
            },
            false,
        ),
    ];
    let error = solve(
        &entities,
        &[relation("c_1", Rule::OnEdge, &["e_a1", "e_r1"])],
        &mut no_values,
    )
    .expect_err("a circle is not a line");
    assert!(error.message.contains("same kind of shape"), "{error}");
    let error = solve(
        &entities,
        &[relation("c_1", Rule::OnEdge, &["e_r1", "e_a2"])],
        &mut no_values,
    )
    .expect_err("the second must be a reference");
    assert!(error.message.contains("not a reference"), "{error}");
}
