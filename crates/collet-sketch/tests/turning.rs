//! Relations and dimensions that turn lines leave their lengths alone (issue #252).

use collet_sketch::{Geom, constraints_from_json, entities_from_json, solve};
use serde_json::{Value, json};

fn lengths_after(constraint: Value, value: f64) -> Vec<f64> {
    let entities = entities_from_json(&json!([
        {"id": "e_a", "line": {"from": [0, 0], "to": [30, 5]}},
        {"id": "e_b", "line": {"from": [0, 20], "to": [20, 38]}}
    ]))
    .expect("entities");
    let constraints = constraints_from_json(&json!([constraint]), "constraints").expect("reads");
    let out = solve(&entities, &constraints, &mut |_| Ok(value)).expect("solves");
    assert!(out.converged && !out.flipped, "{}", out.flipped);
    out.entities
        .iter()
        .map(|e| {
            let Geom::Line { from, to } = e.geom else {
                panic!("a line")
            };
            (to[0] - from[0]).hypot(to[1] - from[1])
        })
        .collect()
}

#[test]
fn lines_turn_and_keep_their_lengths() {
    let kept = [30f64.hypot(5.0), 20f64.hypot(18.0)];
    let mut cases = vec![
        (json!({"id": "c_p", "parallel": ["e_a", "e_b"]}), 0.0),
        (json!({"id": "c_p", "perpendicular": ["e_a", "e_b"]}), 0.0),
    ];
    for degrees in [0.0, 30.0, 90.0, 150.0, 180.0f64] {
        let angle = json!({"id": "c_g", "angle": {"of": ["e_a", "e_b"]}, "value": "x"});
        cases.push((angle, degrees.to_radians()));
    }
    for (constraint, value) in cases {
        let found = lengths_after(constraint.clone(), value);
        for (a, b) in found.iter().zip(kept) {
            assert!((a - b).abs() < 1e-6, "{constraint} {value}: {found:?}");
        }
    }
}
