//! Shortcuts: L draws a line only in a sketch, a changed key survives a restart, and a key
//! that another command already has is refused.

mod common;

use std::path::PathBuf;

use collet_app_core::KernelChoice;
use collet_ui::sketch::tools::Tool;
use collet_ui::{App, Options};
use eframe::egui;
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;

use crate::common::sketching::{empty, settle, sketch_on};

fn window(project: PathBuf, settings: &std::path::Path) -> Harness<'static, App> {
    let options = Options {
        project: Some(project),
        kernel: Some(KernelChoice::Mock),
        settings: Some(settings.to_owned()),
    };
    let mut harness = Harness::builder()
        .with_size(egui::vec2(1100.0, 700.0))
        .build_eframe(|cc| App::new(cc, &options));
    harness.run();
    harness
}

fn line_tool(harness: &Harness<'_, App>) -> Option<Tool> {
    harness
        .state()
        .model()
        .sketch
        .editor
        .as_ref()
        .and_then(|editor| editor.tool())
}

fn open_keyboard(harness: &mut Harness<'_, App>) {
    harness.get_by_label("Tools").click();
    settle(harness);
    harness.get_by_label("Customize").click();
    settle(harness);
    harness.get_by_label("Keyboard…").click();
    settle(harness);
}

fn search_line(harness: &mut Harness<'_, App>) {
    let field = harness.get_by_role_and_label(Role::TextInput, "Search shortcuts");
    field.click();
    field.type_text("Line");
    settle(harness);
}

/// L starts the line tool in a sketch and does nothing while editing the part.
#[test]
fn l_draws_a_line_only_in_a_sketch() {
    let folder = empty("shortcuts-line", &[]);
    let mut harness = window(folder.clone(), &folder.join("ui.json"));
    harness.key_press(egui::Key::L);
    settle(&mut harness);
    assert!(harness.state().model().sketch.editor.is_none());

    sketch_on(&mut harness, "Front Plane");
    harness.key_press(egui::Key::L);
    settle(&mut harness);
    assert_eq!(line_tool(&harness), Some(Tool::Line));
}

/// A key set in Customize Keyboard is still the key after the window is opened again.
#[test]
fn a_changed_key_survives_restart() {
    let folder = empty("shortcuts-keep", &[]);
    let settings = folder.join("ui.json");
    let mut harness = window(folder.clone(), &settings);
    open_keyboard(&mut harness);
    search_line(&mut harness);
    harness.get_by_label("Line").click();
    settle(&mut harness);
    harness.key_press(egui::Key::C);
    settle(&mut harness);
    drop(harness);

    let mut harness = window(folder, &settings);
    sketch_on(&mut harness, "Front Plane");
    harness.key_press(egui::Key::L);
    settle(&mut harness);
    assert_eq!(line_tool(&harness), None);
    harness.key_press(egui::Key::C);
    settle(&mut harness);
    assert_eq!(line_tool(&harness), Some(Tool::Line));
}

/// A key that Save already has is refused, and the line tool keeps L.
#[test]
fn a_clash_is_refused() {
    let folder = empty("shortcuts-clash", &[]);
    let mut harness = window(folder.clone(), &folder.join("ui.json"));
    open_keyboard(&mut harness);
    search_line(&mut harness);
    harness.get_by_label("Line").click();
    settle(&mut harness);
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::S);
    settle(&mut harness);
    harness.get_by_label("Ctrl+S is already Save. Clear that shortcut before using it here.");
    // The first Escape leaves the row; the second closes the dialog.
    harness.key_press(egui::Key::Escape);
    settle(&mut harness);
    harness.key_press(egui::Key::Escape);
    settle(&mut harness);

    sketch_on(&mut harness, "Front Plane");
    harness.key_press(egui::Key::L);
    settle(&mut harness);
    assert_eq!(line_tool(&harness), Some(Tool::Line));
}

/// The dialog is a table: headers line up, a plain key is the cell text, and search
/// matches the category.
#[test]
fn the_keyboard_dialog_is_a_table() {
    let folder = empty("shortcuts-table", &[]);
    let mut harness = window(folder.clone(), &folder.join("ui.json"));
    open_keyboard(&mut harness);
    for header in ["Category", "Command", "Context", "Shortcut"] {
        harness.get_by_label(header);
    }

    let field = harness.get_by_role_and_label(Role::TextInput, "Search shortcuts");
    field.click();
    field.type_text("Line");
    settle(&mut harness);
    // "Collinear" matches the search too, so several rows say Sketch.
    assert!(harness.query_all_by_label("Category Sketch").count() >= 1);
    harness.get_by_label("Line");
    assert!(harness.query_all_by_label("Context Sketch").count() >= 1);
    harness.get_by_label("L");
    assert!(harness.query_by_label("None").is_none());

    harness.get_by_label("L").click();
    settle(&mut harness);
    harness.get_by_label("Press a key (Esc to cancel)");
    harness.key_press(egui::Key::Escape);
    settle(&mut harness);

    let field = harness.get_by_role_and_label(Role::TextInput, "Search shortcuts");
    field.click();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    field.type_text("Circle");
    settle(&mut harness);
    harness.get_by_label("Circle");
    assert!(harness.query_by_label("None").is_none());
    assert!(harness.query_by_label("L").is_none());

    let field = harness.get_by_role_and_label(Role::TextInput, "Search shortcuts");
    field.click();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    field.type_text("sketch");
    settle(&mut harness);
    harness.get_by_label("Line");
}
