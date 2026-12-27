//! The live preview (round 5, R5-3): every pick and every typed value is built in a worker,
//! off the frame; a newer change supersedes an older build; a preview that fails keeps the
//! last good one, dimmed, and says why; the status bar says how long the build took.

mod common;

use std::path::PathBuf;
use std::time::Duration;

use collet_app_core::KernelChoice;
use collet_ui::property::PreviewTiming;
use collet_ui::view3d::Named;
use collet_ui::{App, Options};
use collet_viewport::Kind;
use eframe::egui;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};

use crate::common::{harness_async, history, project, volume};

fn press(harness: &mut Harness<'_, App>, label: &str) {
    harness.get_by_label(label).click();
    settle(harness);
}

/// Runs frames until the preview of the panel is on screen (or there is no panel).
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
    let e = harness.state().model().editing.clone();
    panic!("the preview never settled: {e:?}");
}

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
    settle(harness);
}

/// Types into a field, without waiting for the preview.
/// Types `text` into a field. While the keys go in, the debounce is long, so that the empty
/// field between clearing and typing is never built: an empty value clears the last good
/// preview (property.rs), and whether a frame passes in that gap depends on machine load.
fn type_into(harness: &mut Harness<'_, App>, label: &str, text: &str) {
    let timing = harness.state().model().preview_timing;
    harness.state_mut().model_mut().preview_timing.debounce = Duration::from_secs(5);
    let field = egui::accesskit::Role::TextInput;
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
    harness.state_mut().model_mut().preview_timing = timing;
    // The build may start here, and `settle` waits for it.
    harness.try_run().ok();
}

fn shown_volume(harness: &Harness<'_, App>) -> f64 {
    let mut six = 0.0;
    for body in harness.state().model().view_bodies() {
        let p = |i: u32| glam::DVec3::from_array(body.mesh.positions[i as usize]);
        for t in &body.mesh.triangles {
            six += p(t[0]).dot(p(t[1]).cross(p(t[2])));
        }
    }
    six / 6.0
}

fn status_text(harness: &Harness<'_, App>) -> bool {
    harness
        .query_all_by_label_contains("Preview built in")
        .next()
        .is_some()
}

