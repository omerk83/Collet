//! R8-11: the model's edges in a sketch. A click on an edge of the model makes a reference
//! silently; Convert Entities makes geometry that stays on it; Smart Dimension takes it as
//! a pick. Needs OpenCASCADE (the kernel that tells what an edge is); skipped without it.

mod common;

use collet_app_core::KernelChoice;
use collet_ui::App;
use collet_ui::sketch::edit::{Edit, Editing};
use collet_ui::sketch::{self, Definition, Dimensioning};
use collet_ui::view3d::Named;
use collet_viewport::Kind;
use egui_kittest::Harness;
use glam::DVec2;

use common::project;
use common::sketching::{click_at, definition, open_sketch, press, settle};
use common::{harness_with, history};
use eframe::egui;
use egui::accesskit::Role;

fn open_on_top(name: &str) -> Option<(Harness<'static, App>, std::path::PathBuf, Named)> {
    if !KernelChoice::Occt.available() {
        eprintln!("skipped: no OpenCASCADE kernel");
        return None;
    }
    let folder = project(&format!("sketch-reference-{name}"));
    let mut harness = harness_with(Some(folder.clone()), false, KernelChoice::Occt);
    harness.run();
    let (part, top, edge) = {
        let model = harness.state().model();
        let display = model.display.as_ref().expect("built");
        let body = &display.bodies[0];
        let top = body
            .faces
            .iter()
            .find(|f| f.name.ends_with("/cap-end"))
            .expect("the top face");
        // A straight edge of the top: the one that was a side of the outline.
        let edge = body
            .edges
            .iter()
            .find(|e| e.name.contains("/cap-end") && e.name.contains("e_b3"))
            .expect("an edge of the top");
        (
            body.part.clone(),
            top.reference.clone(),
            Named {
                body: 0,
                part: body.part.clone(),
                kind: Kind::Edge,
                name: edge.name.clone(),
                reference: edge.reference.clone(),
            },
        )
    };
    harness.state_mut().model_mut().sketch_on(&part, top);
    harness.run();
    assert!(harness.state().model().sketch.editor.is_some());
    Some((harness, folder, edge))
}

