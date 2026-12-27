//! Assembly documents through the session: links between files, saving, and mates solved on
//! real part geometry (ADR-0048 to ADR-0051). Runs on the test kernel.

use std::path::{Path, PathBuf};

use collet_app_core::{Actor, KernelChoice, MateOutcome, ProblemKind, Session};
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

#[test]
fn an_assembly_of_two_files_mates_saves_and_reopens_identically() {
    let dir = folder("mate");
    let (_, extrude) = block_file(&dir.join("base.colletprt"), "5 mm");
    block_file(&dir.join("lid.colletprt"), "2 mm");

    let file = dir.join("box.colletasm");
    let mut session = Session::create(&file, "Box").expect("creates");
    session.use_kernel(KernelChoice::Mock).expect("mock kernel");
    let assembly = assembly_of(&session);
    let base = run(
        &mut session,
        "component.insert",
        json!({"assembly": assembly, "path": "base.colletprt"}),
    );
    assert_eq!(base["name"], "Block<1>");
    let lid = run(
        &mut session,
        "component.insert",
        json!({"assembly": assembly, "path": "lid.colletprt",
               "pose": {"position": [3.0, 4.0, 40.0], "rotation": [1.0, 0.0, 0.0, 0.0]}}),
    );
    let got = run(&mut session, "assembly.get", json!({"assembly": assembly}));
    assert_eq!(got["components"][0]["fixed"], true, "the first is fixed");
    assert_eq!(got["components"][1]["fixed"], false);
    assert_eq!(got["components"][1]["source"]["file"], "lid.colletprt");

    // The blocks' extrude ids differ from file to file; read them from each part.
    let state = session
        .assembly_state(&assembly.parse().expect("id"))
        .expect("state");
    assert_eq!(state.instances.len(), 2);
    assert!(state.problems.is_empty(), "{:?}", state.problems);
    let lid_extrude = state.instances[1]
        .project
        .part(&state.instances[1].part)
        .expect("part")
        .features[1]
        .id
        .to_string();

    let steps = session.bus().undo_stack().len();
    let mate = run(
        &mut session,
        "mate.add",
        json!({"assembly": assembly, "kind": "coincident",
               "a": {"component": [base["id"]], "face": format!("{extrude}/cap-end")},
               "b": {"component": [lid["id"]], "face": format!("{lid_extrude}/cap-start")}}),
    );
    assert_eq!(mate["name"], "Coincident1");
    assert_eq!(session.bus().undo_stack().len(), steps + 1, "one undo step");

    let got = run(&mut session, "assembly.get", json!({"assembly": assembly}));
    assert_eq!(got["mates"][0]["alignment"], "anti_aligned");
    let position = &got["components"][1]["pose"]["position"];
    let z = position[2].as_f64().expect("z");
    assert!((z - 5.0).abs() < 1e-6, "the lid sits on the base: {z}");
    assert!((position[0].as_f64().expect("x") - 3.0).abs() < 1e-6);
    let solved = session
        .assembly_solve(&assembly.parse().expect("id"))
        .expect("solves");
    assert_eq!(solved.mates[0].1, MateOutcome::Satisfied);
    assert_eq!(solved.dof, 3);
    assert!(solved.poses.is_empty(), "a solved assembly does not move");

    session.undo().expect("undoes");
    let got = run(&mut session, "assembly.get", json!({"assembly": assembly}));
    assert_eq!(got["components"][1]["pose"]["position"][2], 40.0);
    session.redo().expect("redoes");

    session.save().expect("saves");
    session.close().expect("closes");
    let first = std::fs::read(&file).expect("file");
    let mut again = open(&file);
    assert!(again.warnings().is_empty(), "{:?}", again.warnings());
    again.save().expect("saves");
    again.close().expect("closes");
    assert_eq!(std::fs::read(&file).expect("file"), first);
    std::fs::remove_dir_all(dir).expect("cleanup");
}

