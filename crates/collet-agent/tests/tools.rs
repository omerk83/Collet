//! The tool layer on the test kernel.

use std::path::PathBuf;

use collet_agent::{ToolLayer, compact_report, tool_name};
use collet_app_core::{KernelChoice, Session};
use serde_json::{Value, json};

struct Project {
    folder: PathBuf,
    session: Option<Session>,
}

impl Project {
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!(
            "collet-agent-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.subsec_nanos())
        ));
        let _ = std::fs::remove_dir_all(&folder);
        let mut session = Session::create(&folder, "Agent test").expect("creates");
        session.use_kernel(KernelChoice::Mock).expect("test kernel");
        Self {
            folder,
            session: Some(session),
        }
    }

    fn session(&mut self) -> &mut Session {
        self.session.as_mut().expect("open")
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        if let Some(session) = self.session.take() {
            let _ = session.discard();
        }
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn call(layer: &ToolLayer, session: &mut Session, name: &str, args: Value) -> Value {
    let result = layer.call(session, name, args);
    assert!(!result.is_error, "{name}: {}", result.value);
    result.value
}

/// A square sketch of side `side` on XY, as `feature_create` takes it.
fn square(part: &str, side: &str) -> Value {
    json!({
        "part": part,
        "type": "builtin/sketch",
        "name": "Base",
        "definition": {
            "plane": {"datum": "XY"},
            "entities": [
                {"id": "e_a1", "line": {"from": [0, 0], "to": [20, 0]}},
                {"id": "e_a2", "line": {"from": [20, 0], "to": [20, 20]}},
                {"id": "e_a3", "line": {"from": [20, 20], "to": [0, 20]}},
                {"id": "e_a4", "line": {"from": [0, 20], "to": [0, 0]}},
            ],
            "constraints": [
                {"id": "c_j1", "coincident": ["e_a1.end", "e_a2.start"]},
                {"id": "c_j2", "coincident": ["e_a2.end", "e_a3.start"]},
                {"id": "c_j3", "coincident": ["e_a3.end", "e_a4.start"]},
                {"id": "c_j4", "coincident": ["e_a4.end", "e_a1.start"]},
                {"id": "c_h1", "horizontal": ["e_a1"]},
                {"id": "c_h2", "horizontal": ["e_a3"]},
                {"id": "c_v1", "vertical": ["e_a2"]},
                {"id": "c_v2", "vertical": ["e_a4"]},
                {"id": "c_o", "coincident": ["origin", "e_a1.start"]},
            ],
            "dimensions": [
                {"id": "c_w", "distance": {"of": ["e_a1"]}, "value": side},
                {"id": "c_h", "distance": {"of": ["e_a2"]}, "value": side},
            ],
        },
    })
}

/// The "block" scenario: a part, a parameter, a sketch and an extrude. Returns the part id
/// and the result of the extrude.
fn block(layer: &ToolLayer, session: &mut Session) -> (String, Value) {
    let part = call(layer, session, "part_create", json!({"name": "Block"}));
    let part = part["result"]["id"].as_str().expect("part id").to_owned();
    call(
        layer,
        session,
        "parameter_set",
        json!({"part": part, "name": "side", "expr": "20 mm"}),
    );
    let sketch = call(layer, session, "feature_create", square(&part, "side"));
    let sketch = sketch["result"]["id"]
        .as_str()
        .expect("sketch id")
        .to_owned();
    let extrude = call(
        layer,
        session,
        "feature_create",
        json!({"part": part, "type": "builtin/extrude",
               "definition": {"profile": {"sketch": sketch}, "depth": "side"}}),
    );
    (part, extrude)
}

fn volumes(rebuild: &Value) -> Vec<f64> {
    rebuild["parts"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|p| p["bodies"].as_array().into_iter().flatten())
        .filter_map(|b| b["volume"].as_f64())
        .collect()
}

#[test]
fn every_command_is_a_tool_with_a_schema() {
    let mut project = Project::new("list");
    let layer = ToolLayer::new(project.session());
    let registry = collet_app_core::registry();
    let mut count = 0;
    for command in registry.commands() {
        count += 1;
        let tool = layer
            .tool(&tool_name(&command.id))
            .unwrap_or_else(|| panic!("no tool for `{}`", command.id));
        assert!(!tool.name.contains('.'), "{}", tool.name);
        assert_eq!(tool.input_schema["type"], "object", "{}", tool.name);
        assert!(tool.input_schema.get("$schema").is_none());
        assert!(!tool.description.is_empty());
        assert_eq!(
            tool.mutating,
            command.kind != collet_app_core::CommandKind::Query
        );
    }
    assert!(count >= 15, "the registry has its commands");
    for extra in [
        "rebuild",
        "undo",
        "redo",
        "save",
        "feature_schema",
        "mass_properties",
        "view_picture",
        "section_picture",
        "selection",
        "measure",
        "script_feature_write",
        "step_faces",
        "step_compare",
        "component_faces",
        "drawing_check",
        "design_review",
        "dimension_part",
        "frame_from_loads",
        "set_parameters",
        "add_block",
        "add_cylinder",
        "cut_hole",
    ] {
        let tool = layer.tool(extra).unwrap_or_else(|| panic!("no `{extra}`"));
        assert_eq!(tool.input_schema["type"], "object");
    }
    assert_eq!(layer.tools().len(), count + 22);
    let mut names: Vec<&str> = layer.tools().iter().map(|t| t.name.as_str()).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), layer.tools().len(), "tool names are unique");
}