#[test]
fn convert_entities_makes_a_line_that_stays_on_the_edge() {
    let Some((mut harness, folder, edge)) = open_on_top("convert") else {
        return;
    };
    let kind = harness.state().view().sketch_kind(&edge);
    assert_eq!(kind, Some("line"));
    let model = harness.state_mut().model_mut();
    let editor = model.sketch.editor.as_mut().expect("in a sketch");
    editor.editing = Some(Editing::new(Edit::Convert, &[]));
    model.click_on_model(&edge, kind, DVec2::ZERO, &[], false);
    harness.run();
    let model = harness.state_mut().model_mut();
    let contents = sketch::contents(model).expect("a sketch");
    assert_eq!(contents.shapes.len(), 2, "the reference and its conversion");
    assert_eq!(
        contents.shapes.iter().filter(|s| s.reference).count(),
        1,
        "{:?}",
        contents.shapes
    );
    assert!(contents.lost.is_empty());
    let relations = contents.relations();
    assert!(
        relations.iter().any(|c| c.get("on_edge").is_some()),
        "{relations:?}"
    );
    assert_eq!(contents.definition, Definition::Fully);
    // No warning that a line was turned round, whichever way the edge runs (issue #243).
    assert_eq!(contents.message, None);
    // The same edge a second time makes no second reference, and refuses to convert twice.
    let model = harness.state_mut().model_mut();
    model.click_on_model(&edge, kind, DVec2::ZERO, &[], false);
    harness.run();
    let model = harness.state_mut().model_mut();
    let contents = sketch::contents(model).expect("a sketch");
    assert_eq!(contents.shapes.iter().filter(|s| s.reference).count(), 1);
    assert_eq!(contents.shapes.len(), 2);
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn smart_dimension_takes_a_model_edge_as_a_pick() {
    let Some((mut harness, folder, edge)) = open_on_top("dimension") else {
        return;
    };
    let kind = harness.state().view().sketch_kind(&edge);
    let model = harness.state_mut().model_mut();
    model.sketch.editor.as_mut().expect("open").dimensioning = Some(Dimensioning::default());
    model.click_on_model(&edge, kind, DVec2::ZERO, &[], false);
    harness.run();
    let model = harness.state_mut().model_mut();
    let editor = model.sketch.editor.as_ref().expect("open");
    let picks = editor
        .dimensioning
        .as_ref()
        .expect("still dimensioning")
        .picks
        .clone();
    assert_eq!(picks.len(), 1, "{picks:?}");
    let contents = sketch::contents(model).expect("a sketch");
    let made = contents
        .shapes
        .iter()
        .find(|s| s.reference)
        .expect("the reference exists");
    assert_eq!(made.id, picks[0]);
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn something_that_is_not_an_edge_is_refused_with_a_message() {
    let Some((mut harness, folder, edge)) = open_on_top("refused") else {
        return;
    };
    let model = harness.state_mut().model_mut();
    model.click_on_model(&edge, None, DVec2::ZERO, &[], false);
    harness.run();
    let model = harness.state_mut().model_mut();
    let notice = model.notice.clone().expect("a message");
    assert!(
        notice.error && notice.text.contains("straight edges"),
        "{notice:?}"
    );
    assert_eq!(sketch::contents(model).expect("a sketch").shapes.len(), 0);
    let _ = std::fs::remove_dir_all(&folder);
}

/// Bug report #11: Offset on a converted edge worked from the stand-in the file keeps until
/// the geometry is moved, so the copy was placed wrongly and the sketch reported a line
/// turned round.
#[test]
fn offset_of_a_converted_edge_is_made_from_where_the_edge_is() {
    let Some((mut harness, folder, edge)) = open_on_top("offset") else {
        return;
    };
    let kind = harness.state().view().sketch_kind(&edge);
    let model = harness.state_mut().model_mut();
    let editor = model.sketch.editor.as_mut().expect("in a sketch");
    editor.editing = Some(Editing::new(Edit::Convert, &[]));
    model.click_on_model(&edge, kind, DVec2::ZERO, &[], false);
    harness.run();
    let model = harness.state_mut().model_mut();
    let contents = sketch::contents(model).expect("a sketch");
    let converted = contents
        .shapes
        .iter()
        .find(|s| !s.reference)
        .expect("the conversion")
        .clone();
    let model = harness.state_mut().model_mut();
    model
        .sketch_command(
            "sketch.offset",
            serde_json::json!({"entities": [converted.id], "distance": "3 mm"}),
        )
        .expect("the offset runs");
    harness.run();
    let model = harness.state_mut().model_mut();
    let contents = sketch::contents(model).expect("a sketch");
    assert!(
        contents.message.is_none(),
        "no warning: {:?}",
        contents.message
    );
    let copy = contents
        .shapes
        .iter()
        .find(|s| s.id != converted.id && !s.reference)
        .expect("the copy");
    let (
        collet_ui::sketch::geometry::Geom::Line(a, b),
        collet_ui::sketch::geometry::Geom::Line(c, d),
    ) = (converted.geom.clone(), copy.geom.clone())
    else {
        panic!("lines: {converted:?} {copy:?}");
    };
    // Parallel to the edge, 3 mm from it, and the same length.
    let along = (b - a).normalize();
    assert!(along.perp_dot((d - c).normalize()).abs() < 1e-6);
    assert!((along.perp_dot(c - a).abs() - 3.0).abs() < 1e-6);
    assert!(((d - c).length() - (b - a).length()).abs() < 1e-6);
    let _ = std::fs::remove_dir_all(&folder);
}

/// The Center Rectangle tool's result is accepted by the document and solves: four sides, a
/// construction diagonal, and the centre point on it.
#[test]
fn a_center_rectangle_is_added_and_solves() {
    use collet_ui::sketch::tools::{Aim, Drawing, Tool};
    let Some((mut harness, folder, _edge)) = open_on_top("center-rectangle") else {
        return;
    };
    let aim = |x: f64, y: f64| Aim {
        at: DVec2::new(x, y),
        snap: None,
        infer: None,
        guides: Vec::new(),
    };
    let mut drawing = Drawing::new(Tool::CenterRectangle);
    assert!(drawing.click(aim(2.0, 3.0)).is_none());
    let params = drawing.click(aim(6.0, 5.0)).expect("a rectangle");
    let model = harness.state_mut().model_mut();
    model
        .sketch_command("sketch.add", params)
        .expect("the document takes it");
    harness.run();
    let model = harness.state_mut().model_mut();
    let contents = sketch::contents(model).expect("a sketch");
    assert_ne!(
        contents.definition,
        Definition::Over,
        "{:?}",
        contents.message
    );
    let centre = contents
        .shapes
        .iter()
        .find_map(|s| match s.geom {
            collet_ui::sketch::geometry::Geom::Point(at) => Some(at),
            _ => None,
        })
        .expect("the centre point");
    assert!(
        (centre - DVec2::new(2.0, 3.0)).length() < 1e-6,
        "{centre:?}"
    );
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn intersection_curve_makes_a_line_where_a_side_face_crosses() {
    let Some((mut harness, folder, edge)) = open_on_top("intersect") else {
        return;
    };
    // The side swept from the line `e_b3` crosses the sketch on the top face.
    let side = {
        let model = harness.state().model();
        let display = model.display.as_ref().expect("built");
        let face = display.bodies[0]
            .faces
            .iter()
            .find(|f| f.name.ends_with("/side/e_b3"))
            .expect("a side face");
        Named {
            kind: Kind::Face,
            name: face.name.clone(),
            reference: face.reference.clone(),
            ..edge
        }
    };
    let kind = harness.state().view().sketch_kind(&side);
    assert_eq!(kind, Some("line"));
    let model = harness.state_mut().model_mut();
    let editor = model.sketch.editor.as_mut().expect("in a sketch");
    editor.editing = Some(Editing::new(Edit::Intersect, &[]));
    model.click_on_model(&side, kind, DVec2::ZERO, &[], false);
    harness.run();
    let model = harness.state_mut().model_mut();
    let contents = sketch::contents(model).expect("a sketch");
    assert_eq!(contents.shapes.len(), 2, "the reference and the line");
    assert!(contents.lost.is_empty(), "{:?}", contents.message);
    assert_eq!(contents.definition, Definition::Fully);
    let collet_ui::sketch::geometry::Geom::Line(a, b) = contents
        .shapes
        .iter()
        .find(|s| !s.reference)
        .expect("the line")
        .geom
        .clone()
    else {
        panic!("a line");
    };
    assert!((a - b).length() > 1.0, "{a} {b}");
    let _ = std::fs::remove_dir_all(&folder);
}

/// #589: a corner of the face the sketch is on takes the pointer, and the rectangle is tied
/// to it, in one step.
#[test]
fn a_rectangle_drawn_on_the_corners_is_tied_to_them() {
    let Some((mut harness, folder, _)) = open_on_top("snap") else {
        return;
    };
    settle(&mut harness);
    let corners: Vec<DVec2> = {
        let model = harness.state().model();
        let plane = model.sketch.editor.as_ref().expect("open").plane;
        let display = model.display.as_ref().expect("built");
        display.bodies[0]
            .vertices
            .iter()
            .map(|(_, p)| glam::DVec3::from_array(*p) - plane.origin)
            .filter(|p| p.dot(plane.normal).abs() < 1e-6)
            .map(|p| DVec2::new(p.dot(plane.x), p.dot(plane.y())))
            .collect()
    };
    assert!(corners.len() >= 4, "{corners:?}");
    let low = corners.iter().copied().reduce(DVec2::min).expect("corners");
    // Two opposite corners of the plate (the outline has a fifth).
    let high = corners.iter().copied().reduce(DVec2::max).expect("corners");
    let (part, sketch_id) = open_sketch(&harness);
    let steps = history(&harness).0;
    press(&mut harness, Role::Button, "Corner Rectangle");
    // Each click a little off its corner.
    click_at(&mut harness, low.x + 0.3, low.y - 0.2);
    click_at(&mut harness, high.x - 0.2, high.y + 0.3);
    assert_eq!(history(&harness).0, steps + 1, "one step to undo");
    let stored = definition(&mut harness, &part, &sketch_id);
    let entities = stored["entities"].as_array().expect("entities");
    let tied: Vec<&str> = entities
        .iter()
        .filter(|e| e.get("reference").is_some())
        .map(|e| e["id"].as_str().expect("id"))
        .collect();
    // One corner is the sketch origin, which wins; the other is followed.
    assert_eq!(tied.len(), 1, "{stored}");
    assert!(
        stored["constraints"].to_string().contains("origin"),
        "{stored}"
    );
    let relations = stored["constraints"].to_string();
    assert!(tied.iter().all(|id| relations.contains(id)), "{relations}");
    let contents = sketch::contents(harness.state_mut().model_mut()).expect("a sketch");
    assert_eq!(
        contents.definition,
        Definition::Fully,
        "{:?}",
        contents.message
    );
    let _ = std::fs::remove_dir_all(&folder);
}

/// The sketch's own extrude lies in its plane, but is not there to snap to: following it
/// would make the sketch depend on itself.
#[test]
fn a_sketch_does_not_snap_to_what_it_made() {
    let Some((mut harness, folder, _)) = open_on_top("own") else {
        return;
    };
    harness.state_mut().model_mut().exit_sketch(true);
    let (part, first) = {
        let model = harness.state().model();
        let display = model.display.as_ref().expect("built");
        let part = display.bodies[0].part.clone();
        let session = model.session.as_ref().expect("open");
        let first = session
            .working_snapshot()
            .project
            .parts()
            .flat_map(|p| p.features.iter())
            .find(|f| f.feature_type.as_str() == "builtin/sketch")
            .map(|f| f.id.as_str().to_owned())
            .expect("the first sketch");
        (part, first)
    };
    harness.state_mut().model_mut().edit_sketch(&part, &first);
    settle(&mut harness);
    press(&mut harness, Role::Button, "Corner Rectangle");
    // A corner the later fillet made, on the sketch plane, where the sketch has none.
    click_at(&mut harness, 38.0, 0.2);
    click_at(&mut harness, 20.0, 30.0);
    let stored = definition(&mut harness, &part, &first);
    assert!(!stored.to_string().contains("\"reference\""), "{stored}");
    let _ = std::fs::remove_dir_all(&folder);
}

/// #660: while a sketch is edited, what was made after it is rolled back, and a reference
/// to it is refused.
#[test]
fn a_sketch_cannot_reference_what_was_made_after_it() {
    let Some((mut harness, folder, edge)) = open_on_top("later") else {
        return;
    };
    harness.state_mut().model_mut().exit_sketch(true);
    settle(&mut harness);
    let (part, first) = {
        let model = harness.state().model();
        let display = model.display.as_ref().expect("built");
        let part = display.bodies[0].part.clone();
        let session = model.session.as_ref().expect("open");
        let first = session
            .working_snapshot()
            .project
            .parts()
            .flat_map(|p| p.features.iter())
            .find(|f| f.feature_type.as_str() == "builtin/sketch")
            .map(|f| f.id.as_str().to_owned())
            .expect("the first sketch");
        (part, first)
    };
    harness.state_mut().model_mut().edit_sketch(&part, &first);
    settle(&mut harness);
    let bodies = |harness: &Harness<'static, App>| {
        harness
            .state()
            .model()
            .display
            .as_ref()
            .map(|d| d.bodies.len())
    };
    assert_eq!(bodies(&harness), Some(0), "the extrude is rolled back");

    let before = definition(&mut harness, &part, &first);
    let model = harness.state_mut().model_mut();
    model.click_on_model(&edge, Some("line"), DVec2::ZERO, &[], false);
    settle(&mut harness);
    assert_eq!(definition(&mut harness, &part, &first), before);

    harness.state_mut().model_mut().exit_sketch(true);
    settle(&mut harness);
    assert_eq!(bodies(&harness), Some(1), "rolled forward again");
    let _ = std::fs::remove_dir_all(&folder);
}

/// #685: on a plane the corner does not lie in, the corner still takes the pointer where it
/// falls on the plane, and the line is tied to it.
#[test]
fn a_line_drawn_on_a_corner_off_the_plane_is_tied_to_it() {
    let Some((mut harness, folder, _)) = open_on_top("off-plane") else {
        return;
    };
    // Leave the face's sketch and open one on a datum square to it.
    press(&mut harness, Role::Button, "Exit Sketch");
    settle(&mut harness);
    let part = harness
        .state()
        .model()
        .display
        .as_ref()
        .expect("built")
        .bodies[0]
        .part
        .clone();
    harness
        .state_mut()
        .model_mut()
        .sketch_on(&part, serde_json::json!({"datum": "XZ"}));
    settle(&mut harness);
    let (off, plane_corners): (DVec2, Vec<DVec2>) = {
        let model = harness.state().model();
        let plane = model.sketch.editor.as_ref().expect("open").plane;
        let display = model.display.as_ref().expect("built");
        let all: Vec<(DVec2, f64)> = display.bodies[0]
            .vertices
            .iter()
            .map(|(_, p)| glam::DVec3::from_array(*p) - plane.origin)
            .map(|p| {
                (
                    DVec2::new(p.dot(plane.x), p.dot(plane.y())),
                    p.dot(plane.normal).abs(),
                )
            })
            .collect();
        let flat: Vec<DVec2> = all
            .iter()
            .filter(|(_, off)| *off < 1e-6)
            .map(|(at, _)| *at)
            .collect();
        let off = all
            .iter()
            .filter(|(at, off)| *off > 1.0 && flat.iter().all(|f| f.distance(*at) > 1.0))
            .map(|(at, _)| *at)
            .next()
            .unwrap_or_else(|| panic!("a corner that only projects: {all:?}"));
        (off, flat)
    };
    let (part, sketch_id) = open_sketch(&harness);
    press(&mut harness, Role::Button, "Line");
    click_at(&mut harness, off.x + 0.3, off.y - 0.2);
    click_at(&mut harness, off.x + 0.3, off.y + 20.0);
    let stored = definition(&mut harness, &part, &sketch_id);
    let entities = stored["entities"].as_array().expect("entities");
    assert!(
        entities.iter().any(|e| e.get("reference").is_some()),
        "{stored} {plane_corners:?}"
    );
    let start = entities
        .iter()
        .find_map(|e| e.get("line"))
        .expect("the line");
    let (x, y) = (
        start["from"][0].as_f64().expect("x"),
        start["from"][1].as_f64().expect("y"),
    );
    assert!(
        (x - off.x).abs() < 1e-6 && (y - off.y).abs() < 1e-6,
        "{x} {y} against {off:?}"
    );
    let _ = std::fs::remove_dir_all(&folder);
}
