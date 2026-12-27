//! A face picked for a fillet or chamfer (round 5, R5-2): the panel lists it as "Face <name>"
//! and stores it as the query for all its edges, so that a rebuild finds them again.

mod common;

use collet_ui::App;
use collet_ui::view3d::Named;
use collet_viewport::Kind;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use serde_json::{Map, json};

use crate::common::{can_draw, harness, project};

/// A face of the first body on screen, as a click in the view would select it.
fn some_face(harness: &Harness<'_, App>) -> Named {
    let model = harness.state().model();
    let display = model.display.as_ref().expect("built");
    let body = &display.bodies[0];
    let face = body
        .faces
        .iter()
        .find(|face| !face.name.is_empty())
        .expect("a named face");
    Named {
        body: 0,
        part: body.part.clone(),
        kind: Kind::Face,
        name: face.name.clone(),
        reference: face.reference.clone(),
    }
}

#[test]
fn a_face_selected_before_the_panel_opens_is_taken_as_all_its_edges() {
    for type_name in ["builtin/fillet", "builtin/chamfer"] {
        let folder = project("face-pick");
        let mut harness = harness(Some(folder.clone()), false);
        harness.run();
        let face = some_face(&harness);
        let model = harness.state_mut().model_mut();
        model.selection.items = vec![face.clone()];
        model.start_create(type_name, &Map::new());
        harness.run();
        harness.run();
        // Listed as a face, not as a rule.
        harness.get_by_label("Face Block side face (Line 1)");
        assert!(harness.query_by_label_contains(&face.name).is_none());
        assert!(
            harness.query_all_by_label("Pick edges or faces").count() >= 1,
            "the edges input is on the panel"
        );
        harness.get_by_label("OK").click();
        harness.run();
        harness.run();
        let model = harness.state_mut().model_mut();
        let rows = model.rows();
        let made = rows.last().expect("a feature");
        assert_eq!(made.feature_type, type_name);
        let session = model.session.as_mut().expect("open");
        let feature = session
            .run(
                collet_app_core::Actor::User,
                "feature.get",
                json!({"part": made.part, "id": made.id}),
            )
            .expect("the feature");
        assert_eq!(
            feature["definition"]["edges"],
            json!([{"query": {"edges_of": face.reference}}])
        );
        // Temporary folder; Windows may still hold a file of the closed window open.
        let _ = std::fs::remove_dir_all(&folder);
    }
}

/// Pictures of the panel with a face picked, in both themes, into the folder
/// `COLLET_PICTURES` names (for the pull request; skipped without it, without a graphics
/// adapter or without OpenCASCADE, which draws the rounded edges).
#[test]
fn pictures_of_a_face_pick() {
    let Some(out) = std::env::var_os("COLLET_PICTURES").map(std::path::PathBuf::from) else {
        return;
    };
    if !can_draw() || !collet_app_core::KernelChoice::Occt.available() {
        return;
    }
    for theme in ["light", "dark"] {
        let folder = project(&format!("face-picture-{theme}"));
        let settings = folder.join(".collet").join("ui.json");
        std::fs::write(&settings, json!({"theme": theme}).to_string()).expect("writes");
        let options = collet_ui::Options {
            project: Some(folder.clone()),
            kernel: Some(collet_app_core::KernelChoice::Occt),
            settings: Some(settings),
        };
        let mut harness = Harness::builder()
            .with_size(eframe::egui::vec2(1280.0, 800.0))
            .wgpu()
            .build_eframe(|cc| collet_ui::App::new(cc, &options));
        harness.run();
        // The top face of the block (the one whose name ends in cap-end).
        let display = harness.state().model().display.as_ref().expect("built");
        let body = &display.bodies[0];
        let face = body
            .faces
            .iter()
            .find(|face| face.name.ends_with("/cap-end"))
            .expect("the top");
        let face = Named {
            body: 0,
            part: body.part.clone(),
            kind: Kind::Face,
            name: face.name.clone(),
            reference: face.reference.clone(),
        };
        let model = harness.state_mut().model_mut();
        model.selection.items = vec![face];
        model.start_create("builtin/fillet", &Map::new());
        harness.run();
        harness.run();
        harness.run();
        let picture = harness.render().expect("draws");
        std::fs::create_dir_all(&out).expect("makes");
        picture
            .save(out.join(format!("face-fillet-{theme}.png")))
            .expect("saves");
        drop(harness);
        // Temporary folder; Windows may still hold a file of the closed window open.
        let _ = std::fs::remove_dir_all(&folder);
    }
}

#[test]
fn the_fillet_and_chamfer_panels_offer_several_radii_and_chamfer_styles() {
    let folder = project("blend-options");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    harness
        .state_mut()
        .model_mut()
        .start_create("builtin/fillet", &Map::new());
    harness.run();
    harness.run();
    harness.get_by_label("Radius");
    // The second set starts closed.
    harness.get_by_label("Second radius").click();
    harness.run();
    harness.run();
    harness.get_by_label("Radius 2");
    harness.get_by_label("Edges 2");
    harness.get_by_label("Cancel").click();
    harness.run();
    harness
        .state_mut()
        .model_mut()
        .start_create("builtin/chamfer", &Map::new());
    harness.run();
    harness.run();
    harness.get_by_label("Style");
    for (style, field) in [("Two Distances", "Distance 2"), ("Distance Angle", "Angle")] {
        harness.get_by_label(style).click();
        harness.run();
        harness.run();
        harness.get_by_label(field);
    }
    let _ = std::fs::remove_dir_all(&folder);
}
