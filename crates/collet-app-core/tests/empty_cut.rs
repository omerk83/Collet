//! A cut that takes nothing away, or everything, is refused (issue 254), on OpenCASCADE.
//! Skipped without the kernel unless `COLLET_REQUIRE_KERNELS` names it.
#![allow(clippy::unwrap_used)]

use collet_app_core::{KernelChoice, Session};
use collet_commands::Actor;
use serde_json::{Value, json};

fn run(session: &mut Session, command: &str, params: Value) -> Value {
    session
        .run(Actor::Cli, command, params)
        .unwrap_or_else(|e| panic!("{command}: {e}"))
}

fn rectangle(session: &mut Session, part: &Value, name: &str, at: [f64; 4]) -> Value {
    let [x0, y0, x1, y1] = at;
    let corners = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]];
    let lines: Vec<_> = (0..4)
        .map(|i| {
            json!({"id": format!("e_{name}{i}"),
                   "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
        })
        .collect();
    run(
        session,
        "feature.create",
        json!({"part": part, "type": "builtin/sketch",
               "definition": {"plane": {"datum": "XY"}, "entities": lines}}),
    )["id"]
        .clone()
}

fn add(session: &mut Session, part: &Value, kind: &str, definition: Value) -> Value {
    run(
        session,
        "feature.create",
        json!({"part": part, "type": kind, "definition": definition}),
    )["id"]
        .clone()
}

/// The report row of feature `id` after a rebuild.
fn row(session: &mut Session, id: &Value) -> Value {
    let report = session.rebuild();
    report["parts"][0]["features"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["id"] == *id)
        .unwrap()
        .clone()
}

#[test]
fn a_cut_must_remove_something_and_leave_something() {
    let dir = std::env::temp_dir().join(format!("collet-empty-cut-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut session = Session::create(&dir, "Cut").unwrap();
    if session.use_kernel(KernelChoice::Occt).is_err() {
        let required = std::env::var("COLLET_REQUIRE_KERNELS").unwrap_or_default();
        assert!(!required.split(',').any(|k| k.trim() == "occt"));
        eprintln!("skipped: this build has no OpenCASCADE kernel (see docs/building.md)");
        return;
    }
    let part = run(&mut session, "part.create", json!({"name": "P"}))["id"].clone();
    let block = rectangle(&mut session, &part, "a", [0.0, 0.0, 40.0, 20.0]);
    add(
        &mut session,
        &part,
        "builtin/extrude",
        json!({"profile": {"sketch": block}, "depth": "10 mm"}),
    );
    for (name, at, says) in [
        ("b", [50.0, 0.0, 60.0, 10.0], Some("does not touch")),
        ("c", [-5.0, -5.0, 45.0, 25.0], Some("remove the whole body")),
        ("d", [2.0, 2.0, 6.0, 6.0], None),
    ] {
        let sketch = rectangle(&mut session, &part, name, at);
        let cut = add(
            &mut session,
            &part,
            "builtin/extrude",
            json!({"profile": {"sketch": sketch}, "depth": "10 mm", "operation": "cut"}),
        );
        let row = row(&mut session, &cut);
        match says {
            Some(says) => {
                assert_eq!(row["status"], "error", "{name}: {row}");
                assert!(row["message"].as_str().unwrap().contains(says), "{row}");
                run(
                    &mut session,
                    "feature.delete",
                    json!({"part": part, "id": cut}),
                );
            }
            None => {
                assert_ne!(row["status"], "error", "{name}: {row}");
                // A pattern whose later copies miss the part keeps the ones that cut.
                let pattern = add(
                    &mut session,
                    &part,
                    "builtin/pattern",
                    json!({"seed": cut, "kind": "linear", "count": "3", "spacing": "30 mm",
                           "direction": "x"}),
                );
                let row = self::row(&mut session, &pattern);
                assert_ne!(row["status"], "error", "{row}");
            }
        }
    }
    session.close().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}
