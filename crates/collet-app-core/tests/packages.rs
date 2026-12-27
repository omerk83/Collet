//! A script package in a project: it does not run until the person allows it, and a changed one
//! is refused (tasks 24-1 and 24-2).
#![allow(clippy::unwrap_used)]

use std::path::Path;

use collet_app_core::scripts::LaterEdits;
use collet_app_core::{PackageState, Session};
use collet_commands::Actor;
use collet_packages::write_index;
use serde_json::json;

const SCRIPT: &str = r#"
import { defineFeature, length } from "collet";

export default defineFeature({
  id: "pin",
  name: "Pin",
  version: "1",
  params: { height: length({ default: "10 mm" }) },
  build(ctx, p) {},
});
"#;

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A registry holding the package `pins`.
fn registry(folder: &Path, version: &str) {
    let package = folder.join("packages/pins").join(version);
    write(
        &package.join("package.json"),
        &format!(
            r#"{{"name":"pins","version":"{version}","kind":"scripts","description":"Pins",
                "license":"MIT","features":[{{"file":"pin.ts","id":"pin","version":"1"}}]}}"#
        ),
    );
    write(&package.join("pin.ts"), SCRIPT);
    write_index(folder).unwrap();
}

#[test]
fn a_package_runs_only_once_allowed_and_only_unchanged() {
    let dir = std::env::temp_dir().join(format!("collet-packages-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let registry_folder = dir.join("registry");
    registry(&registry_folder, "1.0.0");
    let project = dir.join("project");
    Session::create(&project, "p").unwrap();
    let config = dir.join("config");

    let mut session = Session::open(&project).unwrap();
    session.set_config_folder(Some(config.clone()));
    let from = registry_folder.to_str().unwrap();
    let installed = session.install_package(Some(from), "pins", None).unwrap();
    assert_eq!(installed.state, PackageState::NeedsPermission);
    let row = |session: &mut Session| {
        session
            .scripts()
            .into_iter()
            .find(|s| s.file == "pins/pin.ts")
            .unwrap()
    };
    assert!(
        row(&mut session)
            .error
            .unwrap()
            .contains("not been allowed")
    );

    assert!(session.allow_package("pins", "another digest").is_err());
    let allowed = session.allow_package("pins", &installed.digest).unwrap();
    assert_eq!(allowed.state, PackageState::Ready);
    assert_eq!(row(&mut session).error, None);

    // Removing a package in use fails its features by name; installing it again brings them
    // back, without another question (issue 606).
    let run = |session: &mut Session, command: &str, params: serde_json::Value| {
        session.run(Actor::Cli, command, params).unwrap()
    };
    let part = run(&mut session, "part.create", json!({"name": "P"}))["id"].clone();
    let params = json!({"part": part, "type": "script/pins/pin@1", "definition": {}});
    let feature = run(&mut session, "feature.create", params)["id"].clone();
    let status = |session: &mut Session| {
        let report = session.rebuild();
        let parts = report["parts"].as_array().unwrap().clone();
        let found = parts
            .iter()
            .flat_map(|p| p["features"].as_array().unwrap())
            .find(|f| f["id"] == feature)
            .unwrap();
        (found["status"].to_string(), found["message"].to_string())
    };
    assert_eq!(status(&mut session).0, "\"built\"");
    session.remove_package("pins").unwrap();
    let (state, message) = status(&mut session);
    assert_eq!(state, "\"error\"");
    assert!(message.contains("`pins` is not installed"), "{message}");
    session.install_package(Some(from), "pins", None).unwrap();
    assert_eq!(status(&mut session).0, "\"built\"");

    // The same content is still allowed in a new session, on this computer only.
    drop(session);
    let mut session = Session::open(&project).unwrap();
    session.set_config_folder(Some(config.clone()));
    assert_eq!(session.packages()[0].state, PackageState::Ready);
    session.set_config_folder(Some(dir.join("another computer")));
    assert_eq!(session.packages()[0].state, PackageState::NeedsPermission);
    session.set_config_folder(Some(config));

    write(&project.join("scripts/pins/pin.ts"), "// changed\n");
    session.reload_scripts();
    assert!(matches!(
        session.packages()[0].state,
        PackageState::Changed(_)
    ));
    assert!(row(&mut session).error.unwrap().contains("changed"));
    let digest = session.packages()[0].digest.clone();
    assert!(session.allow_package("pins", &digest).is_err());

    session.remove_package("pins").unwrap();
    assert!(session.packages().is_empty());
    assert!(!project.join("scripts/pins").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

/// A script that came with a project waits; one Collet wrote runs; a yes can cover later edits.
#[test]
fn a_script_that_was_not_written_here_waits_for_a_yes() {
    let dir = std::env::temp_dir().join(format!("collet-held-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let project = dir.join("project");
    Session::create(&project, "p").unwrap();
    let file = project.join("scripts/pin.ts");
    write(&file, SCRIPT);
    let config = dir.join("config");
    let open = |config: &Path| {
        let mut session = Session::open(&project).unwrap();
        session.set_config_folder(Some(config.to_owned()));
        session
    };

    let mut session = open(&config);
    let held = session.held_scripts();
    assert_eq!(held.len(), 1);
    assert!(
        session.scripts()[0]
            .error
            .clone()
            .unwrap()
            .contains("not been allowed")
    );
    assert!(
        session
            .allow_script("pin.ts", "another", LaterEdits::Ask)
            .is_err()
    );
    session
        .allow_script("pin.ts", &held[0].digest, LaterEdits::Ask)
        .unwrap();
    assert!(session.held_scripts().is_empty());
    assert_eq!(session.scripts()[0].error, None);

    // Remembered on this computer. A changed text waits, and keeps the feature type.
    drop(session);
    let mut session = open(&config);
    assert!(session.held_scripts().is_empty());
    write(&file, &SCRIPT.replace("10 mm", "11 mm"));
    session.reload_scripts();
    assert_eq!(session.held_scripts().len(), 1);
    assert!(session.scripts()[0].type_name.is_some());

    // With later edits, saving again does not ask.
    let held = session.held_scripts();
    session
        .allow_script("pin.ts", &held[0].digest, LaterEdits::Always)
        .unwrap();
    write(&file, &SCRIPT.replace("10 mm", "12 mm"));
    session.reload_scripts();
    assert!(session.held_scripts().is_empty());

    // What Collet writes itself runs at once.
    let row = session
        .script_write("own.ts", &SCRIPT.replace("\"pin\"", "\"own\""))
        .unwrap();
    assert_eq!(row.error, None);
    let elsewhere = open(&dir.join("another computer"));
    assert_eq!(elsewhere.held_scripts().len(), 2);
    let _ = std::fs::remove_dir_all(&dir);
}
