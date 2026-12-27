//! Tools > Flatten in the real window: the blank of a sheet part, its presets and the DXF
//! export. Needs OpenCASCADE; skipped without it unless `COLLET_REQUIRE_KERNELS` names it.

mod common;

use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use collet_app_core::{Actor, KernelChoice, Session};
use collet_ui::files::Folders;
use collet_ui::{App, Options};
use eframe::egui;
use eframe::egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use serde_json::{Value, json};

#[derive(Clone, Default)]
struct Script(Rc<RefCell<VecDeque<PathBuf>>>);

impl Folders for Script {
    fn pick(&mut self, _title: &str, _start: Option<&Path>) -> Option<PathBuf> {
        self.0.borrow_mut().pop_front()
    }
}

/// A project with an L bracket, 2 thick with inside radius 3, drawn as its cross-section.
fn bracket(folder: &Path) {
    let mut session = Session::create(folder, "Bracket").expect("creates");
    let mut run = |command: &str, params: Value| {
        session
            .run(Actor::Cli, command, params)
            .unwrap_or_else(|e| panic!("{command}: {e}"))
    };
    let part = run("part.create", json!({"name": "Bracket"}))["id"].clone();
    let line = |i: u32, from: [f64; 2], to: [f64; 2]| json!({"id": format!("e_b{i}"), "line": {"from": from, "to": to}});
    let arc = |i: u32, from: [f64; 2], to: [f64; 2]| {
        json!({"id": format!("e_b{i}"),
               "arc": {"center": [20.0, 5.0], "from": from, "to": to}})
    };
    let entities = [
        line(1, [0.0, 0.0], [20.0, 0.0]),
        arc(2, [20.0, 0.0], [25.0, 5.0]),
        line(3, [25.0, 5.0], [25.0, 20.0]),
        line(4, [25.0, 20.0], [23.0, 20.0]),
        line(5, [23.0, 20.0], [23.0, 5.0]),
        arc(6, [20.0, 2.0], [23.0, 5.0]),
        line(7, [20.0, 2.0], [0.0, 2.0]),
        line(8, [0.0, 2.0], [0.0, 0.0]),
    ];
    let sketch = run(
        "feature.create",
        json!({"part": part, "type": "builtin/sketch",
               "definition": {"plane": {"datum": "XY"}, "entities": entities}}),
    )["id"]
        .clone();
    run(
        "feature.create",
        json!({"part": part, "type": "builtin/extrude",
               "definition": {"profile": {"sketch": sketch}, "depth": "30 mm"}}),
    );
    session.save().expect("saves");
    session.close().expect("closes");
}

fn click(harness: &mut Harness<'_, App>, label: &str) {
    harness.get_by_label(label).click();
    harness.run();
    harness.run();
}

#[test]
fn the_window_shows_the_blank_and_writes_the_dxf() {
    let required = std::env::var("COLLET_REQUIRE_KERNELS").unwrap_or_default();
    if !KernelChoice::Occt.available() {
        assert!(
            !required.split(',').any(|k| k.trim() == "occt"),
            "COLLET_REQUIRE_KERNELS names occt, but this build does not have it"
        );
        eprintln!("skipped: this build has no OpenCASCADE kernel");
        return;
    }
    let root = std::env::temp_dir().join(format!("collet-flatten-ui-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("makes");
    bracket(&root.join("project"));
    let options = Options {
        project: Some(root.join("project")),
        kernel: Some(KernelChoice::Occt),
        settings: Some(root.join("settings.json")),
    };
    // With `COLLET_UI_PICTURE=<file.png>` the window is also drawn, to be looked at.
    let picture = std::env::var_os("COLLET_UI_PICTURE");
    let builder = Harness::builder().with_size(egui::vec2(1100.0, 800.0));
    let builder = if picture.is_some() {
        builder.wgpu()
    } else {
        builder
    };
    let mut harness = builder.build_eframe(|cc| App::new(cc, &options));
    let script = Script::default();
    harness.state_mut().set_folders(Box::new(script.clone()));
    harness.run();

    click(&mut harness, "Tools");
    click(&mut harness, "Flatten…");
    // A part with no base flange has no K-factor of its own.
    harness.get_by_label_contains("no base flange");
    harness
        .get_by_role_and_label(Role::ComboBox, "Bend rule")
        .click();
    harness.run();
    click(&mut harness, "K-factor");
    // 20 + 15 + (pi / 2)(3 + 0.44 * 2) = 41.095.
    harness.get_by_label_contains("41.095 mm");
    harness.get_by_label_contains("Up 90.0°");
    if let Some(file) = picture {
        harness
            .render()
            .expect("renders")
            .save(file)
            .expect("saves");
    }

    let file = root.join("flat");
    script.0.borrow_mut().push_back(file.clone());
    click(&mut harness, "Export DXF…");
    let written = std::fs::read_to_string(root.join("flat.dxf")).expect("the DXF");
    assert!(written.contains("BEND_UP") && written.contains("OUTLINE"));
    let _ = std::fs::remove_dir_all(root);
}
