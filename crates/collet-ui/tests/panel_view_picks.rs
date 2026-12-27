//! A click in the 3D view while a panel is open: a plane box takes a plane, a profile takes
//! a sketch.

mod common;

use collet_app_core::{Actor, Session};
use collet_ui::App;
use collet_ui::sketch::geometry::Datum;
use common::sketching::{press, settle};
use common::{can_draw, click, harness, project, view_rect};
use eframe::egui;
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use glam::{DVec2, DVec3};
use serde_json::{Map, json};

/// The sample project with a second sketch, a square well away from the plate.
fn with_square(name: &str) -> std::path::PathBuf {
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
            json!({"part": part, "type": "builtin/sketch", "name": "Square",
                   "definition": {"plane": {"datum": "XY"}, "entities": [
                       {"id": "e_1", "line": {"from": [10, -12], "to": [30, -12]}},
                       {"id": "e_2", "line": {"from": [30, -12], "to": [30, -4]}},
                       {"id": "e_3", "line": {"from": [30, -4], "to": [10, -4]}},
                       {"id": "e_4", "line": {"from": [10, -4], "to": [10, -12]}}]}}),
        )
        .expect("a sketch");
    session.save().expect("saves");
    session.close().expect("closes");
    folder
}

fn at(harness: &Harness<'_, App>, point: DVec3) -> egui::Pos2 {
    harness.state().view().on_screen(view_rect(harness), point)
}

fn click_view(harness: &mut Harness<'_, App>, pos: egui::Pos2) {
    harness.hover_at(pos);
    settle(harness);
    click(harness, pos, egui::Modifiers::NONE);
    settle(harness);
}

#[test]
fn a_plane_box_takes_a_plane_clicked_in_the_view() {
    let folder = project("view-plane");
    let mut harness = harness(Some(folder), false);
    settle(&mut harness);
    harness
        .state_mut()
        .model_mut()
        .start_create("builtin/split", &Map::new());
    settle(&mut harness);
    // Near the corner of the Front plane, clear of the plate.
    let bounds = harness.state().view().bounds().expect("a body");
    let half = bounds.radius() * 0.8;
    let corner = Datum::Front.plane().at(DVec2::new(0.9 * half, 0.9 * half));
    let pos = at(&harness, corner);
    click_view(&mut harness, pos);
    press(&mut harness, Role::Button, "OK");
    let made = stored(&mut harness, "Split1");
    assert_eq!(made["plane"], json!([{"datum": "XZ"}]));
}

/// The stored definition of the feature called `name`.
fn stored(harness: &mut Harness<'_, App>, name: &str) -> serde_json::Value {
    let session = harness
        .state_mut()
        .model_mut()
        .session
        .as_mut()
        .expect("open");
    let mut run = |command: &str, params| session.run(Actor::Cli, command, params).expect(command);
    let tree = run("model.tree", json!({}));
    let part = &tree["parts"][0];
    let id = part["features"]
        .as_array()
        .expect("features")
        .iter()
        .find(|f| f["name"] == name)
        .expect("the feature")["id"]
        .clone();
    run("feature.get", json!({"part": part["id"], "id": id}))["definition"].clone()
}

#[test]
fn a_profile_takes_a_sketch_clicked_in_the_view() {
    let folder = with_square("view-sketch");
    let mut harness = harness(Some(folder), false);
    settle(&mut harness);
    harness
        .state_mut()
        .model_mut()
        .start_create("builtin/extrude", &Map::new());
    settle(&mut harness);
    harness.get_by_role_and_label(egui::accesskit::Role::ComboBox, "Sketch");
    let pos = at(&harness, DVec3::new(20.0, -12.0, 0.0));
    click_view(&mut harness, pos);
    let chosen = harness
        .get_by_role_and_label(egui::accesskit::Role::ComboBox, "Sketch")
        .value();
    assert_eq!(chosen.as_deref(), Some("Square"));
}

#[test]
fn a_pattern_of_bodies_picks_a_body_and_makes_new_ones() {
    let folder = project("view-bodies");
    if !can_draw() {
        return;
    }
    let mut harness = harness(Some(folder), true);
    settle(&mut harness);
    let mut seed = Map::new();
    seed.insert("repeat".to_owned(), json!("bodies"));
    harness
        .state_mut()
        .model_mut()
        .start_create("builtin/pattern", &seed);
    settle(&mut harness);
    harness.get_by_label("Pick bodies");
    let top = at(&harness, DVec3::new(20.0, 10.0, 10.0));
    click_view(&mut harness, top);
    press(&mut harness, Role::Button, "OK");
    let display = harness.state().model().display.as_ref().expect("built");
    assert_eq!(display.bodies.len(), 3);
}

#[test]
fn a_split_by_a_sketch_takes_the_sketch_clicked_in_the_view() {
    let folder = with_square("view-split-sketch");
    let mut harness = harness(Some(folder), false);
    settle(&mut harness);
    let mut seed = Map::new();
    seed.insert("by".to_owned(), json!("sketch"));
    harness
        .state_mut()
        .model_mut()
        .start_create("builtin/split", &seed);
    settle(&mut harness);
    let pos = at(&harness, DVec3::new(20.0, -12.0, 0.0));
    click_view(&mut harness, pos);
    let chosen = harness
        .get_by_role_and_label(Role::ComboBox, "Sketch")
        .value();
    assert_eq!(chosen.as_deref(), Some("Square"));
}
