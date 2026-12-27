//! Parts lists, balloons and hole tables on drawings (Block 8, task 22-2): rows that follow
//! the assembly, balloons that number its items, a hole table against its closed form, undo,
//! saving and export. Skipped without OpenCASCADE.
#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use collet_app_core::{Actor, KernelChoice, Session};
use serde_json::{Value, json};

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let path =
            std::env::temp_dir().join(format!("collet-tables-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Folder(path)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn kernel() -> Option<KernelChoice> {
    let occt = KernelChoice::named("occt").unwrap();
    occt.available().then_some(occt)
}

fn run(session: &mut Session, command: &str, params: Value) -> Value {
    session
        .run(Actor::Cli, command, params.clone())
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

fn create(file: &Path, kernel: KernelChoice) -> Session {
    let mut session = Session::create(file, "Tables").expect("creates");
    session.use_kernel(kernel).expect("kernel");
    session
}

/// A rectangle from the origin extruded into a part, with `name` as its part number.
fn block(file: &Path, kernel: KernelChoice, [x, y, z]: [f64; 3], number: &str) -> Value {
    let mut session = create(file, kernel);
    let part = run(&mut session, "part.create", json!({"name": "Block"}))["id"].clone();
    let corners = [[0.0, 0.0], [x, 0.0], [x, y], [0.0, y]];
    let sides: Vec<Value> = (0..4)
        .map(|i| {
            json!({"id": format!("e_a{}", i + 1),
                   "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
        })
        .collect();
    let sketch = run(
        &mut session,
        "feature.create",
        json!({"part": part, "type": "builtin/sketch",
               "definition": {"plane": {"datum": "XY"}, "entities": sides}}),
    )["id"]
        .clone();
    run(
        &mut session,
        "feature.create",
        json!({"part": part, "type": "builtin/extrude",
               "definition": {"profile": {"sketch": sketch}, "depth": format!("{z} mm"),
                              "operation": "new"}}),
    );
    run(
        &mut session,
        "property.set",
        json!({"part": part, "name": "Part Number", "value": number}),
    );
    session.save().unwrap();
    session.close().unwrap();
    part
}

fn insert(session: &mut Session, asm: &str, file: &str, x: f64) {
    run(
        session,
        "component.insert",
        json!({"assembly": asm, "path": file,
               "pose": {"position": [x, 0.0, 0.0], "rotation": [1.0, 0.0, 0.0, 0.0]}}),
    );
}

fn rows(table: &Value) -> Vec<Vec<String>> {
    serde_json::from_value(table["rows"].clone()).unwrap()
}

fn row(cells: [&str; 4]) -> Vec<String> {
    cells.map(str::to_owned).to_vec()
}

#[test]
fn a_parts_list_and_balloons_follow_the_assembly() {
    let Some(kernel) = kernel() else {
        return;
    };
    let dir = Folder::new("bom");
    block(
        &dir.0.join("plate.colletprt"),
        kernel,
        [60.0, 40.0, 5.0],
        "PL-1",
    );
    block(
        &dir.0.join("pin.colletprt"),
        kernel,
        [5.0, 5.0, 20.0],
        "PIN-2",
    );
    let mut s = create(&dir.0.join("top.colletasm"), kernel);
    let asm = s.assembly_document().unwrap().to_string();
    insert(&mut s, &asm, "plate.colletprt", 0.0);
    insert(&mut s, &asm, "pin.colletprt", 80.0);
    let made = run(
        &mut s,
        "drawing.create",
        json!({"name": "D", "model": {"document": asm}, "paper": "asme-b"}),
    );
    let (drawing, sheet) = (made["id"].clone(), made["sheet"].clone());
    let view = run(
        &mut s,
        "view.add",
        json!({"drawing": drawing, "sheet": sheet, "position": [150, 120],
               "kind": {"kind": "named", "orientation": "top"}}),
    )["id"]
        .clone();
    let table = run(
        &mut s,
        "table.add",
        json!({"drawing": drawing, "sheet": sheet, "kind": "bom", "view": view,
               "position": [250, 250]}),
    )["id"]
        .clone();

    let suggested = run(
        &mut s,
        "balloon.suggest",
        json!({"drawing": drawing, "view": view}),
    );
    assert_eq!(suggested["balloons"].as_array().unwrap().len(), 2);
    let added = run(
        &mut s,
        "balloon.add_all",
        json!({"drawing": drawing, "view": view, "balloons": suggested["balloons"]}),
    );
    assert_eq!(added["ids"].as_array().unwrap().len(), 2);
    // Every item has one now.
    let again = run(
        &mut s,
        "balloon.suggest",
        json!({"drawing": drawing, "view": view}),
    );
    assert_eq!(again["balloons"], json!([]));

    let read = run(&mut s, "table.list", json!({"drawing": drawing}));
    assert_eq!(
        rows(&read["tables"][0]),
        [row(["1", "PL-1", "", "1"]), row(["2", "PIN-2", "", "1"])]
    );
    let mut items: Vec<&str> = read["balloons"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| {
            assert_eq!(b["status"], "shown", "{b}");
            b["item"].as_str().unwrap()
        })
        .collect();
    items.sort_unstable();
    assert_eq!(items, ["1", "2"]);

    // Another pin: the quantity follows.
    insert(&mut s, &asm, "pin.colletprt", 100.0);
    let read = run(&mut s, "table.list", json!({"drawing": drawing}));
    assert_eq!(rows(&read["tables"][0])[1], row(["2", "PIN-2", "", "2"]));
    s.undo().unwrap();
    let read = run(&mut s, "table.list", json!({"drawing": drawing}));
    assert_eq!(rows(&read["tables"][0])[1][3], "1");

    // It all goes to the PDF without a warning.
    let out = run(
        &mut s,
        "drawing.export",
        json!({"drawing": drawing, "path": "d.pdf"}),
    );
    assert_eq!(out["warnings"], json!([]));

    // Saved and opened again it reads the same.
    let before = run(&mut s, "table.list", json!({"drawing": drawing}));
    s.save().unwrap();
    s.close().unwrap();
    let mut s = Session::open(&dir.0.join("top.colletasm")).unwrap();
    s.use_kernel(kernel).unwrap();
    let after = run(&mut s, "table.list", json!({"drawing": drawing}));
    assert_eq!(before, after);

    run(
        &mut s,
        "table.delete",
        json!({"drawing": drawing, "table": table}),
    );
    run(
        &mut s,
        "view.delete",
        json!({"drawing": drawing, "view": view}),
    );
    let read = run(&mut s, "table.list", json!({"drawing": drawing}));
    assert_eq!(read, json!({"tables": [], "balloons": []}));
}

/// An 80 by 50 by 10 plate in `file` with two M6 counterbores, at (20, 25) and (60, 25).
fn holed(file: &Path, kernel: KernelChoice) -> (Session, Value) {
    let mut s = create(file, kernel);
    let part = run(&mut s, "part.create", json!({"name": "Plate"}))["id"].clone();
    let feature = |s: &mut Session, kind: &str, definition: Value| {
        run(
            s,
            "feature.create",
            json!({"part": part, "type": format!("builtin/{kind}"), "definition": definition}),
        )["id"]
            .clone()
    };
    let corners = [[0, 0], [80, 0], [80, 50], [0, 50]];
    let sides: Vec<Value> = (0..4)
        .map(|i| {
            json!({"id": format!("e_r{i}"),
                   "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
        })
        .collect();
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
        json!({"plane": {"datum": "XY"},
               "entities": [{"id": "e_p1", "point": {"at": [60, 25]}},
                            {"id": "e_p2", "point": {"at": [20, 25]}}]}),
    );
    feature(
        &mut s,
        "hole",
        json!({"points": {"sketch": points}, "flip": "yes",
               "kind": "counterbore", "size": "M6"}),
    );
    (s, part)
}

#[test]
fn a_hole_table_gives_each_hole_its_place_and_size() {
    let Some(kernel) = kernel() else {
        return;
    };
    let dir = Folder::new("holes");
    let (mut s, part) = holed(&dir.0.join("p.colletprt"), kernel);
    let made = run(
        &mut s,
        "drawing.create",
        json!({"name": "D", "model": {"document": part}, "paper": "asme-b"}),
    );
    let (drawing, sheet) = (made["id"].clone(), made["sheet"].clone());
    let view = run(
        &mut s,
        "view.add",
        json!({"drawing": drawing, "sheet": sheet, "position": [150, 120],
               "kind": {"kind": "named", "orientation": "top"}}),
    )["id"]
        .clone();
    run(
        &mut s,
        "table.add",
        json!({"drawing": drawing, "sheet": sheet, "kind": "hole", "view": view,
               "position": [250, 250]}),
    );
    let read = run(&mut s, "table.list", json!({"drawing": drawing}));
    let size = "⌀6.6 THRU ⌴ ⌀11 ↧6.8";
    assert_eq!(
        rows(&read["tables"][0]),
        [row(["A1", "20", "25", size]), row(["A2", "60", "25", size])],
        "{read}"
    );
}

#[test]
fn a_drawing_in_its_own_file_lists_and_tags_a_linked_assembly() {
    let Some(kernel) = kernel() else {
        return;
    };
    let dir = Folder::new("linked");
    let (mut plate, _) = holed(&dir.0.join("plate.colletprt"), kernel);
    plate.save().unwrap();
    plate.close().unwrap();
    let mut top = create(&dir.0.join("top.colletasm"), kernel);
    let asm = top.assembly_document().unwrap().to_string();
    insert(&mut top, &asm, "plate.colletprt", 0.0);
    insert(&mut top, &asm, "plate.colletprt", 100.0);
    top.save().unwrap();
    top.close().unwrap();

    let mut s = create(&dir.0.join("d.colletdrw"), kernel);
    let made = run(
        &mut s,
        "drawing.create",
        json!({"name": "D", "model": {"path": "top.colletasm"}, "paper": "asme-b"}),
    );
    let (drawing, sheet) = (made["id"].clone(), made["sheet"].clone());
    let view = run(
        &mut s,
        "view.add",
        json!({"drawing": drawing, "sheet": sheet, "position": [150, 120],
               "kind": {"kind": "named", "orientation": "top"}}),
    )["id"]
        .clone();
    for (kind, x) in [("bom", 250), ("hole", 20)] {
        run(
            &mut s,
            "table.add",
            json!({"drawing": drawing, "sheet": sheet, "kind": kind, "view": view,
                   "position": [x, 250]}),
        );
    }
    let read = run(&mut s, "table.list", json!({"drawing": drawing}));
    assert_eq!(
        rows(&read["tables"][0]),
        [row(["1", "plate", "", "2"])],
        "{read}"
    );
    // Both copies' holes, left to right, from the lower left of the view.
    let found = rows(&read["tables"][1]);
    let places: Vec<[&str; 3]> = found
        .iter()
        .map(|r| [r[0].as_str(), r[1].as_str(), r[2].as_str()])
        .collect();
    assert_eq!(
        places,
        [
            ["A1", "20", "25"],
            ["A2", "60", "25"],
            ["A3", "120", "25"],
            ["A4", "160", "25"]
        ]
    );
}

#[test]
fn a_hole_table_lists_plain_cut_holes_and_says_when_there_are_none() {
    let Some(kernel) = kernel() else {
        return;
    };
    let dir = Folder::new("cut");
    let mut s = create(&dir.0.join("p.colletprt"), kernel);
    let part = run(&mut s, "part.create", json!({"name": "Plate"}))["id"].clone();
    let feature = |s: &mut Session, kind: &str, definition: Value| {
        run(
            s,
            "feature.create",
            json!({"part": part, "type": format!("builtin/{kind}"), "definition": definition}),
        )["id"]
            .clone()
    };
    let corners = [[0, 0], [80, 0], [80, 50], [0, 50]];
    let sides: Vec<Value> = (0..4)
        .map(|i| {
            json!({"id": format!("e_r{i}"),
                   "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
        })
        .collect();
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
    // A round boss is not a hole.
    let boss = feature(
        &mut s,
        "sketch",
        json!({"plane": {"datum": "XY"},
               "entities": [{"id": "e_b", "circle": {"center": [40, 40], "radius": 4}}]}),
    );
    feature(
        &mut s,
        "extrude",
        json!({"profile": {"sketch": boss}, "depth": "15 mm", "operation": "join"}),
    );
    let circles = |s: &mut Session, id: &str, centre: [f64; 2], radius: f64, depth: &str| {
        let sketch = feature(
            s,
            "sketch",
            json!({"plane": {"datum": "XY"},
                   "entities": [{"id": id, "circle": {"center": centre, "radius": radius}}]}),
        );
        feature(
            s,
            "extrude",
            json!({"profile": {"sketch": sketch}, "depth": depth, "operation": "cut"}),
        );
    };
    let made = run(
        &mut s,
        "drawing.create",
        json!({"name": "D", "model": {"document": part}, "paper": "asme-b"}),
    );
    let (drawing, sheet) = (made["id"].clone(), made["sheet"].clone());
    let view = run(
        &mut s,
        "view.add",
        json!({"drawing": drawing, "sheet": sheet, "position": [150, 120],
               "kind": {"kind": "named", "orientation": "top"}}),
    )["id"]
        .clone();
    run(
        &mut s,
        "table.add",
        json!({"drawing": drawing, "sheet": sheet, "kind": "hole", "view": view,
               "position": [250, 250]}),
    );
    let read = run(&mut s, "table.list", json!({"drawing": drawing}));
    assert_eq!(
        rows(&read["tables"][0]),
        Vec::<Vec<String>>::new(),
        "{read}"
    );

    // Through, then blind from below: seen from the top only through its hidden edges.
    circles(&mut s, "e_t", [20.0, 25.0], 3.0, "10 mm");
    circles(&mut s, "e_u", [60.0, 25.0], 4.0, "10 mm");
    circles(&mut s, "e_h", [40.0, 15.0], 2.0, "6 mm");
    let read = run(&mut s, "table.list", json!({"drawing": drawing}));
    assert_eq!(
        rows(&read["tables"][0]),
        [
            row(["A1", "20", "25", "⌀6 THRU"]),
            row(["B1", "60", "25", "⌀8 THRU"])
        ],
        "{read}"
    );
    let view = run(
        &mut s,
        "view.add",
        json!({"drawing": drawing, "sheet": sheet, "position": [150, 60],
               "kind": {"kind": "named", "orientation": "bottom"}}),
    )["id"]
        .clone();
    run(
        &mut s,
        "table.add",
        json!({"drawing": drawing, "sheet": sheet, "kind": "hole", "view": view,
               "position": [20, 250]}),
    );
    let read = run(&mut s, "table.list", json!({"drawing": drawing}));
    let sizes: Vec<String> = rows(&read["tables"][1])
        .into_iter()
        .map(|r| r[3].clone())
        .collect();
    assert_eq!(sizes, ["⌀4 ↧6", "⌀6 THRU", "⌀8 THRU"], "{read}");

    // A wider cut into one of them is its counterbore, not a second hole.
    circles(&mut s, "e_c", [20.0, 25.0], 5.0, "4 mm");
    let read = run(&mut s, "table.list", json!({"drawing": drawing}));
    let sizes: Vec<String> = rows(&read["tables"][1])
        .into_iter()
        .map(|r| r[3].clone())
        .collect();
    assert_eq!(sizes, ["⌀4 ↧6", "⌀6 THRU ⌴ ⌀10 ↧4", "⌀8 THRU"], "{read}");
}
