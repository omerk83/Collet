//! Materials and appearances in the window (ADR-0040): the tree's Material row and the menus
//! set them, each as one undo step.

mod common;

use collet_ui::actions::Action;
use eframe::egui;
use egui_kittest::kittest::Queryable as _;
use serde_json::json;

use crate::common::{harness, history, project};

#[test]
fn the_trees_material_row_sets_the_parts_material() {
    let folder = project("materials-row");
    let mut harness = harness(Some(folder), false);
    harness.run();
    let before = history(&harness).0;
    harness.get_by_label("Material <not specified>").click();
    harness.run();
    harness.get_by_label_contains("Aluminium").click();
    harness.run();
    harness.get_by_label("Aluminium 6061-T6").click();
    harness.run();
    assert_eq!(history(&harness).0, before + 1, "one undo step");
    harness.get_by_label("Material: Aluminium 6061-T6");
    let display = harness.state().model().display.as_ref().expect("built");
    assert_eq!(display.report["parts"][0]["material"], "Aluminium 6061-T6");
}

#[test]
fn the_properties_window_sets_a_property_and_starts_a_part_from_a_template() {
    let folder = project("materials-properties");
    let templates = folder.join("test-templates");
    let mut harness = harness(Some(folder), false);
    harness.run();
    let tool = harness.state_mut().properties_mut();
    tool.keep_templates_in(templates.clone());
    tool.open();
    let part = harness.state().model().rows()[0].part.clone();
    harness
        .state_mut()
        .model_mut()
        .apply(Action::run(
            "property.set",
            json!({"part": part, "name": "Finish", "value": "Anodised"}),
        ))
        .expect("property");
    harness.run();
    harness.get_by_label("Anodised");

    harness
        .get_by_role_and_label(egui::accesskit::Role::TextInput, "Template name")
        .focus();
    harness.run();
    harness
        .get_by_role_and_label(egui::accesskit::Role::TextInput, "Template name")
        .type_text("Bracket");
    harness.run();
    harness.get_by_label("Save this part as template").click();
    harness.run();
    assert!(templates.join("Bracket.json").is_file());
    harness.get_by_label("New part from Bracket").click();
    harness.run();
    harness.run();
    let display = harness.state().model().display.as_ref().expect("built");
    assert_eq!(
        display.report["parts"][1]["properties"][0]["shown"],
        "Anodised"
    );
}
