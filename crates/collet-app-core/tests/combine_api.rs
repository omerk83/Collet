//! The body features (combine, move/copy, delete/keep) on OpenCASCADE: closed-form volumes and
//! places, and
//! what is refused. Skipped without the kernel unless `COLLET_REQUIRE_KERNELS` names it.
#![allow(clippy::unwrap_used)]

use collet_app_core::{KernelChoice, Session};
use collet_commands::Actor;
use serde_json::{Value, json};

struct Part {
    session: Session,
    part: Value,
    /// The extrudes, one body each.
    boxes: Vec<String>,
}

fn run(session: &mut Session, command: &str, params: Value) -> Value {
    session
        .run(Actor::Cli, command, params)
        .unwrap_or_else(|e| panic!("{command}: {e}"))
}

/// A part with one box per `[x0, y0, x1, y1, height]`, each its own body.
fn part(name: &str, boxes: &[[f64; 5]]) -> Option<Part> {
    let dir = std::env::temp_dir().join(format!("collet-combine-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut session = Session::create(&dir, "Combine").unwrap();
    if session.use_kernel(KernelChoice::Occt).is_err() {
        let required = std::env::var("COLLET_REQUIRE_KERNELS").unwrap_or_default();
        assert!(!required.split(',').any(|k| k.trim() == "occt"));
        eprintln!("skipped: this build has no OpenCASCADE kernel (see docs/building.md)");
        return None;
    }
    let part = run(&mut session, "part.create", json!({"name": "P"}))["id"].clone();
    let mut made = Vec::new();
    for &[x0, y0, x1, y1, height] in boxes {
        let corners = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]];
        let lines: Vec<_> = (0..4)
            .map(|i| {
                json!({"id": format!("e_{}{}", made.len(), i),
                       "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
            })
            .collect();
        let sketch = run(
            &mut session,
            "feature.create",
            json!({"part": part, "type": "builtin/sketch",
                   "definition": {"plane": {"datum": "XY"}, "entities": lines}}),
        )["id"]
            .clone();
        let solid = run(
            &mut session,
            "feature.create",
            json!({"part": part, "type": "builtin/extrude", "definition": {
                "profile": {"sketch": sketch}, "depth": format!("{height} mm"),
                "operation": "new"}}),
        );
        made.push(solid["id"].as_str().unwrap().to_owned());
    }
    Some(Part {
        session,
        part,
        boxes: made,
    })
}

impl Part {
    fn pick(&self, at: usize) -> Value {
        let feature = &self.boxes[at];
        json!({"face": format!("{feature}/cap-end"), "body": {"feature": feature, "slot": 0}})
    }

    /// Adds a combine and returns its row of the rebuild report and the part's row.
    fn combine(&mut self, operation: &str, main: &[usize], bodies: &[usize]) -> (Value, Value) {
        let mut definition = json!({
            "operation": operation,
            "bodies": bodies.iter().map(|&i| self.pick(i)).collect::<Vec<_>>(),
        });
        if !main.is_empty() {
            definition["main"] = json!(main.iter().map(|&i| self.pick(i)).collect::<Vec<_>>());
        }
        let id = run(
            &mut self.session,
            "feature.create",
            json!({"part": self.part, "type": "builtin/combine", "definition": definition}),
        )["id"]
            .clone();
        let part = self.session.rebuild()["parts"][0].clone();
        let row = part["features"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["id"] == id)
            .unwrap()
            .clone();
        (row, part)
    }
}

fn volume(part: &Value) -> f64 {
    part["mass_properties"]["volume"].as_f64().unwrap()
}

fn bodies(part: &Value) -> usize {
    part["bodies"].as_array().unwrap().len()
}

/// 40 x 30 x 20, a bar 30 x 10 x 10 reaching 10 into it, and a slab across both.
const BOXES: [[f64; 5]; 3] = [
    [0.0, 0.0, 40.0, 30.0, 20.0],
    [30.0, 10.0, 60.0, 20.0, 10.0],
    [35.0, 0.0, 38.0, 30.0, 5.0],
];

#[test]
fn add_subtract_and_common_give_the_closed_form_volumes() {
    // Main block 24000, bar 3000; they share 10 x 10 x 10 = 1000.
    for (operation, main, picked, want) in [
        ("add", &[][..], &[0, 1][..], 26000.0),
        ("subtract", &[0][..], &[1][..], 23000.0),
        ("common", &[][..], &[0, 1][..], 1000.0),
        // The slab shares 3 x 10 x 5 = 150 with both.
        ("common", &[][..], &[0, 1, 2][..], 150.0),
    ] {
        let Some(mut p) = part("volumes", &BOXES) else {
            return;
        };
        let (row, after) = p.combine(operation, main, picked);
        assert_eq!(row["status"], "built", "{operation}: {row}");
        // The third box is left alone unless it was picked.
        let spare = if picked.len() == 3 { 0 } else { 1 };
        assert_eq!(bodies(&after), 1 + spare, "{operation}");
        let slab = if spare == 1 { 450.0 } else { 0.0 };
        assert!(
            (volume(&after) - want - slab).abs() < 1e-3,
            "{operation}: {}",
            volume(&after)
        );
        let display = p.session.display();
        assert!(
            display
                .bodies
                .iter()
                .all(|b| b.faces.iter().all(|f| !f.name.is_empty())),
            "{operation}: every face keeps a name"
        );
    }
}

#[test]
fn what_cannot_be_combined_is_refused_and_changes_nothing() {
    let apart = [[0.0, 0.0, 10.0, 10.0, 10.0], [20.0, 0.0, 30.0, 10.0, 10.0]];
    for (operation, main, picked, word) in [
        ("add", &[][..], &[0, 1][..], "touch"),
        ("common", &[][..], &[0, 1][..], "overlap"),
        ("add", &[][..], &[0, 0][..], "two or more"),
        ("subtract", &[0][..], &[0][..], "itself"),
    ] {
        let Some(mut p) = part("refused", &apart) else {
            return;
        };
        let (row, after) = p.combine(operation, main, picked);
        assert_eq!(row["status"], "error", "{operation}: {row}");
        assert!(
            row["message"].as_str().unwrap().contains(word),
            "{operation}: {row}"
        );
        assert_eq!(bodies(&after), 2);
        assert!((volume(&after) - 2000.0).abs() < 1e-3);
    }
}

impl Part {
    /// Adds a feature and returns its row of the rebuild report and the part's row.
    fn feature(&mut self, kind: &str, definition: Value) -> (Value, Value) {
        let id = run(
            &mut self.session,
            "feature.create",
            json!({"part": self.part, "type": kind, "definition": definition}),
        )["id"]
            .clone();
        let part = self.session.rebuild()["parts"][0].clone();
        let row = part["features"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["id"] == id)
            .unwrap()
            .clone();
        (row, part)
    }
}

fn centre(part: &Value) -> [f64; 3] {
    let c = &part["mass_properties"]["centre_of_mass"];
    [0, 1, 2].map(|i| c[i].as_f64().unwrap())
}

fn near(a: [f64; 3], b: [f64; 3]) -> bool {
    (0..3).all(|i| (a[i] - b[i]).abs() < 1e-6)
}

#[test]
fn a_body_turns_about_its_origin_then_moves() {
    // 40 x 20 x 10, centre (20, 10, 5).
    let block = [[0.0, 0.0, 40.0, 20.0, 10.0]];
    for (definition, want) in [
        // 90 degrees about Z: (20, 10, 5) -> (-10, 20, 5), then +100 along X.
        (json!({"rz": "90 deg", "dx": "100 mm"}), [90.0, 20.0, 5.0]),
        // About the block's own centre it stays put, and moves.
        (
            json!({"rz": "90 deg", "cx": "20 mm", "cy": "10 mm", "dz": "1 mm"}),
            [20.0, 10.0, 6.0],
        ),
        // X first, then Z: (20,10,5) -> (20,-5,10) -> (5,20,10).
        (json!({"rx": "90 deg", "rz": "90 deg"}), [5.0, 20.0, 10.0]),
    ] {
        let Some(mut p) = part("turn", &block) else {
            return;
        };
        let mut definition = definition;
        definition["bodies"] = json!([p.pick(0)]);
        let (row, after) = p.feature("builtin/move_body", definition.clone());
        assert_eq!(row["status"], "built", "{row}");
        assert!((volume(&after) - 8000.0).abs() < 1e-6);
        assert!(
            near(centre(&after), want),
            "{definition}: {:?}",
            centre(&after)
        );
    }
}

#[test]
fn copies_step_along_and_a_bad_count_is_refused() {
    let block = [[0.0, 0.0, 10.0, 10.0, 10.0]];
    let Some(mut p) = part("copies", &block) else {
        return;
    };
    let pick = p.pick(0);
    let (row, after) = p.feature(
        "builtin/move_body",
        json!({"bodies": [pick], "copy": "yes", "count": "2", "dx": "20 mm"}),
    );
    assert_eq!(row["status"], "built", "{row}");
    assert_eq!(bodies(&after), 3);
    // Cubes centred at x = 5, 25 and 45.
    assert!(near(centre(&after), [25.0, 5.0, 5.0]));
    let (row, after) = p.feature(
        "builtin/move_body",
        json!({"bodies": [p.pick(0)], "copy": "yes", "count": "1.5", "dy": "20 mm"}),
    );
    assert_eq!(row["status"], "error", "{row}");
    assert_eq!(bodies(&after), 3);
}

#[test]
fn delete_and_keep_are_each_others_complement() {
    for (kind, want) in [("delete", 3000.0 + 450.0), ("keep", 24000.0)] {
        let Some(mut p) = part("delete", &BOXES) else {
            return;
        };
        let pick = p.pick(0);
        let (row, after) = p.feature(
            "builtin/delete_body",
            json!({"kind": kind, "bodies": [pick]}),
        );
        assert_eq!(row["status"], "built", "{row}");
        assert!(
            (volume(&after) - want).abs() < 1e-3,
            "{kind}: {}",
            volume(&after)
        );
    }
}

#[test]
fn an_inserted_part_is_moved_and_a_part_cannot_insert_itself() {
    let Some(mut p) = part("insert", &[[0.0, 0.0, 10.0, 10.0, 10.0]]) else {
        return;
    };
    let host = run(&mut p.session, "part.create", json!({"name": "Host"}))["id"].clone();
    let source = p.part.clone();
    run(
        &mut p.session,
        "feature.create",
        json!({"part": host, "type": "builtin/insert_part",
               "definition": {"part": source, "dx": "30 mm"}}),
    );
    let report = p.session.rebuild();
    let after = &report["parts"][1];
    assert_eq!(after["features"][0]["status"], "built", "{after}");
    assert!(near(centre(after), [35.0, 5.0, 5.0]), "{after}");
    run(
        &mut p.session,
        "feature.create",
        json!({"part": host, "type": "builtin/insert_part", "definition": {"part": host}}),
    );
    let report = p.session.rebuild();
    let row = &report["parts"][1]["features"][1];
    assert_eq!(row["status"], "error", "{row}");
    assert!(
        row["message"].as_str().unwrap().contains("inserts"),
        "{row}"
    );
}
