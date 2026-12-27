//! The agent writes a feature type as a script (R7-3), recorded with the scripted provider:
//! it writes a counterbore, places it in the tree, and the person changes its diameter in
//! the panel. The result is a normal feature with inputs, not loose geometry.

mod common;

use std::sync::Arc;

use collet_agent::provider::{Reply, Scripted, ScriptedFactory, Step};
use collet_app_core::KernelChoice;
use collet_ui::agent::Status;
use eframe::egui;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use serde_json::json;

use crate::common::plate::until;
use crate::common::{harness_with, history, project, volume};

const COUNTERBORE: &str = r#"import { defineFeature, length } from "collet";
export default defineFeature({
  id: "counterbore",
  name: "Counterbore",
  group: "Holes",
  description: "A hole with a larger, shallow bore at the top of the part",
  params: {
    diameter: length({ default: "6 mm", label: "Hole diameter" }),
    bore: length({ default: "10 mm", label: "Bore diameter" }),
    boreDepth: length({ default: "4 mm", label: "Bore depth" }),
    top: length({ default: "10 mm", label: "Top of the part" }),
  },
  build(ctx, p) {
    const through = ctx.sketch(ctx.planeXY());
    through.circle([20, 10], p.diameter.mm / 2);
    ctx.extrude(through, { depth: p.top.mm, op: "cut" });
    const wide = ctx.sketch(ctx.plane([0, 0, p.top.mm], [1, 0, 0], [0, 0, 1]));
    wide.circle([20, 10], p.bore.mm / 2);
    ctx.extrude(wide, { depth: p.boreDepth.mm, direction: "reverse", op: "cut" });
  },
});
"#;

fn counterbore(d: f64, bore: f64, bore_depth: f64, top: f64) -> f64 {
    std::f64::consts::FRAC_PI_4 * (d * d * top + (bore * bore - d * d) * bore_depth)
}

#[test]
fn the_agent_writes_a_counterbore_and_the_person_edits_it() {
    if !KernelChoice::Occt.available() {
        eprintln!("skipped: no OpenCASCADE");
        return;
    }
    let folder = project("agent-script");
    let mut harness = harness_with(Some(folder.clone()), false, KernelChoice::Occt);
    let factory = ScriptedFactory::new();
    harness
        .state_mut()
        .agent_mut()
        .use_provider(Arc::new(factory.clone()));
    harness.run_ok();
    let part = harness
        .state()
        .model()
        .session
        .as_ref()
        .and_then(|s| {
            s.bus()
                .working()
                .project
                .parts()
                .next()
                .map(|p| p.id.to_string())
        })
        .expect("a part");
    let base = volume(&harness);
    let steps: Vec<Step> = vec![
        Box::new(|_| {
            Reply::call(
                "1. Write a counterbore script.\n2. Place it on the block.",
                &[(
                    "t1",
                    "script_feature_write",
                    json!({"name": "counterbore.ts", "source": COUNTERBORE}),
                )],
            )
        }),
        {
            let part = part.clone();
            Box::new(move |request| {
                let text =
                    request.messages.last().expect("a message").content[0]["content"].to_string();
                assert!(text.contains("script/project/counterbore@1"), "{text}");
                Reply::call(
                    "",
                    &[(
                        "t2",
                        "feature_create",
                        json!({"part": part, "type": "script/project/counterbore@1",
                               "name": "Counterbore",
                               "definition": {"diameter": "6 mm", "bore": "10 mm",
                                              "boreDepth": "4 mm", "top": "10 mm"}}),
                    )],
                )
            })
        },
        Box::new(|_| Reply::say("Added a Counterbore feature: 6 mm hole, 10 mm bore, 4 mm deep.")),
    ];
    factory.push(Scripted::from_steps(steps));
    harness.state_mut().agent_mut().draft = "Add a counterbore hole to the block".to_owned();
    harness.run_ok();
    harness.get_by_label("Send").click();
    until(&mut harness, "the proposal to wait for review", |app| {
        app.agent().status == Status::Review
    });
    harness.run_ok();
    let (steps_before, _) = history(&harness);
    harness.get_by_label("Accept").click();
    harness.run_ok();

    let rows = harness.state().model().rows();
    let row = rows
        .iter()
        .find(|r| r.name == "Counterbore")
        .expect("in the tree");
    assert_eq!(row.status, "built", "{rows:?}");
    assert_eq!(history(&harness).0, steps_before + 1, "one undo step");
    let removed = base - volume(&harness);
    assert!(
        (removed - counterbore(6.0, 10.0, 4.0, 10.0)).abs() < 0.01,
        "removed {removed}"
    );
    assert!(folder.join("scripts/counterbore.ts").is_file());

    // The person opens the feature and changes the diameter in its panel.
    harness
        .query_all_by_label_contains("Counterbore")
        .rfind(|n| n.accesskit_node().role() == egui::accesskit::Role::Button)
        .expect("the tree row")
        .click();
    harness.run_ok();
    let selected = harness.state().model().selected.clone();
    assert_eq!(selected.as_ref(), Some(&row.id), "the row is selected");
    harness.get_by_label("Edit feature").click();
    harness.run_ok();
    let field = egui::accesskit::Role::TextInput;
    harness
        .get_by_role_and_label(field, "Hole diameter")
        .focus();
    harness.run_ok();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    harness.run_ok();
    harness
        .get_by_role_and_label(field, "Hole diameter")
        .type_text("8 mm");
    harness.run_ok();
    harness.get_by_label("OK").click();
    harness.run_ok();
    let removed = base - volume(&harness);
    assert!(
        (removed - counterbore(8.0, 10.0, 4.0, 10.0)).abs() < 0.01,
        "removed {removed} after the edit"
    );
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}
