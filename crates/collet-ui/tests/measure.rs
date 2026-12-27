//! Measuring in the status bar (R8-10) and the Measure tool (R10-3).

mod common;

use collet_app_core::Entity;
use collet_app_core::measure::{DistanceMode, Shape, Surface};

use collet_ui::App;
use collet_ui::actions::Action;
use collet_ui::view3d::Named;
use collet_viewport::Kind;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;

use crate::common::sketching::settle;
use crate::common::{harness, project};

/// The face of the first body whose plane has `normal` pointing out, as a click selects it.
fn face_facing(harness: &Harness<'_, App>, normal: [f64; 3]) -> Named {
    let body = &harness
        .state()
        .model()
        .display
        .as_ref()
        .expect("built")
        .bodies[0];
    let is_it = |face: &&Entity| {
        matches!(face.shape, Shape::Face {
            surface: Surface::Plane { normal: n, .. },
            ..
        } if (0..3).all(|i| (n[i] - normal[i]).abs() < 1e-9))
    };
    let face = body
        .faces
        .iter()
        .filter(|face| !face.name.is_empty())
        .find(is_it)
        .expect("a face that way");
    Named {
        body: 0,
        part: body.part.clone(),
        kind: Kind::Face,
        name: face.name.clone(),
        reference: face.reference.clone(),
    }
}

