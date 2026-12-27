//! Ellipses and splines through the commands (tasks 12-1 and 12-1b): they are stored, they
//! solve and they extrude; one that crosses another curve is refused by name.
#![allow(clippy::unwrap_used)]

use collet_app_core::Session;
use collet_commands::Actor;
use serde_json::{Value, json};

#[test]
fn ellipses_and_splines_extrude_and_crossings_are_refused() {
    // Without OpenCASCADE the features cannot build a curve at all.
    if collet_kernel_occt::open().is_none() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("collet-curves-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut session = Session::create(&dir, "Curves").unwrap();
    let part = session
        .run(Actor::Cli, "part.create", json!({"name": "Plate"}))
        .unwrap()["id"]
        .clone();
    let create = |session: &mut Session, kind: &str, definition: Value| {
        session
            .run(
                Actor::Cli,
                "feature.create",
                json!({"part": part, "type": kind, "definition": definition}),
            )
            .unwrap()["id"]
            .clone()
    };
    let shapes = [
        (
            json!([{"id": "e_a", "ellipse": {"center": [0, 0], "major": [20, 0], "minor": [0, 8]}}]),
            None,
        ),
        (
            json!([{"id": "e_s", "spline": {"points": [[0, 0], [10, 8], [20, 0]], "closed": true}}]),
            None,
        ),
        (
            json!([
                {"id": "e_a", "ellipse": {"center": [0, 0], "major": [20, 0], "minor": [0, 8]}},
                {"id": "e_x", "line": {"from": [0, -12], "to": [0, 12]}}
            ]),
            Some("`e_a` crosses or touches `e_x`"),
        ),
    ];
    for (entities, refusal) in shapes {
        let sketch = create(
            &mut session,
            "builtin/sketch",
            json!({"plane": {"datum": "XY"}, "entities": entities}),
        );
        let extrude = create(
            &mut session,
            "builtin/extrude",
            json!({"profile": {"sketch": sketch}, "depth": "5 mm"}),
        );
        let report = session.rebuild();
        let features = report["parts"][0]["features"].as_array().unwrap().clone();
        let of = |id: &Value| features.iter().find(|f| &f["id"] == id).unwrap().clone();
        assert_eq!(of(&sketch)["status"], json!("built"), "{report:#}");
        let result = of(&extrude);
        match refusal {
            None => assert_eq!(result["status"], json!("built"), "{result:#}"),
            Some(expected) => {
                assert_eq!(result["status"], json!("error"), "{result:#}");
                assert!(result.to_string().contains(expected), "{result:#}");
            }
        }
    }
    drop(session);
    let _ = std::fs::remove_dir_all(&dir);
}
