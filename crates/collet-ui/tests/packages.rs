//! Packages in the window (task 24-1): install from Tools > Packages, and the warning that has
//! to be answered before a package's scripts run.

mod common;

use collet_app_core::{KernelChoice, PackageState};
use collet_ui::actions::Action;
use collet_ui::{App, Options};
use common::plate::until;
use common::{notice, project};
use eframe::egui;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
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

fn settle(harness: &mut Harness<'_, App>) {
    for _ in 0..3 {
        harness.run();
    }
}

fn states(app: &mut App) -> Vec<PackageState> {
    let session = app.model_mut().session.as_ref().expect("a session");
    session.packages().into_iter().map(|p| p.state).collect()
}

#[test]
fn a_package_is_installed_and_runs_only_after_the_warning_is_answered() {
    let folder = project("packages");
    let dir = std::env::temp_dir().join(format!("collet-ui-registry-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let registry = dir.join("registry");
    let package = registry.join("packages/pins/1.0.0");
    std::fs::create_dir_all(&package).expect("folder");
    std::fs::write(
        package.join("package.json"),
        r#"{"name":"pins","version":"1.0.0","kind":"scripts","license":"MIT",
            "features":[{"file":"pin.ts","id":"pin","version":"1"}]}"#,
    )
    .expect("manifest");
    std::fs::write(package.join("pin.ts"), SCRIPT).expect("script");
    collet_packages::write_index(&registry).expect("index");
    let config = dir.join("config");
    std::fs::create_dir_all(&config).expect("folder");
    let settings = config.join("settings.json");
    std::fs::write(&settings, json!({"package_registry": registry}).to_string()).expect("settings");

    let options = Options {
        project: Some(folder.clone()),
        kernel: Some(KernelChoice::Mock),
        settings: Some(settings),
    };
    let mut harness = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_eframe(|cc| App::new(cc, &options));
    settle(&mut harness);
    for label in ["Tools", "Packages…", "Show what it offers"] {
        harness.get_by_label(label).click();
        settle(&mut harness);
    }
    until(&mut harness, "the registry's list", |app| {
        !app.packages().available.is_empty()
    });
    settle(&mut harness);
    harness.get_by_label("Install pins").click();
    harness.step();
    until(&mut harness, "the install", |app| !app.packages().busy());
    settle(&mut harness);
    assert_eq!(states(harness.state_mut()), [PackageState::NeedsPermission]);

    // The warning is up. "Not now" puts it away without allowing anything.
    harness.get_by_label("Not now").click();
    settle(&mut harness);
    assert!(harness.query_by_label("Allow").is_none());
    assert_eq!(states(harness.state_mut()), [PackageState::NeedsPermission]);

    harness.get_by_label("Allow pins…").click();
    settle(&mut harness);
    harness.get_by_label("Allow").click();
    settle(&mut harness);
    assert_eq!(states(harness.state_mut()), [PackageState::Ready]);

    // A package the document uses is not removed without a second yes (issue 606).
    let model = harness.state_mut().model_mut();
    let part = model
        .apply(Action::run("part.create", json!({"name": "P"})))
        .expect("a part")["id"]
        .clone();
    let params = json!({"part": part, "type": "script/pins/pin@1", "definition": {}});
    model
        .apply(Action::run("feature.create", params))
        .expect("a feature");
    settle(&mut harness);
    harness.get_by_label("Remove pins").click();
    settle(&mut harness);
    assert_eq!(states(harness.state_mut()), [PackageState::Ready]);
    harness.get_by_label("Remove anyway").click();
    settle(&mut harness);
    assert!(states(harness.state_mut()).is_empty());
    let _ = std::fs::remove_dir_all(&folder);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Allowing a script takes its "has not been allowed" line off the status bar (issue 631).
#[test]
fn the_status_line_clears_once_the_script_is_allowed() {
    let folder = project("allow-status");
    let config = std::env::temp_dir().join(format!("collet-ui-allow-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&config);
    std::fs::create_dir_all(&config).expect("folder");
    let options = Options {
        project: Some(folder.clone()),
        kernel: Some(KernelChoice::Mock),
        settings: Some(config.join("settings.json")),
    };
    let mut harness = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_eframe(|cc| App::new(cc, &options));
    harness.state_mut().model_mut().script_watch.every = std::time::Duration::ZERO;
    settle(&mut harness);
    std::fs::create_dir_all(folder.join("scripts")).expect("folder");
    std::fs::write(folder.join("scripts/pin.ts"), SCRIPT).expect("script");
    settle(&mut harness);
    let said = notice(&harness);
    assert!(said.contains("has not been allowed"), "{said}");
    harness.get_by_label("Allow").click();
    settle(&mut harness);
    let said = notice(&harness);
    assert!(!said.contains("has not been allowed"), "{said}");
    let _ = std::fs::remove_dir_all(&folder);
    let _ = std::fs::remove_dir_all(&config);
}
