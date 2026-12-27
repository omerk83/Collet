//! The drawing document in a session (task 20-1): `.colletdrw` files, title blocks filled from
//! the model's properties, and links that survive Save As.

use std::path::PathBuf;

use collet_app_core::Session;
use collet_commands::Actor;
use collet_core::{IdSource, RandomIds};
use serde_json::{Value, json};

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let folder = std::env::temp_dir().join(format!("collet-drawing-{}", RandomIds.suffix()));
        std::fs::create_dir_all(&folder).expect("makes");
        Self(folder)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run(session: &mut Session, command: &str, params: Value) -> Value {
    session
        .run(Actor::Cli, command, params)
        .unwrap_or_else(|e| panic!("{command}: {e}"))
}

fn fields(session: &mut Session, drawing: &Value) -> Value {
    run(session, "drawing.title_block", json!({"drawing": drawing}))["sheets"][0].clone()
}

fn set(session: &mut Session, part: &Value, name: &str, value: &str) {
    run(
        session,
        "property.set",
        json!({"part": part, "name": name, "value": value}),
    );
}

#[test]
fn a_title_block_follows_the_models_properties_across_files_and_save_as() {
    let scratch = Scratch::new();
    let model = scratch.0.join("parts/bracket.colletprt");
    let file = scratch.0.join("bracket.colletdrw");

    let mut part_file = Session::create(&model, "Bracket").expect("creates");
    let part = run(&mut part_file, "part.create", json!({"name": "Bracket"}))["id"].clone();
    set(&mut part_file, &part, "PartNumber", "BR-001");
    set(&mut part_file, &part, "Description", "LEFT BRACKET");
    run(
        &mut part_file,
        "material.set",
        json!({"part": part, "name": "6061-T6 aluminium", "density": 2.7}),
    );
    part_file.save().expect("saves");
    part_file.close().expect("closes");

    let mut session = Session::create(&file, "Bracket drawing").expect("creates");
    let drawing = {
        let project = &session.bus().committed().project;
        let drawing = project.drawings().next().expect("a drawing with a sheet");
        assert_eq!(drawing.sheets.len(), 1);
        json!(drawing.id)
    };
    run(
        &mut session,
        "drawing.set",
        json!({"drawing": drawing, "model": {"path": "parts/bracket.colletprt"}}),
    );
    run(
        &mut session,
        "drawing.property_set",
        json!({"drawing": drawing, "name": "DrawnBy", "value": "OK"}),
    );
    let got = fields(&mut session, &drawing);
    assert_eq!(got["problems"], json!([]));
    assert_eq!(got["fields"]["title"], "LEFT BRACKET");
    assert_eq!(got["fields"]["number"], "BR-001");
    assert_eq!(got["fields"]["material"], "6061-T6 aluminium");
    assert_eq!(got["fields"]["drawn_by"], "OK");
    assert_eq!(got["fields"]["sheet"], "1 OF 1");
    assert_eq!(got["fields"]["scale"], "1:1");
    assert_eq!(got["fields"]["size"], "A");
    assert_eq!(got["fields"]["revision"], "");

    // Saved, closed and reopened: the same bytes and the same title block.
    session.save().expect("saves");
    session.close().expect("closes");
    let first = std::fs::read(&file).expect("file");
    let mut session = Session::open(&file).expect("opens");
    assert!(session.warnings().is_empty(), "{:?}", session.warnings());
    session.save().expect("saves");
    assert_eq!(std::fs::read(&file).expect("file"), first);
    assert_eq!(fields(&mut session, &drawing), got);

    // A property changes in the part: the title block follows.
    let mut part_file = Session::open(&model).expect("opens");
    set(&mut part_file, &part, "description", "RIGHT BRACKET");
    set(&mut part_file, &part, "Revision", "B");
    run(
        &mut part_file,
        "property.delete",
        json!({"part": part, "name": "Description"}),
    );
    part_file.save().expect("saves");
    part_file.close().expect("closes");
    let got = fields(&mut session, &drawing);
    assert_eq!(got["fields"]["title"], "RIGHT BRACKET");
    assert_eq!(got["fields"]["revision"], "B");

    // Saved elsewhere, the link still leads to the part.
    let moved = scratch.0.join("drawings/deep/bracket.colletdrw");
    std::fs::create_dir_all(moved.parent().expect("parent")).expect("makes");
    session.save_as(&moved).expect("saves as");
    let project = &session.bus().committed().project;
    let link = project.drawings().next().and_then(|d| d.model.clone());
    assert_eq!(
        link.expect("model").file.as_deref(),
        Some("../../parts/bracket.colletprt")
    );
    assert_eq!(fields(&mut session, &drawing)["fields"]["revision"], "B");

    // A model file that is gone is said, and nothing is made up.
    std::fs::remove_file(&model).expect("removes");
    let got = fields(&mut session, &drawing);
    assert_eq!(got["fields"]["title"], "");
    assert_eq!(got["fields"]["scale"], "1:1");
    assert!(
        got["problems"][0]
            .as_str()
            .expect("a problem")
            .contains("bracket.colletprt"),
        "{got}"
    );
}

