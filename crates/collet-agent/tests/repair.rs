//! The repair request (R6-7): which features need a repair and what the agent is told. The
//! window's recorded repair runs are in `collet-ui/tests/agent_repair.rs`.

use collet_agent::repair;
use collet_app_core::{Actor, KernelChoice, Session};
use serde_json::{Value, json};

fn project(name: &str) -> (std::path::PathBuf, Session) {
    let folder = std::env::temp_dir().join(format!("collet-repair-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let mut session = Session::create(&folder, "Repair").expect("creates");
    session.use_kernel(KernelChoice::Mock).expect("test kernel");
    (folder, session)
}

fn run(session: &mut Session, command: &str, params: Value) -> Value {
    session
        .run(Actor::Cli, command, params)
        .unwrap_or_else(|e| panic!("{command}: {e}"))
}

#[test]
fn a_lost_reference_is_found_and_described() {
    let (folder, mut session) = project("lost");
    let part = run(&mut session, "part.create", json!({"name": "Block"}))["id"].clone();
    let corners = [[0, 0], [20, 0], [20, 20], [0, 20]];
    let lines: Vec<Value> = (0..4)
        .map(|i| {
            json!({"id": format!("e_a{}", i + 1),
                   "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
        })
        .collect();
    let sketch = run(
        &mut session,
        "feature.create",
        json!({"part": part, "type": "builtin/sketch", "name": "Outline",
               "definition": {"plane": {"datum": "XY"}, "entities": lines}}),
    )["id"]
        .clone();
    let extrude = run(
        &mut session,
        "feature.create",
        json!({"part": part, "type": "builtin/extrude", "name": "Block",
               "definition": {"profile": {"sketch": sketch}, "depth": "5 mm"}}),
    )["id"]
        .as_str()
        .expect("id")
        .to_owned();
    // Nothing is broken yet.
    assert!(repair::broken(&session.rebuild()).is_empty());
    assert!(repair::request(&mut session, "p_none", "f_none").is_none());

    // An edge that is not there: the fillet fails (on the test kernel it also has no
    // fillet, but the lost edge is what is reported).
    let fillet = run(
        &mut session,
        "feature.create",
        json!({"part": part, "type": "builtin/fillet", "name": "Round",
               "definition": {"edges": [{"edge": {"between": [
                   format!("{extrude}/side/e_a2"), format!("{extrude}/side/e_zz")]}}],
                   "radius": "1 mm"}}),
    )["id"]
        .as_str()
        .expect("id")
        .to_owned();
    let broken = repair::broken(&session.rebuild());
    assert_eq!(broken.len(), 1, "{broken:?}");
    assert_eq!(broken[0].feature, fillet);
    assert_eq!(broken[0].name, "Round");

    let part = part.as_str().expect("id");
    let text = repair::request(&mut session, part, &fillet).expect("a request");
    assert!(text.contains("`Round`"), "{text}");
    assert!(text.contains(&broken[0].message), "{text}");
    assert!(text.contains("e_zz"), "the definition is in it: {text}");
    assert!(repair::title(&broken[0]).starts_with("Repair Round: "));
    // The rules for the agent are in its system prompt, not in the request.
    assert!(repair::system().contains("This request is a repair"));
    assert!(!text.contains("This request is a repair"));
    // A feature that builds has no repair request shown by the window, but the request
    // can be made for it (the agent then finds nothing wrong).
    assert!(repair::request(&mut session, part, &extrude).is_some());
    session.discard().expect("discards");
    let _ = std::fs::remove_dir_all(&folder);
}
