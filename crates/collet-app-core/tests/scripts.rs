//! Scripts in a project's `scripts/` folder become feature types (R7-2): they load, follow
//! outside edits, report errors with file and line on their features, and keep a feature in
//! the tree when the script is removed. Geometry checks need OpenCASCADE and skip without it
//! unless `COLLET_REQUIRE_KERNELS` names it.
#![allow(clippy::unwrap_used)]

use collet_app_core::{KernelChoice, Session};
use collet_commands::Actor;
use serde_json::{Value, json};

fn script(id: &str, depth: &str) -> String {
    format!(
        r#"import {{ defineFeature, length, select }} from "collet";
export default defineFeature({{
  id: "{id}",
  name: "Pocket",
  params: {{
    face: select.face({{ label: "Face" }}),
    depth: length({{ default: "{depth}", label: "Depth" }}),
  }},
  build(ctx, p) {{
    const [face] = p.face;
    const sketch = ctx.sketch(ctx.planeOf(face));
    sketch.rect(10, 10);
    ctx.extrude(sketch, {{ depth: p.depth, direction: "reverse", op: "cut" }});
  }},
}});
"#
    )
}

fn run(session: &mut Session, command: &str, params: Value) -> Value {
    session
        .run(Actor::Cli, command, params)
        .unwrap_or_else(|e| panic!("{command}: {e}"))
}

