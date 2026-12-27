//! On-canvas handles (WP4 of the tool-previews plan): the extrude's depth arrow follows the
//! panel's field, dragging its tip writes the field and builds the preview, its flip button
//! reverses the direction, and the callout edits the same field.

mod common;

use std::time::Duration;

use collet_ui::App;
use eframe::egui;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};

use crate::common::{harness_async, history, project, volume};

fn settle(harness: &mut Harness<'_, App>) {
    for _ in 0..600 {
        // While a build is in the worker the panel asks to be drawn again every 16 ms,
        // and these frames take no real time: not settling yet is not a failure.
        harness.try_run().ok();
        let building = harness
            .state()
            .model()
            .editing
            .as_ref()
            .is_some_and(|e| e.building());
        if !building {
            harness.run();
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("the preview never settled");
}

fn open_block(name: &str) -> Harness<'static, App> {
    let folder = project(name);
    let mut harness = harness_async(Some(folder), false);
    harness.run();
    let rows = harness.state().model().rows();
    let row = rows.iter().find(|r| r.name == "Block").expect("a row");
    let id = row.id.clone();
    harness
        .query_all_by_label_contains("Block")
        .find(|node| node.accesskit_node().role() == egui::accesskit::Role::Button)
        .expect("the row")
        .click();
    settle(&mut harness);
    assert_eq!(harness.state().model().selected.as_ref(), Some(&id));
    harness.get_by_label("Edit feature").click();
    settle(&mut harness);
    harness
}

fn tips(harness: &Harness<'_, App>) -> Vec<egui::Pos2> {
    harness
        .state()
        .model()
        .editing
        .as_ref()
        .expect("a panel")
        .handle_tips
        .clone()
}

fn depth_field(harness: &Harness<'_, App>) -> String {
    harness
        .get_by_role_and_label(egui::accesskit::Role::TextInput, "Depth")
        .value()
        .unwrap_or_default()
}

#[test]
fn dragging_the_depth_arrow_sets_the_depth_and_builds_it() {
    let mut harness = open_block("handle-drag");
    let before = history(&harness);
    assert_eq!(volume(&harness), 8000.0);
    let start = *tips(&harness).first().expect("a depth handle");
    // Press on the tip, move well along the screen, release.
    harness.hover_at(start);
    harness.run();
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    harness.event(button(start, true));
    harness.run();
    let mut pos = start;
    for _ in 0..10 {
        pos += egui::vec2(0.0, -6.0);
        harness.event(egui::Event::PointerMoved(pos));
        harness.run();
    }
    harness.event(button(pos, false));
    settle(&mut harness);
    let text = depth_field(&harness);
    assert_ne!(text, "20 mm", "the drag wrote the field: {text}");
    assert!(text.ends_with(" mm"));
    // The preview is built from it, and nothing is in the document yet.
    assert_ne!(volume(&harness), 8000.0);
    assert_eq!(history(&harness), before);
}

#[test]
fn the_flip_button_reverses_the_direction() {
    let mut harness = open_block("handle-flip");
    let tip = *tips(&harness).first().expect("a depth handle");
    let base = *harness
        .state()
        .model()
        .editing
        .as_ref()
        .expect("a panel")
        .handle_bases
        .first()
        .expect("its base");
    let side = (tip - base).normalized();
    let button = base + egui::vec2(-side.y, side.x) * 18.0;
    common::click(&mut harness, button, egui::Modifiers::NONE);
    settle(&mut harness);
    let editing = harness.state().model().editing.as_ref().expect("a panel");
    let flipped = editing.value("direction").and_then(|v| v.as_str());
    assert_eq!(flipped, Some("reverse"));
}

/// Pictures for the review: the depth arrow with its flip button and value callout. Only
/// drawn when `COLLET_PICTURES` names a folder.
#[test]
fn pictures_of_the_handles() {
    let Some(pictures) = std::env::var_os("COLLET_PICTURES") else {
        return;
    };
    if !common::can_draw() {
        return;
    }
    for theme in ["light", "dark"] {
        let folder = project(&format!("handle-picture-{theme}"));
        let file = folder.join("ui").join("settings.json");
        std::fs::create_dir_all(file.parent().expect("a folder")).expect("test");
        std::fs::write(&file, format!("{{\"theme\": \"{theme}\"}}")).expect("test");
        let options = collet_ui::Options {
            project: Some(folder.clone()),
            kernel: Some(collet_app_core::KernelChoice::Mock),
            settings: Some(file),
        };
        let mut harness = Harness::builder()
            .with_size(egui::vec2(1100.0, 700.0))
            .wgpu()
            .build_eframe(|cc| App::new(cc, &options));
        harness.state_mut().model_mut().preview_timing =
            collet_ui::property::PreviewTiming::default();
        harness.run();
        harness
            .query_all_by_label_contains("Block")
            .find(|node| node.accesskit_node().role() == egui::accesskit::Role::Button)
            .expect("the row")
            .click();
        settle(&mut harness);
        harness.get_by_label("Edit feature").click();
        settle(&mut harness);
        harness.hover_at(egui::pos2(2.0, 2.0));
        harness.run();
        let picture = harness.render().expect("renders");
        picture
            .save(std::path::Path::new(&pictures).join(format!("handle-extrude-{theme}.png")))
            .expect("saves");
        let _ = std::fs::remove_dir_all(&folder);
    }
}
