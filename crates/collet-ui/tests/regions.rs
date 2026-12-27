//! Closed regions picked in the view for an extrude (round 5, R5-1): the panel lists the
//! picks as "Contours" and stores them in `profile.regions`; the volume is that of
//! the regions picked, and the choice follows the sketch when it changes.

mod common;

use collet_app_core::{Actor, KernelChoice, Session};
use collet_ui::App;
use collet_ui::actions::Action;
use collet_ui::sketch::geometry::Datum;
use collet_ui::{Options, view3d::View3d};
use eframe::egui;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use glam::DVec2;
use serde_json::{Value, json};

use crate::common::{can_draw, click, harness, project, view_rect};

type Role = egui::accesskit::Role;

fn rectangle(id: &str, from: (f64, f64), to: (f64, f64)) -> Vec<Value> {
    let corners = [
        [from.0, from.1],
        [to.0, from.1],
        [to.0, to.1],
        [from.0, to.1],
    ];
    (0..4)
        .map(|i| {
            json!({"id": format!("e_{id}{}", i + 1),
                   "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
        })
        .collect()
}

/// The sample project with a sketch "Shapes" (on the top plane) of the given entities.
fn with_shapes(name: &str, entities: Vec<Value>) -> std::path::PathBuf {
    let folder = project(name);
    let mut session = Session::open(&folder).expect("opens");
    let tree = session
        .run(Actor::Cli, "model.tree", json!({}))
        .expect("a tree");
    let part = tree["parts"][0]["id"].clone();
    session
        .run(
            Actor::Cli,
            "feature.create",
            json!({"part": part, "type": "builtin/sketch", "name": "Shapes",
                   "definition": {"plane": {"datum": "XY"}, "entities": entities}}),
        )
        .expect("a sketch");
    session.save().expect("saves");
    session.close().expect("closes");
    folder
}

fn press(harness: &mut Harness<'_, App>, label: &str) {
    harness.get_by_label(label).click();
    harness.run();
    harness.run();
}

/// Opens the Extrude panel on the sketch "Shapes".
fn open_extrude(harness: &mut Harness<'_, App>) {
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, "Shapes")
        .click();
    harness.run();
    // A new body (the ribbon's boss would join the block, which the test kernel cannot).
    let seed = json!({"operation": "new"});
    let model = harness.state_mut().model_mut();
    model.start_create("builtin/extrude", seed.as_object().expect("a map"));
    harness.run();
    harness.run();
    harness.get_by_label("New Extrude");
    harness.get_by_label("Contours");
}

/// A click in the view on the point `at` of the top plane.
fn click_at(harness: &mut Harness<'_, App>, at: (f64, f64)) {
    let rect = view_rect(harness);
    let view: &View3d = harness.state().view();
    let pos = view.on_screen(rect, Datum::Top.plane().at(DVec2::new(at.0, at.1)));
    assert!(rect.contains(pos), "{at:?} is out of the view at {pos:?}");
    click(harness, pos, egui::Modifiers::NONE);
}

/// The volumes of the bodies of the build on screen.
fn volumes(harness: &Harness<'_, App>) -> Vec<f64> {
    let display = harness.state().model().display.as_ref().expect("built");
    display.report["parts"][0]["bodies"]
        .as_array()
        .expect("bodies")
        .iter()
        .map(|b| b["volume"].as_f64().expect("a volume"))
        .collect()
}

/// The definition of the last feature of the first part.
fn last_definition(harness: &mut Harness<'_, App>) -> Value {
    let session = harness
        .state_mut()
        .model_mut()
        .session
        .as_mut()
        .expect("open");
    let tree = session
        .run(Actor::Cli, "model.tree", json!({}))
        .expect("a tree");
    let part = tree["parts"][0]["id"].clone();
    let last = tree["parts"][0]["features"]
        .as_array()
        .and_then(|f| f.last())
        .expect("a feature")["id"]
        .clone();
    session
        .run(Actor::Cli, "feature.get", json!({"part": part, "id": last}))
        .expect("the feature")["definition"]
        .clone()
}

/// Two rectangles apart: 12 × 16 = 192 mm² and 16 × 6 = 96 mm², both on the block's top.
fn two_rectangles() -> Vec<Value> {
    let mut entities = rectangle("a", (2.0, 2.0), (14.0, 18.0));
    entities.extend(rectangle("b", (22.0, 4.0), (38.0, 10.0)));
    entities
}

#[test]
fn a_picked_rectangle_is_all_that_is_extruded() {
    let folder = with_shapes("regions-two", two_rectangles());
    let mut harness = harness(Some(folder.clone()), false);
    open_extrude(&mut harness);
    harness.get_by_label("All closed regions");
    // As today, both are swept.
    assert_eq!(volumes(&harness), vec![8000.0, 1920.0, 960.0]);

    click_at(&mut harness, (30.0, 7.0));
    harness.get_by_label("Region 2 (96 mm²)");
    assert_eq!(
        volumes(&harness),
        vec![8000.0, 960.0],
        "the preview follows"
    );
    // A second click on it leaves it out again: back to the even-odd rule.
    click_at(&mut harness, (30.0, 7.0));
    harness.get_by_label("All closed regions");
    assert_eq!(volumes(&harness), vec![8000.0, 1920.0, 960.0]);

    click_at(&mut harness, (8.0, 10.0));
    harness.get_by_label("Region 1 (192 mm²)");
    assert_eq!(volumes(&harness), vec![8000.0, 1920.0]);
    press(&mut harness, "OK");
    assert_eq!(volumes(&harness), vec![8000.0, 1920.0]);
    let definition = last_definition(&mut harness);
    assert_eq!(
        definition["profile"]["regions"],
        json!([["e_a1", "e_a2", "e_a3", "e_a4"]])
    );
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_click_outside_every_region_picks_nothing() {
    let folder = with_shapes("regions-outside", two_rectangles());
    let mut harness = harness(Some(folder.clone()), false);
    open_extrude(&mut harness);
    click_at(&mut harness, (18.0, 12.0));
    harness.get_by_label("All closed regions");
    assert_eq!(volumes(&harness), vec![8000.0, 1920.0, 960.0]);
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn the_choice_survives_a_change_of_the_sketch() {
    let folder = with_shapes("regions-follow", two_rectangles());
    let mut harness = harness(Some(folder.clone()), false);
    open_extrude(&mut harness);
    click_at(&mut harness, (30.0, 7.0));
    press(&mut harness, "OK");
    assert_eq!(volumes(&harness), vec![8000.0, 960.0]);

    // The second rectangle's right side moves out by 4 mm (16 → 20 wide: 120 mm²): the
    // regions are named by the entities, so the extrude still finds its pick.
    let mut changed = rectangle("a", (2.0, 2.0), (14.0, 18.0));
    changed.extend(rectangle("b", (22.0, 4.0), (42.0, 10.0)));
    let model = harness.state_mut().model_mut();
    let row = model
        .rows()
        .into_iter()
        .find(|row| row.name == "Shapes")
        .expect("the sketch");
    model
        .apply(Action::run(
            "feature.edit",
            json!({"part": row.part, "id": row.id,
                   "definition": {"plane": {"datum": "XY"}, "entities": changed}}),
        ))
        .expect("edits the sketch");
    harness.run();
    harness.run();
    assert_eq!(volumes(&harness), vec![8000.0, 1200.0]);
    // Close the window (and its version history) first: Windows refuses to delete open files.
    drop(harness);
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

/// The ring needs arcs and holes: OpenCASCADE.
#[test]
fn a_pick_inside_a_hole_is_the_disc() {
    if !KernelChoice::Occt.available() {
        let required = std::env::var("COLLET_REQUIRE_KERNELS").unwrap_or_default();
        assert!(
            !required.split(',').any(|k| k.trim() == "occt"),
            "COLLET_REQUIRE_KERNELS names occt, but this build does not have it"
        );
        eprintln!("skipped: this build has no OpenCASCADE kernel (see docs/building.md)");
        return;
    }
    let mut entities = rectangle("o", (4.0, 2.0), (36.0, 18.0));
    entities.push(json!({"id": "e_c1", "circle": {"center": [20.0, 10.0], "radius": 5.0}}));
    let folder = with_shapes("regions-ring", entities);
    let options = Options {
        project: Some(folder.clone()),
        kernel: Some(KernelChoice::Occt),
        settings: None,
    };
    let mut harness = Harness::builder()
        .with_size(egui::vec2(1100.0, 700.0))
        .build_eframe(|cc| App::new(cc, &options));
    harness.state_mut().model_mut().preview_timing = collet_ui::property::PreviewTiming {
        debounce: std::time::Duration::ZERO,
        wait: true,
    };
    open_extrude(&mut harness);
    // Even-odd: the ring of 32 × 16 less the disc.
    let ring = 32.0 * 16.0 - std::f64::consts::PI * 25.0;
    let near = |a: f64, b: f64| (a - b).abs() < 1e-6 * b;
    let got = volumes(&harness);
    assert!(near(got[1], ring * 10.0), "{got:?}");
    // The disc: a pick inside the hole.
    click_at(&mut harness, (20.0, 10.0));
    let disc = std::f64::consts::PI * 25.0 * 10.0;
    let got = volumes(&harness);
    assert_eq!(got.len(), 2, "{got:?}");
    assert!(near(got[1], disc), "{got:?}");
    press(&mut harness, "OK");
    assert!(near(volumes(&harness)[1], disc));
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

/// Pictures of the panel and the regions in both themes, into the folder `COLLET_PICTURES`
/// names (for the pull request; skipped without it or without a graphics adapter).
#[test]
fn pictures_of_the_regions() {
    let Some(out) = std::env::var_os("COLLET_PICTURES").map(std::path::PathBuf::from) else {
        return;
    };
    if !can_draw() {
        return;
    }
    for theme in ["light", "dark"] {
        let folder = with_shapes(&format!("regions-picture-{theme}"), two_rectangles());
        let settings = folder.join(".collet").join("ui.json");
        std::fs::write(&settings, json!({"theme": theme}).to_string()).expect("writes");
        let options = Options {
            project: Some(folder.clone()),
            kernel: Some(KernelChoice::Mock),
            settings: Some(settings),
        };
        let mut harness = Harness::builder()
            .with_size(egui::vec2(1280.0, 800.0))
            .wgpu()
            .build_eframe(|cc| App::new(cc, &options));
        harness.state_mut().model_mut().preview_timing = collet_ui::property::PreviewTiming {
            debounce: std::time::Duration::ZERO,
            wait: true,
        };
        open_extrude(&mut harness);
        click_at(&mut harness, (8.0, 10.0));
        // The pointer rests on the other one.
        let rect = view_rect(&harness);
        let pos = harness
            .state()
            .view()
            .on_screen(rect, Datum::Top.plane().at(DVec2::new(30.0, 7.0)));
        harness.hover_at(pos);
        harness.run();
        harness.run();
        let picture = harness.render().expect("draws");
        std::fs::create_dir_all(&out).expect("makes");
        picture
            .save(out.join(format!("regions-{theme}.png")))
            .expect("saves");
        drop(harness);
        // Temporary folder; Windows may still hold a file of the closed window open.
        let _ = std::fs::remove_dir_all(&folder);
    }
}

#[test]
fn the_revolve_panel_has_the_same_list() {
    let folder = with_shapes("regions-revolve", two_rectangles());
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, "Shapes")
        .click();
    harness.run();
    let model = harness.state_mut().model_mut();
    model.start_create("builtin/revolve", json!({}).as_object().expect("a map"));
    harness.run();
    harness.run();
    harness.get_by_label("New Revolve");
    harness.get_by_label("Contours");
    harness.get_by_label("All closed regions");
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}
