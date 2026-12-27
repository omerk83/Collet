//! In-context references (ADR-0052): a hole that follows a neighbour's hole. Skipped without
//! OpenCASCADE unless `COLLET_REQUIRE_KERNELS` names it.
#![allow(clippy::unwrap_used)]

use std::f64::consts::PI;

use collet_app_core::measure::Shape;
use collet_app_core::{Actor, KernelChoice, Session};
use collet_core::{ComponentId, DocId};
use collet_doc::external::CapturedShape;
use collet_kernel_api::Surface;
use serde_json::{Value, json};

fn run(session: &mut Session, command: &str, params: Value) -> Value {
    session
        .run(Actor::Cli, command, params.clone())
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

fn id(value: &Value) -> String {
    value["id"].as_str().expect("id").to_owned()
}

/// A part that is a 40 x 30 plate of `thick`, with a circle of radius 4 at `hole` if given.
/// Returns the part and its sketch.
fn plate(
    session: &mut Session,
    name: &str,
    thick: &str,
    hole: Option<[f64; 2]>,
) -> (String, String) {
    let part = id(&run(session, "part.create", json!({"name": name})));
    let corners = [[0.0, 0.0], [40.0, 0.0], [40.0, 30.0], [0.0, 30.0]];
    let mut entities: Vec<Value> = (0..4)
        .map(|i| json!({"id": format!("e_r{i}"), "line": {"from": corners[i], "to": corners[(i + 1) % 4]}}))
        .collect();
    if let Some(center) = hole {
        entities.push(json!({"id": "e_o", "circle": {"center": center, "radius": 4.0}}));
    }
    let sketch = id(&run(
        session,
        "feature.create",
        json!({"part": part, "type": "builtin/sketch",
               "definition": {"plane": {"datum": "XY"}, "entities": entities}}),
    ));
    run(
        session,
        "feature.create",
        json!({"part": part, "type": "builtin/extrude",
               "definition": {"profile": {"sketch": sketch}, "depth": thick, "operation": "new"}}),
    );
    (part, sketch)
}

/// Where the axis of the only cylinder of `part` stands, and the part's volume.
fn drilled_at(session: &mut Session, part: &str) -> (f64, [f64; 2]) {
    let report = session.rebuild();
    let found = report["parts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == json!(part))
        .unwrap();
    for feature in found["features"].as_array().unwrap() {
        assert_eq!(feature["status"], json!("built"), "{feature}");
    }
    let volume = found["bodies"][0]["volume"].as_f64().unwrap();
    let shown = session.display();
    let axis = shown
        .bodies
        .iter()
        .filter(|b| b.part == part)
        .flat_map(|b| &b.faces)
        .find_map(|f| match &f.shape {
            Shape::Face {
                surface: Surface::Cylinder { origin, .. },
                ..
            } => Some([origin[0], origin[1]]),
            _ => None,
        })
        .expect("a hole");
    (volume, axis)
}

#[test]
fn a_hole_follows_the_neighbours_hole() {
    let dir = std::env::temp_dir().join(format!(
        "collet-context-{}",
        collet_core::IdSource::suffix(&mut collet_core::RandomIds)
    ));
    let mut session = Session::create(&dir, "Stack").expect("creates");
    if session.use_kernel(KernelChoice::Occt).is_err() {
        let required = std::env::var("COLLET_REQUIRE_KERNELS").unwrap_or_default();
        assert!(!required.split(',').any(|k| k.trim() == "occt"));
        eprintln!("skipped: this build has no OpenCASCADE kernel");
        return;
    }
    let (base, base_sketch) = plate(&mut session, "Base", "5 mm", Some([12.0, 15.0]));
    let (lid, _) = plate(&mut session, "Lid", "3 mm", None);
    let assembly = id(&run(
        &mut session,
        "assembly.create",
        json!({"name": "Stack"}),
    ));
    let low = id(&run(
        &mut session,
        "component.insert",
        json!({"assembly": assembly, "document": base}),
    ));
    // The lid sits 10 up and 5 along, so its own coordinates differ from the base's.
    let up = id(&run(
        &mut session,
        "component.insert",
        json!({"assembly": assembly, "document": lid,
               "pose": {"position": [5.0, 0.0, 10.0], "rotation": [1.0, 0.0, 0.0, 0.0]}}),
    ));
    let asm: DocId = assembly.parse().unwrap();
    let own: Vec<ComponentId> = vec![up.parse().unwrap()];
    let other: Vec<ComponentId> = vec![low.parse().unwrap()];

    // The circle of the base's hole on its top face.
    let shown = session.assembly_display(&asm).unwrap();
    let element = shown
        .state
        .instances
        .iter()
        .zip(&shown.bodies)
        .find(|(i, _)| i.path == other)
        .unwrap()
        .1[0]
        .edges
        .iter()
        .map(|e| e.reference.clone())
        .find(|reference| {
            matches!(
                session.context_shape(&asm, &own, &other, reference),
                Ok(CapturedShape::Circle { center, .. }) if (center[2] + 5.0).abs() < 1e-9
            )
        })
        .expect("the rim of the hole");
    let shape = session.context_shape(&asm, &own, &other, &element).unwrap();

    let sketch = id(&run(
        &mut session,
        "feature.create",
        json!({"part": lid, "type": "builtin/sketch",
               "definition": {"plane": {"datum": "XY"}, "entities": []}}),
    ));
    let added = run(
        &mut session,
        "sketch.add_external_reference",
        json!({"part": lid, "sketch": sketch, "kind": "point", "reference": {
            "assembly": assembly, "own": own, "component": other,
            "element": element, "shape": shape,
        }}),
    );
    let point = added["entity"].as_str().unwrap().to_owned();
    run(
        &mut session,
        "feature.create",
        json!({"part": lid, "type": "builtin/hole",
               "definition": {"points": {"sketch": sketch}, "flip": "yes"}}),
    );

    let drilled = PI * 3.3 * 3.3 * 3.0;
    let near = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-6;
    let (volume, axis) = drilled_at(&mut session, &lid);
    assert!((volume - (3600.0 - drilled)).abs() < 1e-6, "{volume}");
    assert!(near(axis, [7.0, 15.0]), "{axis:?}");

    // The base's hole moves; the lid keeps its own until it is updated.
    run(
        &mut session,
        "sketch.move",
        json!({"part": base, "sketch": base_sketch, "entities": [{"id": "e_o", "circle": {"center": [20.0, 10.0], "radius": 4.0}}]}),
    );
    assert!((drilled_at(&mut session, &lid).1[0] - 7.0).abs() < 1e-6);
    let part = |session: &Session| {
        let lid: DocId = lid.parse().unwrap();
        session
            .bus()
            .committed()
            .project
            .part(&lid)
            .unwrap()
            .clone()
    };
    let now = part(&session);
    let found = session.context_updates(&asm, &now).unwrap();
    assert_eq!((found.updates.len(), found.lost.len()), (1, 0), "{found:?}");
    run(
        &mut session,
        "sketch.update_external_references",
        json!({"part": lid, "updates": found.updates}),
    );
    let (volume, axis) = drilled_at(&mut session, &lid);
    assert!((volume - (3600.0 - drilled)).abs() < 1e-6, "{volume}");
    assert!(near(axis, [15.0, 10.0]), "{axis:?}");
    let now = part(&session);
    assert!(
        session
            .context_updates(&asm, &now)
            .unwrap()
            .updates
            .is_empty()
    );

    // Locked, it stays.
    run(
        &mut session,
        "sketch.set_external_reference",
        json!({"part": lid, "sketch": sketch, "entity": point, "action": "lock"}),
    );
    run(
        &mut session,
        "sketch.move",
        json!({"part": base, "sketch": base_sketch, "entities": [{"id": "e_o", "circle": {"center": [22.0, 10.0], "radius": 4.0}}]}),
    );
    let now = part(&session);
    assert!(
        session
            .context_updates(&asm, &now)
            .unwrap()
            .updates
            .is_empty()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// The volume of `part` and the heights of its lowest and highest flat faces, after a rebuild.
fn heights(session: &mut Session, part: &str) -> (f64, f64, f64) {
    let report = session.rebuild();
    let found = report["parts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == json!(part))
        .unwrap();
    for feature in found["features"].as_array().unwrap() {
        assert_eq!(feature["status"], json!("built"), "{feature}");
    }
    let volume = found["bodies"][0]["volume"].as_f64().unwrap();
    let z: Vec<f64> = session
        .display()
        .bodies
        .iter()
        .filter(|b| b.part == part)
        .flat_map(|b| &b.faces)
        .filter_map(|f| match &f.shape {
            Shape::Face {
                surface: Surface::Plane { .. },
                point,
                ..
            } => Some(point[2]),
            _ => None,
        })
        .collect();
    let low = z.iter().copied().fold(f64::MAX, f64::min);
    let high = z.iter().copied().fold(f64::MIN, f64::max);
    (volume, low, high)
}

#[test]
fn a_sketch_on_a_neighbours_face_follows_it() {
    let dir = std::env::temp_dir().join(format!(
        "collet-context-face-{}",
        collet_core::IdSource::suffix(&mut collet_core::RandomIds)
    ));
    let mut session = Session::create(&dir, "Boss").expect("creates");
    if session.use_kernel(KernelChoice::Occt).is_err() {
        let required = std::env::var("COLLET_REQUIRE_KERNELS").unwrap_or_default();
        assert!(!required.split(',').any(|k| k.trim() == "occt"));
        eprintln!("skipped: this build has no OpenCASCADE kernel");
        return;
    }
    let (base, _) = plate(&mut session, "Base", "5 mm", None);
    let top = id(&run(&mut session, "part.create", json!({"name": "Boss"})));
    let assembly = id(&run(
        &mut session,
        "assembly.create",
        json!({"name": "Stack"}),
    ));
    let low = id(&run(
        &mut session,
        "component.insert",
        json!({"assembly": assembly, "document": base}),
    ));
    let up = id(&run(
        &mut session,
        "component.insert",
        json!({"assembly": assembly, "document": top,
               "pose": {"position": [0.0, 0.0, 2.0], "rotation": [1.0, 0.0, 0.0, 0.0]}}),
    ));
    let asm: DocId = assembly.parse().unwrap();
    let own: Vec<ComponentId> = vec![up.parse().unwrap()];
    let other: Vec<ComponentId> = vec![low.parse().unwrap()];

    // The base's top face: the flat one whose points are highest.
    let display = session.assembly_display(&asm).unwrap();
    let at = display
        .state
        .instances
        .iter()
        .position(|i| i.path == other)
        .unwrap();
    let element = display.bodies[at]
        .iter()
        .flat_map(|b| &b.faces)
        .find(|f| {
            matches!(&f.shape, Shape::Face { surface: Surface::Plane { normal, .. }, .. }
                if normal[2] > 0.9)
        })
        .map(|f| json!({"face": f.reference["face"]}))
        .expect("a top face");

    let shape = session.context_shape(&asm, &own, &other, &element).unwrap();
    let CapturedShape::Plane { origin, normal } = shape else {
        panic!("{shape:?}");
    };
    // The base's top is at 5, and this part sits at 2: 3 up in its own coordinates.
    assert!((origin[2] - 3.0).abs() < 1e-9 && (normal[2] - 1.0).abs() < 1e-9);

    let reference = json!({"assembly": assembly, "own": own, "component": other,
                           "element": element, "shape": shape});
    let sketch = id(&run(
        &mut session,
        "feature.create",
        json!({"part": top, "type": "builtin/sketch",
               "definition": {"plane": {"external": reference},
                              "entities": [{"id": "e_o", "circle":
                                            {"center": [10.0, 10.0], "radius": 2.0}}]}}),
    ));
    run(
        &mut session,
        "feature.create",
        json!({"part": top, "type": "builtin/extrude",
               "definition": {"profile": {"sketch": sketch}, "depth": "4 mm",
                              "operation": "new"}}),
    );
    let (volume, z0, z1) = heights(&mut session, &top);
    assert!((volume - 16.0 * PI).abs() < 1e-6, "{volume}");
    assert!(
        (z0 - 3.0).abs() < 1e-9 && (z1 - 7.0).abs() < 1e-9,
        "{z0} {z1}"
    );

    // The boss part moves down: the face is now higher in its coordinates.
    run(
        &mut session,
        "component.move",
        json!({"assembly": assembly, "poses": {up.clone():
               {"position": [0.0, 0.0, -1.0], "rotation": [1.0, 0.0, 0.0, 0.0]}}}),
    );
    let update = |session: &mut Session| {
        let part = session
            .working_snapshot()
            .project
            .part(&top.parse::<DocId>().unwrap())
            .unwrap()
            .clone();
        session.context_updates(&asm, &part).unwrap()
    };
    let moved = update(&mut session);
    assert!(moved.lost_planes.is_empty(), "{:?}", moved.lost_planes);
    assert_eq!(moved.updates.len(), 1);

    // Locked, it is left; unlocked, it follows.
    run(
        &mut session,
        "sketch.set_external_reference",
        json!({"part": top, "sketch": sketch, "action": "lock"}),
    );
    assert!(update(&mut session).updates.is_empty());
    run(
        &mut session,
        "sketch.set_external_reference",
        json!({"part": top, "sketch": sketch, "action": "unlock"}),
    );
    let moved = update(&mut session);
    run(
        &mut session,
        "sketch.update_external_references",
        json!({"part": top, "updates": moved.updates}),
    );
    let (volume, z0, z1) = heights(&mut session, &top);
    assert!((volume - 16.0 * PI).abs() < 1e-6, "{volume}");
    assert!(
        (z0 - 6.0).abs() < 1e-9 && (z1 - 10.0).abs() < 1e-9,
        "{z0} {z1}"
    );
}