#[test]
fn missing_and_changed_parts_are_shown_and_links_follow_save_as() {
    let dir = folder("links");
    block_file(&dir.join("base.colletprt"), "5 mm");
    let file = dir.join("one.colletasm");
    let mut session = Session::create(&file, "One").expect("creates");
    let assembly = assembly_of(&session);
    run(
        &mut session,
        "component.insert",
        json!({"assembly": assembly, "path": "base.colletprt"}),
    );
    session.save().expect("saves");
    let id = assembly.parse().expect("id");
    let recorded = |session: &mut Session| {
        let got = run(session, "assembly.get", json!({"assembly": assembly}));
        got["components"][0]["seen"]["entry"].clone()
    };
    let newest = |file: &Path| {
        let part = open(file);
        let id = part.log(1).expect("log").remove(0).id.0;
        part.close().expect("closes");
        json!(id)
    };
    let first = recorded(&mut session);
    assert_eq!(first, newest(&dir.join("base.colletprt")));

    // The part changes on disk.
    let mut part = open(&dir.join("base.colletprt"));
    let extrude = part
        .bus()
        .committed()
        .project
        .parts()
        .next()
        .expect("part")
        .features[1]
        .id
        .to_string();
    let part_id = part
        .bus()
        .committed()
        .project
        .parts()
        .next()
        .expect("part")
        .id
        .to_string();
    let sketch = part
        .bus()
        .committed()
        .project
        .parts()
        .next()
        .expect("part")
        .features[0]
        .id
        .to_string();
    run(
        &mut part,
        "feature.edit",
        json!({"part": part_id, "id": extrude,
               "definition": {"profile": {"sketch": sketch}, "depth": "9 mm", "operation": "new"}}),
    );
    part.save().expect("saves");
    part.close().expect("closes");
    let state = session.assembly_state(&id).expect("state");
    assert_eq!(state.problems[0].kind, ProblemKind::Changed);
    // Saving records what is there now.
    session.save().expect("saves");
    let second = recorded(&mut session);
    assert_eq!(second, newest(&dir.join("base.colletprt")));
    assert_ne!(first, second);
    assert!(
        session
            .assembly_state(&id)
            .expect("state")
            .problems
            .is_empty()
    );

    // A Save As that fails leaves the links as they were.
    let blocked = dir.join("blocked.txt");
    std::fs::write(&blocked, "a file, not a folder").expect("writes");
    assert!(
        session
            .save_as(&blocked.join("below").join("x.colletasm"))
            .is_err()
    );
    let got = run(&mut session, "assembly.get", json!({"assembly": assembly}));
    assert_eq!(got["components"][0]["source"]["file"], "base.colletprt");

    // Save As into a folder below: the link is rewritten and still works.
    let moved = dir.join("sub").join("two.colletasm");
    std::fs::create_dir_all(moved.parent().expect("parent")).expect("makes");
    session.save_as(&moved).expect("saves as");
    let got = run(&mut session, "assembly.get", json!({"assembly": assembly}));
    assert_eq!(got["components"][0]["source"]["file"], "../base.colletprt");
    assert!(
        session
            .assembly_state(&id)
            .expect("state")
            .problems
            .is_empty()
    );

    std::fs::remove_file(dir.join("base.colletprt")).expect("removes");
    let state = session.assembly_state(&id).expect("state");
    assert_eq!(state.problems[0].kind, ProblemKind::Missing);
    assert!(state.instances.is_empty());
    session.close().expect("closes");
    std::fs::remove_dir_all(dir).expect("cleanup");
}

#[test]
fn an_assembly_cannot_contain_itself_through_another_file() {
    let dir = folder("cycle");
    let outer = dir.join("outer.colletasm");
    let inner = dir.join("inner.colletasm");
    Session::create(&outer, "Outer")
        .expect("creates")
        .close()
        .expect("closes");
    let mut session = Session::create(&inner, "Inner").expect("creates");
    let assembly = assembly_of(&session);
    run(
        &mut session,
        "component.insert",
        json!({"assembly": assembly, "path": "outer.colletasm"}),
    );
    session.save().expect("saves");
    session.close().expect("closes");

    let mut session = open(&outer);
    let assembly = assembly_of(&session);
    let error = session
        .run(
            Actor::Cli,
            "component.insert",
            json!({"assembly": assembly, "path": "inner.colletasm"}),
        )
        .expect_err("a cycle");
    assert!(
        error.to_string().contains("Outer contains Inner"),
        "{error}"
    );
    session.close().expect("closes");
    std::fs::remove_dir_all(dir).expect("cleanup");
}

