//! The edit tools of the Sketch tab (R6-8): each button starts its tool, the tool is used
//! once on a small sketch the way a hand would, and the result is one undo step.

mod common;

use collet_ui::App;
use common::sketching::{
    click_at, definition, empty, entity_ids, open_sketch, press, rectangle, settle, sketch_on,
};
use common::{harness, history};
use eframe::egui;
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use serde_json::Value;

/// A sketch on the top plane, with a 20 by 10 rectangle if `box_` is set.
fn start(name: &str, box_: bool) -> (Harness<'static, App>, std::path::PathBuf) {
    let folder = empty(&format!("edit-{name}"), &[]);
    let mut harness = harness(Some(folder.clone()), false);
    settle(&mut harness);
    sketch_on(&mut harness, "Top Plane");
    if box_ {
        rectangle(&mut harness, (0.0, 0.0), (20.0, 10.0));
    }
    (harness, folder)
}

fn stored(harness: &mut Harness<'_, App>) -> Value {
    let (part, sketch) = open_sketch(harness);
    definition(harness, &part, &sketch)
}

/// Draws a line with the Line tool and leaves the tool.
fn line(harness: &mut Harness<'_, App>, a: (f64, f64), b: (f64, f64)) {
    press(harness, Role::Button, "Line");
    click_at(harness, a.0, a.1);
    click_at(harness, b.0, b.1);
    harness.key_press(egui::Key::Escape);
    harness.key_press(egui::Key::Escape);
    settle(harness);
}

fn type_into(harness: &mut Harness<'_, App>, label: &str, text: &str) {
    let field = harness.get_by_role_and_label(Role::TextInput, label);
    field.click();
    harness.run();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    harness.run();
    harness
        .get_by_role_and_label(Role::TextInput, label)
        .type_text(text);
    settle(harness);
}

fn editing(harness: &Harness<'_, App>) -> bool {
    harness
        .state()
        .model()
        .sketch
        .editor
        .as_ref()
        .is_some_and(|e| e.editing.is_some())
}

/// True for a line at X = 10 (the click lands within a few thousandths of it).
fn vertical_at_10(line: &Value) -> bool {
    let x = |end: &str| {
        line[end][0]
            .as_f64()
            .is_some_and(|x| (x - 10.0).abs() < 0.05)
    };
    x("from") && x("to")
}

fn count(definition: &Value, shape: &str) -> usize {
    definition["entities"]
        .as_array()
        .map_or(0, |l| l.iter().filter(|e| e.get(shape).is_some()).count())
}

fn done(mut harness: Harness<'static, App>, folder: std::path::PathBuf) {
    // Escape ends the tool, and it never leaves the sketch.
    harness.key_press(egui::Key::Escape);
    settle(&mut harness);
    assert!(!editing(&harness));
    assert!(harness.state().model().sketch.editor.is_some());
    drop(harness);
    std::fs::remove_dir_all(folder).ok();
}

#[test]
fn trim_cuts_the_piece_clicked() {
    let (mut harness, folder) = start("trim", true);
    line(&mut harness, (10.0, -8.0), (10.0, 18.0));
    let before = history(&harness).0;
    press(&mut harness, Role::Button, "Trim Entities");
    assert!(editing(&harness));
    // The part of the vertical line below the box.
    click_at(&mut harness, 10.0, -4.0);
    assert_eq!(history(&harness).0, before + 1);
    let stored = stored(&mut harness);
    let cut = stored["entities"]
        .as_array()
        .expect("entities")
        .iter()
        .filter_map(|e| e.get("line"))
        .find(|l| vertical_at_10(l))
        .unwrap_or_else(|| panic!("no vertical line in {stored}"));
    let low = cut["from"][1]
        .as_f64()
        .expect("y")
        .min(cut["to"][1].as_f64().expect("y"));
    assert!(low.abs() < 0.05, "trimmed up to the bottom side: {cut}");
    done(harness, folder);
}

