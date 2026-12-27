//! The 3D sketch in the window: drawing lines in space, snapping, dragging, deleting, undo,
//! and choosing one as the path of a structural member.
#![allow(clippy::unwrap_used)]

mod common;

use collet_ui::App;
use common::sketching::{empty, settle};
use common::{can_draw, click, history, notice};
use eframe::egui;
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use glam::DVec3;
use serde_json::Value;

/// Where model point `p` is on screen.
fn on(h: &Harness<'_, App>, p: [f64; 3]) -> egui::Pos2 {
    h.state()
        .view()
        .on_screen(common::view_rect(h), DVec3::from_array(p))
}

fn click_on(h: &mut Harness<'_, App>, p: [f64; 3]) {
    let pos = on(h, p);
    h.hover_at(pos);
    settle(h);
    click(h, pos, egui::Modifiers::NONE);
    settle(h);
}

fn press(h: &mut Harness<'_, App>, label: &str) {
    h.get_by_role_and_label(Role::Button, label).click();
    settle(h);
}

/// The stored definition of the open 3D sketch.
fn definition(h: &mut Harness<'_, App>) -> Value {
    let editor = h
        .state()
        .model()
        .sketch
        .space
        .as_ref()
        .expect("in a sketch");
    let (part, id) = (editor.part.clone(), editor.sketch.clone());
    common::sketching::definition(h, &part, &id)
}

/// A new 3D sketch in an empty part, seen as a new window sees it, with the Line tool.
fn start(name: &str) -> Harness<'static, App> {
    let folder = empty(name, &[]);
    let mut h = common::harness(Some(folder), true);
    settle(&mut h);
    h.get_by_role_and_label(Role::Tab, "Sketch").click();
    settle(&mut h);
    press(&mut h, "3D Sketch");
    assert!(h.state().model().sketch.space.is_some(), "in a 3D sketch");
    h
}

fn line(definition: &Value, i: usize) -> (Vec<f64>, Vec<f64>) {
    let line = &definition["entities"][i]["line"];
    let read = |v: &Value| {
        v.as_array()
            .unwrap_or_else(|| panic!("{definition}"))
            .iter()
            .map(|v| v.as_f64().unwrap())
            .collect()
    };
    (read(&line["from"]), read(&line["to"]))
}

fn near(got: &[f64], want: [f64; 3]) {
    assert!(
        got.iter().zip(want).all(|(a, b)| (a - b).abs() < 0.5),
        "{got:?} is not {want:?}"
    );
}

fn relations(definition: &Value) -> Vec<String> {
    definition["constraints"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| c.as_object())
        .filter_map(|c| c.keys().find(|k| *k != "id").cloned())
        .collect()
}

#[test]
fn lines_follow_the_axes_join_up_and_exit_as_one_step() {
    if !can_draw() {
        return;
    }
    let mut h = start("s3d-draw");
    let before = history(&h).0;
    click_on(&mut h, [0.0, 0.0, 0.0]);
    click_on(&mut h, [30.0, 0.0, 0.0]);
    click_on(&mut h, [30.0, 0.0, 20.0]);
    let drawn = definition(&mut h);
    let (from, to) = line(&drawn, 0);
    near(&from, [0.0; 3]);
    near(&to, [30.0, 0.0, 0.0]);
    let (from, to) = line(&drawn, 1);
    near(&from, [30.0, 0.0, 0.0]);
    near(&to, [30.0, 0.0, 20.0]);
    assert_eq!(
        relations(&drawn),
        ["coincident", "along_x", "coincident", "along_z"]
    );
    assert_eq!(history(&h).0, before + 2, "one step a line");

    // Ctrl+Z takes back the last line; Escape ends the line, then the tool.
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    settle(&mut h);
    assert_eq!(definition(&mut h)["entities"].as_array().unwrap().len(), 1);
    h.key_press(egui::Key::Escape);
    h.key_press(egui::Key::Escape);
    settle(&mut h);
    assert!(
        h.state()
            .model()
            .sketch
            .space
            .as_ref()
            .unwrap()
            .tool
            .is_none()
    );

    press(&mut h, "Exit");
    assert!(h.state().model().sketch.space.is_none());
    assert_eq!(
        history(&h).0,
        before,
        "the sketch and its lines are one step"
    );
}

#[test]
fn a_dragged_end_takes_the_joined_line_and_delete_removes() {
    if !can_draw() {
        return;
    }
    let mut h = start("s3d-drag");
    click_on(&mut h, [0.0, 0.0, 0.0]);
    click_on(&mut h, [30.0, 0.0, 0.0]);
    click_on(&mut h, [30.0, 0.0, 20.0]);
    h.key_press(egui::Key::Escape);
    h.key_press(egui::Key::Escape);
    settle(&mut h);
    let before = history(&h).0;

    // The corner, pulled along the first line: that line stretches, the post goes with it.
    let (from, to) = (on(&h, [30.0, 0.0, 0.0]), on(&h, [40.0, 0.0, 0.0]));
    h.hover_at(from);
    settle(&mut h);
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    h.event(button(from, true));
    h.run();
    for i in 1..=8 {
        h.event(egui::Event::PointerMoved(from.lerp(to, i as f32 / 8.0)));
        h.run();
    }
    h.event(button(to, false));
    settle(&mut h);
    assert_eq!(history(&h).0, before + 1, "a drag is one step");
    let drawn = definition(&mut h);
    let (_, end) = line(&drawn, 0);
    near(&end, [40.0, 0.0, 0.0]);
    let (start_of_post, top) = line(&drawn, 1);
    near(&start_of_post, [40.0, 0.0, 0.0]);
    near(&top, [40.0, 0.0, 20.0]);

    click_on(&mut h, [40.0, 0.0, 10.0]);
    h.key_press(egui::Key::Delete);
    settle(&mut h);
    let left = definition(&mut h);
    assert_eq!(left["entities"].as_array().unwrap().len(), 1, "{left}");
    assert_eq!(relations(&left), ["coincident", "along_x"]);
}

