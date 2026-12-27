//! A part that changes after it was mated: the assembly solves again when it is read, and
//! a save stores where the components then are. Runs on the test kernel.

use std::path::{Path, PathBuf};

use collet_app_core::{Actor, KernelChoice, Session};
use serde_json::{Value, json};

fn folder(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "collet-asm-{name}-{}",
        collet_core::IdSource::suffix(&mut collet_core::RandomIds)
    ));
    std::fs::create_dir_all(&path).expect("makes");
    path
}

fn run(session: &mut Session, command: &str, params: Value) -> Value {
    session
        .run(Actor::Cli, command, params.clone())
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

fn open(path: &Path) -> Session {
    let mut session = Session::open(path).expect("opens");
    session.use_kernel(KernelChoice::Mock).expect("mock kernel");
    session
}

/// A `.colletprt` holding one 20 x 10 x `height` block with its corner on the origin.
/// Returns the sketch's and the extrude's ids.
fn block_file(file: &Path, height: &str) -> (String, String) {
    let mut session = Session::create(file, "Block").expect("creates");
    session.use_kernel(KernelChoice::Mock).expect("mock kernel");
    let part = run(&mut session, "part.create", json!({"name": "Block"}))["id"].clone();
    let sketch = run(
        &mut session,
        "feature.create",
        json!({"part": part, "type": "builtin/sketch", "definition": {
            "plane": {"datum": "XY"},
            "entities": [
                {"id": "e_a1", "line": {"from": [0.0, 0.0], "to": [20.0, 0.0]}},
                {"id": "e_a2", "line": {"from": [20.0, 0.0], "to": [20.0, 10.0]}},
                {"id": "e_a3", "line": {"from": [20.0, 10.0], "to": [0.0, 10.0]}},
                {"id": "e_a4", "line": {"from": [0.0, 10.0], "to": [0.0, 0.0]}}
            ]
        }}),
    )["id"]
        .as_str()
        .expect("id")
        .to_owned();
    let extrude = run(
        &mut session,
        "feature.create",
        json!({"part": part, "type": "builtin/extrude",
               "definition": {"profile": {"sketch": sketch}, "depth": height, "operation": "new"}}),
    )["id"]
        .as_str()
        .expect("id")
        .to_owned();
    session.save().expect("saves");
    session.close().expect("closes");
    (sketch, extrude)
}

fn assembly_of(session: &Session) -> String {
    let project = &session.bus().committed().project;
    project
        .assemblies()
        .next()
        .expect("an assembly")
        .id
        .to_string()
}

/// Sets the depth of the block in `file`.
fn deepen(file: &Path, (sketch, extrude): (&str, &str), depth: &str) {
    let mut session = open(file);
    let part = session
        .bus()
        .committed()
        .project
        .parts()
        .next()
        .expect("a part")
        .id
        .to_string();
    run(
        &mut session,
        "feature.edit",
        json!({"part": part, "id": extrude, "definition": {
            "profile": {"sketch": sketch}, "depth": depth, "operation": "new"}}),
    );
    session.save().expect("saves");
    session.close().expect("closes");
}

/// The height the second component of the assembly is shown at, and is stored at.
fn heights(session: &mut Session) -> (f64, f64) {
    let id = assembly_of(session);
    let shown = session
        .assembly_display(&id.parse().expect("id"))
        .expect("shown");
    let stored = run(session, "assembly.get", json!({"assembly": id}));
    (
        shown.state.instances[1].pose.position[2],
        stored["components"][1]["pose"]["position"][2]
            .as_f64()
            .expect("a number"),
    )
}

#[test]
fn a_changed_part_moves_what_is_mated_to_it() {
    let dir = folder("resolve");
    let (base_sketch, base_extrude) = block_file(&dir.join("base.colletprt"), "5 mm");
    let (_, lid_extrude) = block_file(&dir.join("lid.colletprt"), "2 mm");
    let file = dir.join("box.colletasm");
    let mut session = Session::create(&file, "Box").expect("creates");
    session.use_kernel(KernelChoice::Mock).expect("mock kernel");
    let assembly = assembly_of(&session);
    let base = run(
        &mut session,
        "component.insert",
        json!({"assembly": assembly, "path": "base.colletprt"}),
    );
    let lid = run(
        &mut session,
        "component.insert",
        json!({"assembly": assembly, "path": "lid.colletprt"}),
    );
    run(
        &mut session,
        "mate.add",
        json!({"assembly": assembly, "kind": "coincident",
               "a": {"component": [base["id"]], "face": format!("{base_extrude}/cap-end")},
               "b": {"component": [lid["id"]], "face": format!("{lid_extrude}/cap-start")}}),
    );
    session.save().expect("saves");
    let (shown, stored) = heights(&mut session);
    assert!(
        (shown - 5.0).abs() < 1e-6 && (stored - 5.0).abs() < 1e-6,
        "{shown} {stored}"
    );

    // Changed while the assembly is open.
    deepen(
        &dir.join("base.colletprt"),
        (&base_sketch, &base_extrude),
        "40 mm",
    );
    let (shown, _) = heights(&mut session);
    assert!((shown - 40.0).abs() < 1e-6, "{shown}");
    session.close().expect("closes");

    // Changed while it is closed; the save stores what is shown.
    deepen(
        &dir.join("base.colletprt"),
        (&base_sketch, &base_extrude),
        "60 mm",
    );
    let mut session = open(&file);
    let (shown, _) = heights(&mut session);
    assert!((shown - 60.0).abs() < 1e-6, "{shown}");
    session.save().expect("saves");
    let (shown, stored) = heights(&mut session);
    assert!(
        (shown - 60.0).abs() < 1e-6 && (stored - 60.0).abs() < 1e-6,
        "{stored}"
    );
}
