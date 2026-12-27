//! The equations manager (Tools > Equations): global variables are added, changed and
//! renamed there, and the equations that use them follow.

mod common;

use common::sketching::{empty, press, settle};
use eframe::egui;
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use serde_json::{Value, json};

fn listed(harness: &mut Harness<'_, collet_ui::App>) -> Value {
    let session = harness.state_mut().model_mut().session.as_mut();
    session
        .expect("open")
        .run(collet_app_core::Actor::User, "equations.list", json!({}))
        .expect("lists")
}

fn type_into(harness: &mut Harness<'_, collet_ui::App>, label: &str, text: &str) {
    harness
        .get_by_role_and_label(Role::TextInput, label)
        .click();
    harness.run();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    harness.run();
    harness
        .get_by_role_and_label(Role::TextInput, label)
        .type_text(text);
    harness.run();
    harness.key_press(egui::Key::Enter);
    settle(harness);
}

#[test]
fn a_global_variable_is_added_changed_and_renamed_in_the_manager() {
    let folder = empty("manager", &[("wall", "3 mm"), ("width", "wall * 10")]);
    let mut harness = common::harness(Some(folder), false);
    settle(&mut harness);
    press(&mut harness, Role::Button, "Equations…");

    type_into(&mut harness, "Equation of wall", "5 mm");
    let list = listed(&mut harness);
    assert_eq!(list["globals"][1]["value"]["value"], json!(50.0));
    assert_eq!(list["globals"][0]["used_by"], json!(["width"]));

    type_into(&mut harness, "Name of wall", "thickness");
    let list = listed(&mut harness);
    assert_eq!(list["globals"][0]["name"], "thickness");
    assert_eq!(list["globals"][1]["expr"], "thickness * 10");

    type_into(&mut harness, "New global variable in Project", "gap");
    type_into(&mut harness, "Its value in Project", "2 mm");
    let list = listed(&mut harness);
    assert_eq!(list["globals"][2]["name"], "gap");
    harness.get_by_label("Nothing is broken.");
}

#[test]
fn adding_a_name_that_exists_is_refused() {
    let folder = empty("add-twice", &[("wall", "3 mm")]);
    let mut harness = common::harness(Some(folder), false);
    settle(&mut harness);
    press(&mut harness, Role::Button, "Equations…");

    type_into(&mut harness, "New global variable in Project", "wall");
    type_into(&mut harness, "Its value in Project", "9 mm");
    harness.get_by_label("wall already exists");
    let list = listed(&mut harness);
    assert_eq!(list["globals"][0]["expr"], "3 mm");
}

#[test]
fn deleting_a_used_variable_asks_to_keep_the_values() {
    let folder = empty("keep", &[("wall", "3 mm"), ("width", "wall * 10")]);
    let mut harness = common::harness(Some(folder), false);
    settle(&mut harness);
    press(&mut harness, Role::Button, "Equations…");

    press(&mut harness, Role::Button, "Delete wall");
    press(&mut harness, Role::Button, "Don't delete");
    assert_eq!(
        listed(&mut harness)["globals"]
            .as_array()
            .expect("globals")
            .len(),
        2
    );

    press(&mut harness, Role::Button, "Delete wall");
    press(&mut harness, Role::Button, "Delete, keep values");
    let list = listed(&mut harness);
    assert_eq!(list["globals"].as_array().expect("globals").len(), 1);
    assert_eq!(list["globals"][0]["expr"], "(3 mm) * 10");
}
