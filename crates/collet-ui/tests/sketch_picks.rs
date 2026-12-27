//! R8-5: centres and the origin are drawn and picked, the dimension lock shows itself, and
//! the sketch's state is in words in the status bar and in the tree.

mod common;

use std::path::PathBuf;

use collet_ui::App;
use common::sketching::{
    at, click_at, definition, empty, open_sketch, press, rectangle, settle, sketch_on, type_value,
};
use eframe::egui;
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use serde_json::json;

fn right_click_at(harness: &mut Harness<'_, App>, x: f64, y: f64) {
    let pos = at(harness, x, y);
    harness.hover_at(pos);
    settle(harness);
    for pressed in [true, false] {
        harness.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run();
    }
    settle(harness);
}

fn locked(harness: &Harness<'_, App>) -> bool {
    harness
        .state()
        .model()
        .sketch
        .editor
        .as_ref()
        .and_then(|e| e.dimensioning.as_ref())
        .is_some_and(|d| d.lock.is_some())
}

#[test]
fn the_origin_and_a_circle_centre_can_be_picked_and_dimensioned() {
    let folder = empty("r85-centre", &[]);
    let mut harness = common::harness(Some(folder.clone()), false);
    settle(&mut harness);
    sketch_on(&mut harness, "Front Plane");
    press(&mut harness, Role::Button, "Circle");
    click_at(&mut harness, 30.0, 20.0);
    click_at(&mut harness, 35.0, 20.0);
    harness.key_press(egui::Key::Escape);
    harness.key_press(egui::Key::Escape);
    settle(&mut harness);
    press(&mut harness, Role::Button, "Smart Dimension");
    click_at(&mut harness, 0.0, 0.0);
    click_at(&mut harness, 30.0, 20.0);
    click_at(&mut harness, 15.0, -8.0);
    type_value(&mut harness, "36");
    let (part, sketch) = open_sketch(&harness);
    let stored = definition(&mut harness, &part, &sketch);
    let circle = stored["entities"][0]["id"].as_str().expect("id").to_owned();
    let distance = &stored["dimensions"][0]["distance"];
    assert_eq!(
        distance["of"],
        json!(["origin", format!("{circle}.center")])
    );
    std::fs::remove_dir_all(&folder).ok();
}

#[test]
fn the_state_is_in_words_and_an_under_defined_sketch_is_marked_in_the_tree() {
    let folder = empty("r85-state", &[]);
    let mut harness = common::harness(Some(folder.clone()), false);
    settle(&mut harness);
    sketch_on(&mut harness, "Front Plane");
    rectangle(&mut harness, (0.0, 0.0), (20.0, 10.0));
    harness.get_by_label("Under Defined");
    press(&mut harness, Role::Button, "Exit Sketch");
    settle(&mut harness);
    harness.get_by_label("(-)");
    std::fs::remove_dir_all(&folder).ok();
}

#[test]
fn a_right_click_locks_the_type_and_shows_a_padlock_at_the_pointer() {
    let folder = empty("r85-lock", &[]);
    let mut harness = common::harness(Some(folder.clone()), false);
    settle(&mut harness);
    sketch_on(&mut harness, "Front Plane");
    press(&mut harness, Role::Button, "Line");
    click_at(&mut harness, 0.0, 0.0);
    click_at(&mut harness, 20.0, 10.0);
    harness.key_press(egui::Key::Escape);
    harness.key_press(egui::Key::Escape);
    settle(&mut harness);
    press(&mut harness, Role::Button, "Smart Dimension");
    click_at(&mut harness, 10.0, 5.0);
    assert!(!locked(&harness));
    right_click_at(&mut harness, 10.0, -6.0);
    assert!(locked(&harness));
    assert!(common::notice(&harness).contains("locked: horizontal"));
    // A second right-click unlocks.
    right_click_at(&mut harness, 10.0, -6.0);
    assert!(!locked(&harness));
    std::fs::remove_dir_all(&folder).ok();
}

#[test]
fn pictures_of_picks_and_the_lock() {
    let Some(out) = std::env::var_os("COLLET_PICTURES").map(PathBuf::from) else {
        return;
    };
    if !common::can_draw() {
        return;
    }
    for theme in ["Light", "Dark"] {
        let folder = empty(&format!("r85-pictures-{theme}"), &[]);
        let mut harness = common::harness(Some(folder.clone()), true);
        harness.set_size(egui::vec2(1280.0, 800.0));
        settle(&mut harness);
        harness.get_by_label("Tools").click();
        settle(&mut harness);
        harness.get_by_label("Options…").click();
        settle(&mut harness);
        harness.get_by_label(theme).click();
        settle(&mut harness);
        harness.key_press(egui::Key::Escape);
        settle(&mut harness);
        sketch_on(&mut harness, "Front Plane");
        press(&mut harness, Role::Button, "Circle");
        click_at(&mut harness, 30.0, 20.0);
        click_at(&mut harness, 35.0, 20.0);
        harness.key_press(egui::Key::Escape);
        press(&mut harness, Role::Button, "Line");
        click_at(&mut harness, 0.0, 0.0);
        click_at(&mut harness, 20.0, 10.0);
        harness.key_press(egui::Key::Escape);
        harness.key_press(egui::Key::Escape);
        settle(&mut harness);
        press(&mut harness, Role::Button, "Smart Dimension");
        click_at(&mut harness, 10.0, 5.0);
        right_click_at(&mut harness, 10.0, -6.0);
        let before = harness.render().expect("renders");
        before
            .save(out.join(format!("r8-5-lock-{}.png", theme.to_lowercase())))
            .expect("saves");
        // Unlocked, the same view has no padlock: the pictures differ.
        right_click_at(&mut harness, 10.0, -6.0);
        let after = harness.render().expect("renders");
        assert_ne!(before.as_raw(), after.as_raw());
        std::fs::remove_dir_all(&folder).ok();
    }
}
