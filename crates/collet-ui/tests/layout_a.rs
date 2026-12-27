//! Layout A (R5-7): the ribbon folds to one row and the tree flies out over the view while a
//! feature is edited; the Evaluate tab; the status bar's units. Pictures of the four states
//! (part, sketch, editing a fillet, the agent running a test script) in both themes go into
//! the folder `COLLET_PICTURES` names (skipped without it or without a graphics adapter).

mod common;
mod sketching_shared {
    pub use crate::common::sketching::*;
}

use std::path::{Path, PathBuf};
use std::sync::Arc;

use collet_agent::host::ToolHost;
use collet_agent::provider::{Reply, Scripted, ScriptedFactory};
use collet_agent::{Tool, ToolResult};
use collet_app_core::KernelChoice;
use collet_ui::agent::{Pilots, Tab};
use collet_ui::{App, Options};
use eframe::egui;
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use serde_json::{Map, json};

use crate::common::{can_draw, harness, project};
use crate::sketching_shared::{click_at, press, settle, sketch_on};

#[test]
fn the_status_bar_shows_the_units() {
    let folder = project("layout-units");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    harness.get_by_label("Units: mm");
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn the_ribbon_has_an_evaluate_tab() {
    let folder = project("layout-evaluate");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    press(&mut harness, Role::Tab, "Evaluate");
    harness.get_by_label("Mass Properties").click();
    harness.run();
    harness.run();
    // The window is open: its title is the second thing of that name.
    assert!(harness.query_all_by_label("Mass Properties").count() > 1);
    press(&mut harness, Role::Tab, "Features");
    harness.get_by_label("Fillet");
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn while_a_feature_is_edited_the_ribbon_folds_and_the_tree_flies_out() {
    let folder = project("layout-flyout");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    let full = harness
        .get_by_label("Fillet")
        .rect()
        .height()
        .max(harness.get_by_label("Extruded Cut").rect().height());
    assert!(full > 0.0);
    let before = common::view_rect(&harness).height();
    harness
        .state_mut()
        .model_mut()
        .start_create("builtin/fillet", &Map::new());
    harness.run();
    harness.run();
    // One row of words instead of the tools; the view got the room.
    assert!(harness.query_by_label("Extruded Cut").is_none());
    assert!(common::view_rect(&harness).height() > before);
    // The tree is a flyout over the view, with the feature being made at its end.
    // It starts folded to its heading, so that it does not cover what is picked.
    harness.get_by_label_contains("(feature tree)").click();
    harness.run();
    harness.get_by_label_contains("Round corner");
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

/// Both themes' windows for the pictures.
fn window(name: &str, theme: &str, folder: &Path) -> Harness<'static, App> {
    let settings = folder.join(".collet").join("ui.json");
    std::fs::write(&settings, json!({"theme": theme}).to_string()).expect("writes");
    let options = Options {
        project: Some(folder.to_owned()),
        kernel: Some(KernelChoice::Mock),
        settings: Some(settings),
    };
    let mut harness = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .wgpu()
        .build_eframe(|cc| App::new(cc, &options));
    harness.run();
    let _ = name;
    harness
}

fn save(harness: &mut Harness<'_, App>, out: &Path, state: &str, theme: &str) {
    harness.run_ok();
    let picture = harness.render().expect("draws");
    std::fs::create_dir_all(out).expect("makes");
    picture
        .save(out.join(format!("layout-a-{state}-{theme}.png")))
        .expect("saves");
}

struct FakeHost;

impl ToolHost for FakeHost {
    fn tools(&self) -> Vec<Tool> {
        vec![Tool {
            name: "ui_tree".into(),
            description: "The screen.".into(),
            input_schema: json!({"type": "object"}),
            mutating: false,
        }]
    }

    fn call(&mut self, _name: &str, _arguments: serde_json::Value) -> ToolResult {
        ToolResult::ok(json!({"nodes": []}))
    }
}

struct FakePilots;

impl Pilots for FakePilots {
    fn launch(&self, _project: &Path) -> Result<Box<dyn ToolHost>, String> {
        Ok(Box::new(FakeHost))
    }
}

#[test]
fn pictures_of_the_four_states() {
    let Some(out) = std::env::var_os("COLLET_PICTURES").map(PathBuf::from) else {
        return;
    };
    if !can_draw() {
        return;
    }
    for theme in ["light", "dark"] {
        // 1. The part: tree on the left, view, details, the agent dock on the right.
        let folder = project(&format!("layout-part-{theme}"));
        let mut harness = window("part", theme, &folder);
        save(&mut harness, &out, "part", theme);
        drop(harness);

        // 2. A sketch being drawn.
        let mut harness = window("sketch", theme, &folder);
        sketch_on(&mut harness, "Front Plane");
        press(&mut harness, Role::Button, "Corner Rectangle");
        click_at(&mut harness, 0.0, 0.0);
        click_at(&mut harness, 30.0, 20.0);
        settle(&mut harness);
        save(&mut harness, &out, "sketch", theme);
        drop(harness);

        // 3. Editing a fillet: PropertyManager on the left, the tree flown out over the view.
        let mut harness = window("fillet", theme, &folder);
        harness
            .state_mut()
            .model_mut()
            .start_create("builtin/fillet", &Map::new());
        harness.run();
        harness.run();
        save(&mut harness, &out, "fillet", theme);
        drop(harness);

        // 4. The agent running a test script on its Tests tab.
        let scripts = folder.join("pilot-scripts");
        std::fs::create_dir_all(&scripts).expect("folder");
        std::fs::write(
            scripts.join("two-steps.md"),
            "# Two steps\n\n**Setup.** none\n\n**Steps**\n\n1. Look at the screen. *Expect:* a window.\n2. Click Save. *Expect:* saved.\n\n**Result.** Pass if both held.\n",
        )
        .expect("script");
        let mut harness = window("tests", theme, &folder);
        let factory = ScriptedFactory::new();
        harness
            .state_mut()
            .agent_mut()
            .use_provider(Arc::new(factory.clone()));
        harness
            .state_mut()
            .agent_mut()
            .use_pilot(&scripts, Arc::new(FakePilots));
        factory.push(Scripted::new(vec![
            Reply::call("", &[("a", "ui_tree", json!({}))]),
            Reply::call(
                "",
                &[
                    (
                        "b",
                        "report_step",
                        json!({"step": 1, "result": "pass", "seen": "a window"}),
                    ),
                    (
                        "c",
                        "report_step",
                        json!({"step": 2, "result": "fail", "seen": "no Save button"}),
                    ),
                ],
            ),
            Reply::say("One step failed."),
        ]));
        harness.run();
        harness.get_by_label("Tests").click();
        harness.run();
        assert_eq!(harness.state().agent().tab, Tab::Tests);
        harness.get_by_label("Run two-steps").click();
        let limit = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while harness.state().agent().tests.summary.is_none() {
            harness.run_ok();
            assert!(std::time::Instant::now() < limit, "the test did not end");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        harness.run_ok();
        save(&mut harness, &out, "tests", theme);
        drop(harness);
        // Temporary folder; Windows may still hold a file of the closed window open.
        let _ = std::fs::remove_dir_all(&folder);
    }
}
