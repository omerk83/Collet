//! Combine in the window: a face stands for its body. Two faces selected before the panel
//! opens are taken as the bodies, and OK adds them into one. Needs OpenCASCADE.

mod common;

use collet_app_core::{Actor, KernelChoice, Session};
use collet_ui::view3d::Named;
use collet_viewport::Kind;
use common::{harness, harness_with, project};
use eframe::egui;
use egui_kittest::kittest::Queryable as _;
use serde_json::{Map, json};

/// The sample project with a second box beside the block, overlapping it, as its own body.
fn two_bodies(name: &str) -> std::path::PathBuf {
    let folder = project(name);
    let mut session = Session::open(&folder).expect("opens");
    session.use_kernel(KernelChoice::Occt).expect("kernel");
    let mut run = |command: &str, params: serde_json::Value| {
        session
            .run(Actor::Cli, command, params)
            .unwrap_or_else(|e| panic!("{command}: {e}"))
    };
    let part = run("model.tree", json!({}))["parts"][0]["id"].clone();
    let corners = [[30, 5], [50, 5], [50, 15], [30, 15]];
    let lines: Vec<_> = (0..4)
        .map(|i| {
            json!({"id": format!("e_c{}", i + 1),
                   "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
        })
        .collect();
    let sketch = run(
        "feature.create",
        json!({"part": part, "type": "builtin/sketch", "name": "Bar outline",
               "definition": {"plane": {"datum": "XY"}, "entities": lines}}),
    )["id"]
        .clone();
    run(
        "feature.create",
        json!({"part": part, "type": "builtin/extrude", "name": "Bar",
               "definition": {"profile": {"sketch": sketch}, "depth": "5 mm",
                              "operation": "new"}}),
    );
    session.save().expect("saves");
    session.close().expect("closes");
    folder
}

#[test]
fn two_selected_faces_add_their_bodies() {
    if !KernelChoice::Occt.available() {
        eprintln!("skipped: no OpenCASCADE");
        return;
    }
    let folder = two_bodies("combine");
    let mut harness = harness_with(Some(folder.clone()), false, KernelChoice::Occt);
    harness.run();
    let display = harness.state().model().display.as_ref().expect("built");
    assert_eq!(display.bodies.len(), 2);
    let picks: Vec<Named> = display
        .bodies
        .iter()
        .enumerate()
        .map(|(body, shown)| {
            let face = shown
                .faces
                .iter()
                .find(|f| !f.name.is_empty())
                .expect("a face");
            Named {
                body,
                part: shown.part.clone(),
                kind: Kind::Face,
                name: face.name.clone(),
                reference: face.reference.clone(),
            }
        })
        .collect();
    let model = harness.state_mut().model_mut();
    model.selection.items = picks;
    model.start_create("builtin/combine", &Map::new());
    harness.run();
    harness.run();
    harness.get_by_label("Pick bodies");
    harness.get_by_label("OK").click();
    harness.run();
    harness.run();
    let model = harness.state().model();
    assert_eq!(
        model.rows().last().expect("a feature").feature_type,
        "builtin/combine"
    );
    assert_eq!(model.display.as_ref().expect("built").bodies.len(), 1);
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn combine_is_on_the_ribbon_and_in_the_insert_menu() {
    let folder = project("combine-menu");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    harness.get_by_role_and_label(egui::accesskit::Role::Button, "Combine");
    harness
        .get_by_role_and_label(egui::accesskit::Role::Button, "Insert")
        .click();
    harness.run();
    harness.run();
    // The submenu, listed before the ribbon's tab of the same name.
    harness
        .query_all_by_role_and_label(egui::accesskit::Role::Button, "Features")
        .next()
        .expect("the Features submenu")
        .click();
    harness.run();
    harness.run();
    // The ribbon's button, and now the menu's entry.
    assert_eq!(harness.query_all_by_label("Combine").count(), 2);
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_selected_body_is_deleted_from_the_panel() {
    if !KernelChoice::Occt.available() {
        eprintln!("skipped: no OpenCASCADE");
        return;
    }
    let folder = two_bodies("delete-body");
    let mut harness = harness_with(Some(folder.clone()), false, KernelChoice::Occt);
    harness.run();
    let display = harness.state().model().display.as_ref().expect("built");
    let shown = &display.bodies[1];
    let face = shown
        .faces
        .iter()
        .find(|f| !f.name.is_empty())
        .expect("a face");
    let pick = Named {
        body: 1,
        part: shown.part.clone(),
        kind: Kind::Face,
        name: face.name.clone(),
        reference: face.reference.clone(),
    };
    let model = harness.state_mut().model_mut();
    model.selection.items = vec![pick];
    model.start_create("builtin/delete_body", &Map::new());
    harness.run();
    harness.run();
    harness.get_by_label("OK").click();
    harness.run();
    harness.run();
    let model = harness.state().model();
    assert_eq!(model.display.as_ref().expect("built").bodies.len(), 1);
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn insert_part_is_chosen_from_the_other_parts() {
    if !KernelChoice::Occt.available() {
        eprintln!("skipped: no OpenCASCADE");
        return;
    }
    let folder = project("insert-part");
    let mut session = Session::open(&folder).expect("opens");
    session
        .run(Actor::Cli, "part.create", json!({"name": "Lid"}))
        .expect("a part");
    session.save().expect("saves");
    session.close().expect("closes");
    let mut harness = harness_with(Some(folder.clone()), false, KernelChoice::Occt);
    harness.run();
    let model = harness.state_mut().model_mut();
    // The first part is the sample block: the new feature goes there, and Lid is empty.
    model.start_create("builtin/insert_part", &Map::new());
    harness.run();
    harness.run();
    harness
        .get_by_role_and_label(egui::accesskit::Role::ComboBox, "Part")
        .click();
    harness.run();
    harness
        .get_by_role_and_label(egui::accesskit::Role::Button, "Lid")
        .click();
    harness.run();
    harness.run();
    let combo = harness.get_by_role_and_label(egui::accesskit::Role::ComboBox, "Part");
    assert_eq!(combo.value().as_deref(), Some("Lid"));
    let _ = std::fs::remove_dir_all(&folder);
}
