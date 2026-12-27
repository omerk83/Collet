//! Assemblies through the agent's tools (task 19-3): faces to mate, the mate status that comes
//! with every change, overlaps and broken mates as findings, and one agent per part. Needs
//! OpenCASCADE.

use std::path::PathBuf;

use collet_agent::provider::{
    Message, Provider, ProviderFactory, Reply, Request, Scripted, ScriptedFactory,
};
use collet_agent::team::{PART_BRANCH, Team};
use collet_agent::{ToolLayer, assembly};
use collet_app_core::{KernelChoice, Session};
use serde_json::{Value, json};

struct Project {
    folder: PathBuf,
    session: Session,
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// `None` in a build without the kernel.
fn project(name: &str) -> Option<Project> {
    if !KernelChoice::Occt.available() {
        let required = std::env::var("COLLET_REQUIRE_KERNELS").unwrap_or_default();
        assert!(!required.contains("occt"), "this build has no `occt`");
        eprintln!("skipped: no `occt` kernel");
        return None;
    }
    let folder = std::env::temp_dir().join(format!(
        "collet-agent-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos())
    ));
    let mut session = Session::create(&folder, "Agent test").expect("creates");
    session.use_kernel(KernelChoice::Occt).expect("kernel");
    Some(Project { folder, session })
}

fn call(layer: &ToolLayer, session: &mut Session, name: &str, args: Value) -> Value {
    let result = layer.call(session, name, args);
    assert!(!result.is_error, "{name}: {}", result.value);
    result.value
}

fn id_of(result: &Value) -> String {
    result["result"]["id"].as_str().expect("an id").to_owned()
}

/// A part that is a round pin of diameter 10 and length 20 on XY; returns the part id.
fn pin(layer: &ToolLayer, session: &mut Session, name: &str) -> String {
    let part = id_of(&call(layer, session, "part_create", json!({"name": name})));
    let sketch = id_of(&call(
        layer,
        session,
        "feature_create",
        json!({"part": part, "type": "builtin/sketch", "definition": {
            "plane": {"datum": "XY"},
            "entities": [{"id": "e_c1", "circle": {"center": [0, 0], "radius": 5}}],
        }}),
    ));
    call(
        layer,
        session,
        "feature_create",
        json!({"part": part, "type": "builtin/extrude",
               "definition": {"profile": {"sketch": sketch}, "depth": "20 mm"}}),
    );
    part
}

#[test]
fn an_overlap_is_found_and_a_mate_moves_it_away_using_names() {
    let Some(mut project) = project("asm") else {
        return;
    };
    let session = &mut project.session;
    let layer = ToolLayer::new(session);
    pin(&layer, session, "Pin");
    let made = call(&layer, session, "assembly_create", json!({"name": "Stack"}));
    assert!(
        assembly::findings(session)[0]
            .line
            .contains("no components")
    );
    assert!(
        made["how"]
            .as_str()
            .is_some_and(|h| h.contains("component_faces"))
    );
    // Names go where ids go.
    let insert = |session: &mut Session, z: f64| {
        call(
            &layer,
            session,
            "component_insert",
            json!({"assembly": "Stack", "document": "Pin",
                   "pose": {"position": [0.0, 0.0, z], "rotation": [1.0, 0.0, 0.0, 0.0]}}),
        )
    };
    insert(session, 0.0);
    let second = insert(session, 10.0);
    assert_eq!(second["assembly"]["mates_hold"], true, "{second}");

    let found = assembly::findings(session);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].line.contains("overlap"), "{}", found[0].line);
    assert!(!found[0].line.contains("asked"), "{}", found[0].line);

    let faces = |session: &mut Session, component: &str| {
        call(
            &layer,
            session,
            "component_faces",
            json!({"component": component, "surface": "plane"}),
        )["faces"]
            .as_array()
            .expect("faces")
            .clone()
    };
    let at = |list: &[Value], up: f64| {
        list.iter()
            .find(|f| f["normal"][2] == up)
            .expect("a flat end")["element"]
            .clone()
    };
    let first = faces(session, "Pin<1>");
    let other = faces(session, "Pin<2>");
    assert_eq!(first.len(), 2);
    let mated = call(
        &layer,
        session,
        "mate_add",
        json!({"assembly": "Stack", "kind": "coincident",
               "a": at(&first, 1.0), "b": at(&other, -1.0)}),
    );
    assert_eq!(mated["assembly"]["mates_hold"], true, "{mated}");
    assert_eq!(assembly::findings(session), Vec::new());
    let status = call(&layer, session, "assembly_mate_status", json!({}));
    assert_eq!(status["ok"], true);
    assert_eq!(status["components"][1]["state"], "under_defined");
}

#[test]
fn a_team_builds_each_part_on_its_own_branch_then_assembles() {
    let Some(mut project) = project("team") else {
        return;
    };
    let session = &mut project.session;
    let layer = ToolLayer::new(session);
    let plan = r#"{"parts": [{"name": "Pin", "brief": "a pin"},
                             {"name": "Peg", "brief": "a peg"}], "fit": "side by side"}"#;
    let make =
        |id: &str, name: &str| Reply::call("", &[(id, "part_create", json!({"name": name}))]);
    let scripted = Scripted::new(vec![
        Reply::say(plan),
        make("1", "Pin"),
        Reply::say("Made the pin."),
        make("2", "Peg"),
        Reply::say("Made the peg."),
        Reply::say("Assembled."),
    ]);
    let factory = ScriptedFactory::new();
    factory.push(scripted);
    let mut team = Team::new(factory.make().expect("a provider"));
    let mut history = vec![Message::user("An assembly of a pin and a peg")];
    let tools = layer.agent_tools();
    let mut branched = Vec::new();
    for _ in 0..20 {
        let reply = team
            .complete(
                &Request {
                    system: "system",
                    tools: &tools,
                    messages: &history,
                },
                &mut |_| {},
            )
            .expect("replies");
        history.push(Message {
            role: collet_agent::provider::Role::Assistant,
            content: reply.content.clone(),
        });
        let calls = reply.tool_calls();
        if calls.is_empty() {
            break;
        }
        let mut results = Vec::new();
        for c in calls {
            let result = layer.call(session, &c.name, c.arguments);
            assert!(!result.is_error, "{}: {}", c.name, result.value);
            if c.name == PART_BRANCH {
                branched.push(result.value["branch"].as_str().expect("branch").to_owned());
            }
            results.push(json!({"type": "tool_result", "tool_use_id": c.id,
                                "content": result.value.to_string()}));
        }
        history.push(Message {
            role: collet_agent::provider::Role::User,
            content: results,
        });
    }
    assert_eq!(branched, ["part-pin-1", "part-peg-1"]);
    // Two new parts and nothing that holds them.
    assert!(assembly::unassembled(session, 0).is_some());
    assert!(assembly::unassembled(session, 1).is_none());
    let seen = factory.seen();
    // The planner gets no tools; each part agent starts from its brief alone.
    assert!(seen[0].tools.is_empty());
    assert_eq!(seen[1].messages, 1);
    assert_eq!(seen[3].messages, 1);
    assert_eq!(seen[5].messages, 1);
}