#[test]
fn a_structural_member_can_take_a_3d_sketch_as_its_path() {
    if !can_draw() {
        return;
    }
    let mut h = start("s3d-member");
    click_on(&mut h, [0.0, 0.0, 0.0]);
    click_on(&mut h, [30.0, 0.0, 0.0]);
    press(&mut h, "Exit");
    let sketch = h.state().model().rows()[0].id.clone();
    h.get_by_role_and_label(Role::Tab, "Weldments").click();
    settle(&mut h);
    press(&mut h, "Structural Member");
    press(&mut h, "OK");
    let rows = h.state().model().rows();
    let member = rows
        .iter()
        .find(|r| r.feature_type == "builtin/structural_member");
    let member = member.unwrap_or_else(|| panic!("no member: {:?}", common::notice(&h)));
    let (part, id) = (member.part.clone(), member.id.clone());
    let stored = common::sketching::definition(&mut h, &part, &id);
    assert_eq!(stored["path"]["sketch"], sketch.as_str(), "{stored}");
}

#[test]
fn relations_and_dimensions_are_added_and_typed_in_the_pane() {
    if !can_draw() {
        return;
    }
    let mut h = start("s3d-dim");
    // A line not along any axis: nothing snaps it.
    click_on(&mut h, [0.0, 0.0, 0.0]);
    click_on(&mut h, [30.0, 14.0, 0.0]);
    h.key_press(egui::Key::Escape);
    h.key_press(egui::Key::Escape);
    settle(&mut h);
    click_on(&mut h, [15.0, 7.0, 0.0]);
    let before = history(&h).0;
    press(&mut h, "Along X");
    assert_eq!(history(&h).0, before + 1);
    let held = definition(&mut h);
    assert!(relations(&held).contains(&"along_x".to_owned()), "{held}");

    press(&mut h, "Length");
    let held = definition(&mut h);
    let value = held["dimensions"][0]["value"].as_str().unwrap().to_owned();
    assert!(value.ends_with(" mm"), "{value}");

    let field = h.get_by_role_and_label(Role::TextInput, "D1 Distance");
    field.click();
    settle(&mut h);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.run();
    h.get_by_role_and_label(Role::TextInput, "D1 Distance")
        .type_text("25 mm");
    h.run();
    h.key_press(egui::Key::Enter);
    settle(&mut h);
    assert_eq!(definition(&mut h)["dimensions"][0]["value"], "25 mm");
    let report = &h.state().model().display.as_ref().unwrap().report;
    let end = &report["parts"][0]["features"][0]["sketch"]["entities"][0]["line"]["to"];
    let end: Vec<f64> = end
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap())
        .collect();
    near(&end, [25.0, 0.0, 0.0]);
}

#[test]
fn tab_turns_the_drawing_plane_and_leaves_the_focus() {
    if !can_draw() {
        return;
    }
    let mut h = start("s3d-tab");
    click_on(&mut h, [0.0, 0.0, 0.0]);
    for _ in 0..2 {
        h.key_press(egui::Key::Tab);
        settle(&mut h);
        assert!(h.ctx.memory(|m| m.focused()).is_none());
    }
    // From XY, twice: ZX. A click off the axes now lands at Y = 0.
    click_on(&mut h, [20.0, 0.0, 14.0]);
    let held = definition(&mut h);
    let end = &held["entities"][0]["line"]["to"];
    assert_eq!(end[1].as_f64(), Some(0.0), "{held}");
    assert!(end[2].as_f64().unwrap() > 5.0, "{held}");
}

#[test]
fn a_bad_value_is_refused_and_a_conflicting_relation_says_so() {
    if !can_draw() {
        return;
    }
    let mut h = start("s3d-bad");
    click_on(&mut h, [0.0, 0.0, 0.0]);
    click_on(&mut h, [30.0, 0.0, 0.0]);
    h.key_press(egui::Key::Escape);
    h.key_press(egui::Key::Escape);
    settle(&mut h);
    click_on(&mut h, [15.0, 0.0, 0.0]);
    press(&mut h, "Length");
    let good = definition(&mut h)["dimensions"][0]["value"].clone();
    for bad in ["abc", "0", "-5"] {
        h.get_by_role_and_label(Role::TextInput, "D1 Distance")
            .click();
        settle(&mut h);
        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
        h.run();
        h.get_by_role_and_label(Role::TextInput, "D1 Distance")
            .type_text(bad);
        h.run();
        h.key_press(egui::Key::Enter);
        settle(&mut h);
        assert_eq!(definition(&mut h)["dimensions"][0]["value"], good);
        let said = notice(&h);
        assert!(said.contains("was not accepted"), "{said}");
        assert!(!said.contains("removed"), "{said}");
    }
    // The line runs along X already (it was drawn so); along Z as well would leave nothing.
    press(&mut h, "Along Z");
    let said = notice(&h);
    assert!(said.contains("Over defined"), "{said}");
    assert!(!said.contains("removed"), "{said}");
}
