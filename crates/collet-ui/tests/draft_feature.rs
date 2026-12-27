//! The Draft tool: on the ribbon in both layouts, and its property panel offers Neutral plane,
//! Faces to draft, and Angle.

mod common;

use collet_app_core::Session;
use collet_ui::icons;
use collet_ui::ribbon;
use collet_ui::settings::Layout;
use common::{harness, project};
use eframe::egui;
use egui_kittest::kittest::Queryable as _;

#[test]
fn draft_is_on_the_ribbon_in_both_layouts() {
    let folder = project("draft-tools");
    let session = Session::open(&folder).expect("opens");
    let kinds = session.kinds();
    let labels = |layout| -> Vec<(String, String)> {
        ribbon::tools(layout, &kinds)
            .into_iter()
            .map(|tool| (tool.label, tool.icon))
            .collect()
    };
    let expected = ("Draft".to_owned(), "builtin/draft".to_owned());
    assert!(labels(Layout::SolidWorks).contains(&expected));
    assert!(labels(Layout::Onshape).contains(&expected));
    assert_eq!(icons::name("builtin/draft"), "draft");
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn draft_panel_offers_neutral_faces_and_angle() {
    let folder = project("draft-panel");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    harness.get_by_label("Draft").click();
    harness.run();
    harness.run();
    harness.get_by_label("New Draft");
    harness.get_by_label("Neutral plane");
    harness.get_by_label("Faces to draft");
    let angle = harness.get_by_role_and_label(egui::accesskit::Role::TextInput, "Angle");
    assert_eq!(angle.value().as_deref(), Some("5 deg"));
    let _ = std::fs::remove_dir_all(&folder);
}
