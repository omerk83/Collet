//! The planes and the origin in the 3D view (R8-7): shown in a part with no body, found under
//! the pointer, a menu on a right click, Hide and Show saved in the part file.

mod common;

use collet_ui::App;
use collet_ui::actions::Action;
use collet_ui::sketch::geometry::Datum;
use collet_ui::view3d::datums::Target;
use common::sketching::{empty, press, settle};
use common::{click, harness, history, project, view_rect};
use eframe::egui;
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use glam::{DVec2, DVec3};
use serde_json::json;

/// Where a point on a plane, a fraction of the way to its corner, is on screen.
fn on_plane(harness: &Harness<'_, App>, datum: Datum, a: f64, b: f64) -> egui::Pos2 {
    let half = 40.0 * 0.8_f64.max(0.25);
    let point = datum.plane().at(DVec2::new(a * half, b * half));
    harness.state().view().on_screen(view_rect(harness), point)
}

fn right_click(harness: &mut Harness<'_, App>, pos: egui::Pos2) {
    harness.hover_at(pos);
    settle(harness);
    for pressed in [true, false] {
        harness.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run();
    }
    settle(harness);
}

fn part_id(harness: &Harness<'_, App>) -> String {
    let display = harness.state().model().display.as_ref().expect("built");
    display.report["parts"][0]["id"]
        .as_str()
        .expect("id")
        .to_owned()
}

