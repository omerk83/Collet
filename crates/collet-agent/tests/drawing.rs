//! Drawings through the agent's tools (task 22-3), as a scripted agent would call them: the
//! how-to comes with a new drawing, `drawing_check` names what is missing until each size has
//! its one dimension, and `design_review` flags a hole that is hard to drill. Skipped
//! without OpenCASCADE.
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use collet_agent::ToolLayer;
use collet_app_core::{KernelChoice, Session};
use serde_json::{Value, json};

struct Project {
    folder: PathBuf,
    session: Session,
    layer: ToolLayer,
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

impl Project {
    fn new(name: &str) -> Option<Project> {
        if !KernelChoice::Occt.available() {
            let required = std::env::var("COLLET_REQUIRE_KERNELS").unwrap_or_default();
            assert!(!required.contains("occt"), "this build has no `occt`");
            eprintln!("skipped: no `occt` kernel");
            return None;
        }
        let folder = std::env::temp_dir().join(format!(
            "collet-agent-drawing-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&folder);
        let mut session = Session::create(&folder, "Drawing test").expect("creates");
        session.use_kernel(KernelChoice::Occt).expect("kernel");
        let layer = ToolLayer::new(&session);
        Some(Project {
            folder,
            session,
            layer,
        })
    }

    fn call(&mut self, name: &str, args: Value) -> Value {
        let result = self.layer.call(&mut self.session, name, args);
        assert!(!result.is_error, "{name}: {}", result.value);
        result.value
    }

    fn made(&mut self, name: &str, args: Value) -> Value {
        self.call(name, args)["result"]["id"].clone()
    }

    fn feature(&mut self, part: &Value, kind: &str, definition: Value) -> Value {
        self.made(
            "feature_create",
            json!({"part": part, "type": format!("builtin/{kind}"), "definition": definition}),
        )
    }

    /// An 80 by 50 plate `t` thick with two blind holes of diameter `d`, `deep` deep.
    fn plate(&mut self, deep: &str) -> Value {
        let part = self.made("part_create", json!({"name": "Plate"}));
        for (name, expr) in [("t", "20 mm"), ("d", "3 mm")] {
            self.call(
                "parameter_set",
                json!({"part": part, "name": name, "expr": expr}),
            );
        }
        let corners = [[0, 0], [80, 0], [80, 50], [0, 50]];
        let sides: Vec<Value> = (0..4)
            .map(|i| {
                json!({"id": format!("e_r{i}"),
                       "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
            })
            .collect();
        let sketch = self.feature(
            &part,
            "sketch",
            json!({"plane": {"datum": "XY"}, "entities": sides}),
        );
        self.feature(
            &part,
            "extrude",
            json!({"profile": {"sketch": sketch}, "depth": "t"}),
        );
        let points = self.feature(
            &part,
            "sketch",
            json!({"plane": {"datum": "XY"}, "entities": [
                {"id": "e_h1", "point": {"at": [20, 25]}},
                {"id": "e_h2", "point": {"at": [60, 25]}},
            ]}),
        );
        self.feature(
            &part,
            "hole",
            json!({"points": {"sketch": points}, "flip": "yes", "kind": "simple",
                   "size": "custom", "diameter": "d", "end": "blind", "depth": deep}),
        );
        part
    }

    fn anchors(&mut self, drawing: &Value, view: &Value) -> Vec<Value> {
        self.call(
            "dimension_anchors",
            json!({"drawing": drawing, "view": view}),
        )["anchors"]
            .as_array()
            .unwrap()
            .clone()
    }
}

/// The first vertical or horizontal line of `length` millimetres on the sheet (views here are
/// full size).
fn straight(anchors: &[Value], length: f64) -> &Value {
    anchors
        .iter()
        .find(|t| {
            let p = &t["points"];
            t["shape"] == "line" && {
                let d = |a: usize| p[1][a].as_f64().unwrap() - p[0][a].as_f64().unwrap();
                (d(0).hypot(d(1)) - length).abs() < 1e-6 && d(0).abs().min(d(1).abs()) < 1e-6
            }
        })
        .unwrap_or_else(|| panic!("no straight line of {length}"))
}

#[test]
fn the_check_names_what_is_missing_until_each_size_has_one_dimension() {
    let Some(mut p) = Project::new("check") else {
        return;
    };
    let part = p.plate("18 mm");
    let made = p.call(
        "drawing_create",
        json!({"name": "Plate drawing", "model": {"document": part}, "paper": "asme-b"}),
    );
    assert!(made["how"].as_str().unwrap().contains("drawing_check"));
    let (drawing, sheet) = (
        made["result"]["id"].clone(),
        made["result"]["sheet"].clone(),
    );

    let empty = p.call("drawing_check", json!({}));
    assert_eq!(empty["complete"], false, "{empty}");
    assert_eq!(empty["missing"].as_array().unwrap().len(), 2, "{empty}");

    let view = |p: &mut Project, orientation: &str, at: [f64; 2]| {
        p.made(
            "view_add",
            json!({"drawing": drawing, "sheet": sheet, "position": at,
                   "kind": {"kind": "named", "orientation": orientation}}),
        )
    };
    let front = view(&mut p, "front", [150.0, 210.0]);
    let top = view(&mut p, "top", [150.0, 90.0]);

    // The thickness is a line of the front view, the holes a callout on the top view.
    let sides = p.anchors(&drawing, &front);
    let thick = straight(&sides, 20.0)["anchor"].clone();
    p.call(
        "dimension_add",
        json!({"drawing": drawing, "view": front, "kind": "length", "anchors": [thick],
               "position": [-60, 0]}),
    );
    let holes = p.anchors(&drawing, &top);
    let rim = holes
        .iter()
        .find(|t| t["shape"] == "circle")
        .expect("a rim")["anchor"]
        .clone();
    p.call(
        "dimension_add",
        json!({"drawing": drawing, "view": top, "kind": "hole_callout", "anchors": [rim],
               "position": [0, 40]}),
    );
    let done = p.call("drawing_check", json!({"drawing": "Plate drawing"}));
    assert_eq!(done["missing"], json!([]), "{done}");
    assert_eq!(done["lost"], json!([]), "{done}");
    assert_eq!(done["layout"], json!([]), "{done}");
    assert_eq!(done["complete"], true, "{done}");

    // A view pushed off the sheet is said, and so is a doubled size.
    p.call(
        "view_set",
        json!({"drawing": drawing, "view": front, "position": [-200, 210]}),
    );
    let sides = p.anchors(&drawing, &front);
    let again = straight(&sides, 20.0)["anchor"].clone();
    p.call(
        "dimension_add",
        json!({"drawing": drawing, "view": front, "kind": "length", "anchors": [again],
               "position": [60, 0]}),
    );
    let worse = p.call("drawing_check", json!({}));
    assert_eq!(worse["complete"], false);
    assert!(
        worse["layout"].to_string().contains("off the sheet"),
        "{worse}"
    );
    assert_eq!(worse["doubled"].as_array().unwrap().len(), 1, "{worse}");
}

#[test]
fn a_review_flags_a_deep_flat_bottomed_hole() {
    let Some(mut p) = Project::new("review") else {
        return;
    };
    p.plate("18 mm");
    let review = p.call("design_review", json!({"part": "Plate"}));
    let said = review["parts"][0]["findings"].to_string();
    // 18 deep over 3 across.
    assert!(said.contains("6 diameters deep"), "{said}");
    assert!(said.contains("flat bottom"), "{said}");
    assert!(said.contains("no material"), "{said}");
}

#[test]
fn an_assembly_drawing_wants_a_parts_list_and_balloons() {
    let Some(mut p) = Project::new("assembly") else {
        return;
    };
    let plate = p.plate("18 mm");
    let asm = p.made("assembly_create", json!({"name": "Top"}));
    p.call(
        "component_insert",
        json!({"assembly": asm, "document": plate}),
    );
    let made = p.call(
        "drawing_create",
        json!({"name": "Top drawing", "model": {"document": asm}, "paper": "asme-b"}),
    );
    assert!(made["how"].as_str().unwrap().contains("balloon_suggest"));
    let (drawing, sheet) = (
        made["result"]["id"].clone(),
        made["result"]["sheet"].clone(),
    );
    let view = p.made(
        "view_add",
        json!({"drawing": drawing, "sheet": sheet, "position": [150, 120],
               "kind": {"kind": "named", "orientation": "top"}}),
    );
    let bare = p.call("drawing_check", json!({}));
    assert_eq!(bare["complete"], false, "{bare}");
    assert!(
        bare["parts_list"]
            .to_string()
            .contains("needs a parts list"),
        "{bare}"
    );
    assert_eq!(bare["missing"], json!([]), "{bare}");

    p.call(
        "table_add",
        json!({"drawing": drawing, "sheet": sheet, "kind": "bom", "view": view,
               "position": [250, 250]}),
    );
    let listed = p.call("drawing_check", json!({}));
    assert!(
        listed["parts_list"]
            .to_string()
            .contains("item 1 (Plate) has no balloon"),
        "{listed}"
    );

    let suggested = p.call("balloon_suggest", json!({"drawing": drawing, "view": view}));
    p.call(
        "balloon_add_all",
        json!({"drawing": drawing, "view": view, "balloons": suggested["balloons"]}),
    );
    let done = p.call("drawing_check", json!({}));
    assert_eq!(done["parts_list"], json!([]), "{done}");
    assert_eq!(done["complete"], true, "{done}");

    // A table moved onto the view is said.
    let table = p.call("table_list", json!({"drawing": drawing}))["tables"][0]["id"].clone();
    p.call(
        "table_set",
        json!({"drawing": drawing, "table": table, "position": [140, 130]}),
    );
    let worse = p.call("drawing_check", json!({}));
    assert!(worse["layout"].to_string().contains("bom table"), "{worse}");
}
