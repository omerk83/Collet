//! Dragging sketch geometry (R3-1), and the commands that store a drag and the
//! construction flag.

mod common;

use collet_app_core::{Actor, Session};
use collet_ui::App;
use collet_ui::sketch::{self, Definition};
use common::history;
use common::sketching::{
    definition, drag, empty, entity_ids, open_sketch, press, rectangle, settle, sketch_on,
};
use eframe::egui;
use egui::accesskit::Role;
use egui_kittest::Harness;
use serde_json::{Value, json};

fn stored(harness: &mut Harness<'_, App>) -> Value {
    let (part, sketch) = open_sketch(harness);
    definition(harness, &part, &sketch)
}

fn p(value: &Value) -> (f64, f64) {
    (value[0].as_f64().expect("x"), value[1].as_f64().expect("y"))
}

#[test]
fn dragging_a_corner_is_one_undo_step_and_the_relations_hold() {
    let folder = empty("drag", &[]);
    let mut harness = common::harness(Some(folder.clone()), false);
    settle(&mut harness);
    sketch_on(&mut harness, "Top Plane");
    rectangle(&mut harness, (0.0, 0.0), (20.0, 10.0));
    let before = history(&harness);
    let drawn = stored(&mut harness);
    let corner = p(&drawn["entities"][1]["line"]["to"]);

    // Nothing is written while the pointer moves; one step when it is let go.
    drag(&mut harness, corner, (corner.0 + 8.0, corner.1 + 6.0));
    assert_eq!(history(&harness).0, before.0 + 1);
    let label = harness.state().model().sketch_undo_label();
    assert_eq!(label.as_deref(), Some("Move sketch geometry"));
    let moved = stored(&mut harness);
    let lines: Vec<((f64, f64), (f64, f64))> = (0..4)
        .map(|i| {
            let line = &moved["entities"][i]["line"];
            (p(&line["from"]), p(&line["to"]))
        })
        .collect();
    let far = lines[1].1;
    assert!(
        (far.0 - (corner.0 + 8.0)).abs() < 0.5 && (far.1 - (corner.1 + 6.0)).abs() < 0.5,
        "{far:?}"
    );
    // Horizontal, vertical, closed, and still at the origin.
    assert!((lines[0].0.1 - lines[0].1.1).abs() < 1e-9);
    assert!((lines[1].0.0 - lines[1].1.0).abs() < 1e-9);
    assert!((lines[2].0.1 - lines[2].1.1).abs() < 1e-9);
    assert!((lines[3].0.0 - lines[3].1.0).abs() < 1e-9);
    for i in 0..4 {
        let (end, start) = (lines[i].1, lines[(i + 1) % 4].0);
        assert!((end.0 - start.0).abs() < 1e-9 && (end.1 - start.1).abs() < 1e-9);
    }
    assert!(lines[0].0.0.abs() < 1e-9 && lines[0].0.1.abs() < 1e-9);
    assert_eq!(moved["constraints"], drawn["constraints"]);

    // One Ctrl+Z puts it back exactly.
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    settle(&mut harness);
    assert_eq!(history(&harness), before);
    assert_eq!(stored(&mut harness), drawn);
    std::fs::remove_dir_all(&folder).ok();
}

#[test]
fn a_fully_defined_sketch_does_not_move() {
    let folder = empty("drag-fixed", &[]);
    let mut harness = common::harness(Some(folder.clone()), false);
    settle(&mut harness);
    sketch_on(&mut harness, "Top Plane");
    rectangle(&mut harness, (0.0, 0.0), (20.0, 10.0));
    let (part, sketch) = open_sketch(&harness);
    let ids = entity_ids(&stored(&mut harness));
    let model = harness.state_mut().model_mut();
    model
        .apply(collet_ui::actions::Action::run(
            "sketch.add",
            json!({"part": part, "sketch": sketch, "dimensions": [
                {"distance": {"of": [ids[0]]}, "value": "20 mm"},
                {"distance": {"of": [ids[1]]}, "value": "10 mm"}]}),
        ))
        .expect("dimensions");
    settle(&mut harness);
    assert_eq!(
        sketch::contents(harness.state_mut().model_mut())
            .expect("a sketch")
            .definition,
        Definition::Fully
    );
    let before = history(&harness);
    let drawn = stored(&mut harness);
    drag(&mut harness, (20.0, 10.0), (28.0, 16.0));
    assert_eq!(history(&harness), before);
    assert_eq!(stored(&mut harness), drawn);
    std::fs::remove_dir_all(&folder).ok();
}

