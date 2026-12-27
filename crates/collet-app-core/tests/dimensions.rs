//! Dimensions on drawing views through the commands (Block 8, task 21-1): added from the
//! list of what a view offers, read back through ten model edits against closed forms, shown
//! as lost when their edge goes, and hole callouts. Skipped without OpenCASCADE.
#![allow(clippy::unwrap_used)]

use collet_app_core::{Actor, KernelChoice, Modeler, Session};
use serde_json::{Value, json};

struct Drawn {
    session: Session,
    folder: std::path::PathBuf,
    part: Value,
    drawing: Value,
    sheet: Value,
}

impl Drop for Drawn {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

impl Drawn {
    fn new(name: &str) -> Option<Drawn> {
        let folder =
            std::env::temp_dir().join(format!("collet-dimensions-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let mut session = Session::create(&folder, "Drawn").expect("creates");
        session.use_modeler(Modeler::on(KernelChoice::Occt.open()?));
        let part = session
            .run(Actor::Cli, "part.create", json!({"name": "Plate"}))
            .unwrap()["id"]
            .clone();
        let made = session
            .run(
                Actor::Cli,
                "drawing.create",
                json!({"name": "D", "model": {"document": part}, "paper": "asme-b"}),
            )
            .unwrap();
        Some(Drawn {
            session,
            folder,
            part,
            drawing: made["id"].clone(),
            sheet: made["sheet"].clone(),
        })
    }

    fn run(&mut self, command: &str, params: Value) -> Value {
        self.session
            .run(Actor::Cli, command, params)
            .unwrap_or_else(|e| panic!("{command}: {e}"))
    }

    fn feature(&mut self, kind: &str, definition: Value) -> Value {
        let part = self.part.clone();
        self.run(
            "feature.create",
            json!({"part": part, "type": format!("builtin/{kind}"), "definition": definition}),
        )["id"]
            .clone()
    }

    fn set(&mut self, name: &str, expr: &str) {
        let part = self.part.clone();
        self.run(
            "parameter.set",
            json!({"part": part, "name": name, "expr": expr}),
        );
    }

    /// An 80 by 50 plate `t` thick with two holes through it, `hole` saying what they are.
    fn plate(&mut self, hole: Value) -> (Value, Value) {
        self.set("t", "10 mm");
        let corners = [[0, 0], [80, 0], [80, 50], [0, 50]];
        let sides: Vec<Value> = (0..4)
            .map(|i| {
                json!({"id": format!("e_r{i}"),
                       "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
            })
            .collect();
        let sketch = self.feature(
            "sketch",
            json!({"plane": {"datum": "XY"}, "entities": sides}),
        );
        let base = self.feature(
            "extrude",
            json!({"profile": {"sketch": sketch}, "depth": "t"}),
        );
        let points = self.feature(
            "sketch",
            json!({"plane": {"datum": "XY"}, "entities": [
                {"id": "e_h1", "point": {"at": [20, 25]}},
                {"id": "e_h2", "point": {"at": [60, 25]}},
            ]}),
        );
        let mut definition = json!({"points": {"sketch": points}, "flip": "yes"});
        for (k, v) in hole.as_object().unwrap() {
            definition[k] = v.clone();
        }
        let holes = self.feature("hole", definition);
        (base, holes)
    }

    fn view(&mut self, orientation: &str, at: [f64; 2]) -> Value {
        let (drawing, sheet) = (self.drawing.clone(), self.sheet.clone());
        self.run(
            "view.add",
            json!({"drawing": drawing, "sheet": sheet, "position": at,
                   "kind": {"kind": "named", "orientation": orientation}}),
        )["id"]
            .clone()
    }

    fn targets(&mut self, view: &Value) -> Vec<Value> {
        let drawing = self.drawing.clone();
        let found = self.run(
            "dimension.anchors",
            json!({"drawing": drawing, "view": view}),
        );
        found["anchors"].as_array().unwrap().clone()
    }

    fn add(&mut self, view: &Value, kind: &str, anchors: &[&Value]) -> Value {
        let drawing = self.drawing.clone();
        let anchors: Vec<&Value> = anchors.iter().map(|t| &t["anchor"]).collect();
        self.run(
            "dimension.add",
            json!({"drawing": drawing, "view": view, "kind": kind, "anchors": anchors,
                   "position": [0, 40]}),
        )["id"]
            .clone()
    }

    fn read(&mut self, id: &Value) -> Value {
        let drawing = self.drawing.clone();
        let all = self.run("dimension.list", json!({"drawing": drawing}));
        all["dimensions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|d| &d["id"] == id)
            .cloned()
            .expect("listed")
    }
}

fn point(v: &Value) -> [f64; 2] {
    [v[0].as_f64().unwrap(), v[1].as_f64().unwrap()]
}

/// The straight line of a view between two places on the sheet.
fn line(targets: &[Value], a: [f64; 2], b: [f64; 2]) -> &Value {
    let near = |p: [f64; 2], q: [f64; 2]| (p[0] - q[0]).hypot(p[1] - q[1]) < 1e-6;
    targets
        .iter()
        .find(|t| {
            t["shape"] == "line"
                && t["anchor"]["anchor"].as_str().unwrap().starts_with("edge ")
                && {
                    let (p, q) = (point(&t["points"][0]), point(&t["points"][1]));
                    near(p, a) && near(q, b) || near(p, b) && near(q, a)
                }
        })
        .unwrap_or_else(|| panic!("no line from {a:?} to {b:?}"))
}

fn centre(targets: &[Value], at: [f64; 2]) -> &Value {
    targets
        .iter()
        .find(|t| {
            let kind = t["anchor"]["anchor"].as_str().unwrap();
            t["shape"] == "point" && kind.starts_with("centre ") && {
                let p = point(&t["points"][0]);
                (p[0] - at[0]).hypot(p[1] - at[1]) < 1e-6
            }
        })
        .unwrap_or_else(|| panic!("no centre at {at:?}"))
}

fn circle(targets: &[Value], at: [f64; 2], radius: f64) -> &Value {
    targets
        .iter()
        .find(|t| {
            t["shape"] == "circle" && {
                let p = point(&t["points"][0]);
                (p[0] - at[0]).hypot(p[1] - at[1]) < 1e-6
                    && (t["radius"].as_f64().unwrap() - radius).abs() < 1e-6
            }
        })
        .unwrap_or_else(|| panic!("no circle of {radius} at {at:?}"))
}

fn value(read: &Value) -> f64 {
    assert_eq!(read["status"], "shown", "{read}");
    read["value"].as_f64().unwrap()
}

#[test]
fn dimensions_follow_ten_edits_and_say_when_their_edge_is_gone() {
    let Some(mut d) = Drawn::new("follow") else {
        return;
    };
    let (_, holes) = d.plate(json!({"kind": "simple", "size": "custom", "diameter": "d"}).clone());
    // The hole diameter is a parameter too.
    d.set("d", "6 mm");
    let top = d.view("top", [150.0, 100.0]);
    let front = d.view("front", [150.0, 200.0]);

    // Full size: the outline's centre is at the view's position.
    let seen = d.targets(&top);
    let width = line(&seen, [110.0, 75.0], [190.0, 75.0]);
    let left = line(&seen, [110.0, 75.0], [110.0, 125.0]);
    let first = centre(&seen, [130.0, 100.0]);
    let second = centre(&seen, [170.0, 100.0]);
    let rim = circle(&seen, [130.0, 100.0], 3.0);
    let width = d.add(&top, "length", &[width]);
    let across = d.add(&top, "horizontal", &[left, first]);
    let pitch = d.add(&top, "distance", &[first, second]);
    let bore = d.add(&top, "diameter", &[rim]);
    let note = d.add(&top, "hole_callout", &[rim]);
    let side = d.targets(&front);
    let thick = line(&side, [110.0, 195.0], [110.0, 205.0]);
    let thick = d.add(&front, "length", &[thick]);

    for (step, (t, hole)) in [
        (10, 6),
        (12, 6),
        (12, 8),
        (20, 8),
        (20, 5),
        (4, 5),
        (4, 12),
        (30, 12),
        (30, 3),
        (10, 3),
        (16, 9),
    ]
    .into_iter()
    .enumerate()
    {
        d.set("t", &format!("{t} mm"));
        d.set("d", &format!("{hole} mm"));
        let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-6, "edit {step}: {a} not {b}");
        near(value(&d.read(&width)), 80.0);
        near(value(&d.read(&across)), 20.0);
        near(value(&d.read(&pitch)), 40.0);
        near(value(&d.read(&bore)), f64::from(hole));
        near(value(&d.read(&thick)), f64::from(t));
        assert_eq!(
            d.read(&note)["lines"],
            json!([format!("2X ⌀{hole} THRU")]),
            "edit {step}"
        );
    }

    // Deleting the holes: what held them says so and is never moved elsewhere.
    let part = d.part.clone();
    d.run("feature.delete", json!({"part": part, "id": holes}));
    for id in [&across, &pitch, &bore, &note] {
        let read = d.read(id);
        assert_eq!(read["status"], "lost", "{read}");
        assert_eq!(read["value"], Value::Null);
    }
    assert!((value(&d.read(&width)) - 80.0).abs() < 1e-6);
    d.session.undo().unwrap();
    assert!((value(&d.read(&bore)) - 9.0).abs() < 1e-6);

    // Saved and opened again, they read the same.
    d.session.save().unwrap();
    let mut session = Session::open(&d.folder).unwrap();
    session.use_modeler(Modeler::on(KernelChoice::Occt.open().unwrap()));
    d.session = session;
    assert_eq!(d.read(&note)["lines"], json!(["2X ⌀9 THRU"]));
}

#[test]
fn a_counterbore_callout_and_a_fit() {
    let Some(mut d) = Drawn::new("callout") else {
        return;
    };
    d.plate(json!({"kind": "counterbore", "size": "M6"}));
    let top = d.view("top", [150.0, 100.0]);
    let seen = d.targets(&top);
    let rim = circle(&seen, [130.0, 100.0], 5.5);
    let note = d.add(&top, "hole_callout", &[rim]);
    assert_eq!(
        d.read(&note)["lines"],
        json!(["2X ⌀6.6 THRU", "⌴ ⌀11 ↧6.8"])
    );

    let inner = circle(&seen, [170.0, 100.0], 3.3);
    let size = d.add(&top, "diameter", &[inner]);
    let drawing = d.drawing.clone();
    d.run(
        "dimension.set",
        json!({"drawing": drawing, "dimension": size,
               "tolerance": {"kind": "fit", "class": "H7", "show": "both"}}),
    );
    let read = d.read(&size);
    assert_eq!(read["lines"], json!(["⌀6.6 H7"]));
    assert_eq!(read["stack"], json!(["+0.015", "0"]));
    // Both put lines and text on their sheet.
    let drawing = d.drawing.as_str().unwrap().parse().unwrap();
    let sheet = d.sheet.as_str().unwrap().parse().unwrap();
    let items = d.session.sheet_dimension_items(&drawing, &sheet).unwrap();
    let says = |text: &str| {
        items
            .iter()
            .any(|i| matches!(i, collet_drawing::Item::Text(l) if l.text == text))
    };
    assert!(says("⌀6.6 H7") && says("⌴ ⌀11 ↧6.8") && says("+0.015"));
    // And an export carries them.
    let file = d.folder.join("plate.dxf");
    let written = d.run("drawing.export", json!({"path": file.to_string_lossy()}));
    assert_eq!(written["warnings"], json!([]));
    let dxf = std::fs::read_to_string(&file).unwrap();
    assert!(dxf.contains("H7"), "the fit is in the file");
}

#[test]
fn a_broken_view_reads_the_true_length_and_draws_the_short_one() {
    let Some(mut d) = Drawn::new("broken") else {
        return;
    };
    d.plate(json!({"kind": "simple", "size": "M6"}));
    let top = d.view("top", [150.0, 100.0]);
    let seen = d.targets(&top);
    let width = line(&seen, [110.0, 75.0], [190.0, 75.0]);
    let width = d.add(&top, "length", &[width]);
    let drawing = d.drawing.clone();
    // Take 20 mm out between the holes.
    d.run(
        "view.set",
        json!({"drawing": drawing, "view": top,
               "breaks": [{"runs": "vertical", "from": 30, "to": 50}]}),
    );
    let broken = d.read(&width);
    let at = d.targets(&top);
    let drawn = at
        .iter()
        .filter(|t| {
            t["anchor"]["anchor"]
                .as_str()
                .unwrap()
                .starts_with("centre ")
        })
        .map(|t| point(&t["points"][0])[0])
        .collect::<Vec<_>>();
    let (low, high) = drawn
        .iter()
        .fold((f64::MAX, f64::MIN), |(a, b), x| (a.min(*x), b.max(*x)));
    assert!((value(&broken) - 80.0).abs() < 1e-6, "{broken}");
    // The holes were 40 apart; 20 are gone and the break leaves 8.
    assert!((high - low - 28.0).abs() < 1e-6, "{drawn:?}");
}

#[test]
fn dimensions_added_without_a_position_keep_clear_of_lines_and_each_other() {
    let Some(mut d) = Drawn::new("placed") else {
        return;
    };
    d.plate(json!({"kind": "counterbore", "size": "M6"}));
    let top = d.view("top", [150.0, 100.0]);
    let seen = d.targets(&top);
    let width = line(&seen, [110.0, 75.0], [190.0, 75.0]);
    let height = line(&seen, [110.0, 75.0], [110.0, 125.0]);
    let left = centre(&seen, [130.0, 100.0]);
    let right = centre(&seen, [170.0, 100.0]);
    let rim = circle(&seen, [130.0, 100.0], 5.5);
    let inner = circle(&seen, [170.0, 100.0], 3.3);
    let drawing = d.drawing.clone();
    for (kind, anchors) in [
        ("length", vec![width]),
        ("length", vec![height]),
        ("distance", vec![left, right]),
        ("horizontal", vec![height, left]),
        ("vertical", vec![width, right]),
        ("hole_callout", vec![rim]),
        ("diameter", vec![inner]),
    ] {
        let anchors: Vec<&Value> = anchors.iter().map(|t| &t["anchor"]).collect();
        d.run(
            "dimension.add",
            json!({"drawing": drawing, "view": top, "kind": kind, "anchors": anchors}),
        );
    }
    let id = d.drawing.as_str().unwrap().parse().unwrap();
    let sheet = d.sheet.as_str().unwrap().parse().unwrap();
    let items = d.session.sheet_dimension_items(&id, &sheet).unwrap();
    let boxes: Vec<(String, [f64; 4])> = items
        .iter()
        .filter_map(|i| match i {
            collet_drawing::Item::Text(label) => {
                let c = label.corners(0.0);
                let x = c.map(|p| p[0]);
                let y = c.map(|p| p[1]);
                let low = |v: [f64; 4]| v.into_iter().fold(f64::MAX, f64::min);
                let high = |v: [f64; 4]| v.into_iter().fold(f64::MIN, f64::max);
                Some((label.text.clone(), [low(x), low(y), high(x), high(y)]))
            }
            _ => None,
        })
        .collect();
    assert_eq!(boxes.len(), 8, "{boxes:?}");
    for (i, (name, a)) in boxes.iter().enumerate() {
        for (other, b) in &boxes[i + 1..] {
            let apart = a[0] >= b[2] || b[0] >= a[2] || a[1] >= b[3] || b[1] >= a[3];
            // The two lines of one callout sit one under the other.
            assert!(apart, "{name} on {other}: {a:?} {b:?}");
        }
        // Off the outline, and off both counterbores.
        let outline = [110.0, 75.0, 190.0, 125.0];
        let outside =
            a[2] < outline[0] || a[0] > outline[2] || a[3] < outline[1] || a[1] > outline[3];
        let inside =
            a[0] > outline[0] && a[2] < outline[2] && a[1] > outline[1] && a[3] < outline[3];
        assert!(outside || inside, "{name} on the outline: {a:?}");
        for centre in [[130.0_f64, 100.0], [170.0, 100.0]] {
            let near = |k: usize| centre[k].clamp(a[k], a[k + 2]) - centre[k];
            assert!(near(0).hypot(near(1)) > 5.5, "{name} on a hole: {a:?}");
        }
    }
    let file = d.folder.join("plate.pdf");
    d.run("drawing.export", json!({"path": file.to_string_lossy()}));
    assert!(file.is_file());
}

#[test]
fn model_dimensions_come_into_a_drawing_once() {
    let Some(mut d) = Drawn::new("model") else {
        return;
    };
    d.set("t", "10 mm");
    d.set("w", "80 mm");
    let corners = [[0, 0], [80, 0], [80, 50], [0, 50]];
    let sides: Vec<Value> = (0..4)
        .map(|i| {
            json!({"id": format!("e_r{i}"),
                   "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
        })
        .collect();
    let sketch = d.feature(
        "sketch",
        json!({"plane": {"datum": "XY"}, "entities": sides, "dimensions": [
            {"id": "c_d1", "distance": {"of": ["e_r0"]}, "value": "w"},
            {"id": "c_d2", "distance": {"of": ["e_r1"]}, "value": "50 mm"},
        ]}),
    );
    d.feature(
        "extrude",
        json!({"profile": {"sketch": sketch}, "depth": "t"}),
    );
    let points = d.feature(
        "sketch",
        json!({"plane": {"datum": "XY"}, "entities": [
            {"id": "e_h1", "point": {"at": [20, 25]}},
            {"id": "e_h2", "point": {"at": [60, 25]}},
        ]}),
    );
    d.feature(
        "hole",
        json!({"points": {"sketch": points}, "flip": "yes", "kind": "simple", "size": "M6"}),
    );
    let top = d.view("top", [150.0, 100.0]);
    let front = d.view("front", [150.0, 200.0]);
    let drawing = d.drawing.clone();
    let brought = |d: &mut Drawn, view: &Value| {
        let found = d.run("dimension.model", json!({"drawing": drawing, "view": view}));
        let found = found["dimensions"].clone();
        if found.as_array().unwrap().is_empty() {
            return Vec::new();
        }
        d.run(
            "dimension.add_many",
            json!({"drawing": drawing, "view": view, "dimensions": found}),
        );
        let all = d.run("dimension.list", json!({"drawing": drawing}));
        let mut lines: Vec<String> = all["dimensions"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| &r["view"] == view)
            .map(|r| r["lines"][0].as_str().unwrap().to_owned())
            .collect();
        lines.sort();
        lines
    };
    assert_eq!(brought(&mut d, &top), ["2X ⌀6.6 THRU", "50", "80"]);
    // The 80 is on the top view already.
    assert_eq!(brought(&mut d, &front), ["10"]);
    // Nothing is brought in twice.
    assert_eq!(brought(&mut d, &top), Vec::<String>::new());
    // One undo takes a view's together, and the model's edits show.
    d.session.undo().unwrap();
    let all = d.run("dimension.list", json!({"drawing": drawing}));
    assert_eq!(all["dimensions"].as_array().unwrap().len(), 3);
    // Without a view, every view is looked at and each dimension names its own.
    let left = d.run("dimension.model", json!({"drawing": drawing}));
    let left = left["dimensions"].as_array().unwrap().clone();
    assert_eq!(left.len(), 1, "{left:?}");
    assert_eq!(left[0]["view"], front);
    d.run(
        "dimension.add_many",
        json!({"drawing": drawing, "dimensions": left}),
    );
    // A fit class that has no limits is refused.
    let all = d.run("dimension.list", json!({"drawing": drawing}));
    for class in ["zz99", "H20", "Hh7"] {
        let refused = d.session.run(
            Actor::Cli,
            "dimension.set",
            json!({"drawing": drawing, "dimension": all["dimensions"][0]["id"],
                   "tolerance": {"kind": "fit", "class": class}}),
        );
        assert!(refused.is_err(), "{class}");
    }
}

#[test]
fn a_revolve_and_a_sweep_bring_their_sketch_dimensions() {
    let Some(mut d) = Drawn::new("turned") else {
        return;
    };
    // A stepped shaft about the X axis: ⌀30 for 20, then ⌀16 for 40.
    let corners = [[0, 0], [60, 0], [60, 8], [20, 8], [20, 15], [0, 15]];
    let sides: Vec<Value> = (0..6)
        .map(|i| {
            json!({"id": format!("e_p{i}"),
                   "line": {"from": corners[i], "to": corners[(i + 1) % 6]}})
        })
        .collect();
    let sketch = d.feature(
        "sketch",
        json!({"plane": {"datum": "XY"}, "entities": sides, "dimensions": [
            {"id": "c_d1", "distance": {"of": ["e_p2"]}, "value": "40 mm"},
            {"id": "c_d2", "distance": {"of": ["e_p4"]}, "value": "20 mm"},
        ]}),
    );
    d.feature(
        "revolve",
        json!({"profile": {"sketch": sketch}, "axis": {"line": "e_p0"}, "angle": "360 deg"}),
    );
    let top = d.view("top", [150.0, 100.0]);
    let drawing = d.drawing.clone();
    let brought = |d: &mut Drawn, view: &Value| {
        let found = d.run("dimension.model", json!({"drawing": drawing, "view": view}));
        d.run(
            "dimension.add_many",
            json!({"drawing": drawing, "view": view, "dimensions": found["dimensions"]}),
        );
        let all = d.run("dimension.list", json!({"drawing": drawing}));
        let mut lines: Vec<String> = all["dimensions"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| &r["view"] == view)
            .map(|r| r["lines"][0].as_str().unwrap().to_owned())
            .collect();
        lines.sort();
        lines
    };
    assert_eq!(brought(&mut d, &top), ["20", "40", "⌀16", "⌀30"]);

    // A square bar swept 70 along a straight path, clear of the shaft.
    let square = [[0, 40], [10, 40], [10, 50], [0, 50]];
    let sides: Vec<Value> = (0..4)
        .map(|i| {
            json!({"id": format!("e_q{i}"),
                   "line": {"from": square[i], "to": square[(i + 1) % 4]}})
        })
        .collect();
    let profile = d.feature(
        "sketch",
        json!({"plane": {"datum": "XY"}, "entities": sides, "dimensions": [
            {"id": "c_d3", "distance": {"of": ["e_q0"]}, "value": "10 mm"},
        ]}),
    );
    let path = d.feature(
        "sketch",
        json!({"plane": {"datum": "XZ"}, "entities": [
            {"id": "e_s", "line": {"from": [0, 0], "to": [0, 70]}},
        ], "dimensions": [{"id": "c_d4", "distance": {"of": ["e_s"]}, "value": "70 mm"}]}),
    );
    d.feature(
        "sweep",
        json!({"profile": {"sketch": profile}, "path": {"sketch": path}, "operation": "new"}),
    );
    let front = d.view("front", [150.0, 220.0]);
    let below = d.view("top", [300.0, 100.0]);
    let seen = brought(&mut d, &front);
    assert!(seen.contains(&"70".to_owned()), "{seen:?}");
    // The bar's 10 comes into one of the two views, whichever can show it.
    let left = d.run(
        "dimension.model",
        json!({"drawing": drawing, "view": below}),
    );
    if !left["dimensions"].as_array().unwrap().is_empty() {
        brought(&mut d, &below);
    }
    let all = d.run("dimension.list", json!({"drawing": drawing}));
    let tens = all["dimensions"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["lines"][0] == "10")
        .count();
    assert_eq!(tens, 1, "{all}");
}

/// #588: text placed below a view stays as far below it when the part grows.
#[test]
fn a_placed_dimension_follows_what_it_measures() {
    let Some(mut d) = Drawn::new("follows") else {
        return;
    };
    d.plate(json!({"kind": "simple", "size": "M6"}));
    let front = d.view("front", [150.0, 120.0]);
    let targets = d.targets(&front);
    let left = line(&targets, [110.0, 115.0], [110.0, 125.0]).clone();
    let right = line(&targets, [190.0, 115.0], [190.0, 125.0]).clone();
    let drawing = d.drawing.clone();
    let id = d.run(
        "dimension.add",
        json!({"drawing": drawing, "view": front, "kind": "horizontal",
               "anchors": [left["anchor"], right["anchor"]], "position": [3.0, -20.0]}),
    )["id"]
        .clone();
    assert_eq!(point(&d.read(&id)["at"]), [153.0, 100.0]);
    d.set("t", "30 mm");
    // 15 mm below the bottom edge, which is now 10 mm lower.
    assert_eq!(point(&d.read(&id)["at"]), [153.0, 90.0]);
    // Placed again, it is kept beside what is there now.
    d.run(
        "dimension.set",
        json!({"drawing": drawing, "dimension": id, "position": [3.0, 25.0]}),
    );
    d.set("t", "10 mm");
    assert_eq!(point(&d.read(&id)["at"]), [153.0, 135.0]);
}

/// #633: corners filleted in the model leave no edge of the full width or height.
#[test]
fn model_items_give_a_rounded_rectangle_its_sizes() {
    let Some(mut d) = Drawn::new("rounded") else {
        return;
    };
    let corners = [[0, 0], [80, 0], [80, 50], [0, 50]];
    let sides: Vec<Value> = (0..4)
        .map(|i| {
            json!({"id": format!("e_r{i}"),
                   "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
        })
        .collect();
    let sketch = d.feature(
        "sketch",
        json!({"plane": {"datum": "XY"}, "entities": sides, "dimensions": [
            {"id": "c_w", "distance": {"of": ["e_r0"]}, "value": "80 mm"},
            {"id": "c_h", "distance": {"of": ["e_r1"]}, "value": "50 mm"},
        ]}),
    );
    let base = d.feature(
        "extrude",
        json!({"profile": {"sketch": sketch}, "depth": "10 mm"}),
    );
    let edges: Vec<Value> = [(0, 1), (1, 2), (2, 3), (3, 0)]
        .iter()
        .map(|(a, b)| {
            let side = |i: &i32| format!("{}/side/e_r{i}", base.as_str().unwrap());
            json!({"edge": {"between": [side(a), side(b)]}})
        })
        .collect();
    d.feature("fillet", json!({"edges": edges, "radius": "6 mm"}));
    let top = d.view("top", [150.0, 120.0]);
    let drawing = d.drawing.clone();
    let found = d.run("dimension.model", json!({"drawing": drawing, "view": top}));
    d.run(
        "dimension.add_many",
        json!({"drawing": drawing, "view": top, "dimensions": found["dimensions"]}),
    );
    let all = d.run("dimension.list", json!({"drawing": drawing}));
    let values: Vec<f64> = all["dimensions"]
        .as_array()
        .unwrap()
        .iter()
        .map(value)
        .collect();
    for size in [80.0, 50.0] {
        assert!(values.iter().any(|v| (v - size).abs() < 1e-6), "{values:?}");
    }
}

/// A fillet between drafted walls meets the flat faces in ellipses, not circles. Seen from
/// above it still takes a radius dimension, and it says the fillet's own radius.
#[test]
fn a_fillet_between_drafted_walls_takes_a_radius() {
    let Some(mut d) = Drawn::new("drafted-fillet") else {
        return;
    };
    let corners = [[0, 0], [80, 0], [80, 50], [0, 50]];
    let sides: Vec<Value> = (0..4)
        .map(|i| {
            json!({"id": format!("e_r{i}"),
                   "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
        })
        .collect();
    let sketch = d.feature(
        "sketch",
        json!({"plane": {"datum": "XY"}, "entities": sides}),
    );
    let base = d.feature(
        "extrude",
        json!({"profile": {"sketch": sketch}, "depth": "10 mm", "draft": "3 deg",
               "draft_outward": "yes"}),
    );
    let side = |i: usize| format!("{}/side/e_r{i}", base.as_str().unwrap());
    let edges: Vec<Value> = (0..4)
        .map(|i| json!({"edge": {"between": [side(i), side((i + 1) % 4)]}}))
        .collect();
    d.feature("fillet", json!({"edges": edges, "radius": "5 mm"}));
    let top = d.view("top", [150.0, 150.0]);
    let arcs: Vec<Value> = d
        .targets(&top)
        .into_iter()
        .filter(|t| t["shape"] == "circle")
        .collect();
    // Four corners, each with an edge on the top face and one on the bottom face.
    assert_eq!(arcs.len(), 8, "{arcs:?}");
    for arc in &arcs {
        assert!(
            (arc["radius"].as_f64().unwrap() - 5.0).abs() < 1e-6,
            "{arc}"
        );
        let id = d.add(&top, "radius", &[arc]);
        let read = d.read(&id);
        assert!((value(&read) - 5.0).abs() < 1e-6, "{read}");
    }
}
