//! Picks on a part with several bodies say which body they were made on (ADR-0022). Needs
//! OpenCASCADE; skipped without it unless `COLLET_REQUIRE_KERNELS` names it.
#![allow(clippy::unwrap_used)]

use collet_app_core::{KernelChoice, Session};
use collet_commands::Actor;
use serde_json::{Value, json};

fn run(session: &mut Session, command: &str, params: Value) -> Value {
    session
        .run(Actor::Cli, command, params)
        .unwrap_or_else(|e| panic!("{command}: {e}"))
}

fn rect(pts: [[f64; 2]; 4], pre: &str) -> Vec<Value> {
    (0..4)
        .map(|i| {
            json!({"id": format!("e_{pre}{}", i + 1),
                        "line": {"from": pts[i], "to": pts[(i + 1) % 4]}})
        })
        .collect()
}

#[test]
fn a_part_with_two_bodies_writes_the_body_into_every_pick() {
    let dir = std::env::temp_dir().join(format!("collet-pick-body-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut session = Session::create(&dir, "Pick").unwrap();
    if session.use_kernel(KernelChoice::Occt).is_err() {
        let required = std::env::var("COLLET_REQUIRE_KERNELS").unwrap_or_default();
        assert!(!required.split(',').any(|k| k.trim() == "occt"));
        eprintln!("skipped: this build has no OpenCASCADE kernel (see docs/building.md)");
        return;
    }
    let part = run(&mut session, "part.create", json!({"name": "P"}))["id"].clone();
    let sketch = run(
        &mut session,
        "feature.create",
        json!({"part": part, "type": "builtin/sketch", "definition": {"plane": {"datum": "XY"},
            "entities": rect([[0.0, 0.0], [40.0, 0.0], [40.0, 20.0], [0.0, 20.0]], "a")}}),
    )["id"]
        .clone();
    let block = run(
        &mut session,
        "feature.create",
        json!({"part": part, "type": "builtin/extrude",
               "definition": {"profile": {"sketch": sketch}, "depth": "10 mm"}}),
    )["id"]
        .clone();
    // One body: references are as they always were.
    let one = session.display();
    assert_eq!(one.bodies.len(), 1);
    assert!(
        one.bodies[0]
            .edges
            .iter()
            .all(|e| e.reference.get("body").is_none())
    );

    let slot = run(
        &mut session,
        "feature.create",
        json!({"part": part, "type": "builtin/sketch", "definition": {
            "plane": {"face": format!("{}/cap-end", block.as_str().unwrap())},
            "entities": rect([[15.0, -5.0], [19.0, -5.0], [19.0, 25.0], [15.0, 25.0]], "b")}}),
    )["id"]
        .clone();
    run(
        &mut session,
        "feature.create",
        json!({"part": part, "type": "builtin/extrude", "definition": {
            "profile": {"sketch": slot}, "depth": "12 mm", "direction": "reverse",
            "operation": "cut"}}),
    );
    let two = session.display();
    assert_eq!(two.bodies.len(), 2);
    let keys: Vec<_> = two
        .bodies
        .iter()
        .map(|b| (b.feature.clone(), b.slot))
        .collect();
    assert_ne!(keys[0], keys[1]);
    for body in &two.bodies {
        let named: Vec<_> = body.edges.iter().filter(|e| !e.name.is_empty()).collect();
        assert!(!named.is_empty());
        for entity in named {
            assert_eq!(
                entity.reference["body"],
                json!({"feature": body.feature, "slot": body.slot})
            );
            // A stored reference from before the split still finds it.
            let mut old = entity.reference.clone();
            old.as_object_mut().unwrap().remove("body");
            assert!(entity.is_referred_to_by(&old));
        }
    }
    // The larger half (the one that continues the block) comes first.
    assert_eq!(two.bodies[0].feature, block.as_str().unwrap());
}
