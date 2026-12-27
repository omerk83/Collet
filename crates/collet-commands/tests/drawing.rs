//! Drawings (task 20-1): the commands, undo and the file format.

use std::sync::Arc;

use collet_commands::{Actor, Bus, Registry, Snapshot};
use collet_doc::{
    Document, MemFiles, Project, Scale, View, ViewDisplay, ViewKind, ViewProjection, ViewSource,
    load, save,
};
use serde_json::{Value, json};

fn bus(project: Project) -> Bus {
    Bus::new(Arc::new(Registry::builtin()), Snapshot::new(project)).expect("bus")
}

fn run(bus: &mut Bus, command: &str, params: Value) -> Value {
    bus.run(Actor::User, command, params)
        .unwrap_or_else(|e| panic!("{command}: {e}"))
}

fn refused(bus: &mut Bus, command: &str, params: Value) -> String {
    bus.run(Actor::User, command, params)
        .expect_err(&format!("{command} was accepted"))
        .to_string()
}

fn files(project: &Project) -> MemFiles {
    let mut files = MemFiles::default();
    save(project, &mut files).expect("saves");
    files
}

/// A drawing of a part, with a second sheet and properties.
fn made() -> (Bus, Value, Value, Value) {
    let mut bus = bus(Project::new("P"));
    let part = run(&mut bus, "part.create", json!({"name": "Bracket"}))["id"].clone();
    let created = run(
        &mut bus,
        "drawing.create",
        json!({"name": "Bracket drawing", "model": {"document": part}, "paper": "asme-b",
               "scale": [1, 2]}),
    );
    let (drawing, sheet) = (created["id"].clone(), created["sheet"].clone());
    (bus, part, drawing, sheet)
}

fn field(bus: &mut Bus, drawing: &Value, sheet: usize, name: &str) -> Value {
    let got = run(bus, "drawing.get", json!({"drawing": drawing}));
    got["sheets"][sheet]["sheet_format"]["texts"]
        .as_array()
        .expect("texts")
        .iter()
        .find(|t| t["field"] == name)
        .unwrap_or_else(|| panic!("no field {name}"))
        .clone()
}

#[test]
fn a_drawing_reopens_identically_and_undo_is_exact() {
    let (mut bus, _, drawing, sheet) = made();
    let empty = files(&bus.committed().project);
    run(
        &mut bus,
        "drawing.property_set",
        json!({"drawing": drawing, "name": "DrawnBy", "value": "OK"}),
    );
    run(&mut bus, "sheet.add", json!({"drawing": drawing}));
    run(
        &mut bus,
        "sheet.set_field",
        json!({"drawing": drawing, "sheet": sheet, "field": "title", "text": "LEFT BRACKET"}),
    );
    run(
        &mut bus,
        "drawing.set",
        json!({"drawing": drawing, "projection": "first_angle"}),
    );

    let written = files(&bus.committed().project);
    let loaded = load(&written).expect("loads");
    assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
    assert_eq!(loaded.project, bus.committed().project);
    assert_eq!(files(&loaded.project).files, written.files);
    assert!(written.files.keys().any(|k| k.contains("/sheets/sh_")));

    for _ in 0..4 {
        bus.undo().expect("undoes");
    }
    assert_eq!(files(&bus.committed().project).files, empty.files);
}