#[test]
fn a_flexible_sub_assembly_moves_inside_without_writing_its_file() {
    let dir = folder("flex");
    let (_, extrude) = block_file(&dir.join("base.colletprt"), "5 mm");
    let inner = dir.join("inner.colletasm");
    let mut session = Session::create(&inner, "Inner").expect("creates");
    let assembly = assembly_of(&session);
    let ids: Vec<Value> = [0.0, 40.0]
        .iter()
        .map(|z| {
            run(
                &mut session,
                "component.insert",
                json!({"assembly": assembly, "path": "base.colletprt",
                       "pose": {"position": [0.0, 0.0, z], "rotation": [1.0, 0.0, 0.0, 0.0]}}),
            )["id"]
                .clone()
        })
        .collect();
    assert!(
        session
            .run(
                Actor::Cli,
                "component.move",
                json!({"assembly": assembly, "poses": {ids[0].as_str().expect("id"):
                       {"position": [1.0, 0.0, 0.0], "rotation": [1.0, 0.0, 0.0, 0.0]}}}),
            )
            .is_err(),
        "the fixed component does not move"
    );
    session.save().expect("saves");
    session.close().expect("closes");
    let written = std::fs::read(&inner).expect("file");

    let outer = dir.join("outer.colletasm");
    let mut session = Session::create(&outer, "Outer").expect("creates");
    session.use_kernel(KernelChoice::Mock).expect("mock kernel");
    let assembly = assembly_of(&session);
    let sub = run(
        &mut session,
        "component.insert",
        json!({"assembly": assembly, "path": "inner.colletasm", "flexible": true}),
    )["id"]
        .clone();
    run(
        &mut session,
        "mate.add",
        json!({"assembly": assembly, "kind": "coincident",
               "a": {"component": [sub, ids[0]], "face": format!("{extrude}/cap-end")},
               "b": {"component": [sub, ids[1]], "face": format!("{extrude}/cap-start")}}),
    );
    let state = session
        .assembly_state(&assembly.parse().expect("id"))
        .expect("state");
    assert_eq!(state.instances.len(), 2);
    let z = state.instances[1].pose.position[2];
    assert!((z - 5.0).abs() < 1e-6, "{z}");
    let got = run(&mut session, "assembly.get", json!({"assembly": assembly}));
    let moved = &got["components"][0]["inner"][ids[1].as_str().expect("id")];
    assert!((moved["position"][2].as_f64().expect("z") - 5.0).abs() < 1e-6);

    // Deleting the component takes its mate along.
    run(
        &mut session,
        "component.delete",
        json!({"assembly": assembly, "components": [sub]}),
    );
    let got = run(&mut session, "assembly.get", json!({"assembly": assembly}));
    assert_eq!(got["mates"].as_array().map(Vec::len), Some(0));
    session.close().expect("closes");
    assert_eq!(std::fs::read(&inner).expect("file"), written);
    std::fs::remove_dir_all(dir).expect("cleanup");
}

