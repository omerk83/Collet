//! Keyboard shortcuts of a sketch: a relation by key, and Exit Sketch and Extrude; plus the
//! version in the title bar.

mod common;

use common::sketching::{
    click_at, click_at_with, definition, empty, open_sketch, rectangle, settle, sketch_on,
};
use eframe::egui;
use serde_json::Value;

fn constraints(harness: &mut egui_kittest::Harness<'_, collet_ui::App>) -> usize {
    let (part, sketch) = open_sketch(harness);
    let stored: Value = definition(harness, &part, &sketch);
    stored["constraints"].as_array().map_or(0, Vec::len)
}

/// Alt+E ties two selected lines as Equal; with a line and nothing else it does nothing.
#[test]
fn a_relation_key_adds_the_relation_to_the_selection() {
    let folder = empty("sketch-relation-key", &[]);
    let mut harness = common::harness(Some(folder.clone()), false);
    settle(&mut harness);
    sketch_on(&mut harness, "Top Plane");
    rectangle(&mut harness, (0.0, 0.0), (20.0, 10.0));
    let before = constraints(&mut harness);
    click_at(&mut harness, 0.0, 5.0);
    harness.key_press_modifiers(egui::Modifiers::ALT, egui::Key::E);
    settle(&mut harness);
    assert_eq!(
        constraints(&mut harness),
        before,
        "one line cannot be Equal"
    );
    click_at_with(&mut harness, 20.0, 5.0, egui::Modifiers::COMMAND);
    harness.key_press_modifiers(egui::Modifiers::ALT, egui::Key::E);
    settle(&mut harness);
    assert_eq!(constraints(&mut harness), before + 1);
    std::fs::remove_dir_all(&folder).ok();
}

/// Ctrl+E leaves the sketch and opens the Extrude panel on it.
#[test]
fn ctrl_e_leaves_the_sketch_and_starts_an_extrude() {
    let folder = empty("sketch-extrude-key", &[]);
    let mut harness = common::harness(Some(folder.clone()), false);
    settle(&mut harness);
    sketch_on(&mut harness, "Top Plane");
    rectangle(&mut harness, (0.0, 0.0), (20.0, 10.0));
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::E);
    settle(&mut harness);
    let model = harness.state().model();
    assert!(model.sketch.editor.is_none());
    assert!(model.editing.is_some(), "the Extrude panel is open");
    std::fs::remove_dir_all(&folder).ok();
}

#[test]
fn the_title_names_the_version() {
    assert!(collet_ui::APP_TITLE.starts_with(concat!("Collet ", env!("CARGO_PKG_VERSION"))));
}
