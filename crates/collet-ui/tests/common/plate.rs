//! The plate request of the agent tests (R5-8), shared by the window tests that run it on
//! one provider after another: a part, a 30 x 20 sketch and a 5 mm extrude.

use std::time::{Duration, Instant};

use collet_agent::provider::{Reply, Request, Step};
use collet_ui::App;
use egui_kittest::Harness;
use serde_json::{Value, json};

/// Runs frames until `done` holds; the agent's thread answers between them.
pub fn until(harness: &mut Harness<'_, App>, what: &str, done: impl Fn(&App) -> bool) {
    let limit = Instant::now() + Duration::from_secs(20);
    loop {
        harness.run_ok();
        if done(harness.state()) {
            return;
        }
        assert!(Instant::now() < limit, "timed out waiting for: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The `id` a tool call answered with, from the last message of the history.
pub fn answered_id(request: &Request<'_>) -> String {
    let last = request.messages.last().expect("a message");
    let text = last.content[0]["content"].as_str().expect("a result");
    let value: Value = serde_json::from_str(text).expect("JSON");
    value["result"]["id"].as_str().expect("an id").to_owned()
}

/// Make a part, sketch a 30 × 20 rectangle on XY, extrude it 5 mm.
pub fn plate_script() -> Vec<Step> {
    let corners = [[0, 0], [30, 0], [30, 20], [0, 20]];
    let lines: Vec<Value> = (0..4)
        .map(|i| {
            json!({"id": format!("e_p{}", i + 1),
                   "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
        })
        .collect();
    vec![
        Box::new(|_| {
            Reply::call(
                "1. Make a part, Plate.\n2. Sketch 30 x 20.\n3. Extrude it 5 mm.",
                &[("t1", "part_create", json!({"name": "Plate"}))],
            )
        }),
        Box::new(move |request| {
            let part = answered_id(request);
            Reply::call(
                "",
                &[(
                    "t2",
                    "feature_create",
                    json!({"part": part, "type": "builtin/sketch", "name": "Outline",
                           "definition": {"plane": {"datum": "XY"}, "entities": lines}}),
                )],
            )
        }),
        Box::new(|request| {
            // The part's id is in the first result; the sketch's is in the last.
            let sketch = answered_id(request);
            let first = request.messages[2].content[0]["content"]
                .as_str()
                .map(|t| serde_json::from_str::<Value>(t).expect("JSON"))
                .expect("the first result");
            let part = first["result"]["id"].as_str().expect("part id").to_owned();
            Reply::call(
                "",
                &[(
                    "t3",
                    "feature_create",
                    json!({"part": part, "type": "builtin/extrude", "name": "Plate",
                           "definition": {"profile": {"sketch": sketch}, "depth": "5 mm"}}),
                )],
            )
        }),
        Box::new(|_| Reply::say("Built Plate: 30 x 20 x 5 mm, 3000 mm³.")),
    ]
}