#[test]
fn block_scenario_gives_8000_cubic_millimetres() {
    let mut project = Project::new("block");
    let mut layer = ToolLayer::new(project.session());
    layer.set_origin("mcp/test");
    let session = project.session();
    let (part, extrude) = block(&layer, session);

    // The mutation's result ends with the rebuild status.
    let keys: Vec<&String> = extrude.as_object().expect("object").keys().collect();
    assert_eq!(keys.last().map(|k| k.as_str()), Some("rebuild"));
    assert_eq!(extrude["saved"], true);
    let rebuild = &extrude["rebuild"];
    assert_eq!(rebuild["clean"], true, "{rebuild}");
    let features = rebuild["parts"][0]["features"]
        .as_array()
        .expect("features");
    assert_eq!(features.len(), 2);
    assert!(features.iter().all(|f| f["status"] == "built"), "{rebuild}");
    assert_eq!(features[0]["sketch"]["degrees_of_freedom"], 0);
    let v = volumes(rebuild);
    assert_eq!(v.len(), 1);
    assert!((v[0] - 8000.0).abs() < 1e-6, "{v:?}");

    // The model tree lists what was made.
    let tree = call(&layer, session, "model_tree", json!({}));
    let text = tree.to_string();
    assert!(text.contains(&part), "{tree}");
    assert!(text.contains("builtin/extrude"), "{tree}");
    assert!(text.contains("side"), "{tree}");

    // The explicit rebuild agrees, and so does mass_properties.
    let report = call(&layer, session, "rebuild", Value::Null);
    assert!((volumes(&report)[0] - 8000.0).abs() < 1e-6);
    let mass = call(
        &layer,
        session,
        "mass_properties",
        json!({"part": part, "density": 7.85}),
    );
    let total = &mass["parts"][0]["total"];
    assert!((total["volume"].as_f64().expect("volume") - 8000.0).abs() < 1e-6);
    assert!((total["area"].as_f64().expect("area") - 2400.0).abs() < 1e-6);
    assert!((total["mass_g"].as_f64().expect("mass") - 62.8).abs() < 1e-9);
    let centre = total["centre_of_mass"].as_array().expect("centre");
    for (c, want) in centre.iter().zip([10.0, 10.0, 10.0]) {
        assert!((c.as_f64().expect("number") - want).abs() < 1e-6, "{mass}");
    }

    // Each call was one undo step, labelled with where it came from.
    let undo = session.bus().undo_stack();
    assert_eq!(undo.len(), 4);
    assert!(
        undo.iter().all(|e| e.label.ends_with("[mcp/test]")),
        "{undo:?}"
    );

    // Changing the parameter changes the volume, in the same result.
    let changed = call(
        &layer,
        session,
        "parameter_set",
        json!({"part": part, "name": "side", "expr": "10 mm"}),
    );
    assert!((volumes(&changed["rebuild"])[0] - 1000.0).abs() < 1e-6);
    let undone = call(&layer, session, "undo", Value::Null);
    assert!((volumes(&undone["rebuild"])[0] - 8000.0).abs() < 1e-6);
    let redone = call(&layer, session, "redo", Value::Null);
    assert!((volumes(&redone["rebuild"])[0] - 1000.0).abs() < 1e-6);
}

