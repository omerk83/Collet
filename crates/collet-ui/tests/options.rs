//! Tools > Options: one window for every setting, with pages and a search.

mod common;

use collet_ui::App;
use common::{harness, project};
use eframe::egui;
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;

fn settle(harness: &mut Harness<'_, App>) {
    for _ in 0..3 {
        harness.run();
    }
}

#[test]
fn a_search_finds_a_setting_on_any_page_and_escape_closes() {
    let folder = project("options-search");
    let mut harness = harness(Some(folder.clone()), false);
    harness.set_size(egui::vec2(1280.0, 800.0));
    settle(&mut harness);
    harness.get_by_label("Tools").click();
    settle(&mut harness);
    harness.get_by_label("Options…").click();
    settle(&mut harness);
    assert!(harness.query_by_label("Fine (0.01 mm)").is_none());

    let field = harness.get_by_role_and_label(Role::TextInput, "Search options");
    field.click();
    field.type_text("detail");
    settle(&mut harness);
    harness.get_by_label("Fine (0.01 mm)").click();
    settle(&mut harness);
    assert_eq!(
        harness.state().settings().export_detail,
        collet_ui::settings::ExportDetail::Fine
    );
    harness.get_by_label("Partial (faster on large parts)");

    harness.key_press(egui::Key::Escape);
    settle(&mut harness);
    assert!(
        harness
            .query_by_role_and_label(Role::TextInput, "Search options")
            .is_none()
    );
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn cancel_puts_back_what_the_window_opened_with() {
    let folder = project("options-cancel");
    let mut harness = harness(Some(folder.clone()), false);
    harness.set_size(egui::vec2(1280.0, 800.0));
    settle(&mut harness);
    let before = harness.state().settings();
    for label in ["Tools", "Options…", "Dark"] {
        harness.get_by_label(label).click();
        settle(&mut harness);
    }
    assert_ne!(harness.state().settings(), before);
    harness.get_by_label("Cancel").click();
    settle(&mut harness);
    assert_eq!(harness.state().settings(), before);
    let _ = std::fs::remove_dir_all(&folder);
}
