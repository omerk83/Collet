//! Selection filter toolbar (R10-7): F5 opens it; with only edges on, a click on a face
//! picks nothing.

mod common;

use collet_viewport::{Filter, Kind};
use common::{can_draw, click, harness, project, view_rect};
use eframe::egui;
use egui_kittest::kittest::Queryable as _;

#[test]
fn f5_opens_the_selection_filter_toolbar() {
    let folder = project("filter-toolbar");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    assert!(!harness.state().settings().filter_toolbar);
    harness.key_press(egui::Key::F5);
    harness.run();
    assert!(harness.state().settings().filter_toolbar);
    harness.get_by_label_contains("selection filters");
    harness.get_by_role_and_label(egui::accesskit::Role::Button, "Edges");
    harness.get_by_role_and_label(egui::accesskit::Role::Button, "Planes");
    harness.get_by_role_and_label(egui::accesskit::Role::Button, "Axes");
    harness.get_by_role_and_label(egui::accesskit::Role::Button, "Sketch entities");
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn with_only_edges_on_a_click_on_a_face_picks_nothing() {
    if !can_draw() {
        return;
    }
    let folder = project("filter-edges-only");
    let mut harness = harness(Some(folder.clone()), true);
    harness.run();
    let rect = view_rect(&harness);

    // Confirm a face is under the centre before the filter is narrowed.
    harness.hover_at(rect.center());
    harness.run();
    let hover = harness
        .state()
        .model()
        .selection
        .hover
        .clone()
        .expect("a face under the centre");
    assert_eq!(hover.kind, Kind::Face);

    // Open the toolbar, clear every kind, then turn Edges on alone.
    harness.key_press(egui::Key::F5);
    harness.run();
    harness.get_by_label("Clear").click();
    harness.run();
    harness
        .get_by_role_and_label(egui::accesskit::Role::Button, "Edges")
        .click();
    harness.run();
    assert_eq!(
        harness.state().settings().filter,
        Filter {
            faces: false,
            edges: true,
            vertices: false,
            planes: false,
            axes: false,
            sketches: false,
        }
    );

    harness.hover_at(rect.left_top() + egui::vec2(10.0, 10.0));
    harness.run();
    harness.hover_at(rect.center());
    harness.run();
    assert!(
        harness.state().model().selection.hover.is_none(),
        "a face must not be hovered with edges-only"
    );
    click(&mut harness, rect.center(), egui::Modifiers::NONE);
    assert!(
        harness.state().model().selection.items.is_empty(),
        "a click on a face picks nothing with edges-only"
    );

    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}