#[test]
fn every_change_is_on_disk_at_once() {
    let mut project = Project::new("disk");
    let layer = ToolLayer::new(project.session());
    let (_, extrude) = block(&layer, project.session());
    let id = extrude["result"]["id"].as_str().expect("id").to_owned();
    assert!(!project.session().is_dirty());
    let mut reopened = Session::open(&project.folder).expect("opens");
    let tree = reopened
        .run(collet_app_core::Actor::Cli, "model.tree", Value::Null)
        .expect("tree");
    assert!(
        tree.to_string().contains(&id),
        "the extrude is in the files"
    );
    reopened.discard().expect("discards");
}

#[test]
fn an_invalid_call_is_an_error_result_and_changes_nothing() {
    let mut project = Project::new("invalid");
    let layer = ToolLayer::new(project.session());
    let (part, _) = block(&layer, project.session());
    let session = project.session();
    let digest = session.bus().digest().to_owned();
    let steps = session.bus().undo_stack().len();

    let bad = [
        (
            "feature_create",
            json!({"part": part, "type": "builtin/extrude",
                                  "definition": {"profile": {"sketch": "f_nothere"}, "depth": "1 mm", "operation": "melt"}}),
        ),
        ("feature_create", json!({"part": part, "definition": {}})),
        (
            "feature_create",
            json!({"part": "d_nothere", "type": "builtin/sketch"}),
        ),
        ("feature_delete", json!({"part": part, "id": "f_nothere"})),
        ("parameter_set", json!({"part": part, "name": "side"})),
        ("part_rename", json!({"part": "d_nothere", "name": "X"})),
        ("no_such_tool", json!({})),
        ("feature_schema", json!({"type": "builtin/nothing"})),
        ("mass_properties", json!({"density": -1})),
    ];
    for (name, args) in bad {
        let result = layer.call(session, name, args);
        assert!(result.is_error, "{name} should fail: {}", result.value);
        assert!(
            result.value["error"]
                .as_str()
                .is_some_and(|m| !m.is_empty()),
            "{name}: {}",
            result.value
        );
        assert_eq!(
            session.bus().digest(),
            digest,
            "{name} changed the document"
        );
        assert_eq!(session.bus().undo_stack().len(), steps);
        assert!(
            session.bus().open_label().is_none(),
            "{name} left a transaction"
        );
    }
    // Redo with nothing to redo is an error result too.
    assert!(layer.call(session, "redo", Value::Null).is_error);
}

#[test]
fn feature_schema_describes_each_type() {
    let mut project = Project::new("schema");
    let layer = ToolLayer::new(project.session());
    let session = project.session();
    let list = call(&layer, session, "feature_schema", json!({}));
    let types: Vec<&str> = list["types"]
        .as_array()
        .expect("types")
        .iter()
        .filter_map(|t| t["type"].as_str())
        .collect();
    for wanted in [
        "builtin/sketch",
        "builtin/extrude",
        "builtin/fillet",
        "builtin/chamfer",
    ] {
        assert!(types.contains(&wanted), "{types:?}");
    }
    let extrude = call(
        &layer,
        session,
        "feature_schema",
        json!({"type": "builtin/extrude"}),
    );
    let definition = &extrude["definition"];
    assert_eq!(definition["type"], "object");
    let required = definition["required"].as_array().expect("required");
    assert!(required.contains(&json!("profile")), "{extrude}");
    assert!(required.contains(&json!("depth")), "{extrude}");
    assert_eq!(
        definition["properties"]["operation"]["enum"],
        json!(["new", "join", "cut", "intersect"])
    );
    let fillet = call(
        &layer,
        session,
        "feature_schema",
        json!({"type": "builtin/fillet"}),
    );
    assert_eq!(fillet["definition"]["properties"]["edges"]["type"], "array");
    let sketch = call(
        &layer,
        session,
        "feature_schema",
        json!({"type": "builtin/sketch"}),
    );
    assert!(
        sketch["definition"]
            .as_str()
            .is_some_and(|s| s.contains("coincident"))
    );
}

