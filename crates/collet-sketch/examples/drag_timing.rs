//! How long one frame of dragging takes on a sketch of a hundred entities, all in one
//! connected group (the worst case: nothing can be left out of the solve).
//!
//!     cargo run --release -p collet-sketch --example drag_timing [-- --shuffled]
//!
//! A row of 25 rectangles (100 lines), each joined to the one before at a corner, every
//! other one with a width dimension; the far corner of the last one is dragged through 60
//! frames.

use std::time::Instant;

use collet_core::EntityId;
use collet_sketch::{Constraint, Entity, Geom, Ref, constraints_from_json, drag};
use serde_json::{Value, json};

fn main() {
    let count = 25;
    let mut entities = Vec::new();
    let mut rules: Vec<Value> = Vec::new();
    let mut n = 0;
    let mut rule = |rules: &mut Vec<Value>, body: Value| {
        n += 1;
        let mut body = body;
        body["id"] = json!(format!("c_{n}"));
        rules.push(body);
    };
    for k in 0..count {
        let x = 12.0 * k as f64;
        let p = [[x, 0.0], [x + 10.0, 0.0], [x + 10.0, 8.0], [x, 8.0]];
        for i in 0..4 {
            entities.push(Entity {
                id: EntityId::parse(&format!("e_r{k}x{i}")).expect("id"),
                geom: Geom::Line {
                    from: p[i],
                    to: p[(i + 1) % 4],
                },
                construction: false,
                reference: None,
                follows: None,
            });
        }
        let e = |i: usize| format!("e_r{k}x{i}");
        for i in 0..4 {
            rule(
                &mut rules,
                json!({"coincident": [format!("{}.end", e(i)), format!("{}.start", e((i + 1) % 4))]}),
            );
        }
        rule(&mut rules, json!({"horizontal": [e(0)]}));
        rule(&mut rules, json!({"vertical": [e(1)]}));
        rule(&mut rules, json!({"horizontal": [e(2)]}));
        rule(&mut rules, json!({"vertical": [e(3)]}));
        if k == 0 {
            rule(
                &mut rules,
                json!({"coincident": [format!("{}.start", e(0)), "origin"]}),
            );
        } else {
            // On the line of the one before, 2 mm after it.
            let before = format!("e_r{}x0", k - 1);
            rule(
                &mut rules,
                json!({"horizontal": [format!("{before}.end"), format!("{}.start", e(0))]}),
            );
            rule(
                &mut rules,
                json!({"distance": {"of": [format!("{before}.end"), format!("{}.start", e(0))]}, "value": "2"}),
            );
        }
        if k % 2 == 0 {
            rule(
                &mut rules,
                json!({"distance": {"of": [e(0)]}, "value": "10"}),
            );
        }
    }
    let mut rules: Vec<Constraint> =
        constraints_from_json(&Value::Array(rules), "constraints").expect("rules");
    // `--shuffled`: the constraints in a scrambled order (a sketch edited out of order), which
    // spreads the solver's matrices away from their diagonal.
    if std::env::args().any(|a| a == "--shuffled") {
        let mut state = 7u64;
        for i in (1..rules.len()).rev() {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            rules.swap(i, (state >> 33) as usize % (i + 1));
        }
    }
    let held: Ref = format!("e_r{}x1.end", count - 1).parse().expect("ref");
    let mut value = |c: &Constraint| {
        c.value
            .as_deref()
            .unwrap_or_default()
            .parse::<f64>()
            .map_err(|e| e.to_string())
    };
    let unknowns: usize = entities
        .iter()
        .map(|e| match e.geom {
            Geom::Line { .. } => 4,
            _ => 0,
        })
        .sum();
    let mut at = [12.0 * (count - 1) as f64 + 10.0, 8.0];
    let mut times = Vec::new();
    for frame in 1..=60 {
        let to = [at[0] + 0.5, 8.0 + 0.3 * frame as f64];
        let start = Instant::now();
        let next = drag(&entities, &rules, &mut value, &held, at, to).expect("drags");
        times.push(start.elapsed().as_secs_f64() * 1000.0);
        assert!(next.converged);
        entities = next.entities;
        at = to;
    }
    times.sort_by(f64::total_cmp);
    let mean = times.iter().sum::<f64>() / times.len() as f64;
    println!(
        "{} entities, {unknowns} unknowns, {} constraints: one frame takes {mean:.1} ms on average, {:.1} ms at most (median {:.1} ms)",
        entities.len(),
        rules.len(),
        times[times.len() - 1],
        times[times.len() / 2]
    );
}
