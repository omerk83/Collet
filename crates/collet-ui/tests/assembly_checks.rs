//! The assembly's Evaluate windows (18-1, 18-4), worked through with the mouse. Needs
//! OpenCASCADE and a graphics adapter.

use std::path::Path;
use std::time::{Duration, Instant};

use collet_app_core::{Actor, KernelChoice, Session};
use collet_ui::App;
use eframe::egui;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use glam::DVec3;
use serde_json::{Value, json};

mod common;
use common::{can_draw, harness_with, notice, view_rect};

fn run(session: &mut Session, command: &str, params: Value) -> Value {
    session
        .run(Actor::Cli, command, params)
        .unwrap_or_else(|e| panic!("{command}: {e}"))
}

/// A 20 x 10 x 5 block.
fn block(file: &Path) {
    let mut s = Session::create(file, "Block").expect("creates");
    s.use_kernel(KernelChoice::Occt).expect("kernel");
    let part = run(&mut s, "part.create", json!({"name": "Block"}))["id"].clone();
    let corners = [[0, 0], [20, 0], [20, 10], [0, 10]];
    let lines: Vec<Value> = (0..4)
        .map(|i| {
            json!({"id": format!("e_a{}", i + 1),
                   "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
        })
        .collect();
    let sketch = run(
        &mut s,
        "feature.create",
        json!({"part": part, "type": "builtin/sketch",
               "definition": {"plane": {"datum": "XY"}, "entities": lines}}),
    )["id"]
        .clone();
    run(
        &mut s,
        "feature.create",
        json!({"part": part, "type": "builtin/extrude",
               "definition": {"profile": {"sketch": sketch}, "depth": "5 mm"}}),
    );
    s.save().expect("saves");
    s.close().expect("closes");
}

/// Draws frames until `label` shows: a check runs on its own thread.
fn wait_for(h: &mut Harness<'_, App>, label: &str) {
    let started = Instant::now();
    while h.query_by_label_contains(label).is_none() {
        assert!(
            started.elapsed() < Duration::from_secs(60),
            "`{label}` did not show: {}",
            notice(h)
        );
        std::thread::sleep(Duration::from_millis(10));
        h.step();
    }
    h.run();
}

fn press(h: &mut Harness<'_, App>, label: &str) {
    h.get_by_label(label).click();
    h.step();
    h.step();
}

#[test]
fn interference_mass_and_bill_of_materials_from_the_ribbon() {
    if KernelChoice::Occt.open().is_none() || !can_draw() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("collet-ui-checks-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a folder");
    block(&dir.join("block.colletprt"));
    let file = dir.join("stack.colletasm");
    let mut s = Session::create(&file, "Stack").expect("creates");
    s.use_kernel(KernelChoice::Occt).expect("kernel");
    let asm = s.assembly_document().expect("an assembly");
    for x in [0.0, 15.0] {
        run(
            &mut s,
            "component.insert",
            json!({"assembly": asm, "path": "block.colletprt",
                   "pose": {"position": [x, 0.0, 0.0], "rotation": [1.0, 0.0, 0.0, 0.0]}}),
        );
    }
    s.save().expect("saves");
    s.close().expect("closes");

    let mut h = harness_with(Some(file), true, KernelChoice::Occt);
    h.run();

    press(&mut h, "Interference Detection");
    press(&mut h, "Calculate");
    wait_for(&mut h, "Block<1>  and  Block<2>: 250.000 mm³");
    assert!(h.query_by_label("1 interference").is_some());
    // A line of the results shows the pair alone, and again puts everything back.
    press(&mut h, "Block<1>  and  Block<2>: 250.000 mm³");
    if let Some(out) = std::env::var_os("COLLET_SHOT") {
        h.run();
        let image = h.render().expect("renders");
        image
            .save(Path::new(&out).join("interference.png"))
            .expect("saved");
    }
    press(&mut h, "Close window");

    press(&mut h, "Mass Properties");
    wait_for(&mut h, "Mass: 2.4800 g");
    press(&mut h, "Close window");

    press(&mut h, "Bill of Materials");
    wait_for(&mut h, "Part number");
    assert!(h.query_by_label("block").is_some());
    if let Some(out) = std::env::var_os("COLLET_SHOT") {
        let image = h.render().expect("renders");
        image.save(Path::new(&out).join("bom.png")).expect("saved");
    }
}

#[test]
fn with_stop_at_collision_a_dragged_part_ends_against_the_other() {
    if KernelChoice::Occt.open().is_none() || !can_draw() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("collet-ui-stop-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a folder");
    block(&dir.join("block.colletprt"));
    let file = dir.join("stack.colletasm");
    let mut s = Session::create(&file, "Stack").expect("creates");
    s.use_kernel(KernelChoice::Occt).expect("kernel");
    let asm = s.assembly_document().expect("an assembly");
    // Apart along the screen's right in the default view, so a drag stays in its plane.
    for at in [0.0, 30.0] {
        run(
            &mut s,
            "component.insert",
            json!({"assembly": asm, "path": "block.colletprt",
                   "pose": {"position": [at, at, 0.0], "rotation": [1.0, 0.0, 0.0, 0.0]}}),
        );
    }
    s.save().expect("saves");
    s.close().expect("closes");

    let mut h = harness_with(Some(file), true, KernelChoice::Occt);
    h.run();
    press(&mut h, "Stop at Collision");
    h.run();
    let on_screen = |h: &Harness<'_, App>, p: [f64; 3]| {
        h.state()
            .view()
            .on_screen(view_rect(h), DVec3::from_array(p))
    };
    let (from, to) = (
        on_screen(&h, [40.0, 35.0, 5.0]),
        on_screen(&h, [10.0, 5.0, 5.0]),
    );
    h.hover_at(from);
    h.run();
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    h.event(button(from, true));
    h.run();
    for step in 1..=10 {
        h.event(egui::Event::PointerMoved(
            from + (to - from) * (step as f32 / 10.0),
        ));
        h.run();
    }
    // Said while the button is still down.
    assert!(notice(&h).contains("Stopped"), "{}", notice(&h));
    h.event(button(to, false));
    h.run();
    h.run();

    let session = h.state().model().session.as_ref().expect("open");
    let project = &session.bus().committed().project;
    let assembly = project.assemblies().next().expect("an assembly");
    let [x, y, _] = assembly.components[1].pose.position;
    // It would be at the origin; instead it rests against the first block's side.
    assert!((x - 10.0).abs() < 0.5 && (y - 10.0).abs() < 0.5, "{x} {y}");
}
