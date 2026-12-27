//! The Revolve tools: on the ribbon in both layouts, and a property panel that takes the
//! sketch and its only centerline as SolidWorks does and writes the axis by entity id.

mod common;

use collet_app_core::{Actor, KernelChoice, Session};
use collet_ui::App;
use collet_ui::icons;
use collet_ui::ribbon;
use collet_ui::settings::Layout;
use common::{harness, harness_with, history, names, project};
use eframe::egui;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use serde_json::json;

/// The sample project with a second sketch: a 6 × 8 rectangle 30 from a centerline.
fn with_turn_profile(name: &str) -> std::path::PathBuf {
    let folder = project(name);
    let mut session = Session::open(&folder).expect("opens");
    let tree = session
        .run(Actor::Cli, "model.tree", json!({}))
        .expect("a tree");
    let part = tree["parts"][0]["id"].clone();
    let corners = [[30, 0], [36, 0], [36, 8], [30, 8]];
    let mut entities: Vec<_> = (0..4)
        .map(|i| {
            json!({"id": format!("e_r{}", i + 1),
                   "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
        })
        .collect();
    entities.push(
        json!({"id": "e_c1", "line": {"from": [0, 0], "to": [0, 10]},
                         "construction": true}),
    );
    session
        .run(
            Actor::Cli,
            "feature.create",
            json!({"part": part, "type": "builtin/sketch", "name": "Turn profile",
                   "definition": {"plane": {"datum": "XZ"}, "entities": entities}}),
        )
        .expect("a sketch");
    session.save().expect("saves");
    session.close().expect("closes");
    folder
}

#[test]
fn revolve_is_on_the_ribbon_in_both_layouts() {
    let folder = project("revolve-tools");
    let session = Session::open(&folder).expect("opens");
    let kinds = session.kinds();
    let labels = |layout| -> Vec<(String, String)> {
        ribbon::tools(layout, &kinds)
            .into_iter()
            .map(|tool| (tool.label, tool.icon))
            .collect()
    };
    let solidworks = labels(Layout::SolidWorks);
    let boss = (
        "Revolved Boss/Base".to_owned(),
        "builtin/revolve:join".to_owned(),
    );
    let cut = ("Revolved Cut".to_owned(), "builtin/revolve:cut".to_owned());
    assert!(solidworks.contains(&boss), "{solidworks:?}");
    assert!(solidworks.contains(&cut), "{solidworks:?}");
    // Next to the extrudes, as on SolidWorks' Features tab.
    let at = |label: &str| {
        solidworks
            .iter()
            .position(|(l, _)| l == label)
            .expect("on the ribbon")
    };
    assert_eq!(at("Revolved Boss/Base"), at("Extruded Cut") + 1);
    let onshape = labels(Layout::Onshape);
    assert!(onshape.contains(&("Revolve".to_owned(), "builtin/revolve".to_owned())));
    assert!(!onshape.iter().any(|(l, _)| l.starts_with("Revolved")));
    // Boss and cut look different, in the tree as on the ribbon.
    assert_eq!(icons::name("builtin/revolve:join"), "revolve");
    assert_eq!(icons::name("builtin/revolve"), "revolve");
    assert_eq!(icons::name("builtin/revolve:cut"), "revolve-cut");
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn the_panel_takes_the_selected_sketch_and_its_centerline() {
    let folder = with_turn_profile("revolve-panel");
    let kernel = if KernelChoice::Occt.available() {
        KernelChoice::Occt
    } else {
        KernelChoice::Mock
    };
    let mut harness = harness_with(Some(folder.clone()), false, kernel);
    harness.run();
    let press = |harness: &mut Harness<'_, App>, label: &str| {
        harness.get_by_label(label).click();
        harness.run();
        harness.run();
    };
    let before = history(&harness);
    harness
        .get_by_role_and_label(egui::accesskit::Role::Button, "Turn profile")
        .click();
    harness.run();
    press(&mut harness, "Revolved Boss/Base");
    harness.get_by_label("New Revolve");
    // The selected sketch, its only centerline, a full turn.
    let combo = |harness: &Harness<'_, App>, label: &str| {
        harness
            .get_by_role_and_label(egui::accesskit::Role::ComboBox, label)
            .value()
            .unwrap_or_default()
    };
    assert_eq!(combo(&harness, "Sketch"), "Turn profile");
    assert_eq!(combo(&harness, "Axis"), "Centerline (0, 0) to (0, 10)");
    let angle = harness.get_by_role_and_label(egui::accesskit::Role::TextInput, "Angle");
    assert_eq!(angle.value().as_deref(), Some("360 deg"));
    assert_eq!(history(&harness), before, "a preview is not a step");
    // The test kernel cannot revolve, and OK does not add a feature that fails.
    if !KernelChoice::Occt.available() {
        press(&mut harness, "OK");
        harness.get_by_label("New Revolve");
        assert_eq!(history(&harness), before);
        let _ = std::fs::remove_dir_all(&folder);
        return;
    }
    press(&mut harness, "OK");
    assert_eq!(history(&harness).0, before.0 + 1);
    assert_eq!(names(&harness).len(), 5);

    let session = harness
        .state_mut()
        .model_mut()
        .session
        .as_mut()
        .expect("open");
    let tree = session
        .run(Actor::Cli, "model.tree", json!({}))
        .expect("a tree");
    let part = tree["parts"][0]["id"].clone();
    let features = tree["parts"][0]["features"]
        .as_array()
        .expect("features")
        .clone();
    let revolve = features
        .iter()
        .find(|f| f["type"] == "builtin/revolve")
        .expect("a revolve");
    let got = session
        .run(
            Actor::Cli,
            "feature.get",
            json!({"part": part, "id": revolve["id"]}),
        )
        .expect("the feature");
    let definition = &got["definition"];
    assert_eq!(definition["axis"], json!({"line": "e_c1"}));
    assert_eq!(definition["angle"], json!("360 deg"));
    assert_eq!(definition["operation"], json!("join"));
    assert!(definition["profile"]["sketch"].is_string());
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn without_a_centerline_the_axis_is_asked_for() {
    let folder = project("revolve-ask");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    harness.get_by_label("Revolved Cut").click();
    harness.run();
    harness.run();
    harness.get_by_label("New Revolve");
    // The block's sketch has four lines and no centerline: nothing is guessed.
    let axis = harness.get_by_role_and_label(egui::accesskit::Role::ComboBox, "Axis");
    assert_eq!(axis.value().as_deref(), Some("Choose a line"));
    harness.get_by_label("Axis: choose a line of the sketch.");
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(harness.state().model().editing.is_none());
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

// ---- The axis picked in the view (round 5, R5-4) ----

/// The sample project with a 6 × 8 rectangle off an axis, and two centerlines: the axis
/// 13 to the left of the block, and a second one that must not be taken by mistake.
fn with_two_centerlines(name: &str) -> std::path::PathBuf {
    let folder = project(name);
    let mut session = Session::open(&folder).expect("opens");
    let tree = session
        .run(Actor::Cli, "model.tree", json!({}))
        .expect("a tree");
    let part = tree["parts"][0]["id"].clone();
    let corners = [[-7, 0], [-1, 0], [-1, 8], [-7, 8]];
    let mut entities: Vec<_> = (0..4)
        .map(|i| {
            json!({"id": format!("e_r{}", i + 1),
                   "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
        })
        .collect();
    entities.push(
        json!({"id": "e_axis", "line": {"from": [-13, 0], "to": [-13, 10]},
                         "construction": true}),
    );
    entities.push(
        json!({"id": "e_other", "line": {"from": [-4, 10], "to": [-4, 14]},
                         "construction": true}),
    );
    session
        .run(
            Actor::Cli,
            "feature.create",
            json!({"part": part, "type": "builtin/sketch", "name": "Ring profile",
                   "definition": {"plane": {"datum": "XZ"}, "entities": entities}}),
        )
        .expect("a sketch");
    session.save().expect("saves");
    session.close().expect("closes");
    folder
}

/// Where sketch point `(x, y)` of a sketch on the XZ plane is in the view.
fn on_xz(harness: &Harness<'_, App>, x: f64, y: f64) -> egui::Pos2 {
    let plane = collet_ui::sketch::geometry::Datum::of_key("XZ")
        .expect("a datum")
        .plane();
    let point = plane.at(glam::DVec2::new(x, y));
    harness
        .state()
        .view()
        .on_screen(common::view_rect(harness), point)
}

/// Opens a Revolved Boss/Base on the "Ring profile" sketch.
fn open_revolve(harness: &mut Harness<'_, App>) {
    harness.run();
    harness
        .get_by_role_and_label(egui::accesskit::Role::Button, "Ring profile")
        .click();
    harness.run();
    harness.get_by_label("Revolved Boss/Base").click();
    harness.run();
    harness.run();
    harness.get_by_label("New Revolve");
    // The sketch is beside the block: roll the wheel away from you to take it all in.
    let rect = common::view_rect(harness);
    harness.event(egui::Event::PointerMoved(rect.center()));
    harness.run();
    for _ in 0..3 {
        harness.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: egui::vec2(0.0, 1.0),
            phase: egui::TouchPhase::Move,
            modifiers: egui::Modifiers::NONE,
            source: egui::MouseWheelSource::Unknown,
        });
        harness.run();
    }
}

/// Hovers, then clicks, the axis line as a hand would.
fn click_axis(harness: &mut Harness<'_, App>) {
    let pos = on_xz(harness, -13.0, 5.0);
    assert!(common::view_rect(harness).contains(pos), "{pos:?}");
    harness.hover_at(pos);
    harness.run();
    common::click(harness, pos, egui::Modifiers::NONE);
    harness.run();
    harness.run();
}

fn axis_words(harness: &Harness<'_, App>) -> String {
    harness
        .get_by_role_and_label(egui::accesskit::Role::ComboBox, "Axis")
        .value()
        .unwrap_or_default()
}

#[test]
fn a_click_on_a_line_in_the_view_sets_the_axis() {
    let folder = with_two_centerlines("revolve-axis-click");
    let mut harness = harness(Some(folder.clone()), false);
    open_revolve(&mut harness);
    // Two centerlines: nothing is guessed.
    assert_eq!(axis_words(&harness), "Choose a line");
    let before = history(&harness);
    click_axis(&mut harness);
    assert_eq!(
        axis_words(&harness),
        "Centerline (-13, 0) to (-13, 10)",
        "the list shows the line that was clicked"
    );
    assert_eq!(history(&harness), before, "a pick is not a step");
    // The list stays a second way: choosing the other line there changes the same input.
    harness
        .get_by_role_and_label(egui::accesskit::Role::ComboBox, "Axis")
        .click();
    harness.run();
    harness
        .get_by_label("Centerline (-4, 10) to (-4, 14)")
        .click();
    harness.run();
    harness.run();
    assert_eq!(axis_words(&harness), "Centerline (-4, 10) to (-4, 14)");
    // A click on empty space changes nothing.
    harness.hover_at(on_xz(&harness, -40.0, 40.0));
    harness.run();
    let empty = on_xz(&harness, -40.0, 40.0);
    common::click(&mut harness, empty, egui::Modifiers::NONE);
    assert_eq!(axis_words(&harness), "Centerline (-4, 10) to (-4, 14)");
    click_axis(&mut harness);
    harness.get_by_label("OK").click();
    harness.run();
    harness.run();
    let model = harness.state_mut().model_mut();
    let rows = model.rows();
    let made = rows.last().expect("a feature");
    assert_eq!(made.feature_type, "builtin/revolve");
    let session = model.session.as_mut().expect("open");
    let got = session
        .run(
            Actor::Cli,
            "feature.get",
            json!({"part": made.part, "id": made.id}),
        )
        .expect("the feature");
    assert_eq!(got["definition"]["axis"], json!({"line": "e_axis"}));
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

/// The volume of every body of the build on screen.
fn all_volumes(harness: &Harness<'_, App>) -> f64 {
    let display = harness.state().model().display.as_ref().expect("built");
    display.report["parts"][0]["bodies"]
        .as_array()
        .expect("bodies")
        .iter()
        .filter_map(|b| b["volume"].as_f64())
        .sum()
}

fn occt_harness(
    folder: std::path::PathBuf,
    gpu: bool,
    size: egui::Vec2,
) -> Option<Harness<'static, App>> {
    if !collet_app_core::KernelChoice::Occt.available() {
        eprintln!("skipped: this build has no OpenCASCADE");
        return None;
    }
    let options = collet_ui::Options {
        project: Some(folder),
        kernel: Some(collet_app_core::KernelChoice::Occt),
        settings: None,
    };
    let builder = Harness::builder().with_size(size);
    let builder = if gpu { builder.wgpu() } else { builder };
    let mut harness = builder.build_eframe(|cc| App::new(cc, &options));
    harness.state_mut().model_mut().preview_timing = collet_ui::property::PreviewTiming {
        debounce: std::time::Duration::ZERO,
        wait: true,
    };
    Some(harness)
}

#[test]
fn the_revolved_ring_has_the_closed_form_volume() {
    let folder = with_two_centerlines("revolve-axis-volume");
    let Some(mut harness) = occt_harness(folder.clone(), false, egui::vec2(1100.0, 700.0)) else {
        return;
    };
    harness.run();
    let block = all_volumes(&harness);
    open_revolve(&mut harness);
    click_axis(&mut harness);
    // The preview follows the pick: a ring of radii 6 and 12, 8 high.
    let ring = std::f64::consts::PI * (12.0f64.powi(2) - 6.0f64.powi(2)) * 8.0;
    let with = all_volumes(&harness);
    assert!(
        (with - block - ring).abs() < 1e-3 * ring,
        "{with} - {block} should be {ring}"
    );
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

/// Pictures of the axis picked in the view, in both themes, into the folder
/// `COLLET_PICTURES` names (for the pull request; skipped without it, without a graphics
/// adapter or without OpenCASCADE).
#[test]
fn pictures_of_an_axis_pick() {
    let Some(out) = std::env::var_os("COLLET_PICTURES").map(std::path::PathBuf::from) else {
        return;
    };
    if !common::can_draw() || !collet_app_core::KernelChoice::Occt.available() {
        return;
    }
    for theme in ["light", "dark"] {
        let folder = with_two_centerlines(&format!("revolve-axis-{theme}"));
        std::fs::write(
            folder.join(".collet").join("ui.json"),
            json!({"theme": theme}).to_string(),
        )
        .expect("writes");
        let options = collet_ui::Options {
            project: Some(folder.clone()),
            kernel: Some(collet_app_core::KernelChoice::Occt),
            settings: Some(folder.join(".collet").join("ui.json")),
        };
        let mut harness = Harness::builder()
            .with_size(egui::vec2(1280.0, 800.0))
            .wgpu()
            .build_eframe(|cc| App::new(cc, &options));
        harness.state_mut().model_mut().preview_timing = collet_ui::property::PreviewTiming {
            debounce: std::time::Duration::ZERO,
            wait: true,
        };
        open_revolve(&mut harness);
        harness.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: egui::vec2(0.0, 1.0),
            phase: egui::TouchPhase::Move,
            modifiers: egui::Modifiers::NONE,
            source: egui::MouseWheelSource::Unknown,
        });
        harness.run();
        // Hover the other line first (it is lit), then take the axis.
        click_axis(&mut harness);
        harness.hover_at(on_xz(&harness, -4.0, 12.0));
        harness.run();
        let picture = harness.render().expect("draws");
        std::fs::create_dir_all(&out).expect("makes");
        picture
            .save(out.join(format!("axis-pick-{theme}.png")))
            .expect("saves");
        drop(harness);
        // Temporary folder; Windows may still hold a file of the closed window open.
        let _ = std::fs::remove_dir_all(&folder);
    }
}

/// The line choices show where a dimension put a line, not where it was drawn (#626).
#[test]
fn the_axis_box_shows_the_solved_line() {
    let folder = with_turn_profile("revolve-solved");
    let mut session = Session::open(&folder).expect("opens");
    let tree = session
        .run(Actor::Cli, "model.tree", json!({}))
        .expect("a tree");
    let part = tree["parts"][0]["id"].clone();
    session
        .run(
            Actor::Cli,
            "feature.create",
            json!({"part": part, "type": "builtin/sketch", "name": "Sized",
                   "definition": {"plane": {"datum": "XZ"},
                       "entities": [{"id": "e_a1", "construction": true,
                           "line": {"from": [0, 0], "to": [0, 15.1324]}}],
                       "constraints": [
                           {"id": "c_f1", "fix": ["e_a1.start"], "at": [0, 0]},
                           {"id": "c_v1", "vertical": ["e_a1"]}],
                       "dimensions": [
                           {"id": "c_d1", "distance": {"of": ["e_a1"]}, "value": "15"}]}}),
        )
        .expect("a sketch");
    session.save().expect("saves");
    session.close().expect("closes");

    let mut harness = harness_with(Some(folder), false, KernelChoice::Mock);
    harness.run();
    harness
        .get_by_role_and_label(egui::accesskit::Role::Button, "Sized")
        .click();
    harness.run();
    harness.get_by_label("Revolved Boss/Base").click();
    harness.run();
    harness.run();
    let axis = harness
        .get_by_role_and_label(egui::accesskit::Role::ComboBox, "Axis")
        .value();
    assert_eq!(axis.as_deref(), Some("Centerline (0, 0) to (0, 15)"));
}
