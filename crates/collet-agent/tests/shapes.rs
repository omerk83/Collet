//! The shape tools make ordinary features whose sizes follow named parameters. Skipped
//! without OpenCASCADE.
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use collet_agent::ToolLayer;
use collet_agent::ollama::Ollama;
use collet_agent::provider::{Message, Request, Role};
use collet_app_core::{KernelChoice, Session};
use serde_json::{Value, json};

struct Project {
    folder: PathBuf,
    session: Session,
    layer: ToolLayer,
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

impl Project {
    fn new(name: &str) -> Option<Project> {
        if !KernelChoice::Occt.available() {
            let required = std::env::var("COLLET_REQUIRE_KERNELS").unwrap_or_default();
            assert!(!required.contains("occt"), "this build has no `occt`");
            return None;
        }
        let folder =
            std::env::temp_dir().join(format!("collet-shapes-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let mut session = Session::create(&folder, "Shapes").expect("creates");
        session.use_kernel(KernelChoice::Occt).expect("kernel");
        let layer = ToolLayer::new(&session);
        Some(Project {
            folder,
            session,
            layer,
        })
    }

    fn call(&mut self, name: &str, args: Value) -> Value {
        let result = self.layer.call(&mut self.session, name, args);
        assert!(!result.is_error, "{name}: {}", result.value);
        result.value
    }

    /// The volume of every body after a rebuild, and whether all features built.
    fn volume(&mut self) -> f64 {
        let report = self.call("rebuild", Value::Null);
        assert_eq!(report["clean"], true, "{report}");
        report["parts"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|p| p["bodies"].as_array().unwrap())
            .map(|b| b["volume"].as_f64().unwrap())
            .sum()
    }
}

fn close(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-6 * b.abs(), "{a} is not {b}");
}

#[test]
fn a_cube_follows_its_parameter() {
    let Some(mut p) = Project::new("cube") else {
        return;
    };
    p.call(
        "set_parameters",
        json!({"part": "Cube", "values": {"side": "25 mm"}}),
    );
    p.call(
        "add_block",
        json!({"part": "Cube", "width": "side", "depth": "side", "height": "side"}),
    );
    close(p.volume(), 15625.0);
    let part = p.call("model_tree", Value::Null)["parts"][0]["id"].clone();
    p.call(
        "parameter_set",
        json!({"part": part, "name": "side", "expr": "40 mm"}),
    );
    close(p.volume(), 64000.0);
}

#[test]
fn a_plate_with_a_hole_keeps_both_sizes_editable() {
    let Some(mut p) = Project::new("hole") else {
        return;
    };
    let made = p.call(
        "add_block",
        json!({"part": "Plate", "width": "60", "depth": 40, "height": "8 mm",
               "anchor": "center"}),
    );
    let part = made["result"]["part"].clone();
    p.call(
        "set_parameters",
        json!({"part": part, "values": "{\"hole_d\": 10}"}),
    );
    // Centred on the origin, a hole off-centre to the left and below.
    p.call(
        "cut_hole",
        json!({"part": part, "diameter": "hole_d", "x": -10, "y": "-5 mm"}),
    );
    let pi = std::f64::consts::PI;
    close(p.volume(), 19200.0 - pi * 25.0 * 8.0);
    p.call(
        "parameter_set",
        json!({"part": part, "name": "hole_d", "expr": "20 mm"}),
    );
    close(p.volume(), 19200.0 - pi * 100.0 * 8.0);
    p.call(
        "parameter_set",
        json!({"part": part, "name": "block_width", "expr": "80 mm"}),
    );
    close(p.volume(), 25600.0 - pi * 100.0 * 8.0);
}

#[test]
fn a_tube_and_a_blind_hole() {
    let Some(mut p) = Project::new("tube") else {
        return;
    };
    let pi = std::f64::consts::PI;
    p.call(
        "add_cylinder",
        json!({"part": "Tube", "diameter": 20, "height": 30, "hole_diameter": 10, "x": 5}),
    );
    close(p.volume(), pi * (100.0 - 25.0) * 30.0);
    p.call(
        "add_block",
        json!({"part": "Base", "width": 30, "depth": 30, "height": 10, "x": -40}),
    );
    p.call(
        "cut_hole",
        json!({"part": "Base", "diameter": 6, "x": -25, "y": 15, "depth": 4}),
    );
    close(p.volume(), pi * 75.0 * 30.0 + 9000.0 - pi * 9.0 * 4.0);
}

#[test]
fn a_refused_call_leaves_nothing_behind() {
    let Some(mut p) = Project::new("refused") else {
        return;
    };
    let before = p.call("model_tree", Value::Null);
    for (tool, args) in [
        (
            "add_block",
            json!({"part": "B", "width": 10, "depth": 10, "height": "tall"}),
        ),
        (
            "add_cylinder",
            json!({"part": "B", "diameter": 5, "height": 5, "hole_diameter": 9}),
        ),
        (
            "cut_hole",
            json!({"part": "B", "diameter": 5, "x": 0, "y": 0}),
        ),
    ] {
        let result = p.layer.call(&mut p.session, tool, args);
        assert!(result.is_error, "{tool}: {}", result.value);
    }
    assert_eq!(p.call("model_tree", Value::Null), before);
}

/// The window runs tools inside the transaction the person accepts or rejects as a whole.
#[test]
fn in_an_open_request_a_failed_shape_is_taken_back() {
    let Some(mut p) = Project::new("open") else {
        return;
    };
    p.session
        .begin(collet_commands::Actor::Agent, "request")
        .unwrap();
    let made = p.layer.call_open(
        &mut p.session,
        "add_block",
        json!({"part": "A", "width": 10, "depth": 10, "height": 10}),
    );
    assert!(!made.is_error, "{}", made.value);
    let before = p.layer.call_open(&mut p.session, "model_tree", Value::Null);
    let failed = p.layer.call_open(
        &mut p.session,
        "cut_hole",
        json!({"part": "A", "diameter": 2, "x": 100, "y": 100}),
    );
    assert!(failed.is_error, "{}", failed.value);
    let after = p.layer.call_open(&mut p.session, "model_tree", Value::Null);
    assert_eq!(after.value, before.value);
    p.session.commit().unwrap();
}

/// The benchmark's L bracket is two joined blocks: eight plane faces, and the legs follow
/// the thickness.
#[test]
fn an_l_bracket_is_two_blocks() {
    let Some(mut p) = Project::new("bracket") else {
        return;
    };
    p.call(
        "set_parameters",
        json!({"part": "Bracket", "values":
            {"width": "50 mm", "height": "40 mm", "thickness": "5 mm", "depth": "30 mm"}}),
    );
    p.call(
        "add_block",
        json!({"part": "Bracket", "width": "width", "depth": "thickness", "height": "depth"}),
    );
    p.call(
        "add_block",
        json!({"part": "Bracket", "width": "thickness", "depth": "height", "height": "depth"}),
    );
    close(p.volume(), 12750.0);
    let report = p.call("rebuild", Value::Null);
    assert_eq!(
        report["parts"][0]["bodies"][0]["surfaces"],
        json!({"plane": 8})
    );
    let part = report["parts"][0]["id"].clone();
    p.call(
        "parameter_set",
        json!({"part": part, "name": "thickness", "expr": "8 mm"}),
    );
    close(p.volume(), 19680.0);
}

/// Blocks that touch or overlap become one body, also when `new` is asked for; blocks apart
/// stay two, and the result says so.
#[test]
fn blocks_that_meet_join_and_blocks_apart_are_reported() {
    let Some(mut p) = Project::new("meet") else {
        return;
    };
    p.call(
        "add_block",
        json!({"part": "B", "width": 50, "depth": 5, "height": 30}),
    );
    let upright = p.call(
        "add_block",
        json!({"part": "B", "width": 5, "depth": 35, "height": 30, "y": 5,
               "operation": "new"}),
    );
    assert_eq!(upright["result"]["bodies"], 1, "{upright}");
    assert!(upright["result"]["note"].is_null(), "{upright}");
    close(p.volume(), 12750.0);
    let report = p.call("rebuild", Value::Null);
    assert_eq!(
        report["parts"][0]["bodies"][0]["surfaces"],
        json!({"plane": 8})
    );
    let apart = p.call(
        "add_block",
        json!({"part": "B", "width": 5, "depth": 5, "height": 5, "x": 100}),
    );
    assert_eq!(apart["result"]["bodies"], 2, "{apart}");
    assert!(
        apart["result"]["note"].to_string().contains("separate"),
        "{apart}"
    );
    close(p.volume(), 12875.0);
}

/// The local server reads the whole prompt again when the tool list changes, which takes a
/// small computer minutes. Making a plate and its drawing keeps one list, a short one.
#[test]
fn the_short_list_stays_the_same_through_a_drawing() {
    let Some(mut p) = Project::new("steady") else {
        return;
    };
    let task: Value = serde_json::from_str(include_str!(
        "../../../bench/agent/drawing-two-hole-plate.json"
    ))
    .unwrap();
    let tools = p.layer.agent_tools();
    let mut history = vec![Message::user(task["prompt"].as_str().unwrap())];
    let list = |history: &[Message]| {
        let request = Request {
            system: "system",
            tools: &tools,
            messages: history,
        };
        Ollama::new("", "m", None)
            .with_short_tools(true)
            .body(&request)["tools"]
            .to_string()
    };
    let first = list(&history);
    assert!(first.len() < 45_000, "{} bytes", first.len());
    let mut part = Value::Null;
    let mut drawing = Value::Null;
    for step in 0..6 {
        let (name, args) = match step {
            0 => ("part_create", json!({"name": "Plate"})),
            1 => (
                "add_block",
                json!({"part": part, "width": 70, "depth": 30, "height": 5}),
            ),
            2 => (
                "cut_hole",
                json!({"part": part, "diameter": 6, "x": 10, "y": 15}),
            ),
            3 => (
                "drawing_create",
                json!({"name": "D", "model": {"document": part}, "paper": "asme-b"}),
            ),
            4 => ("view_add_standard", json!({"drawing": drawing})),
            _ => ("drawing_check", json!({})),
        };
        let result = p.layer.call(&mut p.session, name, args.clone());
        let made = result.value["result"]["id"].clone();
        match step {
            0 => part = made,
            3 => drawing = made,
            _ => {}
        }
        history.push(Message {
            role: Role::Assistant,
            content: vec![json!({"type": "tool_use", "id": name, "name": name, "input": args})],
        });
        history.push(Message {
            role: Role::User,
            content: vec![json!({"type": "tool_result", "tool_use_id": name,
                "is_error": result.is_error, "content": result.value.to_string()})],
        });
        assert_eq!(list(&history), first, "after {name}: {}", result.value);
    }
}

/// The benchmark's drawing: a plate with two holes, the views placed without naming the
/// model or the sheet, and every size dimensioned once in one call.
#[test]
fn one_call_dimensions_every_size_of_a_plate_with_holes() {
    let Some(mut p) = Project::new("dims") else {
        return;
    };
    let part = p.call("part_create", json!({"name": "Plate"}))["result"]["id"].clone();
    p.call(
        "set_parameters",
        json!({"part": part, "values": {"length": "70 mm", "width": "30 mm",
            "thickness": "5 mm", "hole_d": "6 mm", "hole_edge": "10 mm"}}),
    );
    p.call(
        "add_block",
        json!({"part": part, "width": "length", "depth": "width", "height": "thickness"}),
    );
    for x in ["hole_edge", "length - hole_edge"] {
        p.call(
            "cut_hole",
            json!({"part": part, "diameter": "hole_d", "x": x, "y": "width / 2"}),
        );
    }
    let drawing =
        p.call("drawing_create", json!({"name": "D", "paper": "asme-b"}))["result"]["id"].clone();
    // Asked for on the title block: the views go where they are clear of it.
    let views = p.call(
        "view_add_standard",
        json!({"drawing": drawing, "position": [330, 60]}),
    );
    assert!(
        views["next"].to_string().contains("dimension_part"),
        "{views}"
    );
    let done = p.call("dimension_part", json!({}));
    assert_eq!(done["result"]["still_missing"], json!([]), "{done}");
    let check = p.call("drawing_check", json!({}));
    assert_eq!(check["missing"], json!([]), "{check}");
    assert_eq!(check["doubled"], json!([]), "{check}");
    assert_eq!(check["lost"], json!([]), "{check}");
    assert_eq!(check["layout"], json!([]), "{check}");
    assert_eq!(check["complete"], true, "{check}");
}
