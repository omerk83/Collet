//! The menu of a right click in the 3D view: on a face it offers "Sketch" on that face, on
//! empty space the view menu. Needs a graphics adapter (hardware or software); without one
//! the test is skipped with a note, unless `COLLET_REQUIRE_GPU` is set.

mod common;

use collet_ui::App;
use collet_viewport::{Camera, Kind, StandardView};
use eframe::egui;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;

use crate::common::{can_draw, click, harness, project, view_rect};

/// A right click at `pos`, as a hand makes it.
fn right_click(harness: &mut Harness<'_, App>, pos: egui::Pos2) {
    harness.hover_at(pos);
    harness.run();
    for pressed in [true, false] {
        harness.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run();
    }
    harness.run();
}

/// The centre of the menu entry `label` that is nearest to `near` (the pointer, where the
/// menu opened); the ribbon may have a button of the same name further away.
fn entry(harness: &Harness<'_, App>, label: &str, near: egui::Pos2) -> Option<egui::Pos2> {
    harness
        .query_all_by_label(label)
        .map(|node| node.rect().center())
        .min_by(|a, b| a.distance(near).total_cmp(&b.distance(near)))
}

#[test]
fn right_click_on_a_face_offers_sketch_on_it() {
    if !can_draw() {
        return;
    }
    let folder = project("menu-face");
    let mut harness = harness(Some(folder.clone()), true);
    harness.run();
    let rect = view_rect(&harness);
    let at = rect.center();

    // The face under the pointer is selected, and its menu opens with "Sketch" first.
    right_click(&mut harness, at);
    let items = harness.state().model().selection.items.clone();
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0].kind, Kind::Face);
    assert!(items[0].name.ends_with("/cap-end"), "{}", items[0].name);
    let sketch = entry(&harness, "Sketch", at).expect("the menu offers Sketch");
    assert!(entry(&harness, "Fillet", at).is_some());
    assert!(entry(&harness, "Chamfer", at).is_some());

    // "Sketch" enters a sketch on that face: its plane is the face's, normal to Z.
    click(&mut harness, sketch, egui::Modifiers::NONE);
    harness.run();
    harness.run();
    let editor = harness
        .state()
        .model()
        .sketch
        .editor
        .as_ref()
        .expect("a sketch is open");
    assert!(
        (editor.plane.normal.z.abs() - 1.0).abs() < 1e-9,
        "{:?}",
        editor.plane.normal
    );
    // The menu is closed once it has done its work.
    assert!(entry(&harness, "Fillet", at).is_none());
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn right_click_on_empty_space_offers_the_view_menu() {
    if !can_draw() {
        return;
    }
    let folder = project("menu-view");
    let mut harness = harness(Some(folder.clone()), true);
    harness.run();
    let rect = view_rect(&harness);
    // The corner of the view is empty space (the block is in the middle).
    let at = rect.left_top() + egui::vec2(10.0, 10.0);
    right_click(&mut harness, at);
    assert!(harness.state().model().selection.items.is_empty());
    assert!(entry(&harness, "Zoom to fit", at).is_some());
    let top = entry(&harness, "Top", at).expect("the view menu has the standard views");

    // "Top" looks at the model from above, and the menu closes.
    click(&mut harness, top, egui::Modifiers::NONE);
    harness.run();
    let mut expected = Camera::default();
    expected.look(StandardView::Top);
    assert_eq!(
        harness.state().view().camera().orientation,
        expected.orientation
    );
    assert!(entry(&harness, "Zoom to fit", at).is_none());
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}
