//! The command-line runner end to end, through the real binary and a real folder.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("collet-cli-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp folder");
    dir
}

fn cli(args: &[&str]) -> (i32, Value, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_collet-cli"))
        .args(args)
        .output()
        .expect("runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let json = serde_json::from_str(&stdout).unwrap_or(Value::Null);
    (
        output.status.code().unwrap_or(-1),
        json,
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

fn text(path: &Path) -> &str {
    path.to_str().expect("utf-8 path")
}

/// Every file under `dir` except the working folder, with its content.
fn files(dir: &Path) -> Vec<(String, String)> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<(String, String)>) {
        for entry in std::fs::read_dir(dir).expect("readable").flatten() {
            let path = entry.path();
            let relative = path
                .strip_prefix(root)
                .expect("inside")
                .to_string_lossy()
                .replace('\\', "/");
            if relative == ".collet" || relative == ".git" {
                continue;
            }
            if path.is_dir() {
                walk(root, &path, out);
            } else {
                out.push((relative, std::fs::read_to_string(&path).expect("text")));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

#[test]
fn new_run_tree() {
    let dir = temp("flow");
    let project = dir.join("bracket");
    let (code, created, _) = cli(&["new", text(&project), "--name", "Bracket"]);
    assert_eq!((code, &created["name"]), (0, &json!("Bracket")));
    assert_eq!(
        cli(&["new", text(&project)]).0,
        2,
        "a second `new` is refused"
    );

    let script = dir.join("script.json");
    std::fs::write(
        &script,
        r#"[
          {"command": "part.create", "params": {"name": "Bracket"}, "as": "part"},
          {"command": "parameter.set", "params": {"part": "$part.id", "name": "width", "expr": "40 mm"}},
          {"transaction": "Base block", "commands": [
            {"command": "feature.create", "as": "sketch",
             "params": {"part": "$part.id", "type": "builtin/sketch", "definition": {
               "plane": {"datum": "XY"},
               "entities": [
                 {"id": "e_a1", "line": {"from": [0, 0], "to": [40, 0]}},
                 {"id": "e_a2", "line": {"from": [40, 0], "to": [40, 20]}},
                 {"id": "e_a3", "line": {"from": [40, 20], "to": [0, 20]}},
                 {"id": "e_a4", "line": {"from": [0, 20], "to": [0, 0]}}
               ]}}},
            {"command": "feature.create", "as": "extrude",
             "params": {"part": "$part.id", "type": "builtin/extrude",
                        "definition": {"profile": {"sketch": "$sketch.id"}, "depth": "10 mm"}}}
          ]},
          {"command": "feature.create", "params": {"part": "$part.id", "type": "builtin/fillet",
            "definition": {"radius": "2 mm", "edges": [
              {"query": {"created_by": {"feature": "$extrude.id", "kind": "edge"}}}]}}},
          {"undo": true},
          {"command": "model.tree"}
        ]"#,
    )
    .expect("script");

    // A dry run reports but writes nothing.
    let before = files(&project);
    let (code, dry, _) = cli(&[
        "run",
        text(&script),
        "--project",
        text(&project),
        "--dry-run",
    ]);
    assert_eq!(
        (code, &dry["ok"], &dry["saved"]),
        (0, &json!(true), &Value::Null)
    );
    assert_eq!(files(&project), before);

    let (code, report, stderr) = cli(&["run", text(&script), "--project", text(&project)]);
    assert_eq!(code, 0, "{stderr}");
    let steps = report["steps"].as_array().expect("steps");
    assert_eq!(steps.len(), 7);
    assert_eq!(steps[5], json!({"undo": "Create feature"}));
    let tree = &steps[6]["result"];
    let names: Vec<&str> = tree["parts"][0]["features"]
        .as_array()
        .expect("features")
        .iter()
        .filter_map(|f| f["name"].as_str())
        .collect();
    assert_eq!(names, ["Sketch1", "Extrude1"], "the fillet was undone");
    assert_eq!(report["saved"]["written"].as_array().map(Vec::len), Some(4));

    // The geometry: a 40 x 20 x 10 block, every feature built.
    let (code, built, stderr) = cli(&["rebuild", "--project", text(&project), "--kernel", "mock"]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(built["clean"], json!(true));
    let part = &built["parts"][0];
    let statuses: Vec<&str> = part["features"]
        .as_array()
        .expect("features")
        .iter()
        .filter_map(|f| f["status"].as_str())
        .collect();
    assert_eq!(statuses, ["built", "built"]);
    assert_eq!(part["bodies"][0]["volume"], json!(8000.0));
    assert_eq!(part["bodies"][0]["faces"], json!(6));
    assert_eq!(part["bodies"][0]["unverified_names"], json!(0));

    // The saved project is what the tree said, and the extrude refers to the sketch by id.
    let (code, saved_tree, _) = cli(&["tree", "--project", text(&project)]);
    assert_eq!(code, 0);
    assert_eq!(&saved_tree, tree);
    let sketch = steps[2]["result"]["id"].as_str().expect("id");
    let extrude = steps[3]["result"]["id"].as_str().expect("id");
    let on_disk = files(&project);
    let (_, extrude_text) = on_disk
        .iter()
        .find(|(path, _)| path.ends_with(&format!("{extrude}.extrude.json")))
        .expect("the extrude's file");
    assert!(
        extrude_text.contains(&format!("\"sketch\": \"{sketch}\"")),
        "{extrude_text}"
    );
    assert!(
        !project
            .join(".collet/journal")
            .read_dir()
            .expect("folder")
            .any(|_| true)
    );

    // Running nothing new changes no file.
    std::fs::write(&script, "[]").expect("script");
    let (_, again, _) = cli(&["run", text(&script), "--project", text(&project)]);
    assert_eq!(again["saved"], json!({"written": [], "removed": []}));
    assert_eq!(files(&project), on_disk);
    std::fs::remove_dir_all(&dir).expect("cleanup");
}

#[test]
fn a_failing_script_writes_nothing() {
    let dir = temp("fail");
    let project = dir.join("p");
    assert_eq!(cli(&["new", text(&project)]).0, 0);
    let before = files(&project);
    let script = dir.join("script.json");
    std::fs::write(
        &script,
        r#"[
          {"command": "part.create", "params": {"name": "A"}, "as": "part"},
          {"transaction": "Turn", "commands": [
            {"command": "feature.create", "params": {"part": "$part.id", "type": "builtin/sketch",
                                                     "definition": {"plane": {"datum": "XY"}}}},
            {"command": "feature.rename", "params": {"part": "$part.id", "id": "f_nope", "name": "x"}}
          ]},
          {"command": "part.create", "params": {"name": "never reached"}}
        ]"#,
    )
    .expect("script");
    let (code, report, _) = cli(&["run", text(&script), "--project", text(&project)]);
    assert_eq!(code, 1);
    assert_eq!(report["ok"], json!(false));
    let steps = report["steps"].as_array().expect("steps");
    assert_eq!(steps.len(), 3, "stops at the failure");
    assert_eq!(steps[2]["error"]["code"], json!("not_found"));
    assert_eq!(files(&project), before);

    for bad in [
        r#"[{"command": "part.rename", "params": {"part": "$nobody.id", "name": "x"}}]"#,
        r#"[{"command": "no.such"}]"#,
        r#"[{"redo": true}]"#,
        r#"[{"what": 1}]"#,
        r#"{"not": "an array"}"#,
    ] {
        std::fs::write(&script, bad).expect("script");
        assert_eq!(
            cli(&["run", text(&script), "--project", text(&project)]).0,
            1,
            "{bad}"
        );
    }
    std::fs::write(&script, "not json").expect("script");
    assert_eq!(
        cli(&["run", text(&script), "--project", text(&project)]).0,
        2
    );
    assert_eq!(
        cli(&[
            "run",
            text(&script),
            "--project",
            text(&dir.join("missing"))
        ])
        .0,
        2
    );
    assert_eq!(cli(&["frobnicate"]).0, 2);
    assert_eq!(
        cli(&["tree", "--project", text(&project), "--surprise"]).0,
        2
    );
    std::fs::remove_dir_all(&dir).expect("cleanup");
}

#[test]
fn commands_lists_the_registry_with_schemas() {
    let (code, list, _) = cli(&["commands"]);
    assert_eq!(code, 0);
    let list = list.as_array().expect("array");
    assert_eq!(list.len(), 139);
    let create = list
        .iter()
        .find(|c| c["command"] == json!("feature.create"))
        .expect("listed");
    assert_eq!(create["kind"], json!("mutation"));
    assert_eq!(create["params"]["required"], json!(["part", "type"]));
    assert!(create["params"]["properties"]["definition"].is_object());
    let export = list
        .iter()
        .find(|c| c["command"] == json!("part.export"))
        .expect("listed");
    assert_eq!(export["kind"], json!("effect"));
    assert_eq!(export["params"]["required"], json!(["path"]));
}

#[test]
fn export_writes_a_file_and_leaves_the_project_alone() {
    let dir = temp("export");
    let project = dir.join("block");
    cli(&["new", text(&project), "--name", "Block"]);
    let script = dir.join("script.json");
    std::fs::write(
        &script,
        r#"[
          {"command": "part.create", "params": {"name": "Block"}, "as": "part"},
          {"command": "feature.create", "as": "sketch",
           "params": {"part": "$part.id", "type": "builtin/sketch", "definition": {
             "plane": {"datum": "XY"},
             "entities": [
               {"id": "e_a1", "line": {"from": [0, 0], "to": [40, 0]}},
               {"id": "e_a2", "line": {"from": [40, 0], "to": [40, 20]}},
               {"id": "e_a3", "line": {"from": [40, 20], "to": [0, 20]}},
               {"id": "e_a4", "line": {"from": [0, 20], "to": [0, 0]}}]}}},
          {"command": "feature.create",
           "params": {"part": "$part.id", "type": "builtin/extrude",
                      "definition": {"profile": {"sketch": "$sketch.id"}, "depth": "10 mm"}}}
        ]"#,
    )
    .expect("script");
    assert_eq!(
        cli(&["run", text(&script), "--project", text(&project)]).0,
        0
    );
    let before = files(&project);

    let out = dir.join("block.3mf");
    let (code, result, stderr) = cli(&[
        "export",
        "--project",
        text(&project),
        "--out",
        text(&out),
        "--kernel",
        "mock",
    ]);
    assert_eq!((code, &result["format"]), (0, &json!("3mf")), "{stderr}");
    assert_eq!(result["bodies"][0]["name"], json!("Extrude1"));
    assert!(std::fs::read(&out).expect("written").starts_with(b"PK"));
    assert_eq!(
        files(&project),
        before,
        "an export changes nothing in the project"
    );

    // A wrong extension without --format is refused, and so is a missing --out.
    let (code, _, stderr) = cli(&[
        "export",
        "--project",
        text(&project),
        "--out",
        text(&dir.join("x.obj")),
        "--kernel",
        "mock",
    ]);
    assert_eq!(code, 1);
    assert!(stderr.contains("format"), "{stderr}");
    assert_eq!(cli(&["export", "--project", text(&project)]).0, 2);
}

/// Every file under `dir`, bytes and all, except the lock file (unreadable on Windows while
/// this process holds it).
fn project_bytes(dir: &Path) -> Vec<(String, Vec<u8>)> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<(String, Vec<u8>)>) {
        for entry in std::fs::read_dir(dir).expect("readable").flatten() {
            let path = entry.path();
            let relative = path
                .strip_prefix(root)
                .expect("inside")
                .to_string_lossy()
                .replace('\\', "/");
            if relative == ".collet/lock" {
                continue;
            }
            if path.is_dir() {
                walk(root, &path, out);
            } else {
                out.push((relative, std::fs::read(&path).expect("bytes")));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

#[test]
fn run_and_rebuild_refuse_a_busy_project() {
    let dir = temp("lock-busy");
    let project = dir.join("p");
    assert_eq!(cli(&["new", text(&project), "--name", "Busy"]).0, 0);
    let script = dir.join("script.json");
    std::fs::write(
        &script,
        r#"[{"command": "part.create", "params": {"name": "Nope"}}]"#,
    )
    .expect("script");
    let _held = collet_app_core::ProjectLock::acquire(&project).expect("the test holds the lock");
    let before = project_bytes(&project);

    let (code, _, stderr) = cli(&["rebuild", "--project", text(&project), "--kernel", "mock"]);
    assert_ne!(code, 0, "{stderr}");
    assert!(
        stderr.contains("is open in another Collet window"),
        "{stderr}"
    );

    let (code, _, stderr) = cli(&["run", text(&script), "--project", text(&project)]);
    assert_ne!(code, 0, "{stderr}");
    assert!(
        stderr.contains("is open in another Collet window"),
        "{stderr}"
    );
    assert_eq!(
        project_bytes(&project),
        before,
        "a busy project is left byte for byte as it was"
    );
    drop(_held);
    std::fs::remove_dir_all(&dir).expect("cleanup");
}

#[test]
fn run_and_rebuild_release_the_lock_when_they_finish() {
    let dir = temp("lock-free");
    let project = dir.join("p");
    assert_eq!(cli(&["new", text(&project), "--name", "Free"]).0, 0);
    let script = dir.join("script.json");
    std::fs::write(&script, "[]").expect("script");

    let (code, built, stderr) = cli(&["rebuild", "--project", text(&project), "--kernel", "mock"]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(built["clean"], json!(true));
    let (code, _, stderr) = cli(&["rebuild", "--project", text(&project), "--kernel", "mock"]);
    assert_eq!(code, 0, "{stderr}");

    let (code, report, stderr) = cli(&["run", text(&script), "--project", text(&project)]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(report["ok"], json!(true));
    let (code, again, stderr) = cli(&["run", text(&script), "--project", text(&project)]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(again["ok"], json!(true));
    std::fs::remove_dir_all(&dir).expect("cleanup");
}

#[test]
fn tools_lists_the_agent_tools() {
    let (code, tools, _) = cli(&["tools"]);
    assert_eq!(code, 0);
    let names: Vec<&str> = tools
        .as_array()
        .expect("list")
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    for wanted in ["feature_create", "model_tree", "rebuild", "mass_properties"] {
        assert!(names.contains(&wanted), "{names:?}");
    }
}