#[test]
fn a_feature_error_comes_back_in_the_rebuild_status() {
    let mut project = Project::new("error");
    let layer = ToolLayer::new(project.session());
    let (part, extrude) = block(&layer, project.session());
    let session = project.session();
    let extrude = extrude["result"]["id"].as_str().expect("id").to_owned();
    // A fillet on edges that do not exist: the command is accepted, the build is not.
    let result = call(
        &layer,
        session,
        "feature_create",
        json!({"part": part, "type": "builtin/fillet", "definition": {
            "edges": [{"edge": {"between": [format!("{extrude}/side/e_zz"), format!("{extrude}/cap-end")]}}],
            "radius": "1 mm"}}),
    );
    let rebuild = &result["rebuild"];
    assert_eq!(rebuild["clean"], false, "{rebuild}");
    let last = rebuild["parts"][0]["features"]
        .as_array()
        .and_then(|f| f.last())
        .expect("feature");
    assert_eq!(last["status"], "error", "{rebuild}");
    assert!(last["message"].as_str().is_some_and(|m| !m.is_empty()));
}

#[test]
fn compact_report_leaves_out_sketch_geometry() {
    let mut project = Project::new("compact");
    let layer = ToolLayer::new(project.session());
    block(&layer, project.session());
    let full = project.session().rebuild();
    let compact = compact_report(&full);
    assert!(full.to_string().contains("\"entities\""));
    assert!(!compact.to_string().contains("\"entities\""));
    assert!(compact.to_string().len() < full.to_string().len());
}

#[test]
fn the_window_layer_leaves_saving_to_the_person() {
    let mut project = Project::new("window");
    let layer = ToolLayer::for_window(project.session());
    assert!(!layer.saves());
    let undo = layer.tool("undo").expect("undo");
    assert!(!undo.description.contains("saves"), "{}", undo.description);
    let part = call(
        &layer,
        project.session(),
        "part_create",
        json!({"name": "A"}),
    );
    assert_eq!(part["saved"], false);
    assert!(project.session().is_dirty(), "nothing written");
    let undone = call(&layer, project.session(), "undo", Value::Null);
    assert_eq!(undone["saved"], false);
    assert!(!project.session().is_dirty(), "back at the files");
}

const SLOT: &str = r#"import { defineFeature, length } from "collet";
export default defineFeature({
  id: "block",
  name: "Block",
  params: { side: length({ default: "10 mm", label: "Side" }), height: length({ default: "5 mm" }) },
  build(ctx, p) {
    const sk = ctx.sketch(ctx.planeXY());
    sk.rect(p.side.mm, p.side.mm);
    ctx.extrude(sk, { depth: p.height.mm, op: "new" });
  },
});
"#;

