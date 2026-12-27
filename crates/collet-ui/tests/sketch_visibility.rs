//! Sketches in the 3D view, show and hide, and what a row of the tree lights (R8-8): a
//! sketch a feature uses starts hidden, an unused one shown; Show and Hide in the row's menu
//! are one undo step each and are kept when the project is saved and opened again; a body's
//! row and a feature's row light their faces in the view.

mod common;

use collet_ui::App;
use collet_ui::actions::Action;
use collet_ui::view3d::{Light, sketches};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use serde_json::json;

use crate::common::{harness, history, project};

fn drawn(harness: &Harness<'_, App>) -> Vec<String> {
    sketches::drawn(harness.state().model(), None)
        .into_iter()
        .map(|(_, id)| id)
        .collect()
}

/// The id of the sketch feature named `name` and its part.
fn sketch_named(harness: &Harness<'_, App>, name: &str) -> (String, String) {
    let row = harness
        .state()
        .model()
        .rows()
        .into_iter()
        .find(|row| row.name == name)
        .unwrap_or_else(|| panic!("a feature called {name}"));
    (row.part, row.id)
}

/// The sample project with a second sketch nothing uses.
fn with_loose_sketch(name: &str) -> (std::path::PathBuf, Harness<'static, App>) {
    let folder = project(name);
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    let part = sketch_named(&harness, "Outline").0;
    let model = harness.state_mut().model_mut();
    model
        .apply(Action::run(
            "feature.create",
            json!({"part": part, "type": "builtin/sketch", "name": "Loose",
                   "definition": {"plane": {"datum": "XZ"}, "entities": [
                       {"id": "e_l1", "line": {"from": [0, 0], "to": [30, 5]}}]}}),
        ))
        .expect("sketch");
    harness.run();
    (folder, harness)
}

fn set_hidden(harness: &mut Harness<'_, App>, name: &str, hidden: serde_json::Value) {
    let (part, feature) = sketch_named(harness, name);
    let model = harness.state_mut().model_mut();
    model
        .apply(Action::run(
            "sketch.set_hidden",
            json!({"part": part, "feature": feature, "hidden": hidden}),
        ))
        .expect("sets");
    harness.run();
}

#[test]
fn a_used_sketch_starts_hidden_and_an_unused_one_shown() {
    let (_, harness) = with_loose_sketch("sketch-vis-default");
    let (_, loose) = sketch_named(&harness, "Loose");
    // The outline is used by the block.
    assert_eq!(drawn(&harness), [loose]);
}

#[test]
fn show_and_hide_in_the_row_menu_are_one_undo_step_each() {
    let (_, mut harness) = with_loose_sketch("sketch-vis-menu");
    let (_, outline) = sketch_named(&harness, "Outline");
    let start = history(&harness);

    harness
        .query_all_by_label("Outline")
        .next()
        .expect("the sketch row")
        .click_secondary();
    harness.run();
    harness.get_by_label("Show").click();
    harness.run();
    assert!(drawn(&harness).contains(&outline), "shown now");
    assert_eq!(history(&harness).0, start.0 + 1);
    assert!(harness.query_all_by_label("Outline").count() >= 1);

    harness.get_by_label("Loose").click_secondary();
    harness.run();
    harness.get_by_label("Hide").click();
    harness.run();
    assert_eq!(drawn(&harness), std::slice::from_ref(&outline));
    assert_eq!(history(&harness).0, start.0 + 2);

    for _ in 0..2 {
        harness
            .state_mut()
            .model_mut()
            .apply(Action::Undo)
            .expect("undoes");
        harness.run();
    }
    assert_eq!(history(&harness), start, "the document is as it began");
    assert!(!drawn(&harness).contains(&outline));
}

#[test]
fn the_choice_survives_saving_and_opening() {
    let (folder, mut harness) = with_loose_sketch("sketch-vis-keep");
    set_hidden(&mut harness, "Outline", json!(false));
    set_hidden(&mut harness, "Loose", json!(true));
    harness
        .state_mut()
        .model_mut()
        .apply(Action::Save)
        .expect("saves");
    drop(harness);

    let harness = self::harness(Some(folder), false);
    let mut harness = harness;
    harness.run();
    let (_, outline) = sketch_named(&harness, "Outline");
    assert_eq!(drawn(&harness), [outline]);
}

