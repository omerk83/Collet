//! The Solid Bodies folder (R5-5): two bodies, one hidden (not drawn, not picked), one
//! coloured (the view uses it), one renamed; the project keeps all three after it is closed
//! and opened again; each is one undo step.

mod common;

use collet_ui::App;
use collet_ui::actions::Action;
use eframe::egui;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use serde_json::json;

use crate::common::{harness, history, project};

/// The sample project with a second, separate body (a tab) next to the block.
fn two_bodies(name: &str) -> (std::path::PathBuf, Harness<'static, App>) {
    let folder = project(name);
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    let model = harness.state_mut().model_mut();
    let part = model.rows()[0].part.clone();
    let corners = [[50, 0], [60, 0], [60, 10], [50, 10]];
    let lines: Vec<_> = (0..4)
        .map(|i| {
            json!({"id": format!("e_t{}", i + 1),
                   "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
        })
        .collect();
    let sketch = model
        .apply(Action::run(
            "feature.create",
            json!({"part": part, "type": "builtin/sketch", "name": "Tab outline",
                   "definition": {"plane": {"datum": "XY"}, "entities": lines}}),
        ))
        .expect("sketch")["id"]
        .clone();
    model
        .apply(Action::run(
            "feature.create",
            json!({"part": part, "type": "builtin/extrude", "name": "Tab",
                   "definition": {"profile": {"sketch": sketch}, "depth": "5 mm",
                                  "operation": "new"}}),
        ))
        .expect("tab");
    harness.run();
    (folder, harness)
}

/// The first part's bodies as the report has them.
fn bodies(harness: &Harness<'_, App>) -> Vec<serde_json::Value> {
    let display = harness.state().model().display.as_ref().expect("built");
    display.report["parts"][0]["bodies"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

fn run(harness: &mut Harness<'_, App>, command: &str, params: serde_json::Value) {
    let model = harness.state_mut().model_mut();
    model
        .apply(Action::run(command, params))
        .unwrap_or_else(|e| panic!("{command}: {e}"));
    harness.run();
}

fn target(harness: &Harness<'_, App>, name: &str) -> serde_json::Value {
    let body = bodies(harness)
        .into_iter()
        .find(|b| b["name"] == name)
        .unwrap_or_else(|| panic!("a body called {name}"));
    let part = harness.state().model().rows()[0].part.clone();
    json!({"part": part, "feature": body["feature"], "slot": body["slot"]})
}

/// The row labelled `label` that sits highest: the folder comes before the feature list, and a
/// body is called after its feature, so both rows read the same.
fn row<'a>(harness: &'a Harness<'_, App>, label: &'a str) -> egui_kittest::Node<'a> {
    harness
        .query_all_by_label(label)
        .min_by(|a, b| a.rect().top().total_cmp(&b.rect().top()))
        .unwrap_or_else(|| panic!("a row labelled {label}"))
}

fn with(mut base: serde_json::Value, key: &str, value: serde_json::Value) -> serde_json::Value {
    base[key] = value;
    base
}

#[test]
fn the_folder_lists_the_bodies_by_the_feature_that_made_them() {
    let (_, harness) = two_bodies("bodies-folder");
    harness.get_by_label("Solid Bodies (2)");
    let names: Vec<_> = bodies(&harness)
        .iter()
        .map(|b| b["name"].as_str().unwrap_or_default().to_owned())
        .collect();
    assert_eq!(names, ["Block", "Tab"]);
    // The part is called Block too, so take the first row under the folder's header.
    let folder = harness.get_by_label("Solid Bodies (2)").rect();
    let block = harness
        .query_all_by_label("Block")
        .filter(|n| n.rect().top() > folder.top())
        .min_by(|a, b| a.rect().top().total_cmp(&b.rect().top()))
        .expect("a Block row");
    let tab = row(&harness, "Tab");
    assert!(
        folder.top() < block.rect().top(),
        "the folder is above its bodies"
    );
    assert!(block.rect().top() < tab.rect().top());
}

#[test]
fn a_hidden_body_is_not_drawn_and_not_picked_and_the_menu_does_it() {
    let (_, mut harness) = two_bodies("bodies-hide");
    assert_eq!(harness.state().view().drawn_bodies(), 2);
    let before = history(&harness).0;
    row(&harness, "Tab").click_secondary();
    harness.run();
    harness.get_by_label("Hide").click();
    harness.run();
    assert_eq!(harness.state().view().drawn_bodies(), 1, "the tab is gone");
    assert_eq!(history(&harness).0, before + 1, "one undo step");
    // Still in the folder, marked, and the model still has both.
    harness.get_by_label("Tab (hidden)");
    assert_eq!(bodies(&harness).len(), 2);

    row(&harness, "Tab (hidden)").click_secondary();
    harness.run();
    harness.get_by_label("Show").click();
    harness.run();
    assert_eq!(harness.state().view().drawn_bodies(), 2);
}

#[test]
fn a_coloured_body_is_drawn_in_its_colour() {
    let (_, mut harness) = two_bodies("bodies-colour");
    let tab = target(&harness, "Tab");
    run(
        &mut harness,
        "body.set_appearance",
        with(tab, "color", json!("#c0392b")),
    );
    let display = harness.state().model().display.as_ref().expect("built");
    let colours: Vec<_> = display.bodies.iter().map(|b| b.colour).collect();
    let red = [192.0 / 255.0, 57.0 / 255.0, 43.0 / 255.0];
    assert_eq!(colours, [None, Some(red)]);
}

#[test]
fn a_renamed_body_keeps_its_name_in_the_folder() {
    let (_, mut harness) = two_bodies("bodies-rename");
    let tab = target(&harness, "Tab");
    run(&mut harness, "body.rename", with(tab, "name", json!("Lug")));
    row(&harness, "Lug");
    // The feature keeps its own name.
    assert_eq!(
        common::names(&harness).last().map(String::as_str),
        Some("Tab")
    );
}

#[test]
fn the_rename_field_takes_a_typed_name() {
    let (_, mut harness) = two_bodies("bodies-rename-typed");
    row(&harness, "Tab").click_secondary();
    harness.run();
    harness.get_by_label("Rename").click();
    harness.run();
    let field = harness.get_by_label("New body name");
    field.type_text("Lug");
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run();
    assert_eq!(bodies(&harness)[1]["name"], "Lug");
}

#[test]
fn each_change_is_one_undo_step() {
    let (_, mut harness) = two_bodies("bodies-undo");
    let tab = target(&harness, "Tab");
    let start = history(&harness).1;
    run(
        &mut harness,
        "body.set_hidden",
        with(tab.clone(), "hidden", json!(true)),
    );
    run(
        &mut harness,
        "body.set_appearance",
        with(tab.clone(), "color", json!("#2e9d5b")),
    );
    run(&mut harness, "body.rename", with(tab, "name", json!("Lug")));
    let undo = |harness: &mut Harness<'static, App>| {
        let model = harness.state_mut().model_mut();
        model.apply(Action::Undo).expect("undoes");
        harness.run();
    };
    undo(&mut harness);
    assert_eq!(bodies(&harness)[1]["name"], "Tab");
    assert_eq!(bodies(&harness)[1]["color"], "#2e9d5b");
    undo(&mut harness);
    assert!(bodies(&harness)[1].get("color").is_none());
    assert_eq!(bodies(&harness)[1]["hidden"], true);
    undo(&mut harness);
    assert!(bodies(&harness)[1].get("hidden").is_none());
    assert_eq!(history(&harness).1, start, "the document is as it began");
}

#[test]
fn looks_survive_closing_and_opening() {
    let (folder, mut harness) = two_bodies("bodies-keep");
    let tab = target(&harness, "Tab");
    run(
        &mut harness,
        "body.set_hidden",
        with(tab.clone(), "hidden", json!(true)),
    );
    run(
        &mut harness,
        "body.set_appearance",
        with(tab.clone(), "color", json!("#2e9d5b")),
    );
    run(&mut harness, "body.rename", with(tab, "name", json!("Lug")));
    harness
        .state_mut()
        .model_mut()
        .apply(Action::Save)
        .expect("saves");
    drop(harness);

    let mut harness = self::harness(Some(folder), false);
    harness.run();
    let found = bodies(&harness);
    assert_eq!(found[1]["name"], "Lug");
    assert_eq!(found[1]["color"], "#2e9d5b");
    assert_eq!(found[1]["hidden"], true);
    assert_eq!(harness.state().view().drawn_bodies(), 1);
}

#[test]
fn a_feature_row_hides_and_shows_the_bodies_it_made() {
    let (_, mut harness) = two_bodies("bodies-feature-menu");
    // The feature list comes after the folder: the lowest "Tab" row is the feature.
    let tab_row = |harness: &Harness<'_, App>| {
        harness
            .query_all_by_label("Tab")
            .max_by(|a, b| a.rect().top().total_cmp(&b.rect().top()))
            .expect("a Tab row")
            .rect()
    };
    let hidden = |harness: &Harness<'_, App>| {
        bodies(harness)
            .iter()
            .find(|b| b["name"] == "Tab")
            .is_some_and(|b| b["hidden"] == true)
    };
    assert!(!hidden(&harness));
    let at = tab_row(&harness).center();
    harness
        .query_all_by_label("Tab")
        .max_by(|a, b| a.rect().top().total_cmp(&b.rect().top()))
        .expect("a Tab row")
        .click_secondary();
    harness.run();
    harness.get_by_label("Hide").click();
    harness.run();
    assert!(
        hidden(&harness),
        "Hide on the feature hides its body ({at:?})"
    );
    assert!(
        !bodies(&harness)
            .iter()
            .any(|b| b["name"] == "Block" && b["hidden"] == true),
        "the other body stays"
    );
}
