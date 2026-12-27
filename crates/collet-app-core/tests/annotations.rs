//! Notes, datums, geometric tolerances, finish and weld symbols and the revision table
//! through the commands (Block 8, task 22-1). Skipped without OpenCASCADE.
#![allow(clippy::unwrap_used)]

use collet_app_core::{Actor, KernelChoice, Modeler, Session};
use serde_json::{Value, json};

fn run(session: &mut Session, command: &str, params: Value) -> Value {
    session
        .run(Actor::Cli, command, params)
        .unwrap_or_else(|e| panic!("{command}: {e}"))
}

fn refused(session: &mut Session, params: Value) -> String {
    session
        .run(Actor::Cli, "annotation.add", params)
        .expect_err("refused")
        .to_string()
}

#[test]
fn a_sheet_with_every_symbol_follows_its_model() {
    let folder = std::env::temp_dir().join(format!("collet-annotations-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let mut s = Session::create(&folder, "Drawn").unwrap();
    let Some(kernel) = KernelChoice::Occt.open() else {
        return;
    };
    s.use_modeler(Modeler::on(kernel));
    let part = run(&mut s, "part.create", json!({"name": "Plate"}))["id"].clone();
    let corners = [[0, 0], [80, 0], [80, 50], [0, 50]];
    let sides: Vec<Value> = (0..4)
        .map(|i| {
            json!({"id": format!("e_r{i}"),
                   "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
        })
        .collect();
    let feature = |s: &mut Session, kind: &str, definition: Value| {
        run(
            s,
            "feature.create",
            json!({"part": part, "type": format!("builtin/{kind}"), "definition": definition}),
        )["id"]
            .clone()
    };
    let sketch = feature(
        &mut s,
        "sketch",
        json!({"plane": {"datum": "XY"}, "entities": sides}),
    );
    feature(
        &mut s,
        "extrude",
        json!({"profile": {"sketch": sketch}, "depth": "10 mm"}),
    );
    let points = feature(
        &mut s,
        "sketch",
        json!({"plane": {"datum": "XY"}, "entities": [
            {"id": "e_h1", "point": {"at": [20, 25]}},
        ]}),
    );
    let hole = feature(
        &mut s,
        "hole",
        json!({"points": {"sketch": points}, "flip": "yes", "kind": "simple", "size": "M6"}),
    );
    let made = run(
        &mut s,
        "drawing.create",
        json!({"name": "D", "model": {"document": part}, "paper": "asme-b"}),
    );
    let (drawing, sheet) = (made["id"].clone(), made["sheet"].clone());
    let view = run(
        &mut s,
        "view.add",
        json!({"drawing": drawing, "sheet": sheet, "position": [150.0, 120.0],
               "kind": {"kind": "named", "orientation": "top"}}),
    )["id"]
        .clone();
    let targets = run(
        &mut s,
        "dimension.anchors",
        json!({"drawing": drawing, "view": view}),
    );
    let targets = targets["anchors"].as_array().unwrap().clone();
    let near = |p: &Value, x: f64, y: f64| {
        (p[0].as_f64().unwrap() - x).hypot(p[1].as_f64().unwrap() - y) < 1e-6
    };
    let edge = |from: [f64; 2], to: [f64; 2]| {
        targets
            .iter()
            .find(|t| {
                let p = &t["points"];
                t["shape"] == "line"
                    && (near(&p[0], from[0], from[1]) && near(&p[1], to[0], to[1])
                        || near(&p[1], from[0], from[1]) && near(&p[0], to[0], to[1]))
            })
            .unwrap()["anchor"]
            .clone()
    };
    let bottom = edge([110.0, 95.0], [190.0, 95.0]);
    let left = edge([110.0, 95.0], [110.0, 145.0]);
    let top = edge([110.0, 145.0], [190.0, 145.0]);
    let right = edge([190.0, 95.0], [190.0, 145.0]);
    let rim = targets.iter().find(|t| t["shape"] == "circle").unwrap()["anchor"].clone();

    let add = |s: &mut Session, mut params: Value| {
        params["drawing"] = drawing.clone();
        run(s, "annotation.add", params)["id"].clone()
    };
    let on = |kind: &str, anchor: &Value, at: [f64; 2]| json!({"view": view, "kind": kind, "anchor": anchor, "position": at});
    let mut datum_a = on("datum", &bottom, [-15.0, -40.0]);
    datum_a["text"] = json!(["A"]);
    add(&mut s, datum_a);
    let mut datum_b = on("datum", &left, [-55.0, 8.0]);
    datum_b["text"] = json!(["B"]);
    add(&mut s, datum_b);
    let mut position = on("frame", &rim, [15.0, 45.0]);
    position["frames"] = json!([{"symbol": "position", "tolerance": "0.2", "diameter": true,
                                 "modifier": "M", "datums": ["A", "B(M)"]}]);
    let position = add(&mut s, position);
    let mut flat = on("frame", &top, [-40.0, 45.0]);
    flat["frames"] = json!([{"symbol": "flatness", "tolerance": "0.05"}]);
    add(&mut s, flat);
    let mut finish = on("finish", &right, [55.0, 5.0]);
    finish["finish"] = json!({"removal": "machined", "roughness": "Ra 1.6"});
    add(&mut s, finish);
    let mut weld = on("weld", &right, [60.0, -30.0]);
    weld["weld"] = json!({"kind": "fillet", "size": "4", "length": "20", "all_around": true});
    weld["text"] = json!(["GMAW"]);
    add(&mut s, weld);
    add(
        &mut s,
        json!({"sheet": sheet, "kind": "note", "position": [30.0, 60.0],
               "text": ["NOTES:", "1. DEBURR ALL EDGES."]}),
    );
    add(
        &mut s,
        json!({"sheet": sheet, "kind": "revisions", "revisions": [
            {"rev": "A", "description": "First issue", "date": "2026-12-25", "approved": "OK"}]}),
    );

    // What cannot be said is refused.
    let again = json!({"drawing": drawing, "view": view, "kind": "datum", "anchor": top,
                       "text": ["A"]});
    assert!(refused(&mut s, again).contains("already used"));
    let form = json!({"drawing": drawing, "view": view, "kind": "frame", "anchor": top,
        "frames": [{"symbol": "flatness", "tolerance": "0.1", "datums": ["A"]}]});
    assert!(refused(&mut s, form).contains("no datums"));
    let nowhere = json!({"drawing": drawing, "sheet": sheet, "kind": "note", "text": ["x"]});
    assert!(refused(&mut s, nowhere).contains("position"));

    let list = |s: &mut Session| {
        run(s, "annotation.list", json!({"drawing": drawing}))["annotations"]
            .as_array()
            .unwrap()
            .clone()
    };
    let all = list(&mut s);
    assert_eq!(all.len(), 8);
    assert!(all.iter().all(|a| a["status"] == "shown"), "{all:?}");

    // One without a position keeps clear of a dimension that was placed the same way.
    let length = run(
        &mut s,
        "dimension.add",
        json!({"drawing": drawing, "view": view, "kind": "horizontal", "anchors": [left, right]}),
    )["id"]
        .clone();
    let mut auto = json!({"drawing": drawing, "view": view, "kind": "datum", "anchor": top,
                          "text": ["C"]});
    let auto = run(&mut s, "annotation.add", auto.take())["id"].clone();
    let text =
        run(&mut s, "dimension.list", json!({"drawing": drawing}))["dimensions"][0]["at"].clone();
    let datum = list(&mut s).into_iter().find(|a| a["id"] == auto).unwrap();
    let apart = |k: usize| datum["at"][k].as_f64().unwrap() - text[k].as_f64().unwrap();
    assert!(apart(0).hypot(apart(1)) > 8.0, "{datum} on {text}");
    for (command, field, id) in [
        ("annotation.delete", "annotation", auto),
        ("dimension.delete", "dimension", length),
    ] {
        run(&mut s, command, json!({"drawing": drawing, field: id}));
    }

    let file = folder.join("plate.pdf");
    let written = run(
        &mut s,
        "drawing.export",
        json!({"path": file.to_string_lossy()}),
    );
    assert_eq!(written["warnings"], json!([]));

    // The hole goes: its frame says so and keeps its place, the rest stay.
    run(&mut s, "feature.delete", json!({"part": part, "id": hole}));
    for a in list(&mut s) {
        let lost = a["id"] == position;
        assert_eq!(a["status"] != "shown", lost, "{a}");
    }
    // Saved and opened again, they are all there; a deleted view takes its own along.
    s.save().unwrap();
    let mut s = Session::open(&folder).unwrap();
    s.use_modeler(Modeler::on(KernelChoice::Occt.open().unwrap()));
    assert_eq!(list(&mut s).len(), 8);
    run(
        &mut s,
        "view.delete",
        json!({"drawing": drawing, "view": view}),
    );
    assert_eq!(list(&mut s).len(), 2);
    let _ = std::fs::remove_dir_all(&folder);
}