#[test]
fn a_drawing_of_a_part_in_the_same_project_weighs_it_in_its_configuration() {
    let scratch = Scratch::new();
    let folder = scratch.0.join("project");
    let mut session = Session::create(&folder, "Block").expect("creates");
    let part = run(&mut session, "part.create", json!({"name": "Block"}))["id"].clone();
    let sketch = run(
        &mut session,
        "feature.create",
        json!({"part": part, "type": "builtin/sketch", "definition": {"plane": {"datum": "XY"}}}),
    )["id"]
        .clone();
    run(
        &mut session,
        "sketch.polygon",
        json!({"part": part, "sketch": sketch, "center": [0.0, 0.0], "corner": [10.0, 10.0],
               "sides": 4}),
    );
    run(
        &mut session,
        "feature.create",
        json!({"part": part, "type": "builtin/extrude",
               "definition": {"profile": {"sketch": sketch}, "end": "blind",
               "depth": "10 mm"}}),
    );
    set(&mut session, &part, "Finish", "=2 * 3 mm");
    let drawing = run(
        &mut session,
        "drawing.create",
        json!({"name": "D", "model": {"document": part}}),
    )["id"]
        .clone();
    let got = fields(&mut session, &drawing);
    assert_eq!(got["problems"], json!([]), "{got}");
    assert_eq!(got["fields"]["finish"], "6 mm");
    // A square of diagonal 20*sqrt(2), 10 mm high: 4000 mm3 of the default 1.24 g/cm3.
    assert_eq!(got["fields"]["weight"], "5.0 g");
}

#[test]
fn a_deleted_drawings_folder_goes_with_the_next_save() {
    let scratch = Scratch::new();
    let folder = scratch.0.join("project");
    let mut session = Session::create(&folder, "P").expect("creates");
    run(&mut session, "part.create", json!({"name": "Block"}));
    let drawing = run(&mut session, "drawing.create", json!({"name": "D"}))["id"].clone();
    session.save().expect("saves");
    assert!(folder.join("drawings/d/drawing.json").exists());
    run(&mut session, "drawing.delete", json!({"drawing": drawing}));
    session.save().expect("saves");
    assert!(!folder.join("drawings/d").exists());
}

