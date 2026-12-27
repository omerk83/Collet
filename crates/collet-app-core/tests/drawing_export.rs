//! `drawing.export` through a real session on OpenCASCADE: the files measure true.

use std::io::Cursor;
use std::path::PathBuf;

use collet_app_core::{Actor, KernelChoice, Modeler, Session};
use dxf::Drawing;
use dxf::entities::EntityType;
use serde_json::{Value, json};

struct Project {
    session: Session,
    folder: PathBuf,
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

impl Project {
    fn run(&mut self, command: &str, params: Value) -> Value {
        self.session
            .run(Actor::Cli, command, params)
            .expect(command)
    }
}

/// A 40 by 30 by 10 block and a drawing of its three standard views on an ASME B sheet.
/// `None` without OpenCASCADE.
fn block(name: &str) -> Option<(Project, String)> {
    let folder = std::env::temp_dir().join(format!("collet-export-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let mut session = Session::create(&folder, "Block").expect("creates");
    session.use_modeler(Modeler::on(KernelChoice::Occt.open()?));
    let mut project = Project { session, folder };
    let part = project.run("part.create", json!({"name": "Block"}))["id"].clone();
    let sketch = project.run(
        "feature.create",
        json!({"part": part, "type": "builtin/sketch", "definition": {
            "plane": {"datum": "XY"},
            "entities": [
                {"id": "e_a", "line": {"from": [0, 0], "to": [40, 0]}},
                {"id": "e_b", "line": {"from": [40, 0], "to": [40, 30]}},
                {"id": "e_c", "line": {"from": [40, 30], "to": [0, 30]}},
                {"id": "e_d", "line": {"from": [0, 30], "to": [0, 0]}},
            ],
        }}),
    )["id"]
        .clone();
    project.run(
        "feature.create",
        json!({"part": part, "type": "builtin/extrude",
               "definition": {"profile": {"sketch": sketch}, "depth": "10 mm"}}),
    );
    project.run(
        "property.set",
        json!({"part": part, "name": "Description", "value": "Test block"}),
    );
    let made = project.run(
        "drawing.create",
        json!({"name": "Block", "model": {"document": part}, "paper": "asme-b"}),
    );
    let (drawing, sheet) = (made["id"].clone(), made["sheet"].clone());
    project.run(
        "view.add_standard",
        json!({"drawing": drawing, "sheet": sheet, "position": [120.0, 100.0]}),
    );
    let drawing = drawing.as_str().expect("an id").to_owned();
    Some((project, drawing))
}

/// The box round the lines of the `VISIBLE` layer that lie within `near` of `centre`.
fn extent(read: &Drawing, centre: [f64; 2], near: [f64; 2]) -> [f64; 2] {
    let points: Vec<[f64; 2]> = read
        .entities()
        .filter(|e| e.common.layer == "VISIBLE")
        .filter_map(|e| match &e.specific {
            EntityType::Line(l) => Some([[l.p1.x, l.p1.y], [l.p2.x, l.p2.y]]),
            _ => None,
        })
        .flatten()
        .filter(|p| (p[0] - centre[0]).abs() < near[0] && (p[1] - centre[1]).abs() < near[1])
        .collect();
    assert!(!points.is_empty(), "lines near {centre:?}");
    let span = |i: usize| {
        let all = points.iter().map(|p| p[i]);
        all.clone().fold(f64::MIN, f64::max) - all.fold(f64::MAX, f64::min)
    };
    [span(0), span(1)]
}

#[test]
fn a_dxf_of_the_standard_views_measures_true() {
    let Some((mut project, drawing)) = block("dxf") else {
        eprintln!("skipped: no OpenCASCADE");
        return;
    };
    let result = project.run("drawing.export", json!({"path": "block.dxf"}));
    assert_eq!(result["warnings"], json!([]));
    let file = result["files"][0].as_str().expect("a file");
    let bytes = std::fs::read(file).expect("written");
    let read = Drawing::load(&mut Cursor::new(bytes)).expect("reads back");
    // The front view is at the position asked for: 40 wide and 10 tall.
    let front = extent(&read, [120.0, 100.0], [25.0, 8.0]);
    assert!(
        (front[0] - 40.0).abs() < 1e-6 && (front[1] - 10.0).abs() < 1e-6,
        "{front:?}"
    );
    let title = read
        .entities()
        .any(|e| matches!(&e.specific, EntityType::Text(t) if t.value == "Test block"));
    assert!(title, "the title block is filled");
    let _ = drawing;
}

#[test]
fn a_pdf_has_a_page_for_each_sheet_and_a_dxf_a_file() {
    let Some((mut project, drawing)) = block("pdf") else {
        eprintln!("skipped: no OpenCASCADE");
        return;
    };
    let second = project.run("sheet.add", json!({"drawing": drawing}))["sheet"].clone();
    assert!(second.is_string(), "{second}");
    let result = project.run("drawing.export", json!({"path": "out/block.pdf"}));
    let pdf = std::fs::read(result["files"][0].as_str().expect("a file")).expect("written");
    let text = String::from_utf8_lossy(&pdf);
    assert!(text.contains("/Count 2"));
    assert!(text.contains("/PrintScaling /None"));
    let result = project.run("drawing.export", json!({"path": "block.dxf"}));
    let files: Vec<&str> = result["files"]
        .as_array()
        .expect("files")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert_eq!(files.len(), 2, "{files:?}");
    assert!(files.iter().all(|f| std::path::Path::new(f).exists()));
    let one = project.run(
        "drawing.export",
        json!({"path": "one.dxf", "sheet": second}),
    );
    assert_eq!(one["files"].as_array().map(Vec::len), Some(1));
}

#[test]
fn what_cannot_be_written_says_why() {
    let Some((mut project, _)) = block("refused") else {
        eprintln!("skipped: no OpenCASCADE");
        return;
    };
    let mut refused = |params: Value| {
        project
            .session
            .run(Actor::Cli, "drawing.export", params)
            .expect_err("refused")
            .to_string()
    };
    assert!(refused(json!({"path": "block.step"})).contains("format"));
    assert!(refused(json!({"path": "a.pdf", "sheet": "sheet_nothere"})).contains("sheet"));
}

#[test]
fn a_window_can_export_on_a_thread_of_its_own() {
    let folder = std::env::temp_dir().join(format!("collet-export-thread-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let mut session = Session::create(&folder, "Block").expect("creates");
    if KernelChoice::Occt.open().is_none() {
        eprintln!("skipped: no OpenCASCADE");
        return;
    }
    session.use_kernel(KernelChoice::Occt).expect("a kernel");
    let mut project = Project { session, folder };
    project.run(
        "drawing.create",
        json!({"name": "Empty", "paper": "iso-a4"}),
    );
    let mut pending = project
        .session
        .start_export(json!({"path": "empty.pdf"}))
        .expect("starts")
        .expect("a worker");
    let answer = loop {
        match pending.poll() {
            Some(answer) => break answer.expect("exports"),
            None => std::thread::sleep(std::time::Duration::from_millis(20)),
        }
    };
    let file = answer["files"][0].as_str().expect("a file");
    assert!(std::fs::read(file).expect("written").starts_with(b"%PDF-"));
}
