//! The Shell tool: on the ribbon in both layouts, in the command registry, and opens its
//! property panel with face selection and thickness.

mod common;

use collet_app_core::Session;
use collet_ui::icons;
use collet_ui::ribbon;
use collet_ui::settings::Layout;
use common::{harness, project};
use eframe::egui;
use egui_kittest::kittest::Queryable as _;

#[test]
fn shell_is_on_the_ribbon_in_both_layouts() {
    let folder = project("shell-tools");
    let session = Session::open(&folder).expect("opens");
    let kinds = session.kinds();
    let labels = |layout| -> Vec<(String, String)> {
        ribbon::tools(layout, &kinds)
            .into_iter()
            .map(|tool| (tool.label, tool.icon))
            .collect()
    };
    let expected = ("Shell".to_owned(), "builtin/shell".to_owned());
    assert!(labels(Layout::SolidWorks).contains(&expected));
    assert!(labels(Layout::Onshape).contains(&expected));
    assert_eq!(icons::name("builtin/shell"), "shell");
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn shell_panel_opens_from_ribbon_with_default_thickness() {
    let folder = project("shell-panel");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    harness.get_by_label("Shell").click();
    harness.run();
    harness.run();
    harness.get_by_label("New Shell");
    let thickness = harness.get_by_role_and_label(egui::accesskit::Role::TextInput, "Thickness");
    assert_eq!(thickness.value().as_deref(), Some("2 mm"));
    let _ = std::fs::remove_dir_all(&folder);
}
