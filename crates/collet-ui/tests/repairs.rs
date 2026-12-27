//! The loose ends of round 2: the parameters table at a narrow width, a long pick in the
//! property panel, the tree's pictures from `model.tree`, and the part shown rolled back to
//! the feature being edited.

mod common;

use collet_app_core::Actor;
use egui_kittest::kittest::Queryable as _;
use serde_json::json;

use crate::common::{harness, project, view_rect};

fn run(
    harness: &mut egui_kittest::Harness<'_, collet_ui::App>,
    command: &str,
    params: serde_json::Value,
) -> serde_json::Value {
    let model = harness.state_mut().model_mut();
    let session = model.session.as_mut().expect("open");
    let value = session
        .run(Actor::Cli, command, params)
        .unwrap_or_else(|e| panic!("{command}: {e}"));
    model.display = Some(session.display());
    model.revision += 1;
    harness.run();
    harness.run();
    value
}

fn part(harness: &egui_kittest::Harness<'_, collet_ui::App>) -> String {
    harness.state().model().rows()[0].part.clone()
}

#[test]
fn the_parameters_table_keeps_its_buttons_inside_a_narrow_pane() {
    let folder = project("repairs-parameters");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    let part = part(&harness);
    run(
        &mut harness,
        "parameter.set",
        json!({"part": part, "name": "a_rather_long_parameter_name", "expr": "12.5 mm + 3 mm"}),
    );
    // At 1100 wide the Agent panel is shown and the table's column is narrow.
    assert!(harness.state().settings().agent_panel);
    let delete = harness.get_by_label("Delete").rect();
    let agent = harness
        .query_all_by_label("Agent")
        .map(|node| node.rect().min.x)
        .fold(f32::INFINITY, f32::min);
    assert!(
        delete.max.x <= agent,
        "Delete at {delete:?} reaches past the table's pane (the Agent panel starts at {agent})"
    );
    harness.get_by_label("Delete").click();
    harness.run();
    harness.run();
    let tree = harness.state_mut().model_mut().tree().expect("open");
    assert_eq!(tree["parts"][0]["parameters"], json!([]));
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_long_pick_is_cut_short_inside_the_panel() {
    let folder = project("repairs-pick");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    let rows = harness.state().model().rows();
    let fillet = rows
        .iter()
        .find(|r| r.name == "Round corner")
        .expect("row")
        .clone();
    harness.state_mut().model_mut().start_edit(&fillet);
    harness.run();
    harness.run();
    let view = view_rect(&harness);
    let entry = harness.get_by_label_contains("Line 1 / ");
    assert!(
        entry.rect().max.x <= view.min.x + 3.0,
        "the entry {:?} reaches into the view at {}",
        entry.rect(),
        view.min.x
    );
    harness.state_mut().model_mut().finish(false);
    harness.run();
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn the_tree_takes_its_pictures_from_the_model_tree() {
    let folder = project("repairs-pictures");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    let rows = harness.state().model().rows();
    let block = rows
        .iter()
        .find(|r| r.name == "Block")
        .expect("row")
        .clone();
    let sketch = rows
        .iter()
        .find(|r| r.name == "Outline")
        .expect("row")
        .clone();
    let cut = run(
        &mut harness,
        "feature.create",
        json!({"part": block.part, "type": "builtin/extrude", "name": "Pocket",
               "definition": {"profile": {"sketch": sketch.id}, "depth": "2 mm",
                              "operation": "cut"}}),
    )["id"]
        .as_str()
        .expect("an id")
        .to_owned();
    let pictures = collet_ui::tree::pictures(harness.state_mut().model_mut());
    assert_eq!(pictures[&cut], "builtin/extrude:cut");
    assert_eq!(pictures[&block.id], "builtin/extrude");
    assert_eq!(collet_ui::icons::name(&pictures[&cut]), "extrude-cut");
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_feature_being_edited_shows_the_part_rolled_back_to_it() {
    let folder = project("repairs-rolled");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    let part = part(&harness);
    // A second body after the block, from a sketch of its own.
    let square = [[60, 0], [70, 0], [70, 10], [60, 10]];
    let lines: Vec<_> = (0..4)
        .map(|i| json!({"id": format!("e_s{i}"), "line": {"from": square[i], "to": square[(i + 1) % 4]}}))
        .collect();
    let sketch = run(
        &mut harness,
        "feature.create",
        json!({"part": part, "type": "builtin/sketch", "name": "Square",
               "definition": {"plane": {"datum": "XY"}, "entities": lines}}),
    )["id"]
        .clone();
    run(
        &mut harness,
        "feature.create",
        json!({"part": part, "type": "builtin/extrude", "name": "Post",
               "definition": {"profile": {"sketch": sketch}, "depth": "5 mm",
                              "operation": "new"}}),
    );
    let all = harness.state().model().view_bodies().len();
    assert_eq!(all, 2, "the block and the post");

    let rows = harness.state().model().rows();
    let block = rows
        .iter()
        .find(|r| r.name == "Block")
        .expect("row")
        .clone();
    harness.state_mut().model_mut().start_edit(&block);
    harness.run();
    harness.run();
    assert_eq!(
        harness.state().model().view_bodies().len(),
        1,
        "while the block is edited the post, which comes later, is not shown"
    );
    // The document's rollback bar did not move.
    let tree = harness.state_mut().model_mut().tree().expect("open");
    assert!(tree["parts"][0].get("rollback_before").is_none(), "{tree}");
    harness.state_mut().model_mut().finish(false);
    harness.run();
    harness.run();
    assert_eq!(harness.state().model().view_bodies().len(), 2);
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}
