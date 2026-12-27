//! What the window tests share: a small project, the application under `egui_kittest`, and
//! a few readings of its state. A test file takes it with `mod common;`.

// Each test file uses its own part of this.
#![allow(dead_code)]

pub mod plate;
pub mod sketching;

use std::path::PathBuf;

use collet_app_core::{KernelChoice, Session};
use collet_ui::{App, Options};
use eframe::egui;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use serde_json::json;

/// A project folder with one part: a 40 × 20 × 10 block and a fillet on one of its edges.
pub fn project(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("collet-ui-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let mut session = Session::create(&folder, "Shell").expect("creates");
    let mut run = |command: &str, params: serde_json::Value| {
        session
            .run(collet_app_core::Actor::Cli, command, params)
            .unwrap_or_else(|e| panic!("{command}: {e}"))
    };
    let part = run("part.create", json!({"name": "Block"}))["id"].clone();
    let corners = [[0, 0], [40, 0], [40, 20], [0, 20]];
    let lines: Vec<_> = (0..4)
        .map(|i| {
            json!({"id": format!("e_b{}", i + 1),
                   "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
        })
        .collect();
    let sketch = run(
        "feature.create",
        json!({"part": part, "type": "builtin/sketch", "name": "Outline",
               "definition": {"plane": {"datum": "XY"}, "entities": lines}}),
    )["id"]
        .clone();
    let block = run(
        "feature.create",
        json!({"part": part, "type": "builtin/extrude", "name": "Block",
               "definition": {"profile": {"sketch": sketch}, "depth": "10 mm"}}),
    )["id"]
        .as_str()
        .expect("an id")
        .to_owned();
    let side = |edge: &str| format!("{block}/side/{edge}");
    run(
        "feature.create",
        json!({"part": part, "type": "builtin/fillet", "name": "Round corner",
               "definition": {"edges": [{"edge": {"between": [side("e_b1"), side("e_b2")]}}],
                              "radius": "2 mm"}}),
    );
    session.save().expect("saves");
    session.close().expect("closes");
    folder
}

/// True if this machine can draw. Without an adapter the drawing test is skipped with a
/// note, unless `COLLET_REQUIRE_GPU` is set.
pub fn can_draw() -> bool {
    use eframe::wgpu;
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let found = !pollster::block_on(instance.enumerate_adapters(wgpu::Backends::all())).is_empty();
    if !found {
        assert!(
            std::env::var_os("COLLET_REQUIRE_GPU").is_none(),
            "COLLET_REQUIRE_GPU is set, but there is no graphics adapter"
        );
        eprintln!("skipped: no graphics adapter on this machine");
    }
    found
}

pub fn harness(folder: Option<PathBuf>, gpu: bool) -> Harness<'static, App> {
    harness_with(folder, gpu, KernelChoice::Mock)
}

/// [`harness`] on another kernel.
pub fn harness_with(
    folder: Option<PathBuf>,
    gpu: bool,
    kernel: KernelChoice,
) -> Harness<'static, App> {
    let options = Options {
        project: folder,
        kernel: Some(kernel),
        settings: None,
    };
    let builder = Harness::builder().with_size(egui::vec2(1100.0, 700.0));
    let builder = if gpu { builder.wgpu() } else { builder };
    let mut harness = builder.build_eframe(|cc| App::new(cc, &options));
    // Tests read the preview in the frame they type it: no pause, and wait for the worker.
    harness.state_mut().model_mut().preview_timing = collet_ui::property::PreviewTiming {
        debounce: std::time::Duration::ZERO,
        wait: true,
    };
    harness
}

/// A harness that builds previews as the application does: after a pause, in the worker.
pub fn harness_async(folder: Option<PathBuf>, gpu: bool) -> Harness<'static, App> {
    let mut harness = harness(folder, gpu);
    harness.state_mut().model_mut().preview_timing = collet_ui::property::PreviewTiming::default();
    harness
}

/// The node of the 3D view itself (its tab has the same label and is much smaller).
pub fn view_rect(harness: &Harness<'_, App>) -> egui::Rect {
    harness
        .query_all_by_label("3D view")
        .map(|node| node.rect())
        .max_by(|a, b| a.area().total_cmp(&b.area()))
        .expect("the 3D view")
}

pub fn click(harness: &mut Harness<'_, App>, pos: egui::Pos2, modifiers: egui::Modifiers) {
    harness.hover_at(pos);
    // The keys are held around the click, as a hand would.
    harness.event(egui::Event::ModifiersChanged(modifiers));
    harness.run();
    for pressed in [true, false] {
        harness.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers,
        });
        harness.run();
    }
    harness.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    harness.run();
}

/// The names of the features, in order.
pub fn names(harness: &Harness<'_, App>) -> Vec<String> {
    let rows = harness.state().model().rows();
    rows.into_iter().map(|row| row.name).collect()
}

pub fn notice(harness: &Harness<'_, App>) -> String {
    let notice = harness.state().model().notice.clone();
    notice.map(|n| n.text).unwrap_or_default()
}

/// The volume of the first body of the build on screen.
pub fn volume(harness: &Harness<'_, App>) -> f64 {
    let display = harness.state().model().display.as_ref().expect("built");
    display.report["parts"][0]["bodies"][0]["volume"]
        .as_f64()
        .expect("a volume")
}

pub fn history(harness: &Harness<'_, App>) -> (usize, String) {
    let session = harness.state().model().session.as_ref().expect("open");
    (
        session.bus().undo_stack().len(),
        session.bus().digest().to_owned(),
    )
}