#[test]
fn leaving_hidden_out_goes_back_to_the_default() {
    let (_, mut harness) = with_loose_sketch("sketch-vis-default-again");
    set_hidden(&mut harness, "Outline", json!(false));
    set_hidden(&mut harness, "Loose", json!(true));
    assert_eq!(drawn(&harness).len(), 1);
    set_hidden(&mut harness, "Outline", json!(null));
    set_hidden(&mut harness, "Loose", json!(null));
    let (_, loose) = sketch_named(&harness, "Loose");
    assert_eq!(drawn(&harness), [loose]);
}

#[test]
fn only_a_sketch_can_be_hidden_this_way() {
    let (_, mut harness) = with_loose_sketch("sketch-vis-not-a-sketch");
    let (part, block) = sketch_named(&harness, "Block");
    let model = harness.state_mut().model_mut();
    let refused = model.apply(Action::run(
        "sketch.set_hidden",
        json!({"part": part, "feature": block, "hidden": true}),
    ));
    assert!(refused.is_err());
}

/// The sample project with a second, separate body (a tab) next to the block.
fn with_tab(name: &str) -> Harness<'static, App> {
    let (_, mut harness) = with_loose_sketch(name);
    let part = sketch_named(&harness, "Outline").0;
    let corners = [[50, 0], [60, 0], [60, 10], [50, 10]];
    let lines: Vec<_> = (0..4)
        .map(|i| {
            json!({"id": format!("e_t{}", i + 1),
                   "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
        })
        .collect();
    let model = harness.state_mut().model_mut();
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
    harness
}

#[test]
fn a_body_row_lights_the_body_and_a_feature_row_the_faces_it_made() {
    let mut harness = with_tab("sketch-vis-light");
    assert_eq!(harness.state().view().lit_faces(), 0, "nothing lit");
    assert!(harness.state().model().lit_by_selection().is_none());
    let tab_faces = {
        let display = harness.state().model().display.as_ref().expect("built");
        assert_eq!(display.bodies.len(), 2);
        display.bodies[1].faces.len()
    };

    // The body's row comes first (the folder is above the feature list).
    let mut rows: Vec<_> = harness
        .query_all_by_label("Tab")
        .map(|n| n.rect())
        .collect();
    rows.sort_by(|a, b| a.top().total_cmp(&b.top()));
    assert_eq!(rows.len(), 2, "a body row and a feature row");
    harness.get_by_label_contains("Solid Bodies");
    let body_row = harness
        .query_all_by_label("Tab")
        .min_by(|a, b| a.rect().top().total_cmp(&b.rect().top()))
        .expect("body row");
    body_row.click();
    harness.run();
    assert!(matches!(
        harness.state().model().lit_by_selection(),
        Some(Light::Body { .. })
    ));
    assert_eq!(
        harness.state().view().lit_faces(),
        tab_faces,
        "the tab body"
    );

    // A feature's row lights the faces that feature made.
    let feature_row = harness
        .query_all_by_label("Tab")
        .max_by(|a, b| a.rect().top().total_cmp(&b.rect().top()))
        .expect("feature row");
    feature_row.click();
    harness.run();
    assert!(matches!(
        harness.state().model().lit_by_selection(),
        Some(Light::Made { .. })
    ));
    assert_eq!(harness.state().view().lit_faces(), tab_faces);
    assert!(harness.state().model().selected_body.is_none());
}

#[test]
fn the_pointer_over_a_row_lights_it_lighter() {
    let mut harness = with_tab("sketch-vis-hover");
    let feature_row = harness
        .query_all_by_label("Tab")
        .max_by(|a, b| a.rect().top().total_cmp(&b.rect().top()))
        .expect("feature row");
    feature_row.hover();
    harness.run();
    assert!(matches!(
        harness.state().view().lit(),
        Some((Light::Made { .. }, true))
    ));
}