#[test]
fn views_and_keys_of_a_newer_version_are_kept() {
    let (bus, part, drawing, sheet) = made();
    let mut project = bus.committed().project.clone();
    let sheet = serde_json::from_value(sheet).expect("sheet id");
    let source = ViewSource {
        file: None,
        document: serde_json::from_value(part).expect("part id"),
        configuration: None,
        extra: Default::default(),
    };
    let view = |name: &str, kind: ViewKind| View {
        id: collet_core::ViewId::mint(),
        name: name.to_owned(),
        sheet: std::clone::Clone::clone(&sheet),
        source: source.clone(),
        position: [100.0, 80.0],
        scale: Some(Scale(2, 1)),
        view: kind,
        display: ViewDisplay::default(),
        crop: None,
        breaks: Vec::new(),
        broken_out: Vec::new(),
        exploded: false,
        extra: [("later".to_owned(), json!(1))].into_iter().collect(),
    };
    let front = view(
        "Front",
        ViewKind::Known(ViewProjection::Named {
            orientation: "front".to_owned(),
            extra: [("roll".to_owned(), json!(30))].into_iter().collect(),
        }),
    );
    let section = json!({"kind": "unfolded", "from": front.id, "line": [1, 2]});
    let newer = view(
        "Section A-A",
        ViewKind::Other(section.as_object().expect("object").clone()),
    );
    // The kinds that cut a view or show part of it (task 21-2).
    let known = |kind: Value| ViewKind::Known(serde_json::from_value(kind).expect("a kind"));
    let section = view(
        "Section B-B",
        known(
            json!({"kind": "section", "from": front.id, "line": [[0, -5], [0, 5]],
                     "label": "B"}),
        ),
    );
    let mut detail = view(
        "Detail C",
        known(
            json!({"kind": "detail", "from": front.id, "centre": [1.5, 2], "radius": 4,
                     "label": "C"}),
        ),
    );
    detail.crop = serde_json::from_value(json!({"shape": "polygon",
        "points": [[0, 0], [5, 0], [0, 5]]}))
    .expect("an outline");
    detail.breaks = serde_json::from_value(json!([{"runs": "vertical", "from": 10, "to": 60}]))
        .expect("a break");
    detail.broken_out = serde_json::from_value(json!(
        [{"outline": [[0, 0], [2, 0], [2, 2]], "depth": 3.5}]))
    .expect("a pocket");
    let cut = [section.clone(), detail.clone()];
    let id = drawing.as_str().expect("id");
    for document in &mut project.documents {
        if let Document::Drawing(d) = document
            && d.id.as_str() == id
        {
            let d = Arc::make_mut(d);
            d.views = vec![Arc::new(front.clone()), Arc::new(newer.clone())];
            d.views.extend(cut.clone().map(Arc::new));
        }
    }
    let loaded = load(&files(&project)).expect("loads").project;
    assert_eq!(loaded, project);
    let d = loaded.drawings().next().expect("drawing");
    assert_eq!(*d.views[0], front);
    assert_eq!(d.views[1].view, newer.view);
    assert_eq!([(*d.views[2]).clone(), (*d.views[3]).clone()], cut);
}

#[test]
fn sheets_change_paper_and_keep_edited_fields() {
    let (mut bus, _, drawing, sheet) = made();
    run(
        &mut bus,
        "sheet.set_field",
        json!({"drawing": drawing, "sheet": sheet, "field": "title", "text": "PLATE"}),
    );
    let before = field(&mut bus, &drawing, 0, "title");
    run(
        &mut bus,
        "sheet.set",
        json!({"drawing": drawing, "sheet": sheet, "paper": "iso-a4",
               "orientation": "portrait", "scale": [5, 1], "name": "Detail"}),
    );
    let got = run(&mut bus, "drawing.get", json!({"drawing": drawing}));
    assert_eq!(got["sheets"][0]["width"], 210.0);
    assert_eq!(got["sheets"][0]["height"], 297.0);
    assert_eq!(got["sheets"][0]["name"], "Detail");
    let after = field(&mut bus, &drawing, 0, "title");
    assert_eq!(after["text"], "PLATE");
    assert_ne!(after["at"], before["at"]);

    // A sheet added after it is the same paper, with the same edits.
    run(&mut bus, "sheet.add", json!({"drawing": drawing}));
    assert_eq!(field(&mut bus, &drawing, 1, "title")["text"], "PLATE");

    // Back to the built-in format.
    run(
        &mut bus,
        "sheet.set_format",
        json!({"drawing": drawing, "sheet": sheet}),
    );
    assert_ne!(field(&mut bus, &drawing, 0, "title")["text"], "PLATE");
}

#[test]
fn a_template_carries_the_settings_to_a_new_drawing() {
    let (mut bus, _, drawing, sheet) = made();
    run(
        &mut bus,
        "sheet.set_field",
        json!({"drawing": drawing, "sheet": sheet, "field": "finish", "text": "ANODIZE"}),
    );
    run(
        &mut bus,
        "drawing.property_set",
        json!({"drawing": drawing, "name": "DrawnBy", "value": "OK"}),
    );
    let template =
        run(&mut bus, "drawing.template", json!({"drawing": drawing}))["template"].clone();
    let next = run(
        &mut bus,
        "drawing.create",
        json!({"name": "Next", "template": template}),
    )["id"]
        .clone();
    let got = run(&mut bus, "drawing.get", json!({"drawing": next}));
    assert_eq!(got["sheets"][0]["paper"], "asme-b");
    assert_eq!(got["sheets"][0]["scale"], json!([1, 2]));
    assert_eq!(got["properties"][0]["value"], "OK");
    assert_eq!(field(&mut bus, &next, 0, "finish")["text"], "ANODIZE");
}

