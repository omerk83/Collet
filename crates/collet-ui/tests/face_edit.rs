//! Move Face and Delete Face in the window: on the ribbon, their panels, the drag arrow, the
//! volume after OK, and a plain reason when the faces cannot follow.

mod common;

use collet_app_core::KernelChoice;
use collet_ui::App;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use serde_json::{Value, json};

use crate::common::{harness, harness_with, project, volume};

/// A window on the real kernel, with previews built in the frame.
fn open(name: &str) -> Option<(std::path::PathBuf, Harness<'static, App>)> {
    if !KernelChoice::Occt.available() {
        eprintln!("skipped: OpenCASCADE is not built in");
        return None;
    }
    let folder = project(name);
    let mut harness = harness_with(Some(folder.clone()), false, KernelChoice::Occt);
    harness.run();
    Some((folder, harness))
}

/// The stored reference of the face whose name contains `part`.
fn face(harness: &Harness<'_, App>, part: &str) -> Value {
    let bodies = harness.state().model().view_bodies();
    bodies
        .iter()
        .flat_map(|body| &body.faces)
        .find(|face| face.name.contains(part))
        .map(|face| face.reference.clone())
        .unwrap_or_else(|| {
            let names: Vec<_> = bodies
                .iter()
                .flat_map(|b| &b.faces)
                .map(|f| &f.name)
                .collect();
            panic!("no face {part} in {names:?}")
        })
}

fn start(harness: &mut Harness<'_, App>, type_name: &str, seed: Value) {
    let seed = seed.as_object().cloned().expect("an object");
    harness
        .state_mut()
        .model_mut()
        .start_create(type_name, &seed);
    harness.run();
    harness.run();
}

fn ok(harness: &mut Harness<'_, App>) {
    harness.get_by_label("OK").click();
    harness.run();
    harness.run();
    assert!(
        harness.state().model().editing.is_none(),
        "the panel closed"
    );
}

/// A fillet of radius 2 takes this much area off the block's corner.
const CORNER: f64 = 4.0 - std::f64::consts::PI;

#[test]
fn both_tools_are_on_the_ribbon() {
    let folder = project("face-ribbon");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    harness.get_by_label("Move Face");
    harness.get_by_label("Delete Face");
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn move_face_offsets_the_picked_face_and_shows_an_arrow() {
    let Some((folder, mut harness)) = open("face-move") else {
        return;
    };
    let top = face(&harness, "/cap-end");
    start(
        &mut harness,
        "builtin/move_face",
        json!({"faces": [top], "distance": "5 mm"}),
    );
    let editing = harness.state().model().editing.as_ref().expect("a panel");
    assert_eq!(editing.handle_tips.len(), 1, "one drag arrow");
    ok(&mut harness);
    let expected = 40.0 * 20.0 * 15.0 - CORNER * 15.0;
    assert!(
        (volume(&harness) - expected).abs() < 0.1,
        "{}",
        volume(&harness)
    );
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn delete_face_takes_a_fillet_away() {
    let Some((folder, mut harness)) = open("face-delete") else {
        return;
    };
    let round = face(&harness, "/blend/");
    start(
        &mut harness,
        "builtin/delete_face",
        json!({"faces": [round]}),
    );
    ok(&mut harness);
    assert!(
        (volume(&harness) - 8000.0).abs() < 0.1,
        "{}",
        volume(&harness)
    );
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn faces_that_cannot_follow_say_why() {
    let Some((folder, mut harness)) = open("face-why") else {
        return;
    };
    let top = face(&harness, "/cap-end");
    start(
        &mut harness,
        "builtin/move_face",
        json!({"faces": [top], "distance": "30 mm", "flip": "yes"}),
    );
    let editing = harness.state().model().editing.as_ref().expect("a panel");
    let said = format!("{:?} {:?}", editing.build, editing.problem);
    assert!(said.contains("could not be offset"), "{said}");
    let _ = std::fs::remove_dir_all(&folder);
}