#[test]
fn pattern_copies_follow_their_seed_and_survive_a_save() {
    let dir = folder("pattern");
    let (_, extrude) = block_file(&dir.join("base.colletprt"), "5 mm");
    let file = dir.join("row.colletasm");
    let mut session = Session::create(&file, "Row").expect("creates");
    session.use_kernel(KernelChoice::Mock).expect("mock kernel");
    let assembly = assembly_of(&session);
    let insert = json!({"assembly": assembly, "path": "base.colletprt"});
    let base = run(&mut session, "component.insert", insert.clone());
    let seed = run(&mut session, "component.insert", insert);
    let made = run(
        &mut session,
        "component.pattern",
        json!({"assembly": assembly, "components": [seed["id"]], "shape": {
            "kind": "linear",
            "first": {"direction": [1.0, 0.0, 0.0], "spacing": 30.0, "count": 3}}}),
    );
    assert_eq!(made["name"], "LinearPattern1");
    assert_eq!(made["copies"].as_array().expect("copies").len(), 2);

    // The mate lifts the seed onto the base; the copies go with it.
    run(
        &mut session,
        "mate.add",
        json!({"assembly": assembly, "kind": "coincident",
               "a": {"component": [base["id"]], "face": format!("{extrude}/cap-end")},
               "b": {"component": [seed["id"]], "face": format!("{extrude}/cap-start")}}),
    );
    let got = run(&mut session, "assembly.get", json!({"assembly": assembly}));
    let at = |i: usize, k: usize| {
        got["components"][i]["pose"]["position"][k]
            .as_f64()
            .expect("a number")
    };
    assert!((at(1, 2) - 5.0).abs() < 1e-6, "the seed moved");
    for (i, step) in [(2, 30.0), (3, 60.0)] {
        assert!((at(i, 0) - at(1, 0) - step).abs() < 1e-6);
        assert!((at(i, 2) - 5.0).abs() < 1e-6, "copy {i} followed");
    }
    let refused = session.run(
        Actor::Cli,
        "component.fix",
        json!({"assembly": assembly, "components": [made["copies"][0]], "fixed": false}),
    );
    assert!(refused.is_err(), "a copy follows its seed");

    session.save().expect("saves");
    session.close().expect("closes");
    let mut session = open(&file);
    let again = run(&mut session, "assembly.get", json!({"assembly": assembly}));
    assert_eq!(again["patterns"], got["patterns"]);
    assert_eq!(again["components"].as_array().expect("list").len(), 4);

    // Deleting the seed takes the pattern and its copies along.
    run(
        &mut session,
        "component.delete",
        json!({"assembly": assembly, "components": [seed["id"]]}),
    );
    let left = run(&mut session, "assembly.get", json!({"assembly": assembly}));
    assert_eq!(left["components"].as_array().expect("list").len(), 1);
    assert_eq!(left["patterns"].as_array().expect("list").len(), 0);
}

#[test]
fn pack_and_go_copies_the_links_and_the_copy_opens_on_its_own() {
    let dir = folder("pack");
    // The part and the sub-assembly live apart, and two files are called `block`.
    std::fs::create_dir_all(dir.join("parts")).expect("makes");
    std::fs::create_dir_all(dir.join("other")).expect("makes");
    std::fs::create_dir_all(dir.join("work")).expect("makes");
    block_file(&dir.join("parts/block.colletprt"), "5 mm");
    block_file(&dir.join("other/block.colletprt"), "2 mm");
    let sub = dir.join("parts/sub.colletasm");
    let mut session = Session::create(&sub, "Sub").expect("creates");
    session.use_kernel(KernelChoice::Mock).expect("mock kernel");
    let inner = assembly_of(&session);
    run(
        &mut session,
        "component.insert",
        json!({"assembly": inner, "path": "block.colletprt"}),
    );
    session.save().expect("saves");
    session.close().expect("closes");

    let file = dir.join("work/top.colletasm");
    let mut session = Session::create(&file, "Top").expect("creates");
    session.use_kernel(KernelChoice::Mock).expect("mock kernel");
    let assembly = assembly_of(&session);
    for path in ["../parts/sub.colletasm", "../other/block.colletprt"] {
        run(
            &mut session,
            "component.insert",
            json!({"assembly": assembly, "path": path}),
        );
    }
    let target = dir.join("packed");
    let refused = session.run(
        Actor::Cli,
        "assembly.pack",
        json!({"folder": target.to_str()}),
    );
    assert!(refused.is_err(), "not saved yet");
    session.save().expect("saves");
    let packed = run(
        &mut session,
        "assembly.pack",
        json!({"folder": target.to_str()}),
    );
    assert_eq!(packed["files"][0], "top.colletasm");
    assert_eq!(packed["files"].as_array().expect("files").len(), 4);
    session.close().expect("closes");

    // The originals are not needed any more.
    std::fs::remove_dir_all(dir.join("parts")).expect("removes");
    std::fs::remove_dir_all(dir.join("other")).expect("removes");
    let session = open(&target.join("top.colletasm"));
    let assembly = assembly_of(&session);
    let state = session
        .assembly_state(&assembly.parse().expect("id"))
        .expect("state");
    assert_eq!(state.instances.len(), 2);
    assert!(state.problems.is_empty(), "{:?}", state.problems);
    session.close().expect("closes");
    let mut left: Vec<String> = std::fs::read_dir(&target)
        .expect("reads")
        .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
        .collect();
    left.sort();
    assert_eq!(left.len(), 4, "no working files are left behind: {left:?}");
}