#[test]
fn what_makes_no_sense_is_refused_and_leaves_no_trace() {
    let (mut bus, part, drawing, sheet) = made();
    let before = files(&bus.committed().project).files;
    let d = &drawing;
    for (command, params, says) in [
        (
            "sheet.set",
            json!({"drawing": d, "sheet": sheet, "scale": [0, 1]}),
            "not a scale",
        ),
        (
            "sheet.set",
            json!({"drawing": d, "sheet": sheet, "paper": "a9"}),
            "not a paper size",
        ),
        (
            "sheet.set",
            json!({"drawing": d, "sheet": sheet, "orientation": "up"}),
            "orientation",
        ),
        (
            "sheet.delete",
            json!({"drawing": d, "sheet": sheet}),
            "at least one sheet",
        ),
        (
            "sheet.set_field",
            json!({"drawing": d, "sheet": sheet, "field": "nope", "text": "x"}),
            "no field",
        ),
        (
            "drawing.set",
            json!({"drawing": d, "projection": "second"}),
            "projection",
        ),
        (
            "drawing.set",
            json!({"drawing": d, "model": {"document": d}}),
            "does not exist",
        ),
        (
            "drawing.set",
            json!({"drawing": d, "model": {"document": part, "file": "/abs.colletprt"}}),
            "relative",
        ),
        (
            "drawing.set",
            json!({"drawing": d, "model": {"document": part, "file": "C:/abs.colletprt"}}),
            "relative",
        ),
        (
            "drawing.property_set",
            json!({"drawing": d, "name": "x", "value": "=1"}),
            "expression",
        ),
    ] {
        let why = refused(&mut bus, command, params);
        assert!(why.contains(says), "{command}: {why}");
    }
    assert_eq!(files(&bus.committed().project).files, before);
    run(&mut bus, "drawing.delete", json!({"drawing": d}));
    assert_eq!(bus.committed().project.drawings().count(), 0);
}

#[test]
fn a_built_in_format_follows_the_paper_and_an_edited_one_stays() {
    let (mut bus, _, drawing, sheet) = made();
    let template =
        run(&mut bus, "drawing.template", json!({"drawing": drawing}))["template"].clone();
    // A template's built-in border is drawn for the paper asked for.
    let next = run(
        &mut bus,
        "drawing.create",
        json!({"name": "Next", "template": template, "paper": "iso-a4"}),
    )["id"]
        .clone();
    let got = run(&mut bus, "drawing.get", json!({"drawing": next}));
    assert_eq!(got["sheets"][0]["sheet_format"]["name"], "iso-a4");
    assert_eq!(
        got["sheets"][0]["sheet_format"]["lines"][0]["to"],
        json!([287.0, 10.0])
    );

    // A line added by hand survives a change of paper.
    let mut format =
        run(&mut bus, "drawing.get", json!({"drawing": drawing}))["sheets"][0]["sheet_format"]
            .clone();
    let lines = format["lines"].as_array_mut().expect("lines");
    lines.push(json!({"from": [10.0, 10.0], "to": [50.0, 10.0]}));
    let count = lines.len();
    run(
        &mut bus,
        "sheet.set_format",
        json!({"drawing": drawing, "sheet": sheet, "sheet_format": format}),
    );
    run(
        &mut bus,
        "sheet.set",
        json!({"drawing": drawing, "sheet": sheet, "paper": "asme-c"}),
    );
    let got = run(&mut bus, "drawing.get", json!({"drawing": drawing}));
    let lines = got["sheets"][0]["sheet_format"]["lines"].as_array();
    assert_eq!(lines.expect("lines").len(), count);
}

#[test]
fn the_tree_lists_drawings_and_a_link_is_relative() {
    let (mut bus, _, drawing, sheet) = made();
    let tree = run(&mut bus, "model.tree", json!({}));
    assert_eq!(tree["drawings"][0]["id"], drawing);
    assert_eq!(tree["drawings"][0]["sheets"][0]["id"], sheet);
    let why = refused(
        &mut bus,
        "drawing.link",
        json!({"drawing": drawing, "files": [{"from": "a", "to": "/b"}]}),
    );
    assert!(why.contains("relative"), "{why}");
}