#[test]
fn extend_lengthens_the_end_nearer_the_click() {
    let (mut harness, folder) = start("extend", true);
    line(&mut harness, (10.0, 3.0), (10.0, 7.0));
    let before = history(&harness).0;
    press(&mut harness, Role::Button, "Extend Entities");
    click_at(&mut harness, 10.0, 6.5);
    assert_eq!(history(&harness).0, before + 1);
    let stored = stored(&mut harness);
    let top = stored["entities"]
        .as_array()
        .expect("entities")
        .iter()
        .filter_map(|e| e.get("line"))
        .filter(|l| vertical_at_10(l))
        .map(|l| {
            l["from"][1]
                .as_f64()
                .expect("y")
                .max(l["to"][1].as_f64().expect("y"))
        })
        .fold(f64::MIN, f64::max);
    assert!((top - 10.0).abs() < 0.05, "reaches the top side: {top}");
    done(harness, folder);
}

#[test]
fn offset_copies_the_picked_sides_at_the_distance_typed() {
    let (mut harness, folder) = start("offset", true);
    let before = history(&harness).0;
    let sides = entity_ids(&stored(&mut harness)).len();
    press(&mut harness, Role::Button, "Offset Entities");
    for at in [(10.0, 0.0), (20.0, 5.0), (10.0, 10.0), (0.0, 5.0)] {
        click_at(&mut harness, at.0, at.1);
    }
    type_into(&mut harness, "Distance", "3 mm");
    press(&mut harness, Role::Button, "OK");
    assert_eq!(history(&harness).0, before + 1);
    let stored = stored(&mut harness);
    assert_eq!(count(&stored, "line"), sides + 4);
    done(harness, folder);
}

#[test]
fn mirror_copies_the_entity_in_the_line_picked() {
    let (mut harness, folder) = start("mirror", true);
    let before = history(&harness).0;
    press(&mut harness, Role::Button, "Mirror Entities");
    click_at(&mut harness, 10.0, 0.0);
    press(&mut harness, Role::Button, "Pick Mirror Line");
    click_at(&mut harness, 0.0, 5.0);
    assert_eq!(history(&harness).0, before + 1);
    let stored = stored(&mut harness);
    assert_eq!(count(&stored, "line"), 5);
    done(harness, folder);
}

#[test]
fn sketch_fillet_rounds_the_corner_of_two_lines() {
    let (mut harness, folder) = start("fillet", true);
    let before = history(&harness).0;
    press(&mut harness, Role::Button, "Sketch Fillet");
    type_into(&mut harness, "Radius", "2 mm");
    click_at(&mut harness, 10.0, 0.0);
    click_at(&mut harness, 20.0, 5.0);
    assert_eq!(history(&harness).0, before + 1);
    let stored = stored(&mut harness);
    assert_eq!(count(&stored, "arc"), 1);
    done(harness, folder);
}

#[test]
fn straight_slot_is_made_from_the_centres_of_its_ends() {
    let (mut harness, folder) = start("slot", false);
    let before = history(&harness).0;
    press(&mut harness, Role::Button, "Straight Slot");
    click_at(&mut harness, -10.0, 0.0);
    click_at(&mut harness, 10.0, 0.0);
    assert_eq!(history(&harness).0, before + 1);
    let stored = stored(&mut harness);
    assert_eq!(count(&stored, "arc"), 2);
    assert_eq!(count(&stored, "line"), 3);
    done(harness, folder);
}

#[test]
fn polygon_has_the_number_of_sides_typed() {
    let (mut harness, folder) = start("polygon", false);
    let before = history(&harness).0;
    press(&mut harness, Role::Button, "Polygon");
    type_into(&mut harness, "Sides", "5");
    click_at(&mut harness, 0.0, 0.0);
    click_at(&mut harness, 12.0, 0.0);
    assert_eq!(history(&harness).0, before + 1);
    let stored = stored(&mut harness);
    assert_eq!(count(&stored, "line"), 5);
    assert_eq!(count(&stored, "circle"), 1);
    done(harness, folder);
}

