//! STEP out of a part and into another as one `builtin/import` feature. Needs OpenCASCADE;
//! skipped without it unless `COLLET_REQUIRE_KERNELS` names it.
#![allow(clippy::unwrap_used)]

use std::f64::consts::PI;
use std::path::{Path, PathBuf};

use collet_app_core::{KernelChoice, Session};
use collet_commands::Actor;
use serde_json::{Value, json};

const LENGTH: f64 = 40.0;
const WIDTH: f64 = 20.0;
const HEIGHT: f64 = 10.0;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("collet-step-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn open(dir: &Path) -> Option<Session> {
    let mut session = if dir.join("project.json").exists() {
        Session::open(dir).unwrap()
    } else {
        Session::create(dir, "Step").unwrap()
    };
    if session.use_kernel(KernelChoice::Occt).is_err() {
        let required = std::env::var("COLLET_REQUIRE_KERNELS").unwrap_or_default();
        assert!(
            !required.split(',').any(|k| k.trim() == "occt"),
            "COLLET_REQUIRE_KERNELS names occt, but this build does not have it"
        );
        eprintln!("skipped: this build has no OpenCASCADE kernel (see docs/building.md)");
        return None;
    }
    Some(session)
}

fn run(session: &mut Session, command: &str, params: Value) -> Value {
    session
        .run(Actor::Cli, command, params)
        .unwrap_or_else(|e| panic!("{command}: {e}"))
}

