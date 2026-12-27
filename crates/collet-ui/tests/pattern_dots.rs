//! Block 5, task 11-2: a click on a pattern's dot in the view skips that copy, and a second
//! click brings it back. Skipped without OpenCASCADE.

mod common;

use collet_app_core::{Actor, KernelChoice, Session};
use collet_ui::App;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use serde_json::{Value, json};

use crate::common::sketching::{definition, empty, settle};
use crate::common::{click, harness_with, view_rect};

/// A 60 × 10 × 2 plate, a 4 × 4 boss at (2, 3) 5 deep, and three of it 15 mm apart along X.
fn pattern_project(name: &str) -> (std::path::PathBuf, Value) {
    let folder = empty(name, &[]);
    let _ = std::fs::remove_dir_all(&folder);
    let mut session = Session::create(&folder, "Pattern").expect("creates");
    let mut run = |command: &str, params: Value| {
        session
            .run(Actor::Cli, command, params)
            .unwrap_or_else(|e| panic!("{command}: {e}"))
    };
    let part = run("part.create", json!({"name": "Plate"}))["id"].clone();
    let mut feature = |kind: &str, definition: Value| {
        run(
            "feature.create",
            json!({"part": part, "type": kind, "definition": definition}),
        )["id"]
            .clone()
    };
    let rectangle = |[x, y, w, h]: [f64; 4]| {
        let corners = [[x, y], [x + w, y], [x + w, y + h], [x, y + h]];
        let lines: Vec<Value> = (0..4)
            .map(|i| {
                json!({"id": format!("e_r{}", i + 1),
                       "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
            })
            .collect();
        json!({"plane": {"datum": "XY"}, "entities": lines})
    };
    let plate = feature("builtin/sketch", rectangle([0.0, 0.0, 60.0, 10.0]));
    feature(
        "builtin/extrude",
        json!({"profile": {"sketch": plate}, "depth": "2 mm"}),
    );
    let boss = feature("builtin/sketch", rectangle([2.0, 3.0, 4.0, 4.0]));
    let seed = feature(
        "builtin/extrude",
        json!({"profile": {"sketch": boss}, "depth": "5 mm", "operation": "join"}),
    );
    feature(
        "builtin/pattern",
        json!({"seed": seed, "kind": "linear", "count": "3", "spacing": "15 mm"}),
    );
    session.save().expect("saves");
    session.close().expect("closes");
    (folder, part)
}

/// Clicks the dot of copy 1: the seed faces' middle by area is (4, 5, 3.875).
fn click_dot(harness: &mut Harness<'_, App>) {
    let point = glam::DVec3::new(19.0, 5.0, 3.875);
    let pos = harness.state().view().on_screen(view_rect(harness), point);
    click(harness, pos, eframe::egui::Modifiers::NONE);
    settle(harness);
}

#[test]
fn a_click_on_a_dot_skips_the_copy_and_another_brings_it_back() {
    if !KernelChoice::Occt.available() {
        return;
    }
    for (clicks, skip) in [(1, json!([1])), (2, Value::Null)] {
        let (folder, _) = pattern_project(&format!("pattern-dots-{clicks}"));
        let mut harness = harness_with(Some(folder.clone()), false, KernelChoice::Occt);
        settle(&mut harness);
        let model = harness.state_mut().model_mut();
        let row = model.rows().pop().expect("the pattern");
        model.start_edit(&row);
        settle(&mut harness);
        for _ in 0..clicks {
            click_dot(&mut harness);
        }
        harness.get_by_label("OK").click();
        settle(&mut harness);
        assert_eq!(
            definition(&mut harness, &row.part, &row.id)["skip"],
            skip,
            "after {clicks} clicks"
        );
        let _ = std::fs::remove_dir_all(&folder);
    }
}

/// Issue 410: a plate and a small block, both bodies of one extrude, and the block
/// patterned. The dots sit on the block's copies, and a click on one skips it while the
/// Bodies box is picking, without adding the face under it.
#[test]
fn a_dot_of_a_body_pattern_skips_the_copy() {
    if !KernelChoice::Occt.available() {
        return;
    }
    let folder = empty("pattern-dots-bodies", &[]);
    let _ = std::fs::remove_dir_all(&folder);
    let mut session = Session::create(&folder, "Bodies").expect("creates");
    let mut run = |command: &str, params: Value| {
        session
            .run(Actor::Cli, command, params)
            .unwrap_or_else(|e| panic!("{command}: {e}"))
    };
    let part = run("part.create", json!({"name": "Plate"}))["id"].clone();
    let mut feature = |kind: &str, definition: Value| {
        run(
            "feature.create",
            json!({"part": part, "type": kind, "definition": definition}),
        )["id"]
            .clone()
    };
    let lines: Vec<Value> = [[0.0, 0.0, 60.0, 10.0], [2.0, 20.0, 4.0, 4.0]]
        .iter()
        .enumerate()
        .flat_map(|(n, &[x, y, w, h])| {
            let corners = [[x, y], [x + w, y], [x + w, y + h], [x, y + h]];
            (0..4).map(move |i| {
                json!({"id": format!("e_r{n}{i}"),
                       "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
            })
        })
        .collect();
    let sketch = feature(
        "builtin/sketch",
        json!({"plane": {"datum": "XY"}, "entities": lines}),
    );
    let extrude = feature(
        "builtin/extrude",
        json!({"profile": {"sketch": sketch}, "depth": "5 mm"}),
    );
    let extrude = extrude.as_str().expect("an id").to_owned();
    session.save().expect("saves");
    session.close().expect("closes");

    let mut harness = harness_with(Some(folder.clone()), false, KernelChoice::Occt);
    settle(&mut harness);
    // The block's top face, as a click on it would give it: it shares its name with the
    // plate's and differs only in the body.
    let display = harness.state().model().display.as_ref().expect("built");
    let top = format!("{extrude}/cap-end");
    let block = display
        .bodies
        .iter()
        .find(|body| body.mesh.positions.iter().all(|p| p[1] > 15.0))
        .expect("the block");
    let face = block.faces.iter().find(|f| f.name == top).expect("its top");
    let definition = json!({"repeat": "bodies", "bodies": [face.reference.clone()],
                            "count": "3", "spacing": "15 mm"});
    let model = harness.state_mut().model_mut();
    model.start_create(
        "builtin/pattern",
        definition.as_object().expect("an object"),
    );
    settle(&mut harness);
    harness.get_by_label("Pick bodies").click();
    settle(&mut harness);
    // The block's middle by area is (4, 22, 2.5); copy 1 is 15 mm along X.
    let point = glam::DVec3::new(19.0, 22.0, 2.5);
    let pos = harness.state().view().on_screen(view_rect(&harness), point);
    click(&mut harness, pos, eframe::egui::Modifiers::NONE);
    settle(&mut harness);
    harness.get_by_label("OK").click();
    settle(&mut harness);
    let row = harness.state().model().rows().pop().expect("the pattern");
    let made = self::definition(&mut harness, &row.part, &row.id);
    assert_eq!(made["skip"], json!([1]));
    assert_eq!(made["bodies"].as_array().map(Vec::len), Some(1), "{made}");
    let _ = std::fs::remove_dir_all(&folder);
}

/// Issue 268: a hole selected in the tree is the feature a new pattern repeats.
#[test]
fn a_selected_hole_is_taken_as_the_feature_to_repeat() {
    if !KernelChoice::Occt.available() {
        return;
    }
    let (folder, plate) = pattern_project("pattern-hole");
    let mut session = Session::open(&folder).expect("opens");
    let mut run = |command: &str, params: Value| {
        session
            .run(Actor::Cli, command, params)
            .unwrap_or_else(|e| panic!("{command}: {e}"))
    };
    let points = run(
        "feature.create",
        json!({"part": plate, "type": "builtin/sketch", "definition":
            {"plane": {"datum": "XY"}, "entities": [{"id": "e_h1", "point": {"at": [30, 5]}}]}}),
    )["id"]
        .clone();
    let hole = run(
        "feature.create",
        json!({"part": plate, "type": "builtin/hole",
               "definition": {"points": {"sketch": points}, "flip": "yes"}}),
    )["id"]
        .as_str()
        .expect("an id")
        .to_owned();
    session.save().expect("saves");
    session.close().expect("closes");
    let mut harness = harness_with(Some(folder.clone()), false, KernelChoice::Occt);
    settle(&mut harness);
    let model = harness.state_mut().model_mut();
    model.selected = Some(hole.clone());
    model.start_create("builtin/pattern", &serde_json::Map::new());
    settle(&mut harness);
    harness.get_by_label("OK").click();
    settle(&mut harness);
    let row = harness
        .state()
        .model()
        .rows()
        .pop()
        .expect("the new pattern");
    assert_eq!(
        definition(&mut harness, &row.part, &row.id)["seed"],
        json!(hole)
    );
    let _ = std::fs::remove_dir_all(&folder);
}

/// Report 10: Mirror takes whole bodies: the panel builds it and keeps what was chosen.
#[test]
fn a_mirror_of_bodies_is_made_from_the_panel() {
    if !KernelChoice::Occt.available() {
        return;
    }
    let (folder, _) = pattern_project("mirror-bodies");
    let mut harness = harness_with(Some(folder.clone()), false, KernelChoice::Occt);
    settle(&mut harness);
    let display = harness.state().model().display.as_ref().expect("built");
    let face = display.bodies[0].faces[0].reference.clone();
    let definition = json!({"repeat": "bodies", "bodies": [face], "plane": [{"datum": "YZ"}]});
    let model = harness.state_mut().model_mut();
    model.start_create("builtin/mirror", definition.as_object().expect("an object"));
    settle(&mut harness);
    harness.get_by_label("Merge solids");
    harness.get_by_label("OK").click();
    settle(&mut harness);
    let row = harness.state().model().rows().pop().expect("the mirror");
    assert_eq!(row.feature_type, "builtin/mirror");
    let made = self::definition(&mut harness, &row.part, &row.id);
    assert_eq!(made["repeat"], "bodies", "{made}");
    let _ = std::fs::remove_dir_all(&folder);
}
