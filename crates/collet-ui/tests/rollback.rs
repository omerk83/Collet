//! The rollback bar: always in the feature list, dragged by hand, one undo step per drag.
//!
//! The sample project gets a second body, a 10 × 10 × 5 tab, so that rolling the bar back
//! above it changes what is built: 8000 mm³ with the tab rolled back, 8500 mm³ without.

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

fn bar(harness: &Harness<'_, App>) -> egui::Rect {
    harness.get_by_label("Rollback bar").rect()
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
    // The bar's tooltip fades in where the pointer was let go.
    harness.run_steps(8);
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

#[test]
fn the_bar_is_there_when_nothing_is_rolled_back() {
    let folder = project("rollback-shown");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    let bar = bar(&harness);
    let last = row(&harness, "Round corner (error)");
    assert!(bar.top() >= last.bottom() - 0.5, "under the last feature");
    // The row is as wide as its words, or the whole list when the list is narrow.
    assert!(bar.right() >= last.right() - 0.5, "across the list");
    assert!(bar.width() > 100.0, "across the list");
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn dragging_the_bar_rolls_back_and_forward() {
    let (folder, mut harness) = with_tab("rollback-drag");
    assert!(close(built(&harness), 8500.0));
    let (steps, _) = history(&harness);

    // Up into the gap above the tab: one command, the tab is rolled back.
    let start = bar(&harness).center();
    let gap = egui::pos2(start.x, row(&harness, "Tab").top() - 1.0);
    drag(&mut harness, start, &[gap]);
    assert_eq!(history(&harness).0, steps + 1, "one undo step");
    assert_eq!(notice(&harness), "Move rollback bar");
    harness.get_by_label("Tab (rolled back)");
    harness.get_by_label("Tab outline");
    assert!(close(built(&harness), 8000.0));
    let moved = bar(&harness);
    assert!(moved.bottom() <= row(&harness, "Tab (rolled back)").top() + 0.5);
    assert!(moved.top() >= row(&harness, "Tab outline").bottom() - 0.5);

    // Undo puts it back at the end.
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    harness.run();
    harness.run();
    row(&harness, "Tab");
    assert!(close(built(&harness), 8500.0));
    assert!(bar(&harness).top() >= row(&harness, "Tab").bottom() - 0.5);

    // Up two features, then back down to the end: two commands.
    let start = bar(&harness).center();
    let gap = egui::pos2(start.x, row(&harness, "Tab outline").top() - 1.0);
    drag(&mut harness, start, &[gap]);
    harness.get_by_label("Tab outline (rolled back)");
    assert!(close(built(&harness), 8000.0));
    let start = bar(&harness).center();
    let below = egui::pos2(start.x, row(&harness, "Tab (rolled back)").bottom() + 30.0);
    drag(&mut harness, start, &[below]);
    row(&harness, "Tab");
    assert!(close(built(&harness), 8500.0));
    assert_eq!(history(&harness).0, steps + 2);
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_drag_let_go_where_it_began_does_nothing() {
    let (folder, mut harness) = with_tab("rollback-still");
    let before = history(&harness);
    let start = bar(&harness).center();
    let away = egui::pos2(start.x, row(&harness, "Tab outline").center().y);
    drag(&mut harness, start, &[away, start]);
    assert_eq!(history(&harness), before);
    assert!(harness.state().model().pending.is_empty());
    row(&harness, "Tab");
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn the_bar_does_not_rebuild_while_dragged() {
    let (folder, mut harness) = with_tab("rollback-held");
    let revision = harness.state().model().revision;
    let start = bar(&harness).center();
    let up = egui::pos2(start.x, row(&harness, "Outline").top() - 1.0);
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    harness.hover_at(start);
    harness.event(button(start, true));
    harness.run();
    for step in 1..=6 {
        harness.event(egui::Event::PointerMoved(start.lerp(up, step as f32 / 6.0)));
        harness.run();
    }
    assert_eq!(
        harness.state().model().revision,
        revision,
        "no build while held"
    );
    assert_eq!(
        harness.output().platform_output.cursor_icon,
        egui::CursorIcon::Grabbing
    );
    harness.event(button(up, false));
    harness.run();
    harness.run();
    // Above the first feature: nothing is built.
    harness.get_by_label("Outline (rolled back)");
    assert!(close(built(&harness), 0.0));
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn hovering_shows_a_hand() {
    let folder = project("rollback-hover");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    let start = bar(&harness).center();
    harness.hover_at(start);
    harness.run();
    assert_eq!(
        harness.output().platform_output.cursor_icon,
        egui::CursorIcon::Grab
    );
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn the_bar_menu_rolls_to_previous_and_to_end() {
    let (folder, mut harness) = with_tab("rollback-menu");
    harness.get_by_label("Rollback bar").click_secondary();
    harness.run();
    harness.get_by_label("Roll to previous").click();
    harness.run();
    harness.run();
    harness.get_by_label("Tab (rolled back)");
    harness.get_by_label("Rollback bar").click_secondary();
    harness.run();
    harness.get_by_label("Roll to previous").click();
    harness.run();
    harness.run();
    harness.get_by_label("Tab outline (rolled back)");
    harness.get_by_label("Rollback bar").click_secondary();
    harness.run();
    harness.get_by_label("Roll to end").click();
    harness.run();
    harness.run();
    row(&harness, "Tab");
    assert!(close(built(&harness), 8500.0));
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_new_feature_goes_in_at_the_bar() {
    let (folder, mut harness) = with_tab("rollback-insert");
    let start = bar(&harness).center();
    let gap = egui::pos2(start.x, row(&harness, "Tab outline").top() - 1.0);
    drag(&mut harness, start, &[gap]);
    harness.get_by_label("Tab outline (rolled back)");
    let part = harness.state().model().rows()[0].part.clone();
    let model = harness.state_mut().model_mut();
    model
        .apply(Action::run(
            "feature.create",
            json!({"part": part, "type": "builtin/sketch", "name": "New sketch",
                   "definition": {"plane": {"datum": "XY"}, "entities": []}}),
        ))
        .expect("created");
    harness.run();
    assert_eq!(
        names(&harness),
        [
            "Outline",
            "Block",
            "Round corner",
            "New sketch",
            "Tab outline",
            "Tab"
        ]
    );
    // It is built, and the bar is under it.
    harness.get_by_label("New sketch");
    let bar = bar(&harness);
    assert!(bar.top() >= row(&harness, "New sketch").bottom() - 0.5);
    assert!(bar.bottom() <= row(&harness, "Tab outline (rolled back)").top() + 0.5);
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}
