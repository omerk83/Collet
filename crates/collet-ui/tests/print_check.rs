//! Tools > Evaluate > Check for 3D Printing (15-4a) in the real window.

mod common;

use egui_kittest::kittest::Queryable as _;

use crate::common::{harness, project};

#[test]
fn the_panel_checks_the_block() {
    let folder = project("print-check");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    harness.state_mut().print_check_mut().open();
    harness.run();
    harness.get_by_label("Check").click();
    harness.run();
    harness.get_by_label_contains("Fits the bed");
    harness.get_by_label("No overhang needs support");
    harness.get_by_label("Thinnest wall 10.00 mm");
}

/// The part is named, and a face is called what the screen calls it, not by its ids (#351).
#[test]
fn the_panel_names_the_part_and_the_face_in_words() {
    let folder = project("print-check-names");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    let tool = harness.state_mut().print_check_mut();
    tool.open();
    // Every wall of the block is thinner than this, so the panel names a face.
    tool.set_min_wall("100");
    harness.run();
    harness.get_by_label("Check").click();
    harness.run();
    harness.get_by_label("Checked: Block");
    harness.get_by_label_contains("from Block ");
    assert!(harness.query_by_label_contains("f_").is_none());
}
