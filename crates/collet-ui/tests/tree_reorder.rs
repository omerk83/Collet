//! Dragging a feature in the tree: one drag is one `feature.reorder` (one undo step), and a drop
//! where the feature already stands does nothing. The project is the one of the rollback tests: a tab after the fillet, which
//! depends on nothing above it, so it can move up.

mod common;

use collet_ui::App;
use collet_ui::actions::Action;
use eframe::egui;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use serde_json::json;

use crate::common::{harness, history, names, notice, project};

/// The sample project with a tab after the fillet, open in the window.
fn with_tab(name: &str) -> (std::path::PathBuf, Harness<'static, App>) {
    let folder = project(name);
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    let model = harness.state_mut().model_mut();
    let part = model.rows()[0].part.clone();
    let corners = [[50, 0], [60, 0], [60, 10], [50, 10]];
    let lines: Vec<_> = (0..4)
        .map(|i| {
            json!({"id": format!("e_t{}", i + 1),
                   "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
        })
        .collect();
    let sketch = model
        .apply(Action::run(
            "feature.create",
            json!({"part": part, "type": "builtin/sketch", "name": "Tab outline",
                   "definition": {"plane": {"datum": "XY"}, "entities": lines}}),
        ))
        .expect("sketch")["id"]
        .clone();
    model
        .apply(Action::run(
            "feature.create",
            json!({"part": part, "type": "builtin/extrude", "name": "Tab",
                   "definition": {"profile": {"sketch": sketch}, "depth": "5 mm"}}),
        ))
        .expect("tab");
    harness.run();
    (folder, harness)
}

/// The volume of everything built, all bodies together.
fn built(harness: &Harness<'_, App>) -> f64 {
    let display = harness.state().model().display.as_ref().expect("built");
    let bodies = display.report["parts"][0]["bodies"].as_array();
    bodies.map_or(0.0, |bodies| {
        bodies.iter().filter_map(|b| b["volume"].as_f64()).sum()
    })
}

/// The feature row labelled `label`: the lowest one, because a body in the Solid Bodies
/// folder above the list is called after its feature and reads the same.
fn row(harness: &Harness<'_, App>, label: &str) -> egui::Rect {
    harness
        .query_all_by_label(label)
        .map(|node| node.rect())
        .max_by(|a, b| a.top().total_cmp(&b.top()))
        .unwrap_or_else(|| panic!("a row labelled {label}"))
}

/// Presses the left button on `from`, moves to each of `path` in turn and lets go at the last.
fn drag(harness: &mut Harness<'_, App>, from: egui::Pos2, path: &[egui::Pos2]) {
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    harness.hover_at(from);
    harness.event(button(from, true));
    harness.run();
    let mut at = from;
    for &to in path {
        for step in 1..=4 {
            harness.event(egui::Event::PointerMoved(at.lerp(to, step as f32 / 4.0)));
            harness.run();
        }
        at = to;
    }
    harness.event(button(at, false));
    harness.run_steps(8);
}

const ORDER: [&str; 5] = ["Outline", "Block", "Round corner", "Tab outline", "Tab"];

#[test]
fn dragging_a_feature_moves_it_in_one_undo_step() {
    let (folder, mut harness) = with_tab("tree-drag");
    assert_eq!(names(&harness), ORDER);
    let before = built(&harness);
    let (steps, _) = history(&harness);

    // Up into the gap in front of the fillet: one command, the sketch moves above it.
    let start = row(&harness, "Tab outline").center();
    let gap = egui::pos2(start.x, row(&harness, "Round corner (error)").top() - 1.0);
    drag(&mut harness, start, &[gap]);
    assert_eq!(history(&harness).0, steps + 1, "one undo step");
    assert_eq!(
        names(&harness),
        ["Outline", "Block", "Tab outline", "Round corner", "Tab"]
    );
    assert_eq!(
        built(&harness),
        before,
        "a sketch moved above the fillet builds the same"
    );

    // Undo puts it back where it was.
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    harness.run();
    harness.run();
    assert_eq!(names(&harness), ORDER);
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_drop_where_the_feature_stands_does_nothing() {
    let (folder, mut harness) = with_tab("tree-still");
    let before = history(&harness);

    // Let go on its own row, and in the gap right under it: both leave the list as it is.
    let start = row(&harness, "Tab outline").center();
    drag(&mut harness, start, &[start]);
    let below = egui::pos2(start.x, row(&harness, "Tab").top() + 1.0);
    drag(&mut harness, start, &[below]);
    assert_eq!(history(&harness), before);
    assert_eq!(names(&harness), ORDER);
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_move_past_a_feature_that_uses_it_is_refused() {
    let (folder, mut harness) = with_tab("tree-refused");
    let before = history(&harness);
    // The part is named Block too, so the row is found between its neighbours instead.
    let (above, below) = (
        row(&harness, "Outline"),
        row(&harness, "Round corner (error)"),
    );
    let start = egui::pos2(
        above.center().x,
        (above.center().y + below.center().y) / 2.0,
    );
    // Down to the end: the fillet, which uses Block, would then sit above it.
    let end = egui::pos2(start.x, row(&harness, "Tab").bottom() + 30.0);
    drag(&mut harness, start, &[end]);
    assert_eq!(history(&harness), before, "nothing changed");
    assert_eq!(names(&harness), ORDER);
    assert!(
        notice(&harness).contains("uses `Block`, so it cannot be placed below it"),
        "the reason is shown: {}",
        notice(&harness)
    );
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}
