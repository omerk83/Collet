//! A drawing of an inch part is in inches, title block and dimensions alike (issue 648).
#![allow(clippy::unwrap_used)]

use collet_app_core::{KernelChoice, Session};
use collet_commands::Actor;
use collet_core::Unit;
use serde_json::{Value, json};

fn run(session: &mut Session, command: &str, params: Value) -> Value {
    session
        .run(Actor::Cli, command, params)
        .unwrap_or_else(|e| panic!("{command}: {e}"))
}

#[test]
fn a_drawing_of_an_inch_part_starts_in_inches_and_says_so() {
    let dir = std::env::temp_dir().join(format!("collet-drawing-units-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("pin.colletprt");
    let mut part = Session::create(&file, "Pin").unwrap();
    run(&mut part, "project.set_units", json!({"length": "in"}));
    let id = run(&mut part, "part.create", json!({"name": "Pin"}))["id"].clone();
    part.save().unwrap();
    part.close().unwrap();

    let mut drawing = Session::create(&dir.join("pin.colletdrw"), "Pin").unwrap();
    drawing.use_kernel(KernelChoice::Mock).unwrap();
    let made = drawing.drawing_document().unwrap();
    let units = |s: &Session| s.working_snapshot().project.units.length;
    assert_eq!(units(&drawing), Unit::Mm);
    run(
        &mut drawing,
        "drawing.set",
        json!({"drawing": made, "model": {"path": "pin.colletprt", "document": id}}),
    );
    assert_eq!(units(&drawing), Unit::In);
    let says = |s: &mut Session| {
        let blocks = run(s, "drawing.title_block", json!({"drawing": made}));
        blocks.to_string()
    };
    assert!(says(&mut drawing).contains("INCHES"));
    // The title block follows the drawing's units, not the model's.
    run(&mut drawing, "project.set_units", json!({"length": "mm"}));
    let now = says(&mut drawing);
    assert!(
        now.contains("MILLIMETERS") && !now.contains("INCHES"),
        "{now}"
    );
}

/// An inch plate with a through hole, drawn: every number on the sheet, and in
/// the files, is in inches. Skipped without OpenCASCADE.
#[test]
fn dimensions_hole_callouts_tables_and_exports_of_an_inch_part_are_in_inches() {
    let dir = std::env::temp_dir().join(format!("collet-drawing-inch-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("plate.colletprt");
    let mut part = Session::create(&file, "Plate").unwrap();
    run(&mut part, "project.set_units", json!({"length": "in"}));
    let id = run(&mut part, "part.create", json!({"name": "Plate"}))["id"].clone();
    let feature = |s: &mut Session, kind: &str, definition: Value| {
        run(
            s,
            "feature.create",
            json!({"part": id, "type": format!("builtin/{kind}"), "definition": definition}),
        )["id"]
            .clone()
    };
    // 2 in by 1 in (millimetres in the geometry), 0.5 in thick, with a 0.25 in hole.
    let corners = [[0.0, 0.0], [50.8, 0.0], [50.8, 25.4], [0.0, 25.4]];
    let sides: Vec<Value> = (0..4)
        .map(|i| {
            json!({"id": format!("e_r{i}"),
                   "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
        })
        .collect();
    let sketch = feature(
        &mut part,
        "sketch",
        json!({"plane": {"datum": "XY"}, "entities": sides}),
    );
    feature(
        &mut part,
        "extrude",
        json!({"profile": {"sketch": sketch}, "depth": "0.5"}),
    );
    let points = feature(
        &mut part,
        "sketch",
        json!({"plane": {"datum": "XY"}, "entities": [
            {"id": "e_h", "point": {"at": [12.7, 12.7]}}]}),
    );
    feature(
        &mut part,
        "hole",
        json!({"points": {"sketch": points}, "flip": "yes", "end": "through",
               "diameter": "0.25"}),
    );
    part.save().unwrap();
    part.close().unwrap();

    let Some(kernel) = KernelChoice::Occt.open() else {
        return;
    };
    let mut s = Session::create(&dir.join("plate.colletdrw"), "Plate").unwrap();
    s.use_modeler(collet_app_core::Modeler::on(kernel));
    let drawing = s.drawing_document().unwrap();
    run(
        &mut s,
        "drawing.set",
        json!({"drawing": drawing, "model": {"path": "plate.colletprt", "document": id}}),
    );
    let sheet = run(&mut s, "drawing.get", json!({"drawing": drawing}))["sheets"][0]["id"].clone();
    run(
        &mut s,
        "view.add_standard",
        json!({"drawing": drawing, "sheet": sheet, "position": [120, 100]}),
    );
    let offered = s.model_dimensions(&drawing, None);
    let offered = serde_json::to_value(offered.unwrap()).unwrap();
    run(
        &mut s,
        "dimension.add_many",
        json!({"drawing": drawing, "dimensions": offered}),
    );
    let top = run(
        &mut s,
        "view.add",
        json!({"drawing": drawing, "sheet": sheet, "position": [300, 180],
               "kind": {"kind": "named", "orientation": "top"}}),
    )["id"]
        .clone();
    run(
        &mut s,
        "table.add",
        json!({"drawing": drawing, "sheet": sheet, "kind": "hole", "view": top,
               "position": [300, 100]}),
    );
    // The overall height reads 0.5 and the hole table places the hole at 0.5, 0.5.
    let said = run(&mut s, "dimension.list", json!({"drawing": drawing}))["dimensions"].clone();
    let lines: Vec<&str> = said
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|d| d["lines"][0].as_str())
        .collect();
    assert_eq!(lines, [".500", "⌀.260 THRU"]);
    let table = run(&mut s, "table.list", json!({"drawing": drawing}));
    assert_eq!(
        table["tables"][0]["rows"][0],
        json!(["A1", ".500", ".500", "⌀.260 THRU"])
    );
    run(&mut s, "drawing.export", json!({"path": "plate.dxf"}));
    let dxf = std::fs::read_to_string(dir.join("plate.dxf")).unwrap();
    for inch in ["%%c.260 THRU", ".500", ".XXX %%p.005"] {
        assert!(dxf.lines().any(|l| l == inch), "{inch}");
    }
    for metric in ["12.7", "12.70", "6.6"] {
        assert!(!dxf.lines().any(|l| l == metric), "{metric}");
    }
}