#[test]
fn two_opposite_faces_of_the_block_give_its_thickness() {
    let folder = project("measure");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    let top = face_facing(&harness, [0.0, 0.0, 1.0]);
    let bottom = face_facing(&harness, [0.0, 0.0, -1.0]);
    let side = face_facing(&harness, [1.0, 0.0, 0.0]);

    // One face gives its area (the status bar); not a distance.
    harness.state_mut().model_mut().selection.items = vec![top.clone()];
    harness.run();
    assert!(harness.query_by_label_contains("Distance:").is_none());
    harness.get_by_label_contains("Area:");

    harness.state_mut().model_mut().selection.items = vec![bottom.clone(), top.clone()];
    harness.run();
    harness.get_by_label("Distance: 10 mm");

    // The long way: the sides are 40 apart.
    let other = face_facing(&harness, [-1.0, 0.0, 0.0]);
    harness.state_mut().model_mut().selection.items = vec![side.clone(), other];
    harness.run();
    harness.get_by_label("Distance: 40 mm");

    // A top and a side meet at a right angle.
    harness.state_mut().model_mut().selection.items = vec![top, side];
    harness.run();
    harness.get_by_label("Angle: 90\u{b0}");

    harness.state_mut().model_mut().selection.items.clear();
    harness.run();
    assert!(harness.query_by_label_contains("Angle:").is_none());
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn measure_panel_opens_from_evaluate_and_shows_closed_form() {
    let folder = project("measure-panel");
    let mut harness = harness(Some(folder.clone()), false);
    settle(&mut harness);

    // Tools > Evaluate > Measure… (the ribbon also has an Evaluate tab).
    harness.get_by_label("Tools").click();
    settle(&mut harness);
    harness
        .query_all_by_label("Evaluate")
        .next()
        .expect("Tools > Evaluate")
        .click();
    settle(&mut harness);
    harness.get_by_label("Measure…").click();
    settle(&mut harness);
    // The window title and the selection prompt.
    assert!(harness.query_by_label_contains("Select faces").is_some());

    let top = face_facing(&harness, [0.0, 0.0, 1.0]);
    let bottom = face_facing(&harness, [0.0, 0.0, -1.0]);
    harness.state_mut().model_mut().selection.items = vec![bottom, top];
    settle(&mut harness);
    // The panel and the status bar both show the thickness of the sample block.
    assert!(
        harness.query_all_by_label("Distance: 10 mm").count() >= 2,
        "expected the reading in both the Measure panel and the status bar"
    );

    // Centre-to-centre on parallel faces uses the face sample points (not the normal gap).
    harness.state_mut().measure_mut().mode = DistanceMode::Centre;
    settle(&mut harness);
    let reading = harness
        .state()
        .view()
        .reading_with(&harness.state().model().selection, DistanceMode::Centre)
        .expect("centre reading");
    let text = reading.text(collet_core::Unit::Mm);
    assert!(
        text.starts_with("Distance:"),
        "expected a distance, got {text}"
    );
    assert_ne!(
        text, "Distance: 10 mm",
        "centre mode should not be the normal gap"
    );

    // Ribbon Evaluate > Measure also opens it (after closing).
    harness.state_mut().measure_mut().open = false;
    settle(&mut harness);
    harness
        .state_mut()
        .model_mut()
        .pending
        .push(Action::OpenMeasure);
    settle(&mut harness);
    assert!(harness.state().measure().open);
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn the_mass_properties_panel_opens_and_says_what_it_can() {
    let folder = project("mass-panel");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    assert!(harness.query_by_label_contains("Density:").is_none());
    harness.state_mut().mass_mut().open();
    harness.run();
    assert!(harness.state().mass().open);
    // With a kernel that measures inertia the numbers are there; the test kernel says why not.
    let shown = harness.query_by_label_contains("Mass:").is_some()
        || harness
            .query_by_label_contains("cannot measure it")
            .is_some();
    assert!(shown, "the panel shows numbers or the reason for none");
    // With numbers there is the quick print estimate too.
    if harness.query_by_label_contains("Mass:").is_some() {
        assert!(harness.query_by_label_contains("Printed mass:").is_some());
    }
}

#[test]
fn a_requirement_turns_red_when_the_block_gets_too_big() {
    use collet_ui::actions::Action;
    use serde_json::json;
    // A block with nothing the test kernel cannot build: a part that builds with an error
    // fails every requirement.
    let folder = {
        let dir = std::env::temp_dir().join(format!("collet-ui-req-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut session = collet_app_core::Session::create(&dir, "Req").expect("creates");
        let mut run = |command: &str, params: serde_json::Value| {
            session
                .run(collet_app_core::Actor::Cli, command, params)
                .unwrap_or_else(|e| panic!("{command}: {e}"))
        };
        let part = run("part.create", json!({"name": "Block"}))["id"].clone();
        let corners = [[0, 0], [40, 0], [40, 20], [0, 20]];
        let lines: Vec<_> = (0..4)
            .map(|i| {
                json!({"id": format!("e_b{}", i + 1),
                            "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
            })
            .collect();
        let sketch = run(
            "feature.create",
            json!({"part": part, "type": "builtin/sketch",
                   "definition": {"plane": {"datum": "XY"}, "entities": lines}}),
        )["id"]
            .clone();
        run(
            "feature.create",
            json!({"part": part, "type": "builtin/extrude",
                   "definition": {"profile": {"sketch": sketch}, "depth": "10 mm"}}),
        );
        session.save().expect("saves");
        session.close().expect("closes");
        dir
    };
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    let report = harness
        .state()
        .model()
        .display
        .as_ref()
        .expect("built")
        .report
        .clone();
    let part = report["parts"][0]["id"].clone();
    let block = report["parts"][0]["features"][1]["id"].clone();
    harness.state_mut().requirements_mut().open();
    harness.state_mut().model_mut().pending.push(Action::run(
        "requirement.add",
        json!({"part": part, "name": "Small", "kind": "volume_below", "limit": 9000.0}),
    ));
    harness.run();
    harness.run();
    harness.get_by_label_contains("Met: Small");
    // Twice as thick: 16 000 mm3 and a little less for the corner.
    harness.state_mut().model_mut().pending.push(Action::run(
        "feature.edit",
        json!({"part": part, "id": block,
               "definition": {"profile": {"sketch": report["parts"][0]["features"][0]["id"]},
                              "depth": "20 mm"}}),
    ));
    harness.run();
    harness.run();
    harness.get_by_label_contains("Not met: Small");
}
