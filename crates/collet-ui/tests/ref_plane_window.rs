//! Reference planes in the window: ribbon (Reference Geometry > Plane), property panel, 3D
//! drawing and picking, sketching on a reference plane, and hiding with the datum planes toggle.

mod common;

use collet_app_core::{Actor, Session};
use collet_ui::actions::Action;
use collet_ui::sketch::geometry::Plane;
use collet_ui::view3d::datums::{Datums, Target};
use common::sketching::{empty, settle};
use common::{can_draw, click, harness, project, view_rect};
use eframe::egui;
use egui_kittest::kittest::Queryable as _;
use glam::{DVec2, DVec3};
use serde_json::json;

#[test]
fn offset_plane_from_ribbon_and_panel_can_be_picked_and_sketched_on() {
    let folder = empty("ref-plane-ribbon", &[]);
    let mut harness = harness(Some(folder.clone()), false);
    settle(&mut harness);

    // Open Reference Geometry > Plane from the ribbon.
    harness.get_by_label("Reference Geometry").click();
    settle(&mut harness);
    harness.get_by_label("Plane").click();
    settle(&mut harness);
    harness.get_by_label("New Plane");

    // Pick Top Plane (XY) in the panel; distance defaults to 10 mm.
    harness.get_by_label("Top Plane").click();
    settle(&mut harness);
    let distance = harness.get_by_role_and_label(egui::accesskit::Role::TextInput, "Distance");
    assert_eq!(distance.value().as_deref(), Some("10 mm"));
    harness.get_by_label("OK").click();
    settle(&mut harness);

    // The new offset plane appears in the tree and report at z = 10.
    let (part_id, plane_id, plane_name) = {
        let report = &harness
            .state()
            .model()
            .display
            .as_ref()
            .expect("built")
            .report;
        let part = &report["parts"][0];
        let feature = part["features"]
            .as_array()
            .expect("features")
            .iter()
            .find(|f| f["type"] == "builtin/plane")
            .expect("offset plane feature");
        assert_eq!(feature["status"], "built", "{feature}");
        assert_eq!(
            feature["sketch"]["plane"]["origin"],
            json!([0.0, 0.0, 10.0])
        );
        (
            part["id"].as_str().expect("part id").to_owned(),
            feature["id"].as_str().expect("plane id").to_owned(),
            feature["name"].as_str().expect("plane name").to_owned(),
        )
    };
    harness.get_by_label(&plane_name);

    // Clear selection, then pick the reference plane in the 3D view.
    harness.state_mut().model_mut().selected = None;
    settle(&mut harness);
    let ref_plane = Plane {
        origin: DVec3::new(0.0, 0.0, 10.0),
        x: DVec3::X,
        normal: DVec3::Z,
    };
    let pick_pos = harness
        .state()
        .view()
        .on_screen(view_rect(&harness), ref_plane.at(DVec2::new(26.0, -26.0)));
    let found = Datums::of(harness.state().model()).expect("datums").under(
        harness.state().view(),
        view_rect(&harness),
        pick_pos,
        collet_viewport::Filter::default(),
    );
    assert_eq!(found, Some(Target::RefPlane(plane_id.clone())));

    click(&mut harness, pick_pos, egui::Modifiers::NONE);
    assert_eq!(
        harness.state().model().selected.as_deref(),
        Some(plane_id.as_str())
    );

    // Starting a sketch puts it on the picked reference plane (`{"plane": "<id>"}`).
    harness.state_mut().model_mut().start_sketch();
    settle(&mut harness);
    let (sketch_id, sketch_plane) = {
        let editor = harness
            .state()
            .model()
            .sketch
            .editor
            .as_ref()
            .expect("sketch editor active");
        (editor.sketch.clone(), editor.plane)
    };
    assert_eq!(sketch_plane.origin, DVec3::new(0.0, 0.0, 10.0));

    // Check the sketch's definition says `{"plane": "<id>"}`, populate it with a 20x10 rectangle,
    // exit the sketch, extrude 5 mm, and verify it starts at z = 10.
    {
        let model = harness.state_mut().model_mut();
        let sketch_feat = model
            .session
            .as_mut()
            .expect("session")
            .run(
                Actor::Cli,
                "feature.get",
                json!({"part": part_id, "id": sketch_id}),
            )
            .expect("feature.get");
        assert_eq!(
            sketch_feat["definition"]["plane"],
            json!({"plane": plane_id})
        );

        model
            .apply(Action::run(
                "feature.edit",
                json!({
                    "part": part_id,
                    "id": sketch_id,
                    "definition": {
                        "plane": {"plane": plane_id},
                        "entities": [
                            {"id": "e_r1", "line": {"from": [0, 0], "to": [20, 0]}},
                            {"id": "e_r2", "line": {"from": [20, 0], "to": [20, 10]}},
                            {"id": "e_r3", "line": {"from": [20, 10], "to": [0, 10]}},
                            {"id": "e_r4", "line": {"from": [0, 10], "to": [0, 0]}}
                        ]
                    }
                }),
            ))
            .expect("edit sketch");
    }
    harness.state_mut().model_mut().exit_sketch(true);
    settle(&mut harness);
    {
        let model = harness.state_mut().model_mut();
        model
            .apply(Action::run(
                "feature.create",
                json!({
                    "part": part_id,
                    "type": "builtin/extrude",
                    "definition": {
                        "profile": {"sketch": sketch_id},
                        "depth": "5 mm"
                    }
                }),
            ))
            .expect("extrude");
    }
    settle(&mut harness);
    let display = harness.state().model().display.as_ref().expect("built");
    let bodies = display.report["parts"][0]["bodies"]
        .as_array()
        .expect("bodies");
    assert_eq!(bodies.len(), 1);
    let vol = bodies[0]["volume"].as_f64().expect("volume");
    assert!((vol - 1000.0).abs() < 1e-3, "expected 1000 mm^3, got {vol}");

    // Check mesh Z bounds start at z = 10 and reach z = 15.
    let mesh = &display.bodies[0].mesh;
    let mut min_z = f64::INFINITY;
    let mut max_z = f64::NEG_INFINITY;
    for p in &mesh.positions {
        min_z = min_z.min(p[2]);
        max_z = max_z.max(p[2]);
    }
    assert!(
        (min_z - 10.0).abs() < 0.05 && (max_z - 15.0).abs() < 0.05,
        "expected Z bounds [10, 15], got [{min_z}, {max_z}]"
    );
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn ref_plane_is_drawn_and_hides_with_datum_planes_toggle() {
    if !can_draw() {
        return;
    }
    let folder = project("ref-plane-gpu");
    // Add an offset plane at z = 45 mm (well above the 20 mm sample block so its square is
    // clearly separated from the body).
    let plane_id = {
        let mut session = Session::open(&folder).expect("opens");
        let tree = session
            .run(Actor::Cli, "model.tree", json!({}))
            .expect("tree");
        let part = tree["parts"][0]["id"].clone();
        let created = session
            .run(
                Actor::Cli,
                "feature.create",
                json!({
                    "part": part,
                    "type": "builtin/plane",
                    "name": "Top Offset",
                    "definition": {
                        "kind": "offset",
                        "plane": [{"datum": "XY"}],
                        "distance": "24 mm"
                    }
                }),
            )
            .expect("create plane");
        session.save().expect("saves");
        session.close().expect("closes");
        created["id"].as_str().expect("id").to_owned()
    };

    let mut harness = harness(Some(folder.clone()), true);
    settle(&mut harness);

    // Show planes via View > Hide/Show > Planes.
    harness.get_by_label("View").click();
    settle(&mut harness);
    harness.get_by_label("Hide/Show").click();
    settle(&mut harness);
    harness.get_by_label("Planes").click();
    settle(&mut harness);

    // Ensure the plane is not selected, so visibility comes strictly from the toggle.
    harness.state_mut().model_mut().selected = None;
    settle(&mut harness);

    let ref_plane = Plane {
        origin: DVec3::new(0.0, 0.0, 24.0),
        x: DVec3::X,
        normal: DVec3::Z,
    };
    let rect = view_rect(&harness);
    let sample_pos = harness
        .state()
        .view()
        .on_screen(rect, ref_plane.at(DVec2::new(10.0, 5.0)));
    assert!(
        rect.contains(sample_pos),
        "sample point {sample_pos:?} outside view {rect:?}"
    );
    assert_eq!(
        Datums::of(harness.state().model()).expect("datums").under(
            harness.state().view(),
            rect,
            sample_pos,
            collet_viewport::Filter::default(),
        ),
        Some(Target::RefPlane(plane_id.clone()))
    );

    let shown_img = harness.render().expect("renders with planes shown");
    let px = (sample_pos.x.round() as u32).min(shown_img.width() - 1);
    let py = (sample_pos.y.round() as u32).min(shown_img.height() - 1);
    let pixel_shown = *shown_img.get_pixel(px, py);

    // Hide planes via View > Hide/Show > Planes.
    harness.get_by_label("View").click();
    settle(&mut harness);
    harness.get_by_label("Hide/Show").click();
    settle(&mut harness);
    harness.get_by_label("Planes").click();
    settle(&mut harness);

    assert_ne!(
        Datums::of(harness.state().model()).expect("datums").under(
            harness.state().view(),
            rect,
            sample_pos,
            collet_viewport::Filter::default(),
        ),
        Some(Target::RefPlane(plane_id))
    );

    let hidden_img = harness.render().expect("renders with planes hidden");
    let pixel_hidden = *hidden_img.get_pixel(px, py);
    assert_ne!(
        pixel_shown, pixel_hidden,
        "expected pixel at ({px}, {py}) to change when reference plane hides (got {pixel_shown:?} both times)"
    );
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn reference_geometry_menu_starts_axis_point_and_csys() {
    let folder = empty("ref-datums-ribbon", &[]);
    let mut harness = harness(Some(folder.clone()), false);
    settle(&mut harness);
    harness.get_by_label("Reference Geometry").click();
    settle(&mut harness);
    harness.get_by_label("Axis").click();
    settle(&mut harness);
    harness.get_by_label("New Axis");
    harness.get_by_label("Cancel").click();
    settle(&mut harness);

    harness.get_by_label("Reference Geometry").click();
    settle(&mut harness);
    harness.get_by_label("Point").click();
    settle(&mut harness);
    harness.get_by_label("New Point");
    harness.get_by_label("Cancel").click();
    settle(&mut harness);

    harness.get_by_label("Reference Geometry").click();
    settle(&mut harness);
    harness.get_by_label("Coordinate System").click();
    settle(&mut harness);
    harness.get_by_label("New Coordinate System");
    harness.get_by_label("Cancel").click();
    settle(&mut harness);
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn an_axis_is_picked_and_hides_with_datum_planes() {
    if !can_draw() {
        return;
    }
    let folder = project("ref-axis-gpu");
    let axis_id = {
        let mut session = Session::open(&folder).expect("opens");
        let tree = session
            .run(Actor::Cli, "model.tree", json!({}))
            .expect("tree");
        let part = tree["parts"][0]["id"].clone();
        let created = session
            .run(
                Actor::Cli,
                "feature.create",
                json!({
                    "part": part,
                    "type": "builtin/axis",
                    "name": "X Axis",
                    "definition": {
                        "kind": "planes",
                        "plane": [{"datum": "XZ"}, {"datum": "XY"}]
                    }
                }),
            )
            .expect("create axis");
        session.save().expect("saves");
        session.close().expect("closes");
        created["id"].as_str().expect("id").to_owned()
    };

    let mut harness = harness(Some(folder.clone()), true);
    settle(&mut harness);
    harness.get_by_label("View").click();
    settle(&mut harness);
    harness.get_by_label("Hide/Show").click();
    settle(&mut harness);
    harness.get_by_label("Planes").click();
    settle(&mut harness);
    harness.state_mut().model_mut().selected = None;
    settle(&mut harness);

    let rect = view_rect(&harness);
    let sample_pos = harness
        .state()
        .view()
        .on_screen(rect, DVec3::new(18.0, 0.0, 0.0));
    assert!(
        rect.contains(sample_pos),
        "sample point {sample_pos:?} outside view {rect:?}"
    );
    assert_eq!(
        Datums::of(harness.state().model()).expect("datums").under(
            harness.state().view(),
            rect,
            sample_pos,
            collet_viewport::Filter::default(),
        ),
        Some(Target::RefPlane(axis_id.clone()))
    );

    let shown_img = harness.render().expect("renders with planes shown");
    let px = (sample_pos.x.round() as u32).min(shown_img.width() - 1);
    let py = (sample_pos.y.round() as u32).min(shown_img.height() - 1);
    let pixel_shown = *shown_img.get_pixel(px, py);

    harness.get_by_label("View").click();
    settle(&mut harness);
    harness.get_by_label("Hide/Show").click();
    settle(&mut harness);
    harness.get_by_label("Planes").click();
    settle(&mut harness);

    assert_ne!(
        Datums::of(harness.state().model()).expect("datums").under(
            harness.state().view(),
            rect,
            sample_pos,
            collet_viewport::Filter::default(),
        ),
        Some(Target::RefPlane(axis_id))
    );
    let hidden_img = harness.render().expect("renders with planes hidden");
    let pixel_hidden = *hidden_img.get_pixel(px, py);
    assert_ne!(
        pixel_shown, pixel_hidden,
        "expected pixel at ({px}, {py}) to change when the axis hides (got {pixel_shown:?} both times)"
    );
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn the_sketch_plane_prompt_offers_reference_planes() {
    let folder = empty("ref-plane-prompt", &[]);
    {
        let mut session = Session::open(&folder).expect("opens");
        let tree = session
            .run(Actor::Cli, "model.tree", json!({}))
            .expect("tree");
        session
            .run(
                Actor::Cli,
                "feature.create",
                json!({
                    "part": tree["parts"][0]["id"],
                    "type": "builtin/plane",
                    "name": "Lifted",
                    "definition": {
                        "kind": "offset",
                        "plane": [{"datum": "XY"}],
                        "distance": "10 mm"
                    }
                }),
            )
            .expect("create plane");
        session.save().expect("saves");
        session.close().expect("closes");
    }
    let mut harness = harness(Some(folder.clone()), false);
    settle(&mut harness);
    harness.state_mut().model_mut().start_sketch();
    settle(&mut harness);
    // Its button in the prompt, which takes the tree's place.
    harness.get_by_label("Select a plane for the sketch: click one in the 3D view or here.");
    harness.get_by_label("Lifted");

    let lifted = Plane {
        origin: DVec3::new(0.0, 0.0, 10.0),
        x: DVec3::X,
        normal: DVec3::Z,
    };
    let at = harness
        .state()
        .view()
        .on_screen(view_rect(&harness), lifted.at(DVec2::new(26.0, -26.0)));
    click(&mut harness, at, egui::Modifiers::NONE);
    let editor = harness.state().model().sketch.editor.as_ref();
    assert_eq!(editor.expect("in a sketch").plane.origin, lifted.origin);
    let _ = std::fs::remove_dir_all(&folder);
}

/// A sketch is not a plane to start a new plane from, and a feature leaves its sketch unlit.
#[test]
fn a_new_plane_does_not_offer_the_sketches() {
    let folder = project("ref-plane-no-sketches");
    let mut harness = harness(Some(folder.clone()), false);
    settle(&mut harness);
    harness.get_by_label("Reference Geometry").click();
    settle(&mut harness);
    harness.get_by_label("Plane").click();
    settle(&mut harness);
    harness.get_by_label("New Plane");
    let sketch = {
        let model = harness.state().model();
        let report = &model.display.as_ref().expect("built").report;
        let features = report["parts"][0]["features"].as_array().expect("features");
        let found = features.iter().find(|f| f["type"] == "builtin/sketch");
        found.expect("a sketch")["name"]
            .as_str()
            .expect("name")
            .to_owned()
    };
    // No entry in the panel (the tree folds the sketch into its extrude).
    assert_eq!(harness.query_all_by_label(&sketch).count(), 0);
    let _ = std::fs::remove_dir_all(&folder);
}
