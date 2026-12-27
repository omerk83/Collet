//! The Preview switch of the property panel (round 2, R2-3): on every panel, remembered,
//! off means nothing is built until OK, on means the feature is drawn tinted, and Cancel
//! leaves no trace either way.

mod common;

use collet_ui::App;
use collet_ui::settings::Preview;
use eframe::egui;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};

use crate::common::{can_draw, harness, history, project, view_rect, volume};

fn press(harness: &mut Harness<'_, App>, label: &str) {
    harness.get_by_label(label).click();
    harness.run();
    harness.run();
}

/// Selects the feature whose row starts with `feature` (a row can carry a status after
/// the name), unless it is selected already: a click on a selected row would clear it.
fn select(harness: &mut Harness<'_, App>, feature: &str) {
    let rows = harness.state().model().rows();
    let row = rows.iter().find(|row| row.name == feature).expect("a row");
    if harness.state().model().selected.as_ref() == Some(&row.id) {
        return;
    }
    harness
        .query_all_by_label_contains(feature)
        .find(|node| node.accesskit_node().role() == egui::accesskit::Role::Button)
        .expect("the row")
        .click();
    harness.run();
    harness.run();
}

fn retype(harness: &mut Harness<'_, App>, label: &str, text: &str) {
    let field = egui::accesskit::Role::TextInput;
    // Focused, not clicked: a long entry in the panel can push a field past the pane's edge.
    harness.get_by_role_and_label(field, label).focus();
    harness.run();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    harness.run();
    harness.key_press(egui::Key::Backspace);
    harness.run();
    if !text.is_empty() {
        harness.get_by_role_and_label(field, label).type_text(text);
    }
    harness.run();
    harness.run();
}

fn switch(harness: &Harness<'_, App>) -> Preview {
    harness.state().model().preview
}

/// The volume of the bodies the 3D view is given, from their meshes (the divergence
/// theorem over the triangles); zero for no bodies.
fn shown_volume(harness: &Harness<'_, App>) -> f64 {
    let bodies = harness.state().model().view_bodies();
    let mut six = 0.0;
    for body in bodies {
        let p = |i: u32| glam::DVec3::from_array(body.mesh.positions[i as usize]);
        for t in &body.mesh.triangles {
            six += p(t[0]).dot(p(t[1]).cross(p(t[2])));
        }
    }
    six / 6.0
}

