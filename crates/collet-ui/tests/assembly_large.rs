//! Times the window on a large assembly (19-5). `COLLET_COMPONENTS` sets the size; run it
//! with `--nocapture` to see the times. Needs OpenCASCADE and a graphics adapter.

use std::path::Path;
use std::time::{Duration, Instant};

use collet_app_core::{Actor, KernelChoice, Session};
use collet_ui::App;
use eframe::egui;
use egui_kittest::Harness;
use glam::DVec3;
use serde_json::{Value, json};

mod common;
use common::{can_draw, harness_with, history, view_rect};

fn run(session: &mut Session, command: &str, params: Value) -> Value {
    session
        .run(Actor::Cli, command, params.clone())
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

/// A plate with a grid of holes: a part with the faces and triangles of a real one.
fn plate(file: &Path, holes: usize) {
    let mut session = Session::create(file, "Plate").expect("creates");
    let part = run(&mut session, "part.create", json!({"name": "Plate"}))["id"].clone();
    let corners = [[-12, -12], [12, -12], [12, 12], [-12, 12]];
    let mut entities: Vec<Value> = (0..4)
        .map(|i| {
            json!({"id": format!("e_b{}", i + 1),
                   "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
        })
        .collect();
    for h in 0..holes {
        let center = [-8 + 8 * (h % 3) as i32, -8 + 8 * (h / 3) as i32];
        entities.push(json!({"id": format!("e_c{h}"),
                             "circle": {"center": center, "radius": 2}}));
    }
    let sketch = run(
        &mut session,
        "feature.create",
        json!({"part": part, "type": "builtin/sketch",
               "definition": {"plane": {"datum": "XY"}, "entities": entities}}),
    )["id"]
        .clone();
    run(
        &mut session,
        "feature.create",
        json!({"part": part, "type": "builtin/extrude",
               "definition": {"profile": {"sketch": sketch}, "depth": "4 mm"}}),
    );
    session.save().expect("saves");
    session.close().expect("closes");
}

fn timed(
    h: &mut Harness<'_, App>,
    frames: usize,
    mut before: impl FnMut(&mut Harness<'_, App>, usize),
) -> Duration {
    let started = Instant::now();
    for i in 0..frames {
        before(h, i);
        h.step();
    }
    started.elapsed() / frames as u32
}

#[test]
fn a_large_assembly_opens_and_drags() {
    if KernelChoice::Occt.open().is_none() || !can_draw() {
        return;
    }
    let size: usize = std::env::var("COLLET_COMPONENTS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(30);
    let dir = std::env::temp_dir().join(format!("collet-ui-large-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a folder");
    for (i, holes) in [1, 2, 4, 6, 9].into_iter().enumerate() {
        plate(&dir.join(format!("p{i}.colletprt")), holes);
    }
    let file = dir.join("many.colletasm");
    let mut session = Session::create(&file, "Many").expect("creates");
    let assembly = session.assembly_document().expect("an assembly");
    let across = (size as f64).sqrt().ceil() as usize;
    for i in 0..size {
        let position = [30.0 * (i % across) as f64, 30.0 * (i / across) as f64, 0.0];
        run(
            &mut session,
            "component.insert",
            json!({"assembly": assembly, "path": format!("p{}.colletprt", i % 5),
                   "pose": {"position": position, "rotation": [1.0, 0.0, 0.0, 0.0]}}),
        );
    }
    session.save().expect("saves");
    session.close().expect("closes");

    let started = Instant::now();
    let mut h = harness_with(Some(file.clone()), true, KernelChoice::Occt);
    h.run();
    println!("{size}: opened in {:?}", started.elapsed());

    println!("idle frame {:?}", timed(&mut h, 10, |_, _| {}));
    let rect = view_rect(&h);
    let hover = timed(&mut h, 10, |h, i| {
        h.hover_at(rect.center() + egui::vec2(i as f32 * 3.0, 0.0));
    });
    println!("hover frame {hover:?}");

    // Hold the first plate near a corner, clear of its holes, and carry it off.
    // A point on the face of the second plate (the first is fixed), clear of its holes.
    let from = h
        .state()
        .view()
        .on_screen(view_rect(&h), DVec3::new(34.0, 4.0, 4.0));
    h.hover_at(from);
    h.run();
    h.run();
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let before = history(&h).0;
    h.event(button(from, true));
    h.step();
    let start = Instant::now();
    h.event(egui::Event::PointerMoved(from + egui::vec2(12.0, 0.0)));
    h.step();
    println!("drag start {:?}", start.elapsed());
    let dragging = timed(&mut h, 20, |h, i| {
        h.event(egui::Event::PointerMoved(
            from + egui::vec2(14.0 + i as f32 * 4.0, 0.0),
        ));
    });
    println!("drag frame {dragging:?}");
    let start = Instant::now();
    h.event(button(from + egui::vec2(90.0, 0.0), false));
    h.run();
    println!("release {:?}", start.elapsed());
    assert_eq!(history(&h).0, before + 1, "the drag moved a component");
    let _ = std::fs::remove_dir_all(dir);
}