#[test]
fn dragging_a_whole_line_moves_it_with_its_neighbours() {
    let folder = empty("drag-line", &[]);
    let mut harness = common::harness(Some(folder.clone()), false);
    settle(&mut harness);
    sketch_on(&mut harness, "Front Plane");
    rectangle(&mut harness, (0.0, 0.0), (20.0, 10.0));
    // The top line, held in its middle, pulled up.
    drag(&mut harness, (10.0, 10.0), (10.0, 15.0));
    let moved = stored(&mut harness);
    let top = &moved["entities"][2]["line"];
    assert!((p(&top["from"]).1 - 15.0).abs() < 0.5, "{moved}");
    assert!((p(&top["to"]).1 - 15.0).abs() < 0.5, "{moved}");
    // The bottom stays on the origin.
    assert_eq!(p(&moved["entities"][0]["line"]["from"]), (0.0, 0.0));
    press(&mut harness, Role::Button, "Exit Sketch");
    std::fs::remove_dir_all(&folder).ok();
}

/// `sketch.move` and `sketch.set_construction` as any client calls them.
#[test]
fn the_commands_keep_ids_flags_and_files_unchanged() {
    let folder = empty("commands", &[]);
    let mut session = Session::open(&folder).expect("opens");
    let tree = session
        .run(Actor::Cli, "model.tree", json!({}))
        .expect("a tree");
    let part = tree["parts"][0]["id"].clone();
    let sketch = session
        .run(
            Actor::Cli,
            "feature.create",
            json!({"part": part, "type": "builtin/sketch", "definition": {
                "plane": {"datum": "XY"},
                "entities": [
                    {"id": "e_a", "line": {"from": [0, 0], "to": [10, 0]}},
                    {"id": "e_b", "circle": {"center": [0, 0], "radius": 3}, "construction": true}
                ],
                "constraints": [{"id": "c_h", "horizontal": ["e_a"]}]}}),
        )
        .expect("a sketch")["id"]
        .clone();
    let get = |session: &mut Session| {
        session
            .run(
                Actor::Cli,
                "feature.get",
                json!({"part": part, "id": sketch}),
            )
            .expect("the sketch")["definition"]
            .clone()
    };
    let original = get(&mut session);
    let depth = session.bus().undo_stack().len();

    let moved = session
        .run(
            Actor::Cli,
            "sketch.move",
            json!({"part": part, "sketch": sketch, "entities": [
                {"id": "e_a", "line": {"from": [1, 1], "to": [12, 1]}},
                {"id": "e_b", "circle": {"center": [2, 2], "radius": 4}}]}),
        )
        .expect("moves");
    assert_eq!(moved["moved"], json!(["e_a", "e_b"]));
    let now = get(&mut session);
    assert_eq!(now["entities"][1]["construction"], true);
    assert_eq!(now["entities"][1]["circle"]["radius"], 4);
    assert_eq!(now["constraints"], original["constraints"]);
    assert_eq!(session.bus().undo_stack().len(), depth + 1);

    // A line cannot become a circle, and an unknown id is refused; nothing changes.
    for wrong in [
        json!([{"id": "e_a", "circle": {"center": [0, 0], "radius": 1}}]),
        json!([{"id": "e_zz", "line": {"from": [0, 0], "to": [1, 0]}}]),
        json!([{"id": "e_a", "line": {"from": [0, 0], "to": [1, 0]}, "construction": true}]),
    ] {
        let refused = session.run(
            Actor::Cli,
            "sketch.move",
            json!({"part": part, "sketch": sketch, "entities": wrong}),
        );
        assert!(refused.is_err(), "{wrong}");
    }
    assert_eq!(get(&mut session), now);

    // Construction off and on again: byte-identical to before.
    for (flag, changed) in [
        (false, json!(["e_b"])),
        (false, json!([])),
        (true, json!(["e_b"])),
    ] {
        let done = session
            .run(
                Actor::Cli,
                "sketch.set_construction",
                json!({"part": part, "sketch": sketch, "ids": ["e_b"], "construction": flag}),
            )
            .expect("sets");
        assert_eq!(done["changed"], changed);
        if !flag {
            assert_eq!(get(&mut session)["entities"][1].get("construction"), None);
        }
    }
    assert_eq!(
        serde_json::to_string(&get(&mut session)).expect("text"),
        serde_json::to_string(&now).expect("text")
    );
    session.undo().expect("undo");
    session.undo().expect("undo");
    session.undo().expect("undo");
    assert_eq!(get(&mut session), original);
    session.discard().expect("closes");
    std::fs::remove_dir_all(&folder).ok();
}