fn all_shown(harness: &Harness<'_, App>) -> Vec<String> {
    let display = harness.state().model().display.as_ref().expect("built");
    display.report["parts"][0]["shown_datums"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|k| k.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

/// The planes a part with bodies shows, sorted (the origin is asked for by itself).
fn shown_datums(harness: &Harness<'_, App>) -> Vec<String> {
    let mut planes: Vec<String> = all_shown(harness)
        .into_iter()
        .filter(|key| key != "origin")
        .collect();
    planes.sort();
    planes
}

/// Which plane the view finds at `pos`.
fn found(harness: &mut Harness<'_, App>, pos: egui::Pos2) -> Option<Target> {
    harness.hover_at(pos);
    settle(harness);
    let rect = view_rect(harness);
    let model = harness.state().model();
    collet_ui::view3d::datums::Datums::of(model)?.under(
        harness.state().view(),
        rect,
        pos,
        collet_viewport::Filter::default(),
    )
}

#[test]
fn a_new_part_shows_its_planes_and_a_click_selects_one() {
    let folder = empty("datums-new", &[]);
    let mut harness = harness(Some(folder), false);
    settle(&mut harness);
    let top = on_plane(&harness, Datum::Top, 0.9, -0.9);
    assert_eq!(found(&mut harness, top), Some(Target::Plane(Datum::Top)));
    click(&mut harness, top, egui::Modifiers::NONE);
    let model = harness.state().model();
    assert_eq!(
        model.sketch.selected_plane.as_ref().map(|(_, d)| *d),
        Some(Datum::Top)
    );
    // The origin is found and selected too.
    let origin = harness
        .state()
        .view()
        .on_screen(view_rect(&harness), DVec3::ZERO);
    click(&mut harness, origin, egui::Modifiers::NONE);
    let model = harness.state().model();
    assert!(model.sketch.selected_origin.is_some());
    assert!(model.sketch.selected_plane.is_none());
}

#[test]
fn a_right_click_on_a_plane_opens_a_menu_and_sketch_enters_the_editor() {
    let folder = empty("datums-sketch", &[]);
    let mut harness = harness(Some(folder), false);
    settle(&mut harness);
    let right = on_plane(&harness, Datum::Right, -0.9, 0.9);
    let target = found(&mut harness, right);
    assert_eq!(target, Some(Target::Plane(Datum::Right)));
    right_click(&mut harness, right);
    // A part with no body cannot hide its planes.
    assert!(harness.query_by_label("Normal To").is_some());
    assert!(harness.query_by_label("Hide").is_some());
    press(&mut harness, Role::Button, "Sketch");
    let editor = harness
        .state()
        .model()
        .sketch
        .editor
        .as_ref()
        .expect("a sketch");
    assert_eq!(editor.plane, Datum::Right.plane());
}

#[test]
fn hide_is_a_command_kept_in_the_part_file_and_undone() {
    let folder = project("datums-hide");
    let mut harness = harness(Some(folder.clone()), false);
    settle(&mut harness);
    // The block has a body: its planes start hidden, and its origin stays, as in SolidWorks.
    assert!(shown_datums(&harness).is_empty());
    assert_eq!(all_shown(&harness), ["origin"]);
    assert_eq!(harness.state().model().display.as_ref().map(|_| 1), Some(1));
    // Show the Front plane from its row.
    let before = history(&harness).0;
    harness.get_by_label("Front Plane").click_secondary();
    settle(&mut harness);
    harness.get_by_label("Show").click();
    settle(&mut harness);
    assert_eq!(shown_datums(&harness), ["XZ"]);
    assert_eq!(history(&harness).0, before + 1, "one undo step");
    harness.get_by_label("Front Plane");

    // View > Hide/Show > Planes shows all three in one step.
    harness.get_by_label("View").click();
    settle(&mut harness);
    harness.get_by_label("Hide/Show").click();
    settle(&mut harness);
    harness.get_by_label("Planes").click();
    settle(&mut harness);
    assert_eq!(shown_datums(&harness), ["XY", "XZ", "YZ"]);
    assert_eq!(history(&harness).0, before + 2);

    // Undo puts the Front plane alone back; redo shows all three again.
    harness
        .state_mut()
        .model_mut()
        .apply(Action::Undo)
        .expect("undoes");
    settle(&mut harness);
    assert_eq!(shown_datums(&harness), ["XZ"]);
    harness
        .state_mut()
        .model_mut()
        .apply(Action::Redo)
        .expect("redoes");
    settle(&mut harness);

    // Saved and reopened.
    let model = harness.state_mut().model_mut();
    model.apply(Action::Save).expect("saves");
    let text = std::fs::read_to_string(
        std::fs::read_dir(folder.join("parts"))
            .expect("parts")
            .next()
            .expect("a part")
            .expect("entry")
            .path()
            .join("part.json"),
    )
    .expect("part.json");
    assert!(text.contains("\"datums\""), "{text}");
    drop(harness);
    let mut again = common::harness(Some(folder), false);
    settle(&mut again);
    assert!(
        again.state().model().display.is_some(),
        "{:?}",
        again.state().model().notice
    );
    assert_eq!(shown_datums(&again), ["XY", "XZ", "YZ"]);
}

#[test]
fn the_command_names_a_part_and_planes() {
    let folder = empty("datums-command", &[]);
    let mut harness = harness(Some(folder), false);
    settle(&mut harness);
    let part = part_id(&harness);
    let model = harness.state_mut().model_mut();
    assert!(
        model
            .apply(Action::run(
                "plane.set_hidden",
                json!({"part": part, "planes": ["sideways"], "hidden": false}),
            ))
            .is_err()
    );
    assert!(
        model
            .apply(Action::run(
                "plane.set_hidden",
                json!({"part": part, "planes": ["origin"], "hidden": false}),
            ))
            .is_ok()
    );
}

/// Pictures of a new part's planes and of a plane's menu, in both themes, into the folder
/// `COLLET_PICTURES` names (for the pull request; skipped without it or a graphics adapter).
#[test]
fn pictures_of_the_planes() {
    let Some(out) = std::env::var_os("COLLET_PICTURES").map(std::path::PathBuf::from) else {
        return;
    };
    if !common::can_draw() {
        return;
    }
    for theme in ["light", "dark"] {
        let folder = empty(&format!("datums-picture-{theme}"), &[]);
        let settings = folder.join(".collet").join("ui.json");
        std::fs::write(&settings, json!({"theme": theme}).to_string()).expect("writes");
        let options = collet_ui::Options {
            project: Some(folder.clone()),
            kernel: Some(collet_app_core::KernelChoice::Mock),
            settings: Some(settings),
        };
        let mut harness = Harness::builder()
            .with_size(egui::vec2(1280.0, 800.0))
            .wgpu()
            .build_eframe(|cc| App::new(cc, &options));
        settle(&mut harness);
        let top = on_plane(&harness, Datum::Top, 0.9, -0.9);
        harness.hover_at(top);
        settle(&mut harness);
        right_click(&mut harness, top);
        let picture = harness.render().expect("draws");
        std::fs::create_dir_all(&out).expect("makes");
        picture
            .save(out.join(format!("planes-menu-{theme}.png")))
            .expect("saves");
    }
}