fn folder(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("collet-scripts-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

/// A 40 × 40 × 20 block centred on the origin, in a project on the kernel `use_kernel` took.
fn block(session: &mut Session) -> (Value, Value) {
    let part = run(session, "part.create", json!({"name": "P"}))["id"].clone();
    let corners = [[-20.0, -20.0], [20.0, -20.0], [20.0, 20.0], [-20.0, 20.0]];
    let sides: Vec<Value> = (0..4)
        .map(|i| {
            json!({"id": format!("e_a{}", i + 1),
            "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
        })
        .collect();
    let sketch = run(
        session,
        "feature.create",
        json!({"part": part, "type": "builtin/sketch",
               "definition": {"plane": {"datum": "XY"}, "entities": sides}}),
    )["id"]
        .clone();
    let pad = run(
        session,
        "feature.create",
        json!({"part": part, "type": "builtin/extrude",
               "definition": {"profile": {"sketch": sketch}, "depth": "20 mm"}}),
    )["id"]
        .clone();
    (part, pad)
}

fn status_of(session: &mut Session, feature: &Value) -> (String, String) {
    let report = session.rebuild();
    for part in report["parts"].as_array().unwrap() {
        for f in part["features"].as_array().unwrap() {
            if &f["id"] == feature {
                return (
                    f["status"].as_str().unwrap().to_owned(),
                    f["message"].as_str().unwrap_or_default().to_owned(),
                );
            }
        }
    }
    panic!("feature not in the report");
}

fn volume(session: &mut Session) -> f64 {
    let report = session.rebuild();
    report["parts"][0]["bodies"][0]["volume"].as_f64().unwrap()
}

#[test]
fn a_script_becomes_a_feature_type_and_follows_outside_edits() {
    let dir = folder("edit");
    let mut session = Session::create(&dir, "Scripts").unwrap();
    session.trust_scripts();
    if session.use_kernel(KernelChoice::Occt).is_err() {
        let required = std::env::var("COLLET_REQUIRE_KERNELS").unwrap_or_default();
        assert!(!required.split(',').any(|k| k.trim() == "occt"));
        eprintln!("skipped: this build has no OpenCASCADE kernel (see docs/building.md)");
        return;
    }
    assert!(
        !session
            .kinds()
            .iter()
            .any(|k| k.type_name.starts_with("script/project/"))
    );
    let (part, pad) = block(&mut session);
    assert!((volume(&mut session) - 32000.0).abs() < 1e-6);

    // The script is written outside the session, as an editor would.
    std::fs::create_dir_all(dir.join("scripts")).unwrap();
    std::fs::write(dir.join("scripts/pocket.ts"), script("pocket", "2 mm")).unwrap();
    assert!(session.reload_scripts());
    assert!(!session.reload_scripts(), "nothing changed since");
    let kind = session
        .kinds()
        .into_iter()
        .find(|k| k.type_name == "script/project/pocket@1")
        .expect("the script's type is offered");
    assert_eq!(kind.label, "Pocket");
    assert_eq!(
        kind.params.len(),
        2,
        "the panel comes from the script's params"
    );
    assert_eq!(
        session.script_path_of("script/project/pocket@1").unwrap(),
        dir.join("scripts").join("pocket.ts")
    );

    let cap = format!("{}/cap-end", pad.as_str().unwrap());
    let pocket = run(
        &mut session,
        "feature.create",
        json!({"part": part, "type": "script/project/pocket@1",
               "definition": {"face": [{"face": cap}]}}),
    )["id"]
        .clone();
    assert_eq!(status_of(&mut session, &pocket).0, "built");
    assert!((volume(&mut session) - (32000.0 - 100.0 * 2.0)).abs() < 1e-6);

    // An edit outside changes what the feature builds; the cache does not hide it.
    std::fs::write(dir.join("scripts/pocket.ts"), script("pocket", "5 mm")).unwrap();
    assert!(session.reload_scripts());
    assert!((volume(&mut session) - (32000.0 - 100.0 * 5.0)).abs() < 1e-6);

    // A script that does not parse fails its features with file and line, and the feature
    // keeps its type and its panel.
    let broken = script("pocket", "5 mm").replace("sketch.rect(10, 10);", "sketch.rect(10, 10;");
    std::fs::write(dir.join("scripts/pocket.ts"), broken).unwrap();
    assert!(session.reload_scripts());
    let (status, message) = status_of(&mut session, &pocket);
    assert_eq!(status, "error");
    assert!(message.contains("scripts/pocket.ts:"), "{message}");
    let info = session.scripts();
    assert_eq!(info.len(), 1);
    assert!(
        info[0]
            .error
            .as_deref()
            .unwrap()
            .contains("scripts/pocket.ts:")
    );
    assert_eq!(
        info[0].type_name.as_deref(),
        Some("script/project/pocket@1"),
        "the last good type stays"
    );
    assert!(
        session
            .kinds()
            .iter()
            .any(|k| k.type_name == "script/project/pocket@1" && !k.params.is_empty())
    );

    // Fixed again: the feature builds.
    std::fs::write(dir.join("scripts/pocket.ts"), script("pocket", "5 mm")).unwrap();
    assert!(session.reload_scripts());
    assert_eq!(status_of(&mut session, &pocket).0, "built");

    // Removed: the feature stays in the tree, unknown, and the body is the block again.
    std::fs::remove_file(dir.join("scripts/pocket.ts")).unwrap();
    assert!(session.reload_scripts());
    let (status, message) = status_of(&mut session, &pocket);
    assert_eq!(status, "error");
    assert!(message.contains("no script here"), "{message}");
    assert!((volume(&mut session) - 32000.0).abs() < 1e-6);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_script_written_through_the_session_loads_and_names_its_error() {
    let dir = folder("write");
    let mut session = Session::create(&dir, "Scripts").unwrap();
    session.trust_scripts();
    let nothing = "import { defineFeature, length } from \"collet\";\n\
        export default defineFeature({ id: \"nothing\", name: \"Nothing\", \
        params: { size: length({ default: \"1 mm\" }) }, build(ctx, p) {} });\n";
    let info = session.script_write("nothing.ts", nothing).unwrap();
    assert_eq!(info.type_name.as_deref(), Some("script/project/nothing@1"));
    assert_eq!(info.error, None);
    assert!(dir.join("scripts/nothing.ts").is_file());

    // The command catalog checks a definition against the script's own params.
    let part = run(&mut session, "part.create", json!({"name": "P"}))["id"].clone();
    let bad = session.run(
        Actor::Cli,
        "feature.create",
        json!({"part": part, "type": "script/project/nothing@1",
               "definition": {"size": "1 mm", "colour": "red"}}),
    );
    assert!(bad.unwrap_err().to_string().contains("unknown key"));
    let good = run(
        &mut session,
        "feature.create",
        json!({"part": part, "type": "script/project/nothing@1",
               "definition": {"size": "3 mm"}}),
    )["id"]
        .clone();
    assert_eq!(status_of(&mut session, &good).0, "built");

    // Names are plain; a broken script is reported by the write, not hidden.
    for bad in ["../x.ts", "A.ts", "x.js", "a/b.ts", ""] {
        assert!(session.script_write(bad, nothing).is_err(), "{bad}");
    }
    let info = session
        .script_write("nothing.ts", "export default defineFeature({")
        .unwrap();
    assert!(info.error.unwrap().starts_with("scripts/nothing.ts:"));
    assert_eq!(
        status_of(&mut session, &good).0,
        "error",
        "the feature keeps its type"
    );

    // A script with an `async build` is refused rather than silently dropping its work.
    let async_build = nothing.replace("build(ctx", "async build(ctx");
    session.script_write("nothing.ts", &async_build).unwrap();
    let (status, message) = status_of(&mut session, &good);
    assert_eq!(status, "error");
    assert!(message.contains("async"), "{message}");

    // A project opened later reads the folder at once.
    session.script_write("nothing.ts", nothing).unwrap();
    session.save().unwrap();
    drop(session);
    let mut again = Session::open(&dir).unwrap();
    again.trust_scripts();
    assert!(
        again
            .kinds()
            .iter()
            .any(|k| k.type_name == "script/project/nothing@1")
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn two_scripts_with_the_same_id_clash_until_one_is_removed() {
    let dir = folder("clash");
    let mut session = Session::create(&dir, "Clash").unwrap();
    session.trust_scripts();
    session.use_kernel(KernelChoice::Mock).unwrap();
    let nut = r#"import { defineFeature, length } from "collet";
export default defineFeature({
  id: "nut",
  name: "Nut",
  params: { size: length({ default: "6 mm" }) },
  build(ctx, p) { let _ = p.size; },
});
"#;
    let info_a = session.script_write("a.ts", nut).unwrap();
    assert_eq!(info_a.error, None);
    let part = run(&mut session, "part.create", json!({"name": "P"}))["id"].clone();
    let feature = run(
        &mut session,
        "feature.create",
        json!({"part": part, "type": "script/project/nut@1", "definition": {"size": "6 mm"}}),
    )["id"]
        .clone();
    assert_eq!(status_of(&mut session, &feature).0, "built");

    // Adding a second file with the same id makes both report the clash and fails the feature.
    let info_b = session.script_write("b.ts", nut).unwrap();
    let expected = "scripts/a.ts and scripts/b.ts both declare id 'nut'; rename one";
    assert_eq!(info_b.error.as_deref(), Some(expected));
    let infos = session.scripts();
    assert_eq!(infos.len(), 2);
    for info in &infos {
        assert_eq!(info.error.as_deref(), Some(expected), "{info:?}");
    }
    let (status, message) = status_of(&mut session, &feature);
    assert_eq!(status, "error");
    assert_eq!(message, expected);

    // Removing one file and reloading clears the clash and the feature builds again.
    std::fs::remove_file(dir.join("scripts/b.ts")).unwrap();
    assert!(session.reload_scripts());
    let infos = session.scripts();
    assert_eq!(infos.len(), 1);
    assert_eq!(infos[0].error, None);
    assert_eq!(status_of(&mut session, &feature).0, "built");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A script's cut that takes nothing away fails as a built-in one does (issue 630).
#[test]
fn a_cut_that_removes_nothing_is_an_error() {
    let dir = folder("air");
    let mut session = Session::create(&dir, "Scripts").unwrap();
    session.trust_scripts();
    if session.use_kernel(KernelChoice::Occt).is_err() {
        let required = std::env::var("COLLET_REQUIRE_KERNELS").unwrap_or_default();
        assert!(!required.split(',').any(|k| k.trim() == "occt"));
        eprintln!("skipped: this build has no OpenCASCADE kernel (see docs/building.md)");
        return;
    }
    let (part, pad) = block(&mut session);
    // Out of the material: the pocket is cut into the air above the face.
    let air = script("air", "2 mm").replace("\"reverse\"", "\"forward\"");
    session.script_write("air.ts", &air).unwrap();
    let top = format!("{}/cap-end", pad.as_str().unwrap());
    let cut = run(
        &mut session,
        "feature.create",
        json!({"part": part, "type": "script/project/air@1",
               "definition": {"face": [{"face": top}]}}),
    )["id"]
        .clone();
    let (status, message) = status_of(&mut session, &cut);
    assert_eq!(status, "error", "{message}");
    assert!(message.contains("does not touch the part"), "{message}");
    assert!((volume(&mut session) - 32000.0).abs() < 1e-6);
    let _ = std::fs::remove_dir_all(&dir);
}