#[test]
fn every_panel_has_the_switch_on_by_default() {
    let folder = project("preview-switch");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    let before = history(&harness);
    assert_eq!(switch(&harness), Preview::On);
    // A new extrude, a new fillet, a new chamfer, and the edit of an existing extrude.
    for (open, title) in [
        ("Extruded Boss/Base", "New Extrude"),
        ("Fillet", "New Fillet"),
        ("Chamfer", "New Chamfer"),
    ] {
        press(&mut harness, open);
        harness.get_by_label(title);
        harness.get_by_label("Preview");
        press(&mut harness, "Cancel");
        assert_eq!(history(&harness), before, "{title}");
    }
    select(&mut harness, "Block");
    press(&mut harness, "Edit feature");
    harness.get_by_label("Edit Block");
    harness.get_by_label("Preview");
    press(&mut harness, "Cancel");
    assert_eq!(history(&harness), before);
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn off_builds_nothing_until_ok_and_cancel_leaves_no_trace() {
    let folder = project("preview-off");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    let before = history(&harness);
    assert_eq!(volume(&harness), 8000.0);

    // On: typing a depth shows it, Cancel leaves nothing (U1).
    select(&mut harness, "Block");
    press(&mut harness, "Edit feature");
    retype(&mut harness, "Depth", "25 mm");
    assert_eq!(volume(&harness), 20000.0);
    assert!((shown_volume(&harness) - 20000.0).abs() < 1e-6);
    press(&mut harness, "Cancel");
    assert_eq!(history(&harness), before);
    assert_eq!(volume(&harness), 8000.0);

    // Off: typing changes nothing that is shown; the view shows the model in front of the
    // block, which is no body at all.
    press(&mut harness, "Edit feature");
    retype(&mut harness, "Depth", "15 mm");
    assert_eq!(volume(&harness), 12000.0);
    press(&mut harness, "Preview");
    assert_eq!(switch(&harness), Preview::Off);
    assert_eq!(volume(&harness), 8000.0, "the preview was dropped");
    assert_eq!(shown_volume(&harness), 0.0);
    retype(&mut harness, "Depth", "25 mm");
    assert_eq!(volume(&harness), 8000.0);
    assert_eq!(shown_volume(&harness), 0.0);
    assert_eq!(history(&harness), before);
    // Cancel with the switch off leaves no trace either.
    press(&mut harness, "Cancel");
    assert_eq!(history(&harness), before);
    assert_eq!(volume(&harness), 8000.0);

    // Off, OK runs the edit and makes one step.
    select(&mut harness, "Block");
    press(&mut harness, "Edit feature");
    retype(&mut harness, "Depth", "25 mm");
    assert_eq!(volume(&harness), 8000.0);
    press(&mut harness, "OK");
    assert!(harness.state().model().editing.is_none());
    assert_eq!(volume(&harness), 20000.0);
    assert_eq!(history(&harness).0, before.0 + 1);
    // Off, a missing input is said while typing, and OK is refused.
    select(&mut harness, "Block");
    press(&mut harness, "Edit feature");
    retype(&mut harness, "Depth", "");
    harness.get_by_label("Depth is needed.");
    harness.get_by_label("OK").click();
    harness.run();
    assert!(harness.state().model().editing.is_some());
    // Off, OK builds first: a depth that does not build keeps the panel open and says why,
    // and nothing reaches the history.
    retype(&mut harness, "Depth", "2 * * mm");
    press(&mut harness, "OK");
    assert!(harness.state().model().editing.is_some());
    harness.get_by_label_contains("It cannot be built");
    assert_eq!(history(&harness).0, before.0 + 1);
    press(&mut harness, "Cancel");
    assert_eq!(volume(&harness), 20000.0);

    // Off, a new extrude makes no fourth feature until OK.
    press(&mut harness, "Extruded Boss/Base");
    let features = |h: &Harness<'_, App>| common::names(h).len();
    assert_eq!(features(&harness), 3);
    press(&mut harness, "Cancel");
    assert_eq!(features(&harness), 3);
    assert_eq!(history(&harness).0, before.0 + 1);

    // On again: the preview comes back at once.
    select(&mut harness, "Block");
    press(&mut harness, "Edit feature");
    retype(&mut harness, "Depth", "5 mm");
    assert_eq!(volume(&harness), 20000.0);
    press(&mut harness, "Preview");
    assert_eq!(switch(&harness), Preview::On);
    assert_eq!(volume(&harness), 4000.0);
    press(&mut harness, "Cancel");
    assert_eq!(volume(&harness), 20000.0);
    assert_eq!(history(&harness).0, before.0 + 1);
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_preview_that_fails_says_so_and_shows_the_model_before() {
    // The test kernel cannot fillet, so editing the fillet previews a failure.
    let folder = project("preview-fails");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    let before = history(&harness);
    select(&mut harness, "Round corner");
    press(&mut harness, "Edit feature");
    retype(&mut harness, "Radius", "3 mm");
    let editing = harness.state().model().editing.clone().expect("open");
    assert!(editing.failed, "{editing:?}");
    harness.get_by_label_contains("The preview failed");
    assert_eq!(harness.state().model().previewed(), None);
    // The view shows the block in front of the fillet.
    assert!((shown_volume(&harness) - 8000.0).abs() < 1e-6);
    press(&mut harness, "Cancel");
    assert_eq!(history(&harness), before);
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn the_switch_survives_a_restart() {
    use collet_app_core::KernelChoice;
    use collet_ui::Options;
    let folder = project("preview-remembered");
    let file = folder.join("ui").join("settings.json");
    let options = Options {
        project: Some(folder.clone()),
        kernel: Some(KernelChoice::Mock),
        settings: Some(file.clone()),
    };
    let build = || {
        Harness::builder()
            .with_size(egui::vec2(1100.0, 700.0))
            .build_eframe(|cc| App::new(cc, &options))
    };
    let mut harness = build();
    harness.run();
    assert_eq!(switch(&harness), Preview::On);
    press(&mut harness, "Extruded Boss/Base");
    press(&mut harness, "Preview");
    press(&mut harness, "Cancel");
    assert_eq!(switch(&harness), Preview::Off);
    let written = std::fs::read_to_string(&file).expect("written");
    assert!(written.contains("\"preview\": false"), "{written}");
    drop(harness);

    let mut again = build();
    again.run();
    assert_eq!(switch(&again), Preview::Off);
    assert_eq!(again.state().settings().preview, Preview::Off);
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn the_previewed_body_is_drawn_tinted() {
    if !can_draw() {
        return;
    }
    let folder = project("preview-tint");
    let mut harness = harness(Some(folder.clone()), true);
    harness.run();
    // A point of the top face of a 40 × 20 × 25 block, off the middle where the depth
    // handle is drawn.
    let pixel = |harness: &mut Harness<'_, App>| {
        harness.run();
        let rect = view_rect(harness);
        let camera = *harness.state().view().camera();
        let aspect = f64::from(rect.width()) / f64::from(rect.height());
        let p = camera.project(glam::DVec3::new(8.0, 4.0, 25.0), aspect);
        let at = egui::pos2(
            rect.left() + ((p.x + 1.0) / 2.0) as f32 * rect.width(),
            rect.top() + ((1.0 - p.y) / 2.0) as f32 * rect.height(),
        );
        // Away from the pointer, so that nothing is lit by hovering.
        harness.hover_at(rect.right_bottom() - egui::vec2(4.0, 4.0));
        harness.run();
        let picture = harness.render().expect("renders");
        if let Some(pictures) = std::env::var_os("COLLET_PICTURES") {
            let n = std::fs::read_dir(&pictures).map_or(0, Iterator::count);
            let path = std::path::Path::new(&pictures).join(format!("preview-{n}.png"));
            picture.save(path).expect("saves the picture");
        }
        let scale = harness.ctx.pixels_per_point();
        picture
            .get_pixel((at.x * scale) as u32, (at.y * scale) as u32)
            .0
    };
    let yellow = |c: [u8; 4]| i32::from(c[0]) - i32::from(c[2]) > 80;

    select(&mut harness, "Block");
    press(&mut harness, "Edit feature");
    retype(&mut harness, "Depth", "25 mm");
    let previewed = pixel(&mut harness);
    assert!(yellow(previewed), "the preview is tinted: {previewed:?}");
    press(&mut harness, "OK");
    // The selected row lights its feature's faces (R8-8); unselected, the block is plain.
    harness.state_mut().model_mut().selected = None;
    let built = pixel(&mut harness);
    assert!(!yellow(built), "the built block is not: {built:?}");
    assert!(
        previewed.iter().zip(built).any(|(a, b)| a.abs_diff(b) > 40),
        "{previewed:?} against {built:?}"
    );
    // Off: the view shows the model in front of the block, and nothing there is tinted.
    select(&mut harness, "Block");
    press(&mut harness, "Edit feature");
    press(&mut harness, "Preview");
    let off = pixel(&mut harness);
    assert!(!yellow(off), "{off:?}");
    press(&mut harness, "Cancel");
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}
