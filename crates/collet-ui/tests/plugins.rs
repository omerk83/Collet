//! Tools > Plugins (R7-5): a plugin is listed, asks for trust once, proposes a command that
//! goes through the bus as one undo step by the actor `plugin`; a plugin that crashes or hangs
//! is reported and the window carries on.

mod common;
mod sketching_shared {
    pub use crate::common::sketching::*;
}

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use collet_plugin_host::Limits;
use collet_ui::App;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use serde_json::json;

use crate::common::{harness, history, project};
use crate::sketching_shared::settle;

/// The path of the test plugin, built if it is not there yet.
fn testbed() -> PathBuf {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let built = Command::new(cargo)
        .args(["build", "-q", "-p", "collet-plugin-host", "--bins"])
        .status()
        .expect("runs cargo");
    assert!(built.success(), "the plugin binaries build");
    let exe = std::env::current_exe().expect("exe");
    let debug = exe.parent().and_then(Path::parent).expect("target dir");
    let name = format!("collet-plugin-testbed{}", std::env::consts::EXE_SUFFIX);
    let path = debug.join(name);
    assert!(path.is_file(), "{}", path.display());
    path
}

fn add_plugin(project: &Path, id: &str, program: &Path, mode: &str) {
    let dir = project.join("plugins").join(id);
    std::fs::create_dir_all(&dir).expect("folder");
    let manifest = json!({
        "id": id, "name": format!("Plugin {id}"), "version": "1",
        "executable": program, "args": [mode],
        "commands": [
            {"id": "propose", "label": format!("Propose {id}")},
        ],
    });
    std::fs::write(dir.join("plugin.json"), manifest.to_string()).expect("manifest");
}

fn wait_for_report(h: &mut Harness<'_, App>) {
    let began = Instant::now();
    while h.state().plugins().report.is_none() {
        assert!(
            began.elapsed() < Duration::from_secs(20),
            "the call never ended"
        );
        std::thread::sleep(Duration::from_millis(20));
        // The spinner repaints for as long as the call runs: single frames, not `run`.
        h.step();
    }
    settle(h);
}

fn open_window(h: &mut Harness<'_, App>) {
    h.get_by_label("Tools").click();
    settle(h);
    h.get_by_label("Plugins…").click();
    settle(h);
}

#[test]
fn a_plugin_proposes_a_change_that_is_one_undo_step_by_the_plugin() {
    let folder = project("plugins-ok");
    add_plugin(&folder, "good", &testbed(), "ok");
    let mut h = harness(Some(folder.clone()), false);
    settle(&mut h);
    open_window(&mut h);
    let before = history(&h).0;

    h.get_by_label("Propose good").click();
    settle(&mut h);
    // Nothing runs before the person agrees.
    assert!(h.query_by_label("Trust and run").is_some());
    assert_eq!(history(&h).0, before);
    h.get_by_label("Trust and run").click();
    h.step();
    wait_for_report(&mut h);

    let report = h.state().plugins().report.clone().expect("a report");
    assert!(report.ok, "{}", report.text);
    assert_eq!(history(&h).0, before + 1, "one undo step");
    let session = h.state().model().session.as_ref().expect("open");
    let last = session.log(1).expect("log").remove(0);
    assert_eq!(last.actor, "plugin");
    let names = h.state_mut().model_mut().tree().expect("tree")["parts"].to_string();
    assert!(names.contains("From plugin"), "{names}");

    // The second run does not ask again.
    h.state_mut().plugins_mut().report = None;
    h.get_by_label("Propose good").click();
    h.step();
    assert!(h.query_by_label("Trust and run").is_none());
    wait_for_report(&mut h);
    assert_eq!(history(&h).0, before + 2);
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn a_plugin_that_crashes_or_hangs_is_reported_and_the_window_carries_on() {
    let folder = project("plugins-bad");
    let program = testbed();
    add_plugin(&folder, "crashy", &program, "crash");
    add_plugin(&folder, "stuck", &program, "hang");
    let mut h = harness(Some(folder.clone()), false);
    settle(&mut h);
    open_window(&mut h);
    let before = history(&h).0;

    for (id, wanted) in [("crashy", "stopped working"), ("stuck", "did not answer")] {
        h.state_mut().plugins_mut().report = None;
        // Only the plugin that hangs is meant to run out of time.
        let call = if id == "stuck" { 700 } else { 15_000 };
        h.state_mut().plugins_mut().limits = Some(Limits {
            start: Duration::from_secs(15),
            call: Duration::from_millis(call),
        });
        h.get_by_label(&format!("Propose {id}")).click();
        settle(&mut h);
        h.get_by_label("Trust and run").click();
        h.step();
        wait_for_report(&mut h);
        let report = h.state().plugins().report.clone().expect("a report");
        assert!(!report.ok);
        assert!(report.text.contains(wanted), "{}", report.text);
    }
    // The document is untouched and the window still answers.
    assert_eq!(history(&h).0, before);
    assert!(!h.state().plugins().running());
    let _ = std::fs::remove_dir_all(folder);
}