#[test]
fn a_typed_value_is_built_after_a_pause_in_the_worker() {
    let folder = project("live-typed");
    let mut harness = harness_async(Some(folder.clone()), false);
    harness.run();
    let before = history(&harness);
    select(&mut harness, "Block");
    press(&mut harness, "Edit feature");
    assert_eq!(volume(&harness), 8000.0);
    assert!(!status_text(&harness), "nothing was built yet");

    // Typed: the frame that takes the text does not wait for a build; it is still on its way.
    type_into(&mut harness, "Depth", "25 mm");
    assert_eq!(volume(&harness), 8000.0, "not built within the pause");
    assert!(
        harness
            .state()
            .model()
            .editing
            .as_ref()
            .expect("open")
            .building()
    );
    // Later it is there, with no OK.
    settle(&mut harness);
    assert_eq!(volume(&harness), 20000.0);
    assert!((shown_volume(&harness) - 20000.0).abs() < 1e-6);
    assert!(harness.state().model().previewed().is_some());
    assert!(
        status_text(&harness),
        "the status bar says how long it took"
    );
    assert!(harness.state().model().preview_ms.is_some());
    press(&mut harness, "Cancel");
    assert_eq!(history(&harness), before);
    assert!(!status_text(&harness), "the note goes with the panel");
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_newer_value_supersedes_an_older_one() {
    let folder = project("live-supersede");
    let mut harness = harness_async(Some(folder.clone()), false);
    harness.run();
    select(&mut harness, "Block");
    press(&mut harness, "Edit feature");
    type_into(&mut harness, "Depth", "15 mm");
    // Still resting when the next value comes: the first is never built.
    type_into(&mut harness, "Depth", "30 mm");
    settle(&mut harness);
    assert_eq!(volume(&harness), 24000.0);
    press(&mut harness, "OK");
    assert_eq!(volume(&harness), 24000.0);
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn ok_while_a_value_rests_commits_that_value() {
    let folder = project("live-ok-early");
    let mut harness = harness_async(Some(folder.clone()), false);
    harness.run();
    select(&mut harness, "Block");
    press(&mut harness, "Edit feature");
    type_into(&mut harness, "Depth", "20 mm");
    // OK at once, before the pause is over.
    harness.get_by_label("OK").click();
    harness.run();
    harness.run();
    assert!(harness.state().model().editing.is_none());
    assert_eq!(volume(&harness), 16000.0);
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_value_that_does_not_build_keeps_the_last_preview_dimmed() {
    let folder = project("live-keeps");
    let mut harness = harness_async(Some(folder.clone()), false);
    harness.run();
    select(&mut harness, "Block");
    press(&mut harness, "Edit feature");
    type_into(&mut harness, "Depth", "25 mm");
    settle(&mut harness);
    assert!((shown_volume(&harness) - 20000.0).abs() < 1e-6);
    assert!(!harness.state().model().preview_dimmed());

    // An expression that is not one: the feature fails to build, and the last preview that
    // built stays.
    type_into(&mut harness, "Depth", "2 * * mm");
    settle(&mut harness);
    assert!(
        harness
            .state()
            .model()
            .editing
            .as_ref()
            .expect("open")
            .failed
    );
    harness.get_by_label_contains("The preview failed");
    assert!(
        (shown_volume(&harness) - 20000.0).abs() < 1e-6,
        "the last good preview"
    );
    assert!(harness.state().model().preview_dimmed());
    assert!(harness.state().model().previewed().is_some());

    // A good value again: not dimmed.
    type_into(&mut harness, "Depth", "5 mm");
    settle(&mut harness);
    assert!((shown_volume(&harness) - 4000.0).abs() < 1e-6);
    assert!(!harness.state().model().preview_dimmed());

    // Turning Preview off drops it.
    press(&mut harness, "Preview");
    assert_eq!(shown_volume(&harness), 0.0);
    assert_eq!(harness.state().model().previewed(), None);
    assert!(!status_text(&harness));
    press(&mut harness, "Cancel");
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

fn occt_harness(folder: PathBuf) -> Option<Harness<'static, App>> {
    if !KernelChoice::Occt.available() {
        eprintln!("skipped: this build has no OpenCASCADE");
        return None;
    }
    let options = Options {
        project: Some(folder),
        kernel: Some(KernelChoice::Occt),
        settings: None,
    };
    let mut harness = Harness::builder()
        .with_size(egui::vec2(1100.0, 700.0))
        .build_eframe(|cc| App::new(cc, &options));
    harness.state_mut().model_mut().preview_timing = PreviewTiming {
        debounce: Duration::from_millis(50),
        wait: false,
    };
    Some(harness)
}

/// The vertical edge of the block between the sides of lines `a` and `b` (1 to 4), as the
/// view names it.
fn corner(harness: &Harness<'_, App>, a: u32, b: u32) -> Named {
    let rows = harness.state().model().rows();
    let block = rows.iter().find(|row| row.name == "Block").expect("block");
    let side = |n: u32| format!("{}/side/e_b{n}", block.id);
    let (a, b) = (side(a), side(b));
    let bodies = harness.state().model().view_bodies();
    for (index, body) in bodies.iter().enumerate() {
        for edge in &body.edges {
            let text = edge.reference.to_string();
            if text.contains(&a) && text.contains(&b) && !text.contains("round") {
                return Named {
                    body: index,
                    part: body.part.clone(),
                    kind: Kind::Edge,
                    name: edge.name.clone(),
                    reference: edge.reference.clone(),
                };
            }
        }
    }
    panic!("no such edge");
}

#[test]
fn a_second_pick_changes_the_fillet_preview_without_ok() {
    let folder = project("live-fillet");
    let Some(mut harness) = occt_harness(folder.clone()) else {
        return;
    };
    harness.run();
    let before = history(&harness);
    let block = volume(&harness);
    press(&mut harness, "Fillet");
    type_into(&mut harness, "Radius", "3 mm");
    settle(&mut harness);

    let first = corner(&harness, 2, 3);
    harness.state_mut().model_mut().selection.items = vec![first.clone()];
    settle(&mut harness);
    let one = volume(&harness);
    assert!(one < block, "one edge rounded: {one} against {block}");

    let second = corner(&harness, 3, 4);
    harness.state_mut().model_mut().selection.items = vec![first.clone(), second];
    settle(&mut harness);
    let two = volume(&harness);
    assert!(two < one, "a second edge rounded: {two} against {one}");
    assert!(status_text(&harness));

    // Removing a pick rebuilds as well.
    harness.state_mut().model_mut().selection.items = vec![first];
    settle(&mut harness);
    assert!((volume(&harness) - one).abs() < 1e-6);

    // The picks are done (the view shows the preview, not what is picked from). Too large a
    // radius: the message, and the last preview that built stays, dimmed.
    harness
        .state_mut()
        .model_mut()
        .editing
        .as_mut()
        .expect("open")
        .picking = None;
    type_into(&mut harness, "Radius", "500 mm");
    settle(&mut harness);
    let editing = harness.state().model().editing.clone().expect("open");
    assert!(editing.failed, "{editing:?}");
    harness.get_by_label_contains("The preview failed");
    assert!(harness.state().model().preview_dimmed());
    let shown = shown_volume(&harness);
    assert!(shown > 0.0 && shown < block, "the last preview: {shown}");

    // Preview off drops it, and Cancel leaves no trace.
    press(&mut harness, "Preview");
    assert_eq!(harness.state().model().previewed(), None);
    press(&mut harness, "Cancel");
    assert_eq!(history(&harness), before);
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

/// R8-4: picks and the preview together. The box stays active, the view keeps showing the
/// model in front of the feature, and the preview is drawn over it, rebuilt after each pick.
#[test]
fn the_preview_follows_every_pick_with_the_box_still_active() {
    let folder = project("live-picks");
    let Some(mut harness) = occt_harness(folder.clone()) else {
        return;
    };
    harness.run();
    let block = volume(&harness);
    press(&mut harness, "Fillet");
    type_into(&mut harness, "Radius", "3 mm");
    settle(&mut harness);
    let picking = |h: &Harness<'_, App>| h.state().model().editing.as_ref().expect("open").picking;
    assert!(
        picking(&harness).is_some(),
        "the box is active from the start"
    );
    assert!(
        harness
            .query_all_by_label_contains("Done picking")
            .next()
            .is_none(),
        "there is no Done picking"
    );
    assert!(
        harness.state().model().overlay_bodies().is_empty(),
        "nothing picked yet"
    );

    let faces_of = |h: &Harness<'_, App>| -> usize {
        h.state()
            .model()
            .overlay_bodies()
            .iter()
            .map(|b| b.faces.len())
            .sum()
    };
    let first = corner(&harness, 2, 3);
    harness.state_mut().model_mut().selection.items = vec![first.clone()];
    settle(&mut harness);
    // Still picking, and the view still shows the model in front of the feature.
    assert!(picking(&harness).is_some());
    assert!(
        (shown_volume(&harness) - block).abs() < block * 1e-3,
        "the model is shown: {} against {block}",
        shown_volume(&harness)
    );
    let one = faces_of(&harness);
    assert!(one > 0, "the preview is drawn over it");

    let second = corner(&harness, 3, 4);
    harness.state_mut().model_mut().selection.items = vec![first.clone(), second];
    settle(&mut harness);
    assert!(picking(&harness).is_some());
    assert!(
        faces_of(&harness) > one,
        "a second edge adds a face to the preview"
    );
    let listed = harness
        .state()
        .model()
        .editing
        .as_ref()
        .expect("open")
        .picks();
    assert_eq!(listed, 2);

    // A radius that does not build: the picks stay listed and the message shows; the
    // overlay of the failed build is not drawn.
    type_into(&mut harness, "Radius", "500 mm");
    settle(&mut harness);
    harness.get_by_label_contains("The preview failed");
    assert_eq!(
        harness
            .state()
            .model()
            .editing
            .as_ref()
            .expect("open")
            .picks(),
        2
    );
    assert!(harness.state().model().overlay_bodies().is_empty());
    press(&mut harness, "Cancel");
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

/// Pictures for the review: the preview built, and the last good preview dimmed beside the
/// message. Only drawn when `COLLET_PICTURES` names a folder.
#[test]
fn pictures_of_the_preview() {
    let Some(pictures) = std::env::var_os("COLLET_PICTURES") else {
        return;
    };
    if !common::can_draw() {
        return;
    }
    for theme in ["light", "dark"] {
        let folder = project(&format!("live-picture-{theme}"));
        let file = folder.join("ui").join("settings.json");
        std::fs::create_dir_all(file.parent().expect("a folder")).expect("test");
        std::fs::write(&file, format!("{{\"theme\": \"{theme}\"}}")).expect("test");
        let options = Options {
            project: Some(folder.clone()),
            kernel: Some(KernelChoice::Mock),
            settings: Some(file),
        };
        let mut harness = Harness::builder()
            .with_size(egui::vec2(1100.0, 700.0))
            .wgpu()
            .build_eframe(|cc| App::new(cc, &options));
        harness.state_mut().model_mut().preview_timing = PreviewTiming {
            debounce: Duration::from_millis(50),
            wait: false,
        };
        harness.run();
        select(&mut harness, "Block");
        press(&mut harness, "Edit feature");
        type_into(&mut harness, "Depth", "25 mm");
        settle(&mut harness);
        let save = |harness: &mut Harness<'_, App>, name: &str| {
            harness.hover_at(egui::pos2(2.0, 2.0));
            harness.run();
            let picture = harness.render().expect("renders");
            let path = std::path::Path::new(&pictures).join(format!("{name}-{theme}.png"));
            picture.save(path).expect("saves");
        };
        save(&mut harness, "preview-built");
        type_into(&mut harness, "Depth", "2 * * mm");
        settle(&mut harness);
        save(&mut harness, "preview-failed-dimmed");
        press(&mut harness, "Cancel");
        // Temporary folder; Windows may still hold a file of the closed window open.
        let _ = std::fs::remove_dir_all(&folder);
    }
}

#[test]
fn the_preview_carries_the_material_a_change_adds_and_removes() {
    let folder = project("live-delta");
    let mut harness = harness_async(Some(folder.clone()), false);
    harness.run();
    select(&mut harness, "Block");
    press(&mut harness, "Edit feature");

    // The block is 40 × 20 wide: what the feature adds is its own volume, as the depth
    // stands, in front of the sketch it grows from.
    type_into(&mut harness, "Depth", "25 mm");
    settle(&mut harness);
    let delta = harness
        .state()
        .model()
        .preview_delta()
        .expect("a delta")
        .clone();
    assert!((delta.added_volume() - 20000.0).abs() < 1e-3, "{delta:?}");
    assert!(delta.removed.is_empty(), "{delta:?}");

    type_into(&mut harness, "Depth", "15 mm");
    settle(&mut harness);
    let delta = harness
        .state()
        .model()
        .preview_delta()
        .expect("a delta")
        .clone();
    assert!((delta.added_volume() - 12000.0).abs() < 1e-3, "{delta:?}");
    assert!(delta.removed.is_empty(), "{delta:?}");

    press(&mut harness, "Cancel");
    assert!(harness.state().model().preview_delta().is_none());
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn opening_edit_shows_the_material_before_any_input_changes() {
    let folder = project("live-delta-open");
    let mut harness = harness_async(Some(folder.clone()), false);
    harness.run();
    select(&mut harness, "Block");
    press(&mut harness, "Edit feature");
    // Nothing typed: what the document holds is built once, and its material is on screen.
    let delta = harness
        .state()
        .model()
        .preview_delta()
        .expect("a delta at once")
        .clone();
    assert!((delta.added_volume() - 8000.0).abs() < 1e-3, "{delta:?}");
    assert!(!status_text(&harness), "that build is not a preview built");
    // And nothing was run on the working copy: Cancel and OK leave the document alone.
    let before = history(&harness);
    press(&mut harness, "OK");
    assert_eq!(history(&harness), before);
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn partial_detail_builds_without_the_material() {
    let folder = project("live-delta-partial");
    let mut harness = harness_async(Some(folder.clone()), false);
    harness.run();
    harness
        .state_mut()
        .model_mut()
        .set_preview_detail(collet_ui::settings::Preview::Partial);
    select(&mut harness, "Block");
    press(&mut harness, "Edit feature");
    type_into(&mut harness, "Depth", "25 mm");
    settle(&mut harness);
    assert_eq!(volume(&harness), 20000.0, "still built");
    assert!(harness.state().model().preview_delta().is_none());
    press(&mut harness, "Cancel");
    let _ = std::fs::remove_dir_all(&folder);
}

/// Pictures of a cut (removed material in red) and of a boss (added material in yellow), on
/// OpenCASCADE. Only drawn when `COLLET_PICTURES` names a folder.
#[test]
fn pictures_of_added_and_removed_material() {
    let Some(pictures) = std::env::var_os("COLLET_PICTURES") else {
        return;
    };
    if !common::can_draw() || !KernelChoice::Occt.available() {
        return;
    }
    for theme in ["light", "dark"] {
        let folder = project(&format!("live-delta-picture-{theme}"));
        let mut session = collet_app_core::Session::open(&folder).expect("opens");
        let part = session.rebuild()["parts"][0]["id"].clone();
        let mut run = |command: &str, params: serde_json::Value| {
            session
                .run(collet_app_core::Actor::Cli, command, params)
                .unwrap_or_else(|e| panic!("{command}: {e}"))
        };
        let rectangle = |x: f64, y: f64, w: f64, d: f64, tag: &str| {
            let corners = [[x, y], [x + w, y], [x + w, y + d], [x, y + d]];
            let lines: Vec<_> = (0..4)
                .map(|i| {
                    serde_json::json!({"id": format!("e_{tag}{i}"),
                        "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
                })
                .collect();
            serde_json::json!({"plane": {"datum": "XY"}, "entities": lines})
        };
        let pocket = run(
            "feature.create",
            serde_json::json!({"part": part, "type": "builtin/sketch", "name": "Slot outline",
                "definition": rectangle(12.0, 6.0, 12.0, 8.0, "p")}),
        )["id"]
            .clone();
        run(
            "feature.create",
            serde_json::json!({"part": part, "type": "builtin/extrude", "name": "Slot cut",
                "definition": {"profile": {"sketch": pocket}, "depth": "22 mm", "end": "mid_plane",
                               "operation": "cut"}}),
        );
        session.save().expect("saves");
        session.close().expect("closes");

        let file = folder.join("ui").join("settings.json");
        std::fs::create_dir_all(file.parent().expect("a folder")).expect("test");
        std::fs::write(&file, format!("{{\"theme\": \"{theme}\"}}")).expect("test");
        let options = Options {
            project: Some(folder.clone()),
            kernel: Some(KernelChoice::Occt),
            settings: Some(file),
        };
        let mut harness = Harness::builder()
            .with_size(egui::vec2(1100.0, 700.0))
            .wgpu()
            .build_eframe(|cc| App::new(cc, &options));
        harness.state_mut().model_mut().preview_timing = PreviewTiming {
            debounce: Duration::from_millis(50),
            wait: false,
        };
        harness.run();
        select(&mut harness, "Slot cut");
        press(&mut harness, "Edit feature");
        // The panel shows the document's own build until an input changes.
        type_into(&mut harness, "Depth", "24 mm");
        settle(&mut harness);
        let delta = harness.state().model().preview_delta().expect("a delta");
        assert!((delta.removed_volume() - 960.0).abs() < 1e-3, "{delta:?}");
        assert!(delta.added.is_empty(), "{delta:?}");
        harness.hover_at(egui::pos2(2.0, 2.0));
        harness.run();
        let picture = harness.render().expect("renders");
        let path = std::path::Path::new(&pictures).join(format!("preview-cut-{theme}.png"));
        picture.save(path).expect("saves");
        press(&mut harness, "Cancel");
        let _ = std::fs::remove_dir_all(&folder);
    }
}

/// WP2 of the tool-preview plan: a pick is built at once. Even with a long rest for typed
/// values, picking an edge builds its preview without waiting for the pause.
#[test]
fn a_pick_is_built_at_once_not_after_the_typing_pause() {
    let folder = project("live-pick-at-once");
    let Some(mut harness) = occt_harness(folder.clone()) else {
        return;
    };
    harness.run();
    press(&mut harness, "Fillet");
    type_into(&mut harness, "Radius", "3 mm");
    settle(&mut harness);
    harness.state_mut().model_mut().preview_timing = PreviewTiming {
        debounce: Duration::from_secs(600),
        wait: false,
    };
    let first = corner(&harness, 2, 3);
    harness.state_mut().model_mut().selection.items = vec![first];
    // `settle` panics if the build waits for the pause.
    settle(&mut harness);
    assert!(!harness.state().model().overlay_bodies().is_empty());
    // Only the fillet's own face is drawn over the part, which keeps its colour.
    harness.run();
    assert_eq!(harness.state().view().overlay_made_drawn(), 1);
    press(&mut harness, "Cancel");
    let _ = std::fs::remove_dir_all(&folder);
}

/// WP3: the view says when the preview is being built and, when it fails, why, with the
/// failure anchored at the pick when there is one.
#[test]
fn the_view_says_when_the_preview_builds_and_when_it_fails() {
    use collet_ui::view3d::PreviewStatus;
    let folder = project("live-status");
    let mut harness = harness_async(Some(folder.clone()), false);
    harness.run();
    select(&mut harness, "Block");
    press(&mut harness, "Edit feature");
    assert_eq!(harness.state().model().preview_status(), None);

    type_into(&mut harness, "Depth", "25 mm");
    assert_eq!(
        harness.state().model().preview_status(),
        Some(PreviewStatus::Building)
    );
    settle(&mut harness);
    assert_eq!(harness.state().model().preview_status(), None);

    type_into(&mut harness, "Depth", "2 * * mm");
    settle(&mut harness);
    let status = harness.state().model().preview_status();
    assert!(
        matches!(&status, Some(PreviewStatus::Failed { message, .. }) if !message.is_empty()),
        "{status:?}"
    );
    // (The chip itself is drawn with the graphics device, which the tests do not have.)

    // Turning Preview off takes the chip away.
    press(&mut harness, "Preview");
    assert_eq!(harness.state().model().preview_status(), None);
    press(&mut harness, "Cancel");
    let _ = std::fs::remove_dir_all(&folder);
}
