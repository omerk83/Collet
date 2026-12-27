//! The window without a screen: `egui_kittest` runs the application, finds things by their
//! accessible labels and feeds it input.
//!
//! The project is a block with a fillet, built on the test kernel, which cannot fillet: so
//! the feature list has an error to show. With a graphics adapter (hardware or software) the
//! 3D view is drawn and checked too; without one that part is skipped with a note, unless
//! `COLLET_REQUIRE_GPU` is set.

mod common;

use collet_app_core::KernelChoice;
use collet_ui::{App, Options};
use collet_viewport::{Kind, Preset, Projection};
use eframe::egui;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use serde_json::json;

use crate::common::{can_draw, click, harness, history, names, notice, project, view_rect, volume};

#[test]
fn panels_show_the_project() {
    let folder = project("panels");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();

    // The three panels, by their tabs.
    for tab in ["Features", "3D view", "Details"] {
        assert!(harness.query_all_by_label(tab).next().is_some(), "{tab}");
    }
    // The features in order, the failed one saying so.
    harness.get_by_label("Outline");
    harness.get_by_label("Round corner (error)");
    harness.get_by_label("1 feature in error");
    harness.get_by_label_contains("Kernel: mock");
    // Nothing selected: the details are the body's.
    harness.get_by_label("8000.000 mm³");
    harness.get_by_label("closed and valid");

    // Selecting the failed feature shows why it failed and what it refers to.
    harness.get_by_label("Round corner (error)").click();
    harness.run();
    assert!(harness.state().model().selected.is_some());
    // The details name the type as a person would, not as the file does.
    harness.get_by_label("Type");
    assert!(harness.query_by_label("builtin/fillet").is_none());
    assert!(
        harness
            .query_all_by_label_contains(": exact")
            .next()
            .is_some()
    );
    // Selecting it again deselects.
    harness.get_by_label("Round corner (error)").click();
    harness.run();
    assert!(harness.state().model().selected.is_none());
    harness.get_by_label("8000.000 mm³");
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn nothing_open_and_a_folder_that_is_not_a_project() {
    let mut empty = harness(None, false);
    empty.run();
    empty.get_by_label("Part");
    empty.get_by_label("No project");

    let missing = std::env::temp_dir().join("collet-ui-there-is-no-such-project");
    let mut broken = harness(Some(missing), false);
    broken.run();
    broken.get_by_label_contains("collet-ui-there-is-no-such-project");
}

#[test]
fn menus_change_the_view_and_the_navigation() {
    let folder = project("menus");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    let start = *harness.state().view().camera();

    harness.get_by_label("View").click();
    harness.run();
    harness.get_by_label("Top Ctrl+5").click();
    harness.run();
    let top = *harness.state().view().camera();
    assert!((top.forward() - glam::DVec3::NEG_Z).length() < 1e-9);
    assert!((start.forward() - top.forward()).length() > 0.1);

    harness.get_by_label("View").click();
    harness.run();
    harness.get_by_label("Perspective").click();
    harness.run();
    assert_eq!(
        harness.state().view().camera().projection,
        Projection::Perspective
    );

    assert_eq!(harness.state().settings().navigation, Preset::SolidWorks);
    harness.get_by_label("Tools").click();
    harness.run();
    harness.get_by_label("Options…").click();
    harness.run();
    harness.get_by_label("View and mouse").click();
    harness.run();
    harness.get_by_label("Blender").click();
    harness.run();
    assert_eq!(harness.state().settings().navigation, Preset::Blender);
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn the_3d_view_draws_and_navigates() {
    if !can_draw() {
        return;
    }
    let folder = project("view");
    let mut harness = harness(Some(folder.clone()), true);
    harness.run();
    let rect = view_rect(&harness);
    assert!(rect.width() > 500.0 && rect.height() > 400.0, "{rect:?}");

    let picture = harness.render().expect("renders");
    if let Some(pictures) = std::env::var_os("COLLET_PICTURES") {
        let path = std::path::Path::new(&pictures).join("shell.png");
        picture.save(path).expect("saves the picture");
    }
    let at = |p: egui::Pos2| picture.get_pixel(p.x as u32, p.y as u32).0;
    let differs = |a: [u8; 4], b: [u8; 4]| a.iter().zip(b).any(|(a, b)| a.abs_diff(b) > 12);
    let background = at(rect.left_top() + egui::vec2(8.0, 8.0));
    assert!(background[0] > 200, "a light background: {background:?}");
    assert!(!differs(
        at(rect.right_bottom() - egui::vec2(8.0, 8.0)),
        background
    ));
    // The block was fitted into the view: its middle is in the middle.
    assert!(differs(at(rect.center()), background), "the block is drawn");

    // SolidWorks preset: dragging with the middle button turns the view about its target.
    let before = *harness.state().view().camera();
    let middle = egui::PointerButton::Middle;
    let press = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: middle,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let to = rect.center() + egui::vec2(80.0, 30.0);
    harness.event(egui::Event::PointerMoved(rect.center()));
    harness.event(press(rect.center(), true));
    harness.run();
    harness.event(egui::Event::PointerMoved(to));
    harness.run();
    harness.event(press(to, false));
    harness.run();
    let turned = *harness.state().view().camera();
    assert!(
        (turned.forward() - before.forward()).length() > 0.1,
        "it turned"
    );
    assert_eq!(turned.target, before.target);
    assert_eq!(turned.half_height, before.half_height);

    // The left button is not a navigation button in any preset.
    harness.drag_at(rect.center());
    harness.run();
    harness.drop_at(rect.center() + egui::vec2(50.0, 50.0));
    harness.run();
    assert_eq!(
        harness.state().view().camera().orientation,
        turned.orientation
    );

    // SolidWorks preset: rolling the wheel towards you magnifies.
    harness.event(egui::Event::PointerMoved(rect.center()));
    harness.run();
    harness.event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: egui::vec2(0.0, -1.0),
        phase: egui::TouchPhase::Move,
        modifiers: egui::Modifiers::NONE,
        source: egui::MouseWheelSource::Unknown,
    });
    harness.run();
    let zoomed = *harness.state().view().camera();
    assert!(zoomed.half_height < turned.half_height, "magnified");

    // Still a picture after all that, and the same size.
    let after = harness.render().expect("renders");
    assert_eq!(after.dimensions(), picture.dimensions());
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn pointing_and_clicking_selects_by_name() {
    if !can_draw() {
        return;
    }
    let folder = project("select");
    let mut harness = harness(Some(folder.clone()), true);
    harness.run();
    let rect = view_rect(&harness);
    let plain = harness.render().expect("renders");

    // Over the middle of the block: its top face, by its name, and the status line says so.
    harness.hover_at(rect.center());
    harness.run();
    let hover = harness
        .state()
        .model()
        .selection
        .hover
        .clone()
        .expect("over the block");
    assert_eq!(hover.kind, Kind::Face);
    assert!(hover.name.ends_with("/cap-end"), "{}", hover.name);
    harness.get_by_label("Face: Block end face");
    assert!(harness.state().model().selection.items.is_empty());
    // The face under the pointer is tinted.
    let hovered = harness.render().expect("renders");
    let at =
        |picture: &image::RgbaImage, p: egui::Pos2| picture.get_pixel(p.x as u32, p.y as u32).0;
    let beside = rect.center() + egui::vec2(40.0, 0.0);
    assert_ne!(at(&hovered, beside), at(&plain, beside));

    // A click selects it; the details list it.
    click(&mut harness, rect.center(), egui::Modifiers::NONE);
    assert_eq!(harness.state().model().selection.items, vec![hover.clone()]);
    harness.get_by_label("1 selected");

    // The same with Ctrl on the block's front face adds; again takes it away.
    let front = rect.center() + egui::vec2(50.0, 115.0);
    click(&mut harness, front, egui::Modifiers::COMMAND);
    let items = harness.state().model().selection.items.clone();
    assert_eq!(items.len(), 2, "{items:?}");
    assert!(items[1].name.contains("/side/"), "{items:?}");
    harness.get_by_label("2 selected");
    click(&mut harness, front, egui::Modifiers::COMMAND);
    assert_eq!(harness.state().model().selection.items, vec![hover.clone()]);

    // A plain click elsewhere replaces; on the background it clears.
    click(&mut harness, front, egui::Modifiers::NONE);
    assert_eq!(harness.state().model().selection.items.len(), 1);
    assert!(
        harness.state().model().selection.items[0]
            .name
            .contains("/side/")
    );
    let corner = rect.left_top() + egui::vec2(10.0, 10.0);
    click(&mut harness, corner, egui::Modifiers::NONE);
    assert!(harness.state().model().selection.items.is_empty());
    assert!(harness.state().model().selection.hover.is_none());

    // Escape clears too.
    click(&mut harness, rect.center(), egui::Modifiers::NONE);
    assert_eq!(harness.state().model().selection.items.len(), 1);
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(harness.state().model().selection.items.is_empty());

    // With faces switched off in the Select menu, the face is passed over.
    harness.get_by_label("Select").click();
    harness.run();
    harness
        .get_by_role_and_label(egui::accesskit::Role::CheckBox, "Faces")
        .click();
    harness.run();
    assert!(!harness.state().settings().filter.faces);
    harness.key_press(egui::Key::Escape);
    harness.run();
    harness.hover_at(corner);
    harness.run();
    harness.hover_at(rect.center());
    harness.run();
    assert!(harness.state().model().selection.hover.is_none());
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn the_tree_and_the_toolbar_run_commands() {
    let folder = project("tree");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    let press = |harness: &mut Harness<'_, App>, label: &str| {
        harness.get_by_label(label).click();
        harness.run();
    };

    // Suppressing the failed fillet leaves a clean build; undo and redo go through it.
    press(&mut harness, "Round corner (error)");
    press(&mut harness, "Suppress");
    harness.get_by_label("Round corner (suppressed)");
    harness.get_by_label("Built without errors");
    assert_eq!(notice(&harness), "Suppress feature");
    harness.get_by_label("Unsuppress");
    press(&mut harness, "Undo");
    harness.get_by_label("Round corner (error)");
    assert_eq!(notice(&harness), "Undone: Suppress feature");
    press(&mut harness, "Redo");
    harness.get_by_label("Round corner (suppressed)");

    // Renaming in place: the old name is selected, so typing replaces it.
    press(&mut harness, "Rename");
    harness.run();
    harness.get_by_label("New name").type_text("Corner");
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run();
    harness.run();
    assert_eq!(names(&harness), ["Outline", "Block", "Corner"]);
    assert!(harness.state().model().renaming.is_none());
    // Escape drops what was typed.
    press(&mut harness, "Rename");
    harness.run();
    harness.get_by_label("New name").type_text("Nothing");
    harness.run();
    harness.key_press(egui::Key::Escape);
    harness.run();
    harness.run();
    assert_eq!(names(&harness), ["Outline", "Block", "Corner"]);
    assert!(harness.state().model().renaming.is_none());

    // Moving up is refused: the corner uses the block, so it cannot go in front of it.
    press(&mut harness, "Move up");
    assert_eq!(names(&harness), ["Outline", "Block", "Corner"]);
    assert!(
        notice(&harness).contains("uses `Block`, so it cannot be placed above it"),
        "the reason is shown: {}",
        notice(&harness)
    );
    let last = harness.state().model().selected_row().expect("selected");
    let down = last.items().into_iter().find(|i| i.label == "Move down");
    assert!(!down.expect("there").enabled, "the last cannot move down");

    // The rollback bar.
    press(&mut harness, "Roll back to here");
    harness.get_by_label_contains("Rollback bar");
    harness.get_by_label("Corner (rolled back)");
    press(&mut harness, "Roll to end");
    harness.get_by_label("Corner (suppressed)");
    harness.get_by_label("Rollback bar");

    // Delete, and Ctrl+Z brings it back.
    press(&mut harness, "Delete");
    assert_eq!(names(&harness), ["Outline", "Block"]);
    assert!(harness.state().model().selected.is_none());
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    harness.run();
    harness.run();
    assert_eq!(names(&harness), ["Outline", "Block", "Corner"]);

    // Save.
    let dirty = |harness: &Harness<'_, App>| {
        let session = harness.state().model().session.as_ref();
        session.expect("open").is_dirty()
    };
    assert!(dirty(&harness));
    press(&mut harness, "Save");
    assert!(!dirty(&harness));
    assert_eq!(notice(&harness), "Saved");
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn the_palette_runs_any_command_from_its_schema() {
    let folder = project("palette");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();

    // Ctrl+Shift+P, a few letters, Enter: the form of the first match.
    harness.key_press_modifiers(
        egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
        egui::Key::P,
    );
    harness.run();
    harness.run();
    assert!(harness.state().palette().is_open());
    harness
        .get_by_label("Search commands")
        .type_text("rename part");
    harness.run();
    assert!(harness.query_by_label("Delete feature").is_none());
    harness.key_press(egui::Key::Enter);
    harness.run();
    harness.run();
    // The only part is filled in; the name is asked for, and typing goes there.
    harness.get_by_label("Run").click();
    harness.run();
    harness.get_by_label("`name` is needed.");
    harness.run();
    harness
        .get_by_role_and_label(egui::accesskit::Role::TextInput, "name *")
        .type_text("Housing");
    harness.run();
    harness.get_by_label("Run").click();
    harness.run();
    harness.run();
    assert!(!harness.state().palette().is_open(), "{}", notice(&harness));
    assert!(harness.query_all_by_label("Housing").next().is_some());
    assert_eq!(notice(&harness), "Rename part");

    // A query stays open and shows its result.
    harness.get_by_label("Commands").click();
    harness.run();
    harness.run();
    harness
        .get_by_label("Search commands")
        .type_text("model tree");
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run();
    harness.run();
    harness.get_by_label("Run").click();
    harness.run();
    harness.run();
    assert!(harness.state().palette().is_open());
    assert!(
        harness
            .query_all_by_label_contains("\"name\": \"Round corner\"")
            .next()
            .is_some()
    );
    harness.key_press(egui::Key::Escape);
    harness.run();
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(!harness.state().palette().is_open());
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn the_property_panel_previews_and_cancel_leaves_no_trace() {
    let folder = project("property");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    let press = |harness: &mut Harness<'_, App>, label: &str| {
        harness.get_by_label(label).click();
        harness.run();
        harness.run();
    };
    let retype = |harness: &mut Harness<'_, App>, label: &str, text: &str| {
        harness
            .get_by_role_and_label(egui::accesskit::Role::TextInput, label)
            .click();
        harness.run();
        harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
        harness.run();
        harness.key_press(egui::Key::Backspace);
        harness.run();
        if text.is_empty() {
            harness.run();
            return;
        }
        harness
            .get_by_role_and_label(egui::accesskit::Role::TextInput, label)
            .type_text(text);
        harness.run();
        harness.run();
    };
    let before = history(&harness);
    assert_eq!(volume(&harness), 8000.0);

    // Editing the block: the picture follows the depth as it is typed.
    let block = |harness: &mut Harness<'_, App>| {
        harness
            .get_by_role_and_label(egui::accesskit::Role::Button, "Block")
            .click();
        harness.run();
        harness.run();
    };
    block(&mut harness);
    press(&mut harness, "Edit feature");
    harness.get_by_label("Edit Block");
    assert_eq!(history(&harness), before, "opening changes nothing");
    retype(&mut harness, "Depth", "25 mm");
    assert_eq!(volume(&harness), 20000.0);
    assert_eq!(history(&harness), before, "a preview is not a step");
    // Something that is not a length: no result, and OK is refused.
    retype(&mut harness, "Depth", "");
    harness.get_by_label("Depth is needed.");
    harness.get_by_label("OK").click();
    harness.run();
    assert!(harness.state().model().editing.is_some());
    // Cancel: nothing happened (U1).
    press(&mut harness, "Cancel");
    assert!(harness.state().model().editing.is_none());
    assert_eq!(volume(&harness), 8000.0);
    assert_eq!(history(&harness), before);

    // The same with OK is one undo step, named after the panel.
    press(&mut harness, "Edit feature");
    retype(&mut harness, "Depth", "25 mm");
    press(&mut harness, "OK");
    assert_eq!(volume(&harness), 20000.0);
    assert_eq!(history(&harness).0, before.0 + 1);
    assert_eq!(notice(&harness), "Edit Block");
    press(&mut harness, "Undo");
    assert_eq!(history(&harness), before);

    // OK without a change makes no step.
    if harness.state().model().selected.is_none() {
        block(&mut harness);
    }
    press(&mut harness, "Edit feature");
    press(&mut harness, "OK");
    assert_eq!(history(&harness), before);

    // A new extrude: the only sketch is taken, the preview shows a fourth feature, and
    // Cancel takes it away again.
    press(&mut harness, "Extruded Boss/Base");
    harness.get_by_label("New Extrude");
    assert_eq!(names(&harness).len(), 4);
    assert_eq!(history(&harness), before);
    harness.key_press(egui::Key::Escape);
    harness.run();
    harness.run();
    assert!(harness.state().model().editing.is_none());
    assert_eq!(names(&harness).len(), 3);
    assert_eq!(history(&harness), before);
    press(&mut harness, "Extruded Boss/Base");
    retype(&mut harness, "Depth", "5 mm");
    // A body of its own: the test kernel cannot join, and OK does not add a feature that
    // fails.
    press(&mut harness, "New");
    press(&mut harness, "OK");
    assert_eq!(names(&harness).len(), 4);
    assert_eq!(history(&harness).0, before.0 + 1);
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_fillet_takes_its_edges_from_clicks_in_the_view() {
    if !can_draw() {
        return;
    }
    let folder = project("pick-edges");
    let mut harness = harness(Some(folder.clone()), true);
    harness.run();
    let before = history(&harness);
    let edges = |harness: &Harness<'_, App>| {
        let model = harness.state().model();
        let display = model.display.as_ref().expect("built");
        let features = display.report["parts"][0]["features"]
            .as_array()
            .expect("list");
        features.len()
    };

    // A new fillet starts by picking; nothing is made until an edge is picked.
    harness.get_by_label("Fillet").click();
    harness.run();
    harness.run();
    harness.get_by_label("New Fillet");
    assert!(
        harness.query_all_by_label("Pick edges or faces").count() >= 1,
        "the fillet panel picks edges"
    );
    harness.get_by_label_contains("pick at least one of the edges");
    assert_eq!(edges(&harness), 3);
    // A plain click on an edge adds it. Faces can be picked too (a face stands for all its
    // edges, R5-2), so the search wants an edge under the pointer. Where one is depends on
    // the layout of the window, so it is looked for.
    let rect = view_rect(&harness);
    let mut edge = None;
    'search: for dy in (-200..=200).step_by(20) {
        for dx in (-300..=300).step_by(5) {
            let at = rect.center() + egui::vec2(dx as f32, dy as f32);
            harness.hover_at(at);
            harness.run();
            let hover = harness.state().model().selection.hover.clone();
            if hover.is_some_and(|named| named.kind == Kind::Edge) {
                edge = Some(at);
                break 'search;
            }
        }
    }
    let edge = edge.expect("an edge is somewhere in the view");
    click(&mut harness, edge, egui::Modifiers::NONE);
    harness.run();
    let items = harness.state().model().selection.items.clone();
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0].kind, Kind::Edge);
    assert!(items[0].reference["edge"]["between"].is_array());
    // A face joins the list, and a second click takes it out again.
    click(&mut harness, rect.center(), egui::Modifiers::NONE);
    harness.run();
    let items = harness.state().model().selection.items.clone();
    assert_eq!(items.len(), 2, "{items:?}");
    assert_eq!(items[1].kind, Kind::Face);
    click(&mut harness, rect.center(), egui::Modifiers::NONE);
    harness.run();
    assert_eq!(harness.state().model().selection.items.len(), 1);
    // The preview holds the new feature; the test kernel cannot fillet, and the panel says so.
    assert_eq!(edges(&harness), 4);
    let editing = harness.state().model().editing.clone().expect("open");
    assert!(editing.problem.is_none());
    assert!(editing.build.is_some());
    assert_eq!(history(&harness), before);
    // Clicking the edge again takes it out, and with it the feature.
    click(&mut harness, edge, egui::Modifiers::NONE);
    harness.run();
    assert_eq!(edges(&harness), 3);
    harness.get_by_label("Cancel").click();
    harness.run();
    harness.run();
    assert_eq!(history(&harness), before);
    assert!(!harness.state().model().selection.additive);
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn settings_are_remembered_and_the_layout_can_be_onshapes() {
    use collet_ui::settings::{Layout, Theme};
    let folder = project("settings");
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
    // The defaults: SolidWorks' layout with its names and tabs, the system's theme, and
    // nothing written until something is chosen.
    let settings = harness.state().settings();
    assert_eq!(settings.layout, Layout::SolidWorks);
    assert_eq!(settings.theme, Theme::System);
    assert_eq!(settings.navigation, Preset::SolidWorks);
    assert!(!settings.reverse_wheel);
    harness.get_by_label("Extruded Boss/Base");
    harness.get_by_label("Extruded Cut");
    harness.get_by_role_and_label(egui::accesskit::Role::Tab, "Sketch");
    // Only the project the window opened is written down (the recent projects).
    let written: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&file).expect("written")).expect("json");
    let keys: Vec<&String> = written.as_object().expect("an object").keys().collect();
    assert_eq!(keys, ["recent"]);

    for label in ["Tools", "Options…", "Onshape (one row)", "Dark"] {
        harness.get_by_label(label).click();
        harness.run();
    }
    // OK keeps the choices; Escape and Cancel would put them back.
    harness.get_by_label("OK").click();
    harness.run();
    // Onshape's row: one Extrude, no tabs.
    harness.get_by_label("Extrude");
    assert!(harness.query_by_label("Extruded Cut").is_none());
    assert!(
        harness
            .query_by_role_and_label(egui::accesskit::Role::Tab, "Sketch")
            .is_none()
    );
    assert_eq!(harness.ctx.theme(), egui::Theme::Dark);
    let written = std::fs::read_to_string(&file).expect("written");
    assert!(written.contains("\"layout\": \"onshape\""), "{written}");
    drop(harness);

    // The next run starts where this one ended.
    let mut again = build();
    again.run();
    assert_eq!(again.state().settings().layout, Layout::Onshape);
    assert_eq!(again.state().settings().theme, Theme::Dark);
    assert_eq!(again.ctx.theme(), egui::Theme::Dark);
    drop(again);

    // A file that is not JSON means the defaults, not a failure.
    std::fs::write(&file, "not json").expect("writes");
    let mut broken = build();
    broken.run();
    assert_eq!(broken.state().settings().layout, Layout::SolidWorks);
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn the_parameters_table_sets_and_deletes_through_commands() {
    let folder = project("parameters");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    let before = history(&harness);
    let field = |harness: &mut Harness<'_, App>, label: &str, text: &str, enter: bool| {
        let role = egui::accesskit::Role::TextInput;
        harness.get_by_role_and_label(role, label).click();
        harness.run();
        harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
        harness.run();
        harness.get_by_role_and_label(role, label).type_text(text);
        harness.run();
        if enter {
            harness.key_press(egui::Key::Enter);
            harness.run();
            harness.run();
        }
    };
    let parameters = |harness: &mut Harness<'_, App>| {
        let tree = harness.state_mut().model_mut().tree().expect("open");
        tree["parts"][0]["parameters"].clone()
    };
    harness.get_by_label("Parameters");

    // A new parameter of the part: name, expression, Enter.
    field(&mut harness, "New parameter in Block", "depth", false);
    field(&mut harness, "Its expression in Block", "12 mm", true);
    let list = parameters(&mut harness);
    assert_eq!(list[0]["name"], "depth");
    assert_eq!(list[0]["expr"], "12 mm");
    harness.get_by_label("12 mm");
    assert_eq!(notice(&harness), "Set parameter");
    assert_eq!(history(&harness).0, before.0 + 1);

    // Changing its expression; the value follows.
    field(&mut harness, "depth =", "depth_typo + 1", true);
    assert!(notice(&harness).starts_with("Set parameter:"), "refused");
    assert_eq!(parameters(&mut harness)[0]["expr"], "12 mm");
    field(&mut harness, "depth =", "2 * 7.5 mm", true);
    assert_eq!(parameters(&mut harness)[0]["expr"], "2 * 7.5 mm");
    harness.get_by_label("15 mm");

    // Delete, and undo brings it back.
    harness.get_by_label("Delete").click();
    harness.run();
    harness.run();
    assert_eq!(parameters(&mut harness), json!([]));
    harness.get_by_label("Undo").click();
    harness.run();
    harness.run();
    assert_eq!(parameters(&mut harness)[0]["name"], "depth");
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn the_view_cube_and_the_keys_turn_to_standard_views() {
    use collet_viewport::StandardView;
    if !can_draw() {
        return;
    }
    let folder = project("cube");
    let mut harness = harness(Some(folder.clone()), true);
    harness.run();
    let rect = view_rect(&harness);
    let facing = |harness: &Harness<'_, App>, view: StandardView| {
        let now = harness.state().view().camera().orientation;
        now.dot(view.orientation()).abs() > 1.0 - 1e-9
    };
    // From the isometric start the cube shows Front, Right and Top.
    assert!(facing(&harness, StandardView::Isometric));
    let faces = harness.state().view().cube(rect);
    let mut shown: Vec<&str> = faces.iter().map(|(view, _)| view.name()).collect();
    shown.sort_unstable();
    assert_eq!(shown, ["Front", "Right", "Top"]);

    // A click on a face looks at it, and selects nothing behind it.
    for view in [StandardView::Top, StandardView::Right] {
        let faces = harness.state().view().cube(rect);
        let (_, corners) = faces.iter().find(|(v, _)| *v == view).expect("visible");
        let middle = corners[0] + (corners[2] - corners[0]) / 2.0;
        click(&mut harness, middle, egui::Modifiers::NONE);
        assert!(facing(&harness, view), "{}", view.name());
        assert!(harness.state().model().selection.items.is_empty());
        // Back to where three faces show.
        harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Num7);
        harness.run();
        assert!(facing(&harness, StandardView::Isometric));
    }
    // Seen square on, only that face is there.
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Num1);
    harness.run();
    assert!(facing(&harness, StandardView::Front));
    let faces = harness.state().view().cube(rect);
    assert_eq!(faces.len(), 1);
    assert_eq!(faces[0].0, StandardView::Front);
    // The picture has the cube in its corner.
    harness.render().expect("renders");
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}