/// A part with a block of `LENGTH` x `WIDTH` x `HEIGHT`; returns its id and the extrude's.
fn block(session: &mut Session) -> (Value, Value) {
    let part = run(session, "part.create", json!({"name": "Block"}))["id"].clone();
    let corners = [[0.0, 0.0], [LENGTH, 0.0], [LENGTH, WIDTH], [0.0, WIDTH]];
    let lines: Vec<Value> = (0..4)
        .map(|i| {
            json!({"id": format!("e_b{}", i + 1),
                   "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
        })
        .collect();
    let sketch = run(
        session,
        "feature.create",
        json!({"part": part, "type": "builtin/sketch",
               "definition": {"plane": {"datum": "XY"}, "entities": lines}}),
    )["id"]
        .clone();
    let extrude = run(
        session,
        "feature.create",
        json!({"part": part, "type": "builtin/extrude",
               "definition": {"profile": {"sketch": sketch}, "depth": "10 mm"}}),
    )["id"]
        .clone();
    (part, extrude)
}

fn bodies(session: &mut Session) -> Vec<Value> {
    let report = session.rebuild();
    report["parts"][0]["bodies"].as_array().unwrap().clone()
}

fn near(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() <= 1e-6 * expected,
        "{actual} is not {expected}"
    );
}

#[test]
fn a_filleted_block_goes_out_and_comes_back_with_the_same_volume_and_faces() {
    let source = scratch("out");
    let Some(mut a) = open(&source) else {
        return;
    };
    let (part, extrude) = block(&mut a);
    // One 40 mm edge of the top face, between the cap and a side.
    run(
        &mut a,
        "feature.create",
        json!({"part": part, "type": "builtin/fillet", "definition": {
            "edges": [{"edge": {"between": [
                format!("{}/side/e_b1", extrude.as_str().unwrap()),
                format!("{}/cap-end", extrude.as_str().unwrap())]}}],
            "radius": "2 mm"}}),
    );
    let before = bodies(&mut a).remove(0);
    let file = source.join("out/block.step");
    run(
        &mut a,
        "part.export_step",
        json!({"part": part, "path": file.to_str().unwrap()}),
    );
    assert!(
        std::fs::read_to_string(&file)
            .unwrap()
            .starts_with("ISO-10303-21;")
    );

    let target = scratch("in");
    let mut b = open(&target).unwrap();
    let part = run(&mut b, "part.create", json!({"name": "Imported"}))["id"].clone();
    let imported = run(
        &mut b,
        "part.import_step",
        json!({"part": part, "path": file.to_str().unwrap()}),
    );
    assert_eq!(imported["name"], json!("block"));
    let after = bodies(&mut b);
    assert_eq!(after.len(), 1);
    near(
        after[0]["volume"].as_f64().unwrap(),
        before["volume"].as_f64().unwrap(),
    );
    assert_eq!(after[0]["surfaces"], before["surfaces"]);
    assert_eq!(after[0]["faces"], before["faces"]);
    assert_eq!(after[0]["valid"], json!(true));
}

#[test]
fn a_fillet_on_an_imported_edge_survives_a_save_and_reload() {
    let source = scratch("blk");
    let Some(mut a) = open(&source) else {
        return;
    };
    let (part, _) = block(&mut a);
    let file = source.join("block.step");
    run(
        &mut a,
        "part.export_step",
        json!({"part": part, "path": file.to_str().unwrap()}),
    );

    let target = scratch("fillet");
    let mut b = open(&target).unwrap();
    let part = run(&mut b, "part.create", json!({"name": "Imported"}))["id"].clone();
    let import = run(
        &mut b,
        "part.import_step",
        json!({"part": part, "path": file.to_str().unwrap()}),
    )["id"]
        .clone();
    let vertical = json!({"query": {"filter": {
        "input": {"created_by": {"feature": import, "kind": "edge"}},
        "where": {"parallel_to": "Z"}}}});
    run(
        &mut b,
        "feature.create",
        json!({"part": part, "type": "builtin/fillet",
               "definition": {"edges": [vertical], "radius": "1 mm"}}),
    );
    let expected = LENGTH * WIDTH * HEIGHT - 4.0 * (1.0 - PI / 4.0) * HEIGHT;
    let report = b.rebuild();
    assert_eq!(report["clean"], json!(true), "{report:#}");
    near(
        report["parts"][0]["bodies"][0]["volume"].as_f64().unwrap(),
        expected,
    );

    // The STEP file is inside the project folder, content-addressed.
    b.save().unwrap();
    let imports: Vec<_> = std::fs::read_dir(target.join("parts/imported/imports"))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(imports.len(), 1, "{imports:?}");
    assert!(imports[0].ends_with(".step") && imports[0].len() == 64 + 5);
    b.close().unwrap();

    // Delete the file the import came from: the project does not need it.
    std::fs::remove_file(&file).unwrap();
    let mut c = open(&target).unwrap();
    let report = c.rebuild();
    assert_eq!(report["clean"], json!(true), "{report:#}");
    let fillet = &report["parts"][0]["features"][1];
    assert_eq!(fillet["status"], json!("built"), "{report:#}");
    // The imported faces carry geometric names, the same after the reload.
    let names: Vec<String> = c.display().bodies[0]
        .faces
        .iter()
        .map(|f| f.name.clone())
        .collect();
    assert!(names.iter().any(|n| n.contains("/imported/#")), "{names:?}");
    near(
        report["parts"][0]["bodies"][0]["volume"].as_f64().unwrap(),
        expected,
    );
}

#[test]
fn a_folder_without_its_imports_says_which_file_is_missing() {
    let source = scratch("lost");
    let Some(mut a) = open(&source) else {
        return;
    };
    let (part, _) = block(&mut a);
    let file = source.join("block.step");
    run(
        &mut a,
        "part.export_step",
        json!({"part": part, "path": file.to_str().unwrap()}),
    );
    run(
        &mut a,
        "part.import_step",
        json!({"part": part, "path": file.to_str().unwrap()}),
    );
    a.save().unwrap();
    a.close().unwrap();
    std::fs::remove_dir_all(source.join("parts/block/imports")).unwrap();
    let mut b = open(&source).unwrap();
    let report = b.rebuild();
    let import = &report["parts"][0]["features"][2];
    assert_eq!(import["status"], json!("error"), "{report:#}");
    assert!(
        import["message"]
            .as_str()
            .unwrap()
            .contains("imports folder"),
        "{import:#}"
    );
}

#[test]
fn a_step_file_in_inches_from_another_cad_system_comes_in_as_millimetres() {
    // `tests/data/other-cad-block-inch.step` is written the way SolidWorks writes a part: an
    // AP214 product with a manifold solid, its length unit declared as the inch.
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/other-cad-block-inch.step");
    let dir = scratch("inch");
    let Some(mut session) = open(&dir) else {
        return;
    };
    let part = run(&mut session, "part.create", json!({"name": "Inch"}))["id"].clone();
    run(
        &mut session,
        "part.import_step",
        json!({"part": part, "path": file.to_str().unwrap()}),
    );
    let report = session.rebuild();
    assert_eq!(report["clean"], json!(true), "{report:#}");
    let bodies = report["parts"][0]["bodies"].as_array().unwrap();
    assert_eq!(bodies.len(), 1);
    // 1 x 2 x 0.5 inch.
    near(bodies[0]["volume"].as_f64().unwrap(), 25.4_f64.powi(3));
    assert_eq!(bodies[0]["surfaces"], json!({"plane": 6}));
    assert_eq!(bodies[0]["unverified_names"], json!(0));
}

#[test]
fn an_assembly_exported_by_command_comes_back_with_one_solid_per_component() {
    let source = scratch("asm-out");
    let Some(mut a) = open(&source) else {
        return;
    };
    let (part, _) = block(&mut a);
    let volume = bodies(&mut a)[0]["volume"].as_f64().unwrap();
    let assembly = run(&mut a, "assembly.create", json!({"name": "Pair"}))["id"].clone();
    for (x, turn) in [(0.0, 0.0), (100.0, std::f64::consts::FRAC_1_SQRT_2)] {
        let w = if turn == 0.0 { 1.0 } else { turn };
        run(
            &mut a,
            "component.insert",
            json!({"assembly": assembly, "document": part,
                   "pose": {"position": [x, 0.0, 0.0], "rotation": [w, 0.0, 0.0, turn]}}),
        );
    }
    let file = source.join("out/pair.step");
    run(
        &mut a,
        "assembly.export_step",
        json!({"assembly": assembly, "path": file.to_str().unwrap()}),
    );

    let target = scratch("asm-in");
    let mut b = open(&target).unwrap();
    let part = run(&mut b, "part.create", json!({"name": "Imported"}))["id"].clone();
    run(
        &mut b,
        "part.import_step",
        json!({"part": part, "path": file.to_str().unwrap()}),
    );
    let after = bodies(&mut b);
    assert_eq!(after.len(), 2);
    for body in after {
        near(body["volume"].as_f64().unwrap(), volume);
        assert_eq!(body["valid"], json!(true));
    }
}