#[test]
fn an_assembly_exports_every_visible_component_as_a_mesh() {
    let dir = folder("mesh");
    block_file(&dir.join("base.colletprt"), "5 mm");
    let file = dir.join("pair.colletasm");
    let mut session = Session::create(&file, "Pair").expect("creates");
    session.use_kernel(KernelChoice::Mock).expect("mock kernel");
    let assembly = assembly_of(&session);
    for x in [0.0, 100.0] {
        run(
            &mut session,
            "component.insert",
            json!({"assembly": assembly, "path": "base.colletprt",
                   "pose": {"position": [x, 0.0, 0.0], "rotation": [1.0, 0.0, 0.0, 0.0]}}),
        );
    }
    for (name, format) in [("a.stl", "stl"), ("a.3mf", "3mf"), ("a.glb", "glb")] {
        let out = run(
            &mut session,
            "part.export",
            json!({"path": dir.join(name).to_str(), "format": format}),
        );
        let bodies = out["bodies"].as_array().expect("bodies");
        assert_eq!(bodies.len(), 2, "{out}");
        assert_eq!(
            bodies[1]["name"].as_str().map(|n| &n[..8]),
            Some("Block<2>")
        );
    }
}

/// Two blocks in an assembly, with the ids of both extrudes.
fn two_blocks(dir: &Path) -> (Session, String, [(Value, String); 2]) {
    block_file(&dir.join("base.colletprt"), "5 mm");
    block_file(&dir.join("lid.colletprt"), "2 mm");
    let mut session = Session::create(&dir.join("two.colletasm"), "Two").expect("creates");
    session.use_kernel(KernelChoice::Mock).expect("mock kernel");
    let assembly = assembly_of(&session);
    let ids = ["base.colletprt", "lid.colletprt"].map(|path| {
        run(
            &mut session,
            "component.insert",
            json!({"assembly": assembly, "path": path}),
        )["id"]
            .clone()
    });
    let state = session
        .assembly_state(&assembly.parse().expect("id"))
        .expect("state");
    let extrude = |i: usize| {
        let instance = &state.instances[i];
        let part = instance.project.part(&instance.part).expect("part");
        part.features[1].id.to_string()
    };
    let parts = [(ids[0].clone(), extrude(0)), (ids[1].clone(), extrude(1))];
    (session, assembly, parts)
}

#[test]
fn a_width_mate_and_a_limit_mate_solve_on_real_faces() {
    let dir = folder("advanced");
    let (mut session, assembly, [base, lid]) = two_blocks(&dir);
    let face = |of: &(Value, String), name: &str| json!({"component": [of.0], "face": format!("{}/{name}", of.1)});
    // The lid centred between the two ends of the base, along the line the sketch calls x.
    run(
        &mut session,
        "mate.add",
        json!({"assembly": assembly, "kind": "width",
               "a": face(&base, "side/e_a4"), "b": face(&lid, "side/e_a4"),
               "more": [face(&base, "side/e_a2"), face(&lid, "side/e_a2")]}),
    );
    // And held 1 to 3 mm above it; it starts above, so the range is above.
    run(
        &mut session,
        "component.move",
        json!({"assembly": assembly, "poses": {(lid.0.as_str().expect("id")):
            {"position": [0.0, 0.0, 40.0], "rotation": [1.0, 0.0, 0.0, 0.0]}}}),
    );
    run(
        &mut session,
        "mate.add",
        json!({"assembly": assembly, "kind": "distance", "min": "1 mm", "max": "3 mm",
               "a": face(&base, "cap-end"), "b": face(&lid, "cap-start")}),
    );
    let got = run(&mut session, "assembly.get", json!({"assembly": assembly}));
    assert_eq!(got["mates"][1]["min"], "1 mm");
    let z = got["components"][1]["pose"]["position"][2]
        .as_f64()
        .expect("z");
    assert!(
        (z - 8.0).abs() < 1e-6,
        "brought to the far end of the range: {z}"
    );
    let solved = session
        .assembly_solve(&assembly.parse().expect("id"))
        .expect("solves");
    for (_, outcome) in &solved.mates {
        assert_eq!(*outcome, MateOutcome::Satisfied);
    }

    // Mates of the wrong shape are refused, and say what they want.
    for (params, says) in [
        (json!({"kind": "width"}), "1 or 2"),
        (
            json!({"kind": "distance", "min": "3 mm", "max": "1 mm"}),
            "more than the maximum",
        ),
        (
            json!({"kind": "angle", "min": "90 deg", "max": "10 deg"}),
            "more than the maximum",
        ),
        (json!({"kind": "distance", "min": "1 mm"}), "together"),
        (
            json!({"kind": "parallel", "min": "1 mm", "max": "2 mm"}),
            "no limits",
        ),
    ] {
        let mut all = json!({"assembly": assembly, "a": face(&base, "cap-end"),
                             "b": face(&lid, "cap-start")});
        for (key, value) in params.as_object().expect("object") {
            all[key] = value.clone();
        }
        let error = session
            .run(Actor::Cli, "mate.add", all)
            .expect_err("refused");
        assert!(error.to_string().contains(says), "{error}");
    }
    session.save().expect("saves");
    session.close().expect("closes");
    let again = open(&dir.join("two.colletasm"));
    assert!(again.warnings().is_empty(), "{:?}", again.warnings());
    std::fs::remove_dir_all(dir).expect("cleanup");
}

