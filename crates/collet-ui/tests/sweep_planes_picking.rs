//! Fewer steps to pick sketches and planes: a sweep with two sketches fills the profile
//! and the path, and a plane input offers sketches and reference planes beside the datums.

mod common;

use collet_app_core::{Actor, Session};
use common::{harness, project};
use eframe::egui;
use egui_kittest::kittest::Queryable as _;
use serde_json::{Map, json};

/// The sample project with a second sketch, a line on the XZ plane.
fn with_path(name: &str) -> std::path::PathBuf {
    let folder = project(name);
    let mut session = Session::open(&folder).expect("opens");
    let tree = session
        .run(Actor::Cli, "model.tree", json!({}))
        .expect("a tree");
    let part = tree["parts"][0]["id"].clone();
    session
        .run(
            Actor::Cli,
            "feature.create",
            json!({"part": part, "type": "builtin/sketch", "name": "Rail",
                   "definition": {"plane": {"datum": "XZ"}, "entities": [
                       {"id": "e_p1", "line": {"from": [0, 0], "to": [0, 30]}}]}}),
        )
        .expect("a sketch");
    session.save().expect("saves");
    session.close().expect("closes");
    folder
}

#[test]
fn a_sweep_with_two_sketches_takes_one_as_profile_and_the_other_as_path() {
    let folder = with_path("sweep-two-sketches");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    let first = harness
        .state()
        .model()
        .rows()
        .into_iter()
        .find(|row| row.feature_type == "builtin/sketch" && row.name != "Rail")
        .map(|row| row.name)
        .expect("a sketch row");
    harness
        .get_by_role_and_label(egui::accesskit::Role::Button, &first)
        .click();
    harness.run();
    harness
        .state_mut()
        .model_mut()
        .start_create("builtin/sweep", &Map::new());
    harness.run();
    harness.run();
    let combo = |label: &str| {
        harness
            .get_by_role_and_label(egui::accesskit::Role::ComboBox, label)
            .value()
            .unwrap_or_default()
    };
    assert_eq!(combo("Profile"), first);
    assert_eq!(combo("Path"), "Rail");
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_plane_input_offers_the_sketches() {
    let folder = with_path("split-sketch");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    harness
        .state_mut()
        .model_mut()
        .start_create("builtin/split", &Map::new());
    harness.run();
    harness.run();
    harness.get_by_label("Rail");
    let _ = std::fs::remove_dir_all(&folder);
}
