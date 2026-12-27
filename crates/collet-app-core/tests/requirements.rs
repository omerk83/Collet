//! Requirements (R10-8, ADR-0031): checked at every rebuild, kept in the file.
#![allow(clippy::unwrap_used)]

use collet_app_core::{KernelChoice, Session};
use collet_commands::Actor;
use serde_json::{Value, json};

fn requirement<'a>(report: &'a Value, name: &str) -> &'a Value {
    report["parts"][0]["requirements"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["name"] == name)
        .unwrap()
}

#[test]
fn requirements_follow_the_model_and_the_file() {
    let dir = std::env::temp_dir().join(format!("collet-requirements-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut session = Session::create(&dir, "Req").unwrap();
    session.use_kernel(KernelChoice::Mock).unwrap();
    let part = session
        .run(Actor::Cli, "part.create", json!({"name": "Plate"}))
        .unwrap();
    let part = part["id"].clone();
    let sketch = session
        .run(
            Actor::Cli,
            "feature.create",
            json!({"part": part, "type": "builtin/sketch", "definition": {"plane": {"datum": "XY"},
                "entities": [
                  {"id": "e_a1", "line": {"from": [0, 0], "to": [10, 0]}},
                  {"id": "e_a2", "line": {"from": [10, 0], "to": [10, 10]}},
                  {"id": "e_a3", "line": {"from": [10, 10], "to": [0, 10]}},
                  {"id": "e_a4", "line": {"from": [0, 10], "to": [0, 0]}}]}}),
        )
        .unwrap();
    let pad = session
        .run(
            Actor::Cli,
            "feature.create",
            json!({"part": part, "type": "builtin/extrude",
                   "definition": {"profile": {"sketch": sketch["id"]}, "depth": "10 mm"}}),
        )
        .unwrap();
    // 10 x 10 x 10 mm = 1000 mm3 = 1.24 g of PLA.
    let light = session
        .run(
            Actor::Cli,
            "requirement.add",
            json!({"part": part, "name": "Light", "kind": "mass_below", "limit": 2.0}),
        )
        .unwrap();
    session
        .run(
            Actor::Cli,
            "requirement.add",
            json!({"part": part, "name": "One piece", "kind": "body_count", "limit": 1.0}),
        )
        .unwrap();
    let report = session.rebuild();
    assert_eq!(requirement(&report, "Light")["passed"], true);
    assert!((requirement(&report, "Light")["measured"].as_f64().unwrap() - 1.24).abs() < 1e-9);
    assert_eq!(requirement(&report, "One piece")["passed"], true);

    // A thicker plate breaks the mass limit.
    session
        .run(
            Actor::Cli,
            "feature.edit",
            json!({"part": part, "id": pad["id"],
                   "definition": {"profile": {"sketch": sketch["id"]}, "depth": "20 mm"}}),
        )
        .unwrap();
    let report = session.rebuild();
    assert_eq!(requirement(&report, "Light")["passed"], false);

    // The limit moves, the requirement passes again; bad input is refused.
    session
        .run(
            Actor::Cli,
            "requirement.edit",
            json!({"part": part, "id": light["id"], "limit": 3.0}),
        )
        .unwrap();
    assert_eq!(requirement(&session.rebuild(), "Light")["passed"], true);
    assert!(
        session
            .run(
                Actor::Cli,
                "requirement.add",
                json!({"part": part, "name": "x", "kind": "nope", "limit": 1.0}),
            )
            .is_err()
    );
    session
        .run(
            Actor::Cli,
            "requirement.delete",
            json!({"part": part, "id": light["id"]}),
        )
        .unwrap();
    let report = session.rebuild();
    assert_eq!(
        report["parts"][0]["requirements"].as_array().unwrap().len(),
        1
    );
    // The file keeps it: save, open again, same requirement.
    session.save().unwrap();
    drop(session);
    let mut again = Session::open(&dir).unwrap();
    again.use_kernel(KernelChoice::Mock).unwrap();
    let report = again.rebuild();
    assert_eq!(requirement(&report, "One piece")["kind"], "body_count");
}
