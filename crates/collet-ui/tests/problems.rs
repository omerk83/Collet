//! The problem dialog: sending a part with an invalid body to the slicer names the body in a
//! dialog (what, which, what to try, Copy, Show it) and writes nothing; the status bar keeps
//! its short line. The mock kernel calls a prism deeper than 100 m invalid.

mod common;

use std::path::PathBuf;

use collet_app_core::{Actor, KernelChoice, Session};
use collet_ui::settings::SlicerFile;
use eframe::egui;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use serde_json::json;

use crate::common::harness_with;

fn tall_project(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("collet-ui-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let mut session = Session::create(&folder, "Tall").expect("creates");
    session.use_kernel(KernelChoice::Mock).expect("mock");
    let mut run = |command: &str, params: serde_json::Value| {
        session
            .run(Actor::Cli, command, params)
            .unwrap_or_else(|e| panic!("{command}: {e}"))
    };
    let part = run("part.create", json!({"name": "Mast"}))["id"].clone();
    let corners = [[0, 0], [10, 0], [10, 10], [0, 10]];
    let lines: Vec<_> = (0..4)
        .map(|i| {
            json!({"id": format!("e_m{}", i + 1),
                   "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
        })
        .collect();
    let sketch = run(
        "feature.create",
        json!({"part": part, "type": "builtin/sketch", "name": "Outline",
               "definition": {"plane": {"datum": "XY"}, "entities": lines}}),
    )["id"]
        .clone();
    run(
        "feature.create",
        json!({"part": part, "type": "builtin/extrude", "name": "Tall mast",
               "definition": {"profile": {"sketch": sketch}, "depth": "200000 mm"}}),
    );
    session.save().expect("saves");
    session.close().expect("closes");
    folder
}

fn send_to_slicer(harness: &mut Harness<'_, collet_ui::App>) {
    harness.get_by_label("File").click();
    harness.run();
    harness.run();
    harness
        .get_all_by_label_contains("Send to Slicer")
        .last()
        .expect("an entry")
        .click();
    harness.run();
    harness.run();
}

#[test]
fn sending_an_invalid_body_opens_a_dialog_that_names_it() {
    let folder = tall_project("problem-dialog");
    let mut harness = harness_with(Some(folder.clone()), false, KernelChoice::Mock);
    send_to_slicer(&mut harness);

    let model = harness.state().model();
    assert!(model.report_open, "the dialog is open");
    let problem = model.report.clone().expect("a problem");
    assert!(problem.what.contains("Tall mast"), "{}", problem.what);
    assert!(
        problem.what.contains("not a valid solid"),
        "{}",
        problem.what
    );
    assert!(problem.target.is_some());
    // The status bar keeps a short line.
    let notice = model.notice.clone().expect("a notice");
    assert!(notice.error && notice.text.starts_with("Send to slicer failed"));
    // The dialog shows what, which and what to try, with its buttons.
    assert!(
        harness
            .query_all_by_label_contains("is not a valid solid")
            .count()
            >= 1
    );
    assert!(harness.query_by_label_contains("To try:").is_some());
    assert!(harness.query_by_label("Copy").is_some());
    assert!(harness.query_by_label("Show it").is_some());
    // Nothing was written.
    assert!(!folder.join(".collet").join("slicer").exists());

    harness.get_by_label("Show it").click();
    harness.run();
    harness.run();
    let model = harness.state().model();
    assert!(!model.report_open, "Show it closes the dialog");
    let selected = model.selected_row().expect("the feature is selected");
    assert_eq!(selected.name, "Tall mast");

    // "Show problem" in the status bar brings it back; Close ends it.
    harness.get_by_label("Show problem").click();
    harness.run();
    harness.run();
    assert!(harness.state().model().report_open);
    // The panels' tabs have close buttons too; the dialog is drawn after them.
    harness
        .query_all_by_label("Close")
        .last()
        .expect("the dialog's Close")
        .click();
    harness.run();
    harness.run();
    assert!(!harness.state().model().report_open);
}

#[test]
fn the_slicer_file_is_a_setting_that_is_remembered() {
    let folder = tall_project("slicer-setting");
    let settings =
        std::env::temp_dir().join(format!("collet-slicer-setting-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&settings);
    let file = settings.join("settings.json");
    let options = collet_ui::Options {
        project: Some(folder),
        kernel: Some(KernelChoice::Mock),
        settings: Some(file.clone()),
    };
    let mut harness = Harness::builder()
        .with_size(egui::vec2(1100.0, 700.0))
        .build_eframe(|cc| collet_ui::App::new(cc, &options));
    harness.run();
    assert_eq!(harness.state().settings().slicer_file, SlicerFile::Step);
    harness.get_by_label("Tools").click();
    harness.run();
    harness.get_by_label("Options…").click();
    harness.run();
    harness.get_by_label("Files and export").click();
    harness.run();
    harness.get_by_label_contains("3MF").click();
    harness.run();
    harness.run();
    assert_eq!(harness.state().settings().slicer_file, SlicerFile::ThreeMf);
    let text = std::fs::read_to_string(&file).expect("saved");
    assert!(text.contains("\"slicer_file\": \"3mf\""), "{text}");
}

/// Issue 420: a long message is cut off before "Units: mm", not drawn over it.
#[test]
fn a_long_status_message_stops_before_the_units() {
    let mut harness = common::harness(Some(common::project("long-status")), false);
    harness.run();
    let long = "A message that goes on and on about what happened. ".repeat(8);
    for error in [false, true] {
        harness.state_mut().model_mut().notice = Some(collet_ui::actions::Notice {
            text: long.clone(),
            error,
        });
        harness.run();
        let units = harness.get_by_label("Units: mm").rect();
        let message = harness.get_by_label_contains("goes on and on").rect();
        assert!(
            message.right() <= units.left(),
            "error {error}: {message:?} over {units:?}"
        );
    }
}