fn ghosts(harness: &Harness<'_, App>) -> Vec<collet_ui::sketch::preview::Ghost> {
    harness
        .state()
        .model()
        .sketch
        .editor
        .as_ref()
        .map(|e| e.ghosts.clone())
        .unwrap_or_default()
}

#[test]
fn trim_shows_the_piece_that_goes_before_the_click() {
    use collet_ui::sketch::preview::Mark;
    let (mut harness, folder) = start("trim-preview", true);
    line(&mut harness, (10.0, -8.0), (10.0, 18.0));
    press(&mut harness, Role::Button, "Trim Entities");
    let before = history(&harness).0;
    // The pointer over the part of the vertical line below the box: no click.
    harness.hover_at(common::sketching::at(&harness, 10.0, -4.0));
    settle(&mut harness);
    harness.run();
    let shown = ghosts(&harness);
    assert!(
        shown.iter().any(|g| g.mark == Mark::Cut),
        "the piece that goes is marked: {shown:?}"
    );
    assert!(shown.iter().any(|g| g.mark == Mark::Kept), "{shown:?}");
    assert_eq!(history(&harness).0, before, "nothing was done");
    done(harness, folder);
}

#[test]
fn offset_shows_its_copy_before_ok() {
    use collet_ui::sketch::preview::Mark;
    let (mut harness, folder) = start("offset-preview", true);
    press(&mut harness, Role::Button, "Offset Entities");
    for (x, y) in [(10.0, 0.0), (20.0, 5.0), (10.0, 10.0), (0.0, 5.0)] {
        click_at(&mut harness, x, y);
    }
    harness.hover_at(common::sketching::at(&harness, 30.0, 30.0));
    settle(&mut harness);
    harness.run();
    let before = history(&harness).0;
    let added = ghosts(&harness)
        .iter()
        .filter(|g| g.mark == Mark::Added)
        .count();
    assert_eq!(added, 4, "the four sides of the copy");
    assert_eq!(history(&harness).0, before);
    // The first Escape drops the picks, the second ends the tool.
    harness.key_press(egui::Key::Escape);
    settle(&mut harness);
    done(harness, folder);
}

#[test]
fn centerpoint_slots_are_made_from_their_middle_and_ends() {
    let (mut harness, folder) = start("center-slots", false);
    let before = history(&harness).0;
    press(&mut harness, Role::Button, "Slot flyout");
    press(&mut harness, Role::Button, "Centerpoint Straight Slot");
    click_at(&mut harness, 0.0, 30.0);
    click_at(&mut harness, 10.0, 30.0);
    assert_eq!(history(&harness).0, before + 1);
    press(&mut harness, Role::Button, "Slot flyout");
    press(&mut harness, Role::Button, "Centerpoint Arc Slot");
    click_at(&mut harness, 0.0, -20.0);
    click_at(&mut harness, 20.0, -20.0);
    click_at(&mut harness, 0.0, 0.0);
    assert_eq!(history(&harness).0, before + 2);
    let stored = stored(&mut harness);
    assert_eq!(count(&stored, "arc"), 6);
    assert_eq!(count(&stored, "point"), 1);
    done(harness, folder);
}

#[test]
fn a_polygon_can_have_its_circle_touch_the_sides() {
    let (mut harness, folder) = start("polygon-inside", false);
    press(&mut harness, Role::Button, "Polygon");
    press(&mut harness, Role::RadioButton, "Inscribed circle");
    click_at(&mut harness, 0.0, 0.0);
    click_at(&mut harness, 12.0, 0.0);
    let stored = stored(&mut harness);
    assert_eq!(count(&stored, "circle"), 2);
    done(harness, folder);
}
