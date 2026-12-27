//! Scenario 4 (R7-2): a script in the project's `scripts/` folder is a feature type with a
//! ribbon button and a panel; the hex nut pocket is placed, edited and rebuilt; a save in an
//! outside editor rebuilds it; a broken script shows its file and line and does not crash.
//! Needs OpenCASCADE (the pocket is a cut); skipped without it unless `COLLET_REQUIRE_KERNELS`
//! names it.

#![allow(clippy::unwrap_used)]

mod common;

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use collet_app_core::{Actor, KernelChoice, Session};
use collet_ui::actions::{Action, Do};
use collet_ui::view3d::Named;
use collet_viewport::Kind;
use egui_kittest::kittest::Queryable as _;
use serde_json::json;

use crate::common::{harness_with, volume};

const NUT: &str = include_str!("../../../scripts/examples/hex-nut-pocket.ts");
const NUT_TYPE: &str = "script/project/hex-nut-pocket@1";

static OPENED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

fn record(path: &Path) -> Result<(), String> {
    OPENED.lock().unwrap().push(path.to_owned());
    Ok(())
}

/// A project with a 40 × 40 × 20 block centred on the origin and the nut script in `scripts/`.
fn project(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("collet-ui-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let mut session = Session::create(&folder, "Nut").expect("creates");
    let mut run = |command: &str, params: serde_json::Value| {
        session
            .run(Actor::Cli, command, params)
            .unwrap_or_else(|e| panic!("{command}: {e}"))
    };
    let part = run("part.create", json!({"name": "Block"}))["id"].clone();
    let corners = [[-20, -20], [20, -20], [20, 20], [-20, 20]];
    let lines: Vec<_> = (0..4)
        .map(|i| {
            json!({"id": format!("e_b{}", i + 1),
                   "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
        })
        .collect();
    let sketch = run(
        "feature.create",
        json!({"part": part, "type": "builtin/sketch", "name": "Outline",
               "definition": {"plane": {"datum": "XY"}, "entities": lines}}),
    )["id"]
        .clone();
    run(
        "feature.create",
        json!({"part": part, "type": "builtin/extrude", "name": "Block",
               "definition": {"profile": {"sketch": sketch}, "depth": "20 mm"}}),
    );
    session.save().expect("saves");
    session.close().expect("closes");
    std::fs::create_dir_all(folder.join("scripts")).expect("makes");
    std::fs::write(folder.join("scripts/hex-nut-pocket.ts"), NUT).expect("writes");
    folder
}

fn hexagon(across_flats: f64) -> f64 {
    3.0_f64.sqrt() / 2.0 * across_flats * across_flats
}

#[test]
fn a_script_is_placed_edited_reloaded_and_reports_its_errors() {
    if !KernelChoice::Occt.available() {
        let required = std::env::var("COLLET_REQUIRE_KERNELS").unwrap_or_default();
        assert!(!required.split(',').any(|k| k.trim() == "occt"));
        eprintln!("skipped: this build has no OpenCASCADE kernel (see docs/building.md)");
        return;
    }
    let folder = project("scripts");
    let mut harness = harness_with(Some(folder.clone()), false, KernelChoice::Occt);
    let session = harness.state_mut().model_mut().session.as_mut();
    session.expect("a session").trust_scripts();
    harness.state_mut().model_mut().script_watch.every = std::time::Duration::ZERO;
    harness.state_mut().model_mut().script_watch.opener = record;
    harness.run();
    assert!((volume(&harness) - 32000.0).abs() < 1e-6);

    // The script is a button on the ribbon, with the panel its params describe.
    let top = {
        let display = harness.state().model().display.as_ref().expect("built");
        let body = &display.bodies[0];
        let face = body
            .faces
            .iter()
            .find(|face| face.name.ends_with("/cap-end"))
            .expect("the top");
        Named {
            body: 0,
            part: body.part.clone(),
            kind: Kind::Face,
            name: face.name.clone(),
            reference: face.reference.clone(),
        }
    };
    harness.state_mut().model_mut().selection.items = vec![top];
    harness.run();
    harness.get_by_label("Hex nut pocket").click();
    harness.run();
    harness.run();
    harness.get_by_label("Across flats");
    harness.get_by_label("Depth");
    harness.get_by_label("OK").click();
    harness.run();
    harness.run();

    let row = harness.state().model().rows().pop().expect("a feature");
    assert_eq!(row.feature_type, NUT_TYPE);
    assert_eq!(row.status, "built");
    // M3 nut: 5.5 mm across flats, 2.4 mm deep.
    let want = 32000.0 - hexagon(5.5) * 2.4;
    assert!(
        (volume(&harness) - want).abs() < 1e-6,
        "{}",
        volume(&harness)
    );

    // Edited by name from the panel's commands: the same feature, other values.
    let model = harness.state_mut().model_mut();
    let definition = {
        let session = model.session.as_mut().expect("open");
        let got = session
            .run(
                Actor::User,
                "feature.get",
                json!({"part": row.part, "id": row.id}),
            )
            .expect("the feature");
        let mut definition = got["definition"]
            .as_object()
            .cloned()
            .expect("a definition");
        definition.insert("acrossFlats".into(), json!("8 mm"));
        definition.insert("depth".into(), json!("4 mm"));
        definition
    };
    model
        .apply(Action::run(
            "feature.edit",
            json!({"part": row.part, "id": row.id, "definition": definition}),
        ))
        .expect("edits");
    harness.run();
    let want = 32000.0 - hexagon(8.0) * 4.0;
    assert!(
        (volume(&harness) - want).abs() < 1e-6,
        "{}",
        volume(&harness)
    );

    // A save in an outside editor builds the feature again with the new script.
    let doubled = NUT.replace("depth: p.depth,", "depth: p.depth.mm * 2,");
    assert_ne!(doubled, NUT);
    std::fs::write(folder.join("scripts/hex-nut-pocket.ts"), doubled).expect("writes");
    harness.run();
    let want = 32000.0 - hexagon(8.0) * 8.0;
    assert!(
        (volume(&harness) - want).abs() < 1e-6,
        "{}",
        volume(&harness)
    );

    // A script that does not parse: the feature shows the error with file and line, the
    // window carries on, and the type and its panel stay.
    let broken = NUT.replace("sketch.polyline(corners);", "sketch.polyline(corners;");
    std::fs::write(folder.join("scripts/hex-nut-pocket.ts"), broken).expect("writes");
    harness.run();
    let model = harness.state().model();
    let row = model.rows().pop().expect("a feature");
    assert_eq!(row.status, "error");
    assert!(row.editable, "the panel is still there");
    let notice = model.notice.clone().expect("a notice");
    assert!(notice.error);
    assert!(
        notice.text.starts_with("scripts/hex-nut-pocket.ts:"),
        "{}",
        notice.text
    );
    let report = &model.display.as_ref().expect("built").report;
    let message = report["parts"][0]["features"][2]["message"]
        .as_str()
        .unwrap();
    assert!(
        message.starts_with("scripts/hex-nut-pocket.ts:"),
        "{message}"
    );
    assert!(
        (volume(&harness) - 32000.0).abs() < 1e-6,
        "the block without the pocket"
    );

    // The tree's menu opens the script in the outside editor.
    let items = row.items();
    let open = items
        .iter()
        .find(|item| item.what == Do::OpenScript)
        .expect("the entry");
    assert_eq!(open.label, "Open script in editor");
    harness.state_mut().model_mut().choose(&row, Do::OpenScript);
    let opened = OPENED.lock().unwrap().clone();
    assert_eq!(opened, [folder.join("scripts").join("hex-nut-pocket.ts")]);

    // Fixed again.
    std::fs::write(folder.join("scripts/hex-nut-pocket.ts"), NUT).expect("writes");
    harness.run();
    let row = harness.state().model().rows().pop().expect("a feature");
    assert_eq!(row.status, "built");
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}