#[test]
fn a_drawing_of_an_assembly_weighs_every_component() {
    let scratch = Scratch::new();
    let part_file = scratch.0.join("peg.colletprt");
    let mut session = Session::create(&part_file, "Peg").expect("creates");
    let part = run(&mut session, "part.create", json!({"name": "Peg"}))["id"].clone();
    let sketch = run(
        &mut session,
        "feature.create",
        json!({"part": part, "type": "builtin/sketch", "definition": {"plane": {"datum": "XY"}}}),
    )["id"]
        .clone();
    run(
        &mut session,
        "sketch.polygon",
        json!({"part": part, "sketch": sketch, "center": [0.0, 0.0], "corner": [10.0, 10.0],
               "sides": 4}),
    );
    run(
        &mut session,
        "feature.create",
        json!({"part": part, "type": "builtin/extrude",
               "definition": {"profile": {"sketch": sketch}, "end": "blind",
               "depth": "10 mm"}}),
    );
    session.save().expect("saves");
    session.close().expect("closes");

    // A layout: a part with a sketch and nothing else.
    let layout_file = scratch.0.join("layout.colletprt");
    let mut session = Session::create(&layout_file, "Layout").expect("creates");
    let layout = run(&mut session, "part.create", json!({"name": "Layout"}))["id"].clone();
    run(
        &mut session,
        "feature.create",
        json!({"part": layout, "type": "builtin/sketch", "definition": {"plane": {"datum": "XY"}}}),
    );
    session.save().expect("saves");
    session.close().expect("closes");

    let asm_file = scratch.0.join("pair.colletasm");
    let mut session = Session::create(&asm_file, "Pair").expect("creates");
    let assembly = {
        let project = &session.bus().committed().project;
        json!(project.assemblies().next().expect("an assembly").id)
    };
    for _ in 0..2 {
        run(
            &mut session,
            "component.insert",
            json!({"assembly": assembly, "path": "peg.colletprt"}),
        );
    }
    run(
        &mut session,
        "component.insert",
        json!({"assembly": assembly, "path": "layout.colletprt"}),
    );
    session.save().expect("saves");
    session.close().expect("closes");

    let mut session = Session::create(&scratch.0.join("pair.colletdrw"), "Pair").expect("creates");
    let drawing = {
        let project = &session.bus().committed().project;
        json!(project.drawings().next().expect("a drawing").id)
    };
    run(
        &mut session,
        "drawing.set",
        json!({"drawing": drawing, "model": {"path": "pair.colletasm"}}),
    );
    let got = fields(&mut session, &drawing);
    assert_eq!(got["problems"], json!([]), "{got}");
    // Two of the 4000 mm3 pegs.
    assert_eq!(got["fields"]["weight"], "9.9 g");

    // What a section view offers to leave uncut.
    let of = session
        .working_snapshot()
        .project
        .drawings()
        .next()
        .expect("a drawing")
        .model
        .clone();
    let parts = session.drawing_components(&of.expect("a model"));
    let names: Vec<&str> = parts.iter().map(|p| p.1.as_str()).collect();
    assert_eq!(names.len(), 3, "{names:?}");
    assert!(names.iter().all(|n| n.ends_with('>')), "{names:?}");

    // A component that is gone would make the weight a lie: it is said instead.
    std::fs::remove_file(&part_file).expect("removes");
    let got = fields(&mut session, &drawing);
    assert_eq!(got["fields"]["weight"], "");
    assert!(
        got["problems"][0]
            .as_str()
            .expect("a problem")
            .contains("peg"),
        "{got}"
    );
}

#[test]
fn a_renamed_model_file_is_found_again_for_the_drawing() {
    let scratch = Scratch::new();
    let old = scratch.0.join("peg.colletprt");
    let mut session = Session::create(&old, "Peg").expect("creates");
    let part = run(&mut session, "part.create", json!({"name": "Peg"}))["id"].clone();
    session.save().expect("saves");
    session.close().expect("closes");

    let mut session = Session::create(&scratch.0.join("peg.colletdrw"), "Peg").expect("creates");
    let drawing = {
        let project = &session.bus().committed().project;
        project.drawings().next().expect("a drawing").id.clone()
    };
    run(
        &mut session,
        "drawing.set",
        json!({"drawing": drawing, "model": {"path": "peg.colletprt", "document": part}}),
    );
    let new = scratch.0.join("pin.colletprt");
    assert_eq!(session.drawing_relinks(&drawing, &old), Vec::<Value>::new());
    std::fs::rename(&old, &new).expect("renames");
    assert_eq!(
        session.drawing_relinks(&drawing, &new),
        vec![json!({"from": "peg.colletprt", "to": "pin.colletprt"})]
    );
}

#[test]
fn the_rev_box_shows_the_latest_revision_of_the_table() {
    let scratch = Scratch::new();
    let file = scratch.0.join("bracket.colletdrw");
    let mut session = Session::create(&file, "Bracket drawing").expect("creates");
    let (drawing, sheet) = {
        let project = &session.bus().committed().project;
        let drawing = project.drawings().next().expect("a drawing with a sheet");
        (json!(drawing.id), json!(drawing.sheets[0].id))
    };
    assert_eq!(fields(&mut session, &drawing)["fields"]["revision"], "");
    let table = run(
        &mut session,
        "annotation.add",
        json!({"drawing": drawing, "sheet": sheet, "kind": "revisions",
               "revisions": [{"rev": "A"}]}),
    )["id"]
        .clone();
    assert_eq!(fields(&mut session, &drawing)["fields"]["revision"], "A");
    run(
        &mut session,
        "annotation.set",
        json!({"drawing": drawing, "annotation": table,
               "revisions": [{"rev": "A"}, {"rev": "B"}]}),
    );
    assert_eq!(fields(&mut session, &drawing)["fields"]["revision"], "B");
    // What is typed into the box stays.
    run(
        &mut session,
        "sheet.set_field",
        json!({"drawing": drawing, "sheet": sheet, "field": "revision", "text": "7"}),
    );
    assert_eq!(fields(&mut session, &drawing)["fields"]["revision"], "7");
}
