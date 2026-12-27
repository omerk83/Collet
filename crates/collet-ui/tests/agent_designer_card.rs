//! R11-5: the designer's summary card. When the agent's change waits for Accept or Reject, the
//! panel shows the part's requirements with the measured numbers (the same report as Tools >
//! Requirements), and the card's verdict counts what is met. Scripted provider, no network.

mod common;

use std::sync::Arc;

use collet_agent::provider::{Reply, Scripted, ScriptedFactory, Step};
use collet_ui::App;
use collet_ui::agent::Status;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use serde_json::{Value, json};

use crate::common::plate::{answered_id, plate_script, until};
use crate::common::{harness, project};

/// The plate script, then the extrude and two requirements on the same part: a mass the plate
/// meets (3000 mm³ of PLA is about 3.7 g) and a volume at most 2000 mm³ that it does not.
fn designer_script() -> Vec<Step> {
    let mut steps: Vec<Step> = plate_script().into_iter().take(2).collect();
    steps.push(Box::new(|request| {
        let sketch = answered_id(request);
        let first = request.messages[2].content[0]["content"]
            .as_str()
            .map(|t| serde_json::from_str::<Value>(t).expect("JSON"))
            .expect("the first result");
        let part = first["result"]["id"].as_str().expect("part id").to_owned();
        Reply::call(
            "",
            &[
                (
                    "t3",
                    "feature_create",
                    json!({"part": part, "type": "builtin/extrude", "name": "Plate",
                           "definition": {"profile": {"sketch": sketch}, "depth": "5 mm"}}),
                ),
                (
                    "t4",
                    "requirement_add",
                    json!({"part": part, "name": "Light", "kind": "mass_below", "limit": 50.0}),
                ),
                (
                    "t5",
                    "requirement_add",
                    json!({"part": part, "name": "Small", "kind": "volume_below", "limit": 2000.0}),
                ),
            ],
        )
    }));
    steps.push(Box::new(|_| {
        Reply::say("Built Plate with two requirements.")
    }));
    steps
}

#[test]
fn the_card_shows_what_the_designer_proved_before_accept() {
    let folder = project("agent-designer-card");
    let mut harness: Harness<'static, App> = harness(Some(folder.clone()), false);
    let factory = ScriptedFactory::new();
    harness
        .state_mut()
        .agent_mut()
        .use_provider(Arc::new(factory.clone()));
    harness.run_ok();
    factory.push(Scripted::from_steps(designer_script()));
    harness.state_mut().agent_mut().draft = "Make a plate under 2000 mm³ and light".to_owned();
    harness.run_ok();
    harness.get_by_label("Send").click();
    harness.run_ok();
    until(&mut harness, "the change to wait for review", |app| {
        app.agent().status == Status::Review
    });
    harness.run_ok();

    // The verdict and both lines, with the measured number of the proposal, before Accept.
    harness.get_by_label_contains("1 of 2 requirements met");
    harness.get_by_label_contains("Met: Light");
    harness.get_by_label_contains("Not met: Small");
    harness.get_by_label("Accept");
    harness.get_by_label("Reject");
    assert_eq!(harness.state().agent().status, Status::Review);

    let _ = std::fs::remove_dir_all(&folder);
}
