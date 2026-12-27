//! Helpers of the sketch editor's tests (R3-1): entering a sketch and clicking in it by
//! sketch coordinates.

use std::path::PathBuf;

use collet_app_core::{Actor, Session};
use collet_ui::App;
use eframe::egui;
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use glam::DVec2;
use serde_json::{Value, json};

use super::{click, view_rect};

/// A project with one empty part and, if given, project parameters (name, expression).
pub fn empty(name: &str, parameters: &[(&str, &str)]) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("collet-r31-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let mut session = Session::create(&folder, "Sketching").expect("creates");
    session
        .run(Actor::Cli, "part.create", json!({"name": "Plate"}))
        .expect("a part");
    for (name, expr) in parameters {
        session
            .run(
                Actor::Cli,
                "parameter.set",
                json!({"name": name, "expr": expr}),
            )
            .expect("a parameter");
    }
    session.save().expect("saves");
    session.close().expect("closes");
    folder
}

pub fn settle(harness: &mut Harness<'_, App>) {
    harness.run();
    harness.run();
}

pub fn press(harness: &mut Harness<'_, App>, role: Role, label: &str) {
    harness.get_by_role_and_label(role, label).click();
    settle(harness);
}

/// Where sketch point `(x, y)` of the open sketch is on screen.
pub fn at(harness: &Harness<'_, App>, x: f64, y: f64) -> egui::Pos2 {
    let editor = harness
        .state()
        .model()
        .sketch
        .editor
        .as_ref()
        .expect("in a sketch");
    let point = editor.plane.at(DVec2::new(x, y));
    harness.state().view().on_screen(view_rect(harness), point)
}

pub fn click_at_with(harness: &mut Harness<'_, App>, x: f64, y: f64, modifiers: egui::Modifiers) {
    let pos = at(harness, x, y);
    // The pointer moves there first, as a hand would, so that snapping sees it.
    harness.hover_at(pos);
    settle(harness);
    click(harness, pos, modifiers);
    settle(harness);
}

pub fn click_at(harness: &mut Harness<'_, App>, x: f64, y: f64) {
    click_at_with(harness, x, y, egui::Modifiers::NONE);
}

/// Presses at sketch point `from`, moves in steps to `to` and releases.
pub fn drag(harness: &mut Harness<'_, App>, from: (f64, f64), to: (f64, f64)) {
    let start = at(harness, from.0, from.1);
    harness.hover_at(start);
    settle(harness);
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    harness.event(button(start, true));
    harness.run();
    let steps = 12;
    let mut pos = start;
    for i in 1..=steps {
        let t = f64::from(i) / f64::from(steps);
        pos = at(
            harness,
            from.0 + (to.0 - from.0) * t,
            from.1 + (to.1 - from.1) * t,
        );
        harness.event(egui::Event::PointerMoved(pos));
        harness.run();
    }
    harness.event(button(pos, false));
    settle(harness);
}

/// Enters a new sketch on a datum plane, by the tree and the ribbon.
pub fn sketch_on(harness: &mut Harness<'_, App>, plane: &str) {
    press(harness, Role::Button, plane);
    press(harness, Role::Tab, "Sketch");
    press(harness, Role::Button, "Sketch");
    assert!(
        harness.state().model().sketch.editor.is_some(),
        "in a sketch"
    );
}

/// The part and the id of the open sketch.
pub fn open_sketch(harness: &Harness<'_, App>) -> (String, String) {
    let editor = harness
        .state()
        .model()
        .sketch
        .editor
        .as_ref()
        .expect("in a sketch");
    (editor.part.clone(), editor.sketch.clone())
}

/// The stored definition of a sketch.
pub fn definition(harness: &mut Harness<'_, App>, part: &str, id: &str) -> Value {
    let session = harness
        .state_mut()
        .model_mut()
        .session
        .as_mut()
        .expect("open");
    session
        .run(Actor::User, "feature.get", json!({"part": part, "id": id}))
        .expect("the sketch")["definition"]
        .clone()
}

/// The ids of the stored entities, in order.
pub fn entity_ids(definition: &Value) -> Vec<String> {
    definition["entities"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|e| e["id"].as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

/// Draws a corner rectangle from `a` to `c` with the tool, which stays in use.
pub fn rectangle(harness: &mut Harness<'_, App>, a: (f64, f64), c: (f64, f64)) {
    press(harness, Role::Button, "Corner Rectangle");
    click_at(harness, a.0, a.1);
    click_at(harness, c.0, c.1);
    // Out of the tool.
    harness.key_press(egui::Key::Escape);
    settle(harness);
}

/// Types `text` into the open dimension value field and presses Enter.
pub fn type_value(harness: &mut Harness<'_, App>, text: &str) {
    // The field has the keyboard as soon as it opens.
    if harness
        .query_by_role_and_label(Role::TextInput, "Dimension value")
        .is_none()
    {
        let editor = harness
            .state()
            .model()
            .sketch
            .editor
            .as_ref()
            .expect("in a sketch");
        panic!(
            "no value field: {:?} {:?}",
            editor.dimensioning, editor.typing
        );
    }
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    harness.run();
    harness
        .get_by_role_and_label(Role::TextInput, "Dimension value")
        .type_text(text);
    harness.run();
    harness.key_press(egui::Key::Enter);
    settle(harness);
}