#[test]
fn a_script_is_written_then_placed_like_any_feature() {
    let mut project = Project::new("script-write");
    let layer = ToolLayer::new(project.session());
    assert!(layer.tool("script_feature_write").is_some());
    let session = project.session();
    let part = call(&layer, session, "part_create", json!({"name": "P"}))["result"]["id"]
        .as_str()
        .expect("an id")
        .to_owned();

    // A broken file is reported with its line and is not a feature type.
    let bad = layer.call(
        session,
        "script_feature_write",
        json!({"name": "block.ts", "source": "import { defineFeature } from \"collet\";\nexport default defineFeature({ id: ;\n"}),
    );
    assert!(bad.is_error, "{}", bad.value);
    assert!(
        bad.value.to_string().contains("block.ts:2"),
        "{}",
        bad.value
    );
    // A name that leaves the folder is refused.
    let escape = layer.call(
        session,
        "script_feature_write",
        json!({"name": "../x.ts", "source": SLOT}),
    );
    assert!(escape.is_error);

    // The good one answers with the type and its inputs.
    let ok = call(
        &layer,
        session,
        "script_feature_write",
        json!({"name": "block.ts", "source": SLOT}),
    );
    assert_eq!(ok["type"], "script/project/block@1");
    assert!(ok["schema"].to_string().contains("side"), "{ok}");
    let types = call(&layer, session, "feature_schema", json!({}));
    assert!(types.to_string().contains("script/project/block@1"));

    let made = call(
        &layer,
        session,
        "feature_create",
        json!({"part": part, "type": "script/project/block@1", "name": "Block",
               "definition": {"side": "20 mm", "height": "3 mm"}}),
    );
    let status = made["rebuild"].to_string();
    assert!(status.contains("built"), "{status}");
    assert!(status.contains("1200"), "{status}");

    // Writing a second file that declares the same id returns the clash error.
    let clash = layer.call(
        session,
        "script_feature_write",
        json!({"name": "other.ts", "source": SLOT}),
    );
    assert!(clash.is_error, "{}", clash.value);
    assert!(
        clash
            .value
            .to_string()
            .contains("scripts/block.ts and scripts/other.ts both declare id 'block'; rename one"),
        "{}",
        clash.value
    );
}

#[test]
fn web_tools_exist_only_when_switched_on() {
    let mut project = Project::new("web");
    let off = ToolLayer::for_window(project.session());
    assert!(off.tool("web_search").is_none() && off.tool("web_fetch").is_none());
    let on =
        ToolLayer::for_window(project.session()).with_web(collet_agent::web::WebConfig::default());
    assert!(on.tool("web_search").is_some_and(|t| !t.mutating));
    assert!(on.tool("web_fetch").is_some_and(|t| !t.mutating));
    assert!(on.agent_tools().iter().any(|t| t.name == "web_fetch"));
    // Without the switch the call is unknown; with it a private address is refused.
    let r = off.call(
        project.session(),
        "web_fetch",
        json!({"url": "https://example.com"}),
    );
    assert!(r.is_error);
    let r = on.call(
        project.session(),
        "web_fetch",
        json!({"url": "http://127.0.0.1:11434/"}),
    );
    assert!(
        r.is_error && r.value.to_string().contains("refused"),
        "{}",
        r.value
    );
    let r = on.call(project.session(), "web_search", json!({"query": "  "}));
    assert!(r.is_error);
}

#[test]
fn what_small_models_write_is_taken_for_what_it_means() {
    let mut project = Project::new("lenient");
    let session = project.session();
    let layer = ToolLayer::new(session);
    call(&layer, session, "part_create", json!({"name": "Plate"}));
    call(
        &layer,
        session,
        "parameter_set",
        json!({"part": "Plate", "name": "d", "expr": "10 mm"}),
    );
    // The part by name, the plane as a word, ids of the wrong shape, a size as a string and
    // as an expression.
    let made = call(
        &layer,
        session,
        "feature_create",
        json!({"part": "Plate", "type": "builtin/sketch", "name": "Round",
            "definition": {"plane": {"plane": "XY"},
                "entities": [
                    {"id": "circle1", "circle": {"center": ["0 mm", 0], "radius": "d / 2"}},
                    {"id": "line1", "line": {"from": [20, 0], "to": ["30 mm", 0]},
                     "construction": true}],
                "constraints": [{"id": "D1", "horizontal": ["line1"]}]}}),
    );
    let notes = made["adjusted"].to_string();
    assert!(notes.contains("datum"), "{notes}");
    assert!(notes.contains("e_circle1"), "{notes}");
    let sketch = made["result"]["id"].as_str().expect("id").to_owned();
    let part = call(&layer, session, "model_tree", json!({}))["parts"][0]["id"].clone();
    let definition = call(
        &layer,
        session,
        "feature_get",
        json!({"part": part, "id": sketch}),
    )["definition"]
        .clone();
    assert_eq!(definition["plane"], json!({"datum": "XY"}));
    assert_eq!(definition["entities"][0]["circle"]["radius"], json!(5.0));
    assert_eq!(
        definition["constraints"][0]["horizontal"],
        json!(["e_line1"])
    );
    let dimension = &definition["dimensions"][0];
    assert_eq!(dimension["radius"], json!({"of": ["e_circle1"]}));
    assert_eq!(dimension["value"], "d / 2");
    // A sketch by name.
    let extrude = call(
        &layer,
        session,
        "feature_create",
        json!({"part": "Plate", "type": "builtin/extrude",
            "definition": {"profile": {"sketch": "Round"}, "depth": "d", "operation": "new"}}),
    );
    // The test kernel has no circles, so only the reference is checked.
    assert!(
        extrude["adjusted"].to_string().contains(&sketch),
        "{extrude}"
    );
}

