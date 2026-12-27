//! A feature the kernel cannot build offers a report of it, filled in and not sent.

mod common;

use collet_app_core::{Actor, KernelChoice, Session};
use collet_ui::report::bundle::Kind;
use egui_kittest::kittest::Queryable as _;
use serde_json::json;

use crate::common::harness_with;

#[test]
fn a_fillet_the_kernel_refuses_offers_a_report() {
    if !KernelChoice::Occt.available() {
        eprintln!("skipped: this build has no OpenCASCADE");
        return;
    }
    let folder = std::env::temp_dir().join(format!("collet-limit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let mut session = Session::create(&folder, "Limit").expect("creates");
    session.use_kernel(KernelChoice::Occt).expect("OpenCASCADE");
    let mut run = |command: &str, params: serde_json::Value| {
        session.run(Actor::Cli, command, params).expect(command)["id"]
            .as_str()
            .expect("id")
            .to_owned()
    };
    let part = run("part.create", json!({"name": "Block"}));
    let corners = [[0, 0], [40, 0], [40, 20], [0, 20]];
    let lines: Vec<_> = (0..4)
        .map(|i| {
            json!({"id": format!("e_a{}", i + 1),
                   "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
        })
        .collect();
    let sketch = run(
        "feature.create",
        json!({"part": part, "type": "builtin/sketch",
               "definition": {"plane": {"datum": "XY"}, "entities": lines}}),
    );
    let block = run(
        "feature.create",
        json!({"part": part, "type": "builtin/extrude",
               "definition": {"profile": {"sketch": sketch}, "depth": "10 mm"}}),
    );
    // Wider than both faces beside the edge: no kernel route builds it.
    run(
        "feature.create",
        json!({"part": part, "type": "builtin/fillet", "name": "Round corner",
               "definition": {"radius": "50 mm", "edges": [{"edge": {"between": [
                   format!("{block}/side/e_a1"), format!("{block}/side/e_a2")]}}]}}),
    );
    session.save().expect("saves");
    session.close().expect("closes");

    let mut harness = harness_with(Some(folder), false, KernelChoice::Occt);
    harness.run_ok();
    harness
        .get_by_label("Round corner (error)")
        .click_secondary();
    harness.run_ok();
    harness.get_by_label("Report kernel limit…").click();
    harness.run_ok();
    harness.run_ok();
    let report = harness.state_mut().report_tool_mut();
    assert!(report.is_open());
    assert_eq!(report.kind, Kind::KernelLimit);
    assert_eq!(report.title, "Kernel limit: fillet failed");
    assert!(
        report.description.contains("Round corner"),
        "{}",
        report.description
    );
    assert!(report.sent.is_none());
}
