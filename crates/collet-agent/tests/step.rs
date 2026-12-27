//! `step_faces` and `step_compare`: what they report, on OpenCASCADE, against closed forms.
//! A build without the kernel skips them.

use std::path::PathBuf;

use collet_agent::ToolLayer;
use collet_app_core::{KernelChoice, Session};
use serde_json::{Value, json};

fn folder() -> PathBuf {
    std::env::temp_dir().join(format!("collet-agent-step-{}", std::process::id()))
}

fn call(layer: &ToolLayer, session: &mut Session, name: &str, args: Value) -> Value {
    let result = layer.call(session, name, args);
    assert!(!result.is_error, "{name}: {}", result.value);
    result.value
}

/// A part with a `w` x 10 x 5 block, its corner at (`x`, 0, 0).
fn block(layer: &ToolLayer, session: &mut Session, name: &str, x: f64, w: f64) -> Value {
    let part = call(layer, session, "part_create", json!({"name": name}))["result"]["id"].clone();
    let points = [[x, 0.0], [x + w, 0.0], [x + w, 10.0], [x, 10.0]];
    let entities: Vec<Value> = (0..4)
        .map(|i| json!({"id": format!("e_{i}"), "line": {"from": points[i], "to": points[(i + 1) % 4]}}))
        .collect();
    let joins: Vec<Value> = (0..4)
        .map(|i| json!({"id": format!("c_{i}"), "coincident": [format!("e_{i}.end"), format!("e_{}.start", (i + 1) % 4)]}))
        .collect();
    let sketch = call(
        layer,
        session,
        "feature_create",
        json!({"part": part, "type": "builtin/sketch", "definition": {
            "plane": {"datum": "XY"}, "entities": entities, "constraints": joins}}),
    )["result"]["id"]
        .clone();
    call(
        layer,
        session,
        "feature_create",
        json!({"part": part, "type": "builtin/extrude",
               "definition": {"profile": {"sketch": sketch}, "depth": "5 mm"}}),
    );
    part
}

#[test]
fn faces_and_differences_are_the_closed_forms() {
    if !KernelChoice::Occt.available() {
        eprintln!("skipped: this build has no `occt` kernel");
        return;
    }
    let folder = folder();
    let _ = std::fs::remove_dir_all(&folder);
    let mut session = Session::create(&folder, "Step").expect("creates");
    session.use_kernel(KernelChoice::Occt).expect("kernel");
    let layer = ToolLayer::new(&session);
    let session = &mut session;
    block(&layer, session, "Import", 0.0, 20.0);
    let same = block(&layer, session, "Same", 0.0, 20.0);
    block(&layer, session, "Shifted", 5.0, 20.0);
    let digest = session.bus().digest().to_owned();

    let faces = call(&layer, session, "step_faces", json!({"part": "Import"}));
    let body = &faces["bodies"][0];
    assert_eq!(body["volume"], 1000.0);
    assert_eq!(
        body["box"],
        json!({"min": [0.0, 0.0, 0.0], "max": [20.0, 10.0, 5.0]})
    );
    let list = body["faces"].as_array().expect("faces");
    assert_eq!(list.len(), 6);
    assert!(
        list.iter()
            .all(|f| f["class"] == "plane" && f["name"].is_string())
    );
    assert!(
        list.iter()
            .all(|f| f["corners"].as_array().map(Vec::len) == Some(4))
    );

    let equal = call(
        &layer,
        session,
        "step_compare",
        json!({"reference": "Import", "rebuilt": same}),
    );
    assert_eq!(equal["within_limit"], true, "{equal}");
    assert_eq!(equal["missing"]["volume"], 0.0);
    assert_eq!(equal["extra"]["volume"], 0.0);

    // Same volume, 5 mm along X: a quarter is missing and a quarter is extra.
    for _ in 0..2 {
        let moved = call(
            &layer,
            session,
            "step_compare",
            json!({"reference": "Import", "rebuilt": "Shifted"}),
        );
        assert_eq!(moved["within_limit"], false, "{moved}");
        assert_eq!(moved["volume_error_percent"], 0.0);
        assert_eq!(moved["missing"]["percent"], 25.0);
        assert_eq!(moved["extra"]["percent"], 25.0);
        assert_eq!(
            moved["missing"]["largest"][0]["centre"],
            json!([2.5, 5.0, 2.5])
        );
        assert_eq!(
            moved["extra"]["largest"][0]["centre"],
            json!([22.5, 5.0, 2.5])
        );
    }

    for bad in [
        json!({"reference": "Import", "rebuilt": "Import"}),
        json!({"reference": "Import", "rebuilt": "Nothing"}),
        json!({"reference": "Import"}),
    ] {
        assert!(layer.call(session, "step_compare", bad).is_error);
    }
    assert_eq!(session.bus().digest(), digest, "read-only");
    let _ = std::fs::remove_dir_all(&folder);
}