#[test]
fn path_and_cam_mates_follow_the_edges_of_a_part() {
    let dir = folder("outline");
    let (mut session, assembly, [base, lid]) = two_blocks(&dir);
    let doc = assembly.parse().expect("id");
    let shown = session.assembly_display(&doc).expect("shows");
    // The four edges round the top of the base, and one corner of the lid.
    let at = |reference: &Value, component: &Value| {
        let mut element = reference.clone();
        element["component"] = json!([component]);
        element
    };
    let top: Vec<Value> = shown.bodies[0][0]
        .edges
        .iter()
        .filter(|e| match e.shape {
            collet_app_core::measure::Shape::Edge { point, .. } => (point[2] - 5.0).abs() < 1e-9,
            _ => false,
        })
        .map(|e| at(&e.reference, &base.0))
        .collect();
    assert_eq!(top.len(), 4);
    let corner = shown.bodies[1][0]
        .vertices
        .iter()
        .find(|(_, p)| p.iter().all(|x| x.abs() < 1e-9))
        .map(|(e, _)| at(&e.reference, &lid.0))
        .expect("the corner at the origin");
    run(
        &mut session,
        "component.move",
        json!({"assembly": assembly, "poses": {(lid.0.as_str().expect("id")):
            {"position": [8.0, 14.0, 9.0], "rotation": [1.0, 0.0, 0.0, 0.0]}}}),
    );
    run(
        &mut session,
        "mate.add",
        json!({"assembly": assembly, "kind": "path", "a": corner, "b": top[0],
               "more": top[1..]}),
    );
    let got = run(&mut session, "assembly.get", json!({"assembly": assembly}));
    let position = &got["components"][1]["pose"]["position"];
    let [x, y, z] = [0, 1, 2].map(|i| position[i].as_f64().expect("number"));
    // Down to the top of the base, and in to the nearest edge (y = 10).
    assert!((x - 8.0).abs() < 1e-6 && (y - 10.0).abs() < 1e-6 && (z - 5.0).abs() < 1e-6);
    // A cam wants the whole outline.
    let error = session
        .run(
            Actor::Cli,
            "mate.add",
            json!({"assembly": assembly, "kind": "cam", "a": corner, "b": top[0]}),
        )
        .map(|_| {
            session
                .assembly_solve(&doc)
                .expect("solves")
                .mates
                .last()
                .expect("a mate")
                .1
                .clone()
        });
    assert!(
        matches!(&error, Ok(MateOutcome::Unsupported(why)) if why.contains("closed")),
        "{error:?}"
    );
    // A gear needs its ratio.
    let error = session
        .run(
            Actor::Cli,
            "mate.add",
            json!({"assembly": assembly, "kind": "gear", "a": corner, "b": top[0]}),
        )
        .expect_err("refused");
    assert!(error.to_string().contains("value"), "{error}");
    std::fs::remove_dir_all(dir).expect("cleanup");
}