#[test]
fn a_refused_feature_says_what_to_send() {
    let mut project = Project::new("hint");
    let session = project.session();
    let layer = ToolLayer::new(session);
    call(&layer, session, "part_create", json!({"name": "Plate"}));
    let tree = layer.call(session, "model_tree", json!({}));
    assert!(tree.value["planes"].to_string().contains("datum"));
    for definition in [
        json!({}),
        json!({"plane": "top"}),
        json!({"plane": {"plane": "f_1"}}),
    ] {
        let result = layer.call(
            session,
            "feature_create",
            json!({"part": "Plate", "type": "builtin/sketch", "definition": definition}),
        );
        assert!(result.is_error);
        let send = result.value["send"].as_str().expect("an example");
        assert!(send.contains(r#"{"datum": "XY"}"#), "{send}");
    }
    let lines = layer.call(
        session,
        "sketch_add",
        json!({"part": "Plate", "sketch": "f_sketch1", "entities": []}),
    );
    assert!(lines.is_error);
    assert!(
        lines.value["sketches"]
            .to_string()
            .contains("no sketch yet")
    );
    let result = layer.call(
        session,
        "feature_create",
        json!({"part": "Plate", "type": "builtin/extrude", "definition": {"offset": 0}}),
    );
    assert!(result.is_error);
    assert!(
        result.value["send"]["properties"]["depth"].is_object(),
        "{}",
        result.value
    );
}

#[test]
fn the_slips_of_the_local_runs_are_taken() {
    let mut project = Project::new("slips");
    let session = project.session();
    let layer = ToolLayer::new(session);
    call(&layer, session, "part_create", json!({"name": "Plate"}));
    // Constraints as text, two of one id, `fix` without `at`, an `id` inside the shape.
    let made = call(
        &layer,
        session,
        "feature_create",
        json!({"part": "Plate", "type": "builtin/sketch", "name": "Sketch1",
            "definition": {"plane": {"datum": "XY"},
                "entities": [{"line": {"id": "e_a1", "from": [0, 0], "to": [20, 0]}}],
                "constraints": "[{\"id\": \"c_1\", \"horizontal\": [\"e_a1\"]}, {\"id\": \"c_1\", \"fix\": [\"e_a1.start\"]}]"}}),
    );
    let notes = made["adjusted"].to_string();
    assert!(notes.contains("the second `c_1`"), "{notes}");
    assert!(notes.contains("`fix` holds"), "{notes}");
    let sketch = made["result"]["id"].as_str().expect("id").to_owned();
    // The sketch under `sketch`, by a name written another way.
    let extrude = layer.call(
        session,
        "feature_create",
        json!({"part": "Plate", "type": "builtin/extrude",
            "definition": {"sketch": "sketch_1", "depth": "5 mm", "operation": "new"}}),
    );
    let notes = extrude.value["adjusted"].to_string();
    assert!(notes.contains(&sketch), "{}", extrude.value);
    // A radius that names a parameter nobody made.
    let circle = layer.call(
        session,
        "sketch_add",
        json!({"part": "Plate", "sketch": "Sketch1",
            "entities": [{"id": "e_c1", "circle": {"center": [5, 5], "radius": "hole_d / 2"}}]}),
    );
    assert!(circle.is_error);
    let why = circle.value["error"].as_str().expect("why");
    assert!(
        why.contains("hole_d") && why.contains("parameter_set"),
        "{why}"
    );
}

#[test]
fn the_slips_of_the_latest_runs_are_taken() {
    let mut project = Project::new("latest");
    let session = project.session();
    let layer = ToolLayer::new(session);
    call(&layer, session, "part_create", json!({"name": "Plate"}));
    call(
        &layer,
        session,
        "parameter_set",
        json!({"part": "Plate", "name": "side", "expr": "20 mm"}),
    );
    let none = layer.call(
        session,
        "sketch_add",
        json!({"part": "Plate", "sketch": "f_sketch1", "entities": []}),
    );
    assert!(none.value["sketches"].to_string().contains("no sketch yet"));
    let made = call(
        &layer,
        session,
        "feature_create",
        json!({"part": "Plate", "type": "builtin/sketch", "name": "Base",
            "definition": {"plane": {"datum": "XY"},
                "entities": [{"id": "e_a1", "line": {"from": [0, 0], "to": [20, 0]}}],
                "constraints": [
                    {"id": "c_1", "horizontal": "e_a1"},
                    {"id": "c_2", "fix": {"of": ["e_a1.start"], "at": [0, 0]}}],
                "dimensions": [{"id": "c_3", "distance": {"of": "e_a1", "value": "20 mm"}}]}}),
    );
    assert!(
        made["adjusted"].to_string().contains("takes a list"),
        "{made}"
    );
    // A made-up id is the only sketch; `distance` and `normal` are what they mean.
    let extrude = layer.call(
        session,
        "feature_create",
        json!({"part": "Plate", "type": "builtin/extrude",
            "definition": {"profile": {"sketch": "sketch_plate_base"}, "distance": "5 mm",
                "direction": "normal", "operation": "new"}}),
    );
    let notes = extrude.value["adjusted"].to_string();
    assert!(
        notes.contains("Base") && notes.contains("`depth`"),
        "{}",
        extrude.value
    );
    assert!(notes.contains("forward"), "{notes}");
    if !extrude.is_error {
        assert!(
            extrude.value["next"].to_string().contains("side"),
            "{}",
            extrude.value
        );
    }
    let missing = layer.call(
        session,
        "sketch_add",
        json!({"part": "Plate", "sketch": "Base",
            "constraints": [{"id": "c_9", "horizontal": ["e_1"]}]}),
    );
    assert!(
        missing.value["entities_sent"].is_array(),
        "{}",
        missing.value
    );
}

#[test]
fn a_sketch_without_ids_or_wrapped_once_more_is_taken() {
    let mut project = Project::new("ids");
    let session = project.session();
    let layer = ToolLayer::new(session);
    call(&layer, session, "part_create", json!({"name": "Plate"}));
    let made = call(
        &layer,
        session,
        "feature_create",
        json!({"part": "Plate", "type": "builtin/sketch",
            "definition": "{\"sketch\": {\"plane\": \"XY\", \"entities\": [{\"line\": {\"from\": [0, 0], \"to\": [20, 0]}}, {\"line\": {\"from\": [20, 0], \"to\": [20, 9]}}], \"constraints\": [{\"coincident\": [\"e_1.end\", \"e_2.start\"]}], \"dimensions\": [{\"distance\": {\"of\": [\"e_1\"], \"at\": [1, 2]}, \"value\": \"20 mm\"}]}}"}),
    );
    let notes = made["adjusted"].to_string();
    assert!(notes.contains("without `id` is `e_2`"), "{notes}");
    let sketch = made["result"]["id"].as_str().expect("id").to_owned();
    let extrude = layer.call(
        session,
        "feature_create",
        json!({"part": "Plate", "type": "builtin/extrude",
            "definition": {"profile": {"sketch": sketch}, "depth": "5 mm",
                "both_sides": true, "operation": "new"}}),
    );
    assert!(
        extrude.value["adjusted"].to_string().contains("symmetric"),
        "{}",
        extrude.value
    );
}

/// The forms of the r8 laptop runs: `fix` as an object, a point named where `at` takes two
/// numbers, a drawing's `model` as text and a drawing named where an id goes.
#[test]
fn the_slips_of_the_bracket_and_drawing_runs_are_taken() {
    let mut project = Project::new("r8");
    let layer = ToolLayer::new(project.session());
    let session = project.session();
    let part =
        call(&layer, session, "part_create", json!({"name": "Bracket"}))["result"]["id"].clone();
    let sketch = call(
        &layer,
        session,
        "feature_create",
        json!({"part": part, "type": "builtin/sketch", "definition": {
            "plane": {"datum": "XY"},
            "entities": [{"id": "e_a", "line": {"from": [0, 0], "to": [10, 0]}},
                         {"id": "e_b", "line": {"from": [0, 0], "to": [0, 10]}}],
            "constraints": [
                {"id": "c_1", "fix": {"entity": "e_a.start", "at": [0, 0]}},
                {"id": "c_2", "fix": ["e_b.start"], "at": "origin"},
                {"id": "c_3", "horizontal": ["e_a"], "at": "e_a.start"},
            ],
        }}),
    );
    assert!(sketch["result"]["id"].is_string(), "{sketch}");
    let stored = call(
        &layer,
        session,
        "feature_get",
        json!({"part": part, "id": sketch["result"]["id"]}),
    )
    .to_string();
    assert!(
        stored.contains(r#""coincident":["origin","e_b.start"]"#),
        "{stored}"
    );

    let drawing = call(
        &layer,
        session,
        "drawing_create",
        json!({"name": "Sheet A", "model": format!("{{\"document\":{part}}}"), "paper": "asme-b"}),
    );
    assert!(drawing["result"]["id"].is_string(), "{drawing}");
    let by_name = call(
        &layer,
        session,
        "drawing_create",
        json!({"name": "Sheet B", "model": "Bracket", "paper": "asme-b"}),
    );
    assert!(by_name["result"]["id"].is_string(), "{by_name}");
    let deleted = call(
        &layer,
        session,
        "drawing_delete",
        json!({"drawing": "Sheet A"}),
    );
    assert!(deleted["error"].is_null(), "{deleted}");
}

/// The forms of the r9 laptop runs: a part's name for `mass_properties`, a material without
/// a name, an extrude input beside `id`, and dimensions keyed by their ids.
#[test]
fn the_slips_of_the_assembly_and_second_bracket_runs_are_taken() {
    let mut project = Project::new("r9");
    let layer = ToolLayer::new(project.session());
    let session = project.session();
    call(&layer, session, "part_create", json!({"name": "L Bracket"}));
    let sketch = call(
        &layer,
        session,
        "feature_create",
        json!({"part": "L Bracket", "type": "builtin/sketch", "definition": {
            "plane": {"datum": "XY"},
            "entities": {"e_c": {"circle": {"center": [0, 0], "radius": 5}}},
            "dimensions": {"c_d": {"diameter": {"of": ["e_c"]}, "value": "10 mm"}},
        }}),
    );
    assert!(sketch["result"]["id"].is_string(), "{sketch}");
    let extrude = call(
        &layer,
        session,
        "feature_create",
        json!({"part": "L Bracket", "type": "builtin/extrude", "definition": {
            "profile": {"sketch": sketch["result"]["id"]}, "depth": "5 mm",
            "operation": "new"}}),
    );
    let edited = call(
        &layer,
        session,
        "feature_edit",
        json!({"part": "L Bracket", "id": extrude["result"]["id"], "direction": "reverse"}),
    );
    assert!(edited["adjusted"].to_string().contains("`set`"), "{edited}");
    let material = call(
        &layer,
        session,
        "material_set",
        json!({"part": "L Bracket", "density": 7.85}),
    );
    assert!(
        material["adjusted"].to_string().contains("Custom"),
        "{material}"
    );
    call(
        &layer,
        session,
        "mass_properties",
        json!({"part": "L Bracket"}),
    );
}
