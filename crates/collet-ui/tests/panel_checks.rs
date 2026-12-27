//! What hands-on testing found in the property panel and the ribbon
//! (docs/plan/ui-testing.md, first findings).

mod common;

use collet_ui::App;
use eframe::egui;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};

use crate::common::{harness, history, project, view_rect};

fn press(harness: &mut Harness<'_, App>, label: &str) {
    harness.get_by_label(label).click();
    harness.run();
    harness.run();
}

fn retype(harness: &mut Harness<'_, App>, label: &str, text: &str) {
    let field = egui::accesskit::Role::TextInput;
    harness.get_by_role_and_label(field, label).focus();
    harness.run();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    harness.run();
    harness.get_by_role_and_label(field, label).type_text(text);
    harness.run();
    harness.run();
}

fn open_extrude(harness: &mut Harness<'_, App>) {
    harness
        .state_mut()
        .model_mut()
        .start_create("builtin/extrude", &serde_json::Map::new());
    harness.run();
    harness.run();
    let editing = harness.state().model().editing.clone();
    if editing.is_some_and(|e| e.value("profile").is_none_or(serde_json::Value::is_null)) {
        press(harness, "Choose a sketch");
        press(harness, "Outline");
    }
}

#[test]
fn ok_is_refused_while_the_feature_does_not_build() {
    let folder = project("ok-refused");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    let before = history(&harness);
    open_extrude(&mut harness);
    retype(&mut harness, "Depth", "-3");
    harness.get_by_label_contains("must be more than zero");
    // The button is off, and finishing some other way is refused too.
    assert!(harness.get_by_label("OK").accesskit_node().is_disabled());
    harness.state_mut().model_mut().finish(true);
    harness.run();
    assert!(harness.state().model().editing.is_some());
    assert_eq!(history(&harness), before);
    retype(&mut harness, "Depth", "3");
    press(&mut harness, "OK");
    assert!(harness.state().model().editing.is_none());
    assert_eq!(history(&harness).0, before.0 + 1);
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn without_preview_ok_builds_first_and_stays_open_on_failure() {
    let folder = project("ok-refused-no-preview");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    let before = history(&harness);
    open_extrude(&mut harness);
    press(&mut harness, "Preview");
    retype(&mut harness, "Depth", "-3");
    press(&mut harness, "OK");
    harness.get_by_label_contains("It cannot be built");
    assert!(harness.state().model().editing.is_some());
    assert_eq!(history(&harness), before);
    retype(&mut harness, "Depth", "3");
    press(&mut harness, "OK");
    assert!(harness.state().model().editing.is_none());
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_huge_value_is_asked_about() {
    let folder = project("far");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    open_extrude(&mut harness);
    retype(&mut harness, "Depth", "1e9");
    harness.get_by_label_contains("Check the values and their units");
    retype(&mut harness, "Depth", "20");
    assert!(
        harness
            .query_by_label_contains("Check the values and their units")
            .is_none()
    );
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn selecting_a_feature_and_changing_tab_leave_the_view_where_it_is() {
    let folder = project("ribbon-height");
    let mut harness = harness(Some(folder.clone()), false);
    harness.set_size(egui::vec2(1280.0, 800.0));
    harness.run();
    let view = view_rect(&harness);
    let row = harness.state().model().rows()[1].id.clone();
    harness.state_mut().model_mut().selected = Some(row);
    harness.run();
    harness.run();
    harness.get_by_label("Edit feature");
    assert_eq!(view_rect(&harness), view);
    for tab in ["Sketch", "Evaluate", "Features"] {
        harness
            .get_by_role_and_label(egui::accesskit::Role::Tab, tab)
            .click();
        harness.run();
        harness.run();
        assert_eq!(view_rect(&harness), view, "{tab}");
    }
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn the_panel_fits_its_column_at_the_default_window_size() {
    let folder = project("panel-fits");
    let mut harness = harness(Some(folder.clone()), false);
    harness.set_size(egui::vec2(1280.0, 800.0));
    harness.run();
    open_extrude(&mut harness);
    let column = view_rect(&harness).left();
    let field = harness.get_by_role_and_label(egui::accesskit::Role::TextInput, "Depth");
    assert!(field.rect().right() <= column);
    retype(&mut harness, "Depth", "-3");
    let message = harness.get_by_label_contains("The preview failed");
    assert!(message.rect().right() <= column, "{:?}", message.rect());
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_chamfer_shows_and_writes_only_what_its_style_uses() {
    let folder = project("chamfer-styles");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    harness
        .state_mut()
        .model_mut()
        .start_create("builtin/chamfer", &serde_json::Map::new());
    harness.run();
    harness.run();
    let shown = |harness: &Harness<'_, App>, label: &str| {
        harness
            .query_by_role_and_label(egui::accesskit::Role::TextInput, label)
            .is_some()
    };
    for (style, two, angle) in [
        ("Equal", false, false),
        ("Two Distances", true, false),
        ("Distance Angle", false, true),
    ] {
        if style != "Equal" {
            press(&mut harness, style);
        }
        assert_eq!(shown(&harness, "Distance 2"), two, "{style}");
        assert_eq!(shown(&harness, "Angle"), angle, "{style}");
    }
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_new_plane_takes_the_selected_datum() {
    let folder = project("plane-preselect");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    press(&mut harness, "Right Plane");
    harness
        .state_mut()
        .model_mut()
        .start_create("builtin/plane", &serde_json::Map::new());
    harness.run();
    harness.run();
    let editing = harness.state().model().editing.clone().expect("open");
    assert_eq!(
        editing.value("plane"),
        Some(&serde_json::json!([{"datum": "YZ"}]))
    );
    assert_eq!(editing.problem, None);
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_new_sweep_takes_the_closed_sketch_as_the_profile() {
    let folder = project("sweep-order");
    let mut session = collet_app_core::Session::open(&folder).expect("opens");
    let tree = session
        .run(
            collet_app_core::Actor::Cli,
            "model.tree",
            serde_json::json!({}),
        )
        .expect("a tree");
    let part = tree["parts"][0]["id"].clone();
    // A path drawn after the profile the project already has, and one before nothing.
    session
        .run(
            collet_app_core::Actor::Cli,
            "feature.create",
            serde_json::json!({"part": part, "type": "builtin/sketch", "name": "Way",
                "definition": {"plane": {"datum": "XZ"},
                    "entities": [{"id": "e_w1", "line": {"from": [0, 0], "to": [0, 30]}}]}}),
        )
        .expect("a sketch");
    session.save().expect("saves");
    session.close().expect("closes");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    // The open sketch is selected, as the last one drawn often is.
    let row = harness
        .state()
        .model()
        .rows()
        .last()
        .expect("a row")
        .id
        .clone();
    harness.state_mut().model_mut().selected = Some(row.clone());
    harness
        .state_mut()
        .model_mut()
        .start_create("builtin/sweep", &serde_json::Map::new());
    harness.run();
    let editing = harness.state().model().editing.clone().expect("open");
    assert_eq!(
        editing.value("path"),
        Some(&serde_json::json!({"sketch": row}))
    );
    let profile = editing.value("profile").expect("set");
    assert_ne!(profile, &serde_json::json!({"sketch": row}));
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn ctrl_shift_z_redoes_instead_of_undoing() {
    let folder = project("redo-chord");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    let part = harness.state().model().rows()[0].part.clone();
    harness
        .state_mut()
        .model_mut()
        .pending
        .push(collet_ui::actions::Action::run(
            "parameter.set",
            serde_json::json!({"part": part, "name": "w", "expr": "4 mm"}),
        ));
    harness.run();
    let made = history(&harness);
    let mut chord = |modifiers: egui::Modifiers| {
        harness.key_press_modifiers(modifiers, egui::Key::Z);
        harness.run();
        harness.run();
        history(&harness)
    };
    let command = egui::Modifiers::COMMAND;
    assert_eq!(chord(command).0, made.0 - 1);
    assert_eq!(chord(command | egui::Modifiers::SHIFT), made);
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn the_section_offset_can_be_typed() {
    let folder = project("section-offset");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    press(&mut harness, "View");
    harness.get_by_label_contains("Section View").click();
    harness.run();
    harness.run();
    press(&mut harness, "Section on");
    let offset = |harness: &Harness<'_, App>| {
        harness
            .query_by_role(egui::accesskit::Role::SpinButton)
            .is_some()
    };
    assert!(offset(&harness), "the menu stays open");
    harness
        .get_by_role(egui::accesskit::Role::SpinButton)
        .click();
    harness.run();
    harness.run();
    assert!(offset(&harness), "a click in the offset keeps it open");
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_number_stored_as_a_number_is_shown() {
    let folder = project("numeric-turns");
    let mut session = collet_app_core::Session::open(&folder).expect("opens");
    let part = session
        .bus()
        .committed()
        .project
        .parts()
        .next()
        .expect("a part");
    let part = part.id.to_string();
    let mut run = |params: serde_json::Value| {
        session
            .run(collet_app_core::Actor::Cli, "feature.create", params)
            .expect("runs")["id"]
            .clone()
    };
    let sketch = run(serde_json::json!({"part": part, "type": "builtin/sketch",
        "definition": {"plane": {"datum": "XZ"}, "entities": [
            {"id": "e_w", "circle": {"center": [8, 0], "radius": 1}},
            {"id": "e_z", "line": {"from": [0, 0], "to": [0, 10]}, "construction": true}]}}));
    run(
        serde_json::json!({"part": part, "type": "builtin/coil", "name": "Spring",
        "definition": {"profile": {"sketch": sketch}, "axis": {"line": "e_z"},
                       "pitch": "4 mm", "turns": 5}}),
    );
    session.save().expect("saves");
    session.close().expect("closes");

    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    let rows = harness.state().model().rows();
    let coil = rows
        .into_iter()
        .find(|r| r.name == "Spring")
        .expect("listed");
    harness.state_mut().model_mut().start_edit(&coil);
    harness.run();
    let editing = harness.state().model().editing.clone().expect("open");
    assert_eq!(editing.value("turns"), Some(&serde_json::json!("5")));
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn properties_show_the_part_of_the_selection() {
    let folder = project("second-part");
    let mut session = collet_app_core::Session::open(&folder).expect("opens");
    session
        .run(
            collet_app_core::Actor::Cli,
            "part.create",
            serde_json::json!({"name": "Lid"}),
        )
        .expect("runs");
    session.save().expect("saves");
    session.close().expect("closes");

    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    let current = |harness: &Harness<'_, App>| {
        let part = harness.state().model().current_part().expect("a part");
        part["name"].as_str().expect("named").to_owned()
    };
    assert_eq!(current(&harness), "Block");
    harness
        .get_all_by_label("Lid")
        .next()
        .expect("in the tree")
        .click();
    harness.run();
    harness.run();
    assert_eq!(current(&harness), "Lid");
    let _ = std::fs::remove_dir_all(&folder);
}
