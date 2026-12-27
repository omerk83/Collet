//! Assembly STEP export keeps the tree: one product per part, one occurrence per copy. Skipped
//! without OpenCASCADE unless `COLLET_REQUIRE_KERNELS` names it.
#![allow(clippy::unwrap_used)]

use collet_app_core::{Actor, KernelChoice, Session};
use collet_core::DocId;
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

fn insert(session: &mut Session, assembly: &str, document: &str, x: f64) {
    run(
        session,
        "component.insert",
        json!({"assembly": assembly, "document": document,
               "pose": {"position": [x, 0.0, 0.0], "rotation": [1.0, 0.0, 0.0, 0.0]}}),
    );
}

#[test]
fn a_step_assembly_keeps_names_copies_and_sub_assemblies() {
    let dir = std::env::temp_dir().join(format!(
        "collet-asm-step-{}",
        collet_core::IdSource::suffix(&mut collet_core::RandomIds)
    ));
    let mut session = Session::create(&dir, "Rack").expect("creates");
    if session.use_kernel(KernelChoice::Occt).is_err() {
        let required = std::env::var("COLLET_REQUIRE_KERNELS").unwrap_or_default();
        assert!(!required.split(',').any(|k| k.trim() == "occt"));
        eprintln!("skipped: this build has no OpenCASCADE kernel");
        return;
    }
    let (base, _) = plate(&mut session, "BasePlate", "5 mm", None);
    let (shelf, _) = plate(&mut session, "ShelfPlate", "3 mm", None);
    let pair = id(&run(
        &mut session,
        "assembly.create",
        json!({"name": "ShelfPair"}),
    ));
    insert(&mut session, &pair, &shelf, 0.0);
    insert(&mut session, &pair, &shelf, 50.0);
    let rack = id(&run(
        &mut session,
        "assembly.create",
        json!({"name": "RackTop"}),
    ));
    insert(&mut session, &rack, &base, 0.0);
    insert(&mut session, &rack, &pair, 100.0);
    insert(&mut session, &rack, &pair, 300.0);

    let asm: DocId = rack.parse().unwrap();
    let text = String::from_utf8(session.assembly_step(&asm).unwrap()).unwrap();
    for name in ["BasePlate", "ShelfPlate", "ShelfPair", "RackTop"] {
        assert!(text.contains(&format!("PRODUCT('{name}'")), "{name}");
    }
    // Each product once: two parts, the pair and the top; base, two pairs and two shelves
    // are occurrences.
    assert_eq!(text.matches("PRODUCT(").count(), 4, "{text}");
    assert_eq!(text.matches("NEXT_ASSEMBLY_USAGE_OCCURRENCE(").count(), 5);
    // Read back: every copy is there, in its place.
    let back = id(&run(&mut session, "part.create", json!({"name": "Back"})));
    run(
        &mut session,
        "part.import_step",
        json!({"part": back, "content": text}),
    );
    let report = session.rebuild();
    let parts = report["parts"].as_array().unwrap();
    let bodies = parts.iter().find(|p| p["id"] == json!(back)).unwrap()["bodies"]
        .as_array()
        .unwrap()
        .clone();
    let volumes: f64 = bodies.iter().map(|b| b["volume"].as_f64().unwrap()).sum();
    // The base and four shelves.
    assert_eq!(bodies.len(), 5);
    assert!(
        (volumes - (6000.0 + 4.0 * 3600.0)).abs() < 1e-6,
        "{volumes}"
    );
    // The farthest shelf: the second pair at 300, its second shelf 50 on, 40 wide.
    let shown = session.display();
    let reach = shown
        .bodies
        .iter()
        .filter(|b| b.part == back)
        .flat_map(|b| &b.vertices)
        .map(|(_, point)| point[0])
        .fold(0.0, f64::max);
    assert!((reach - 390.0).abs() < 1e-6, "{reach}");
}

#[test]
fn a_mirrored_part_with_its_origin_at_a_corner_lands_on_the_mirror_image() {
    let dir = std::env::temp_dir().join(format!(
        "collet-mirror-{}",
        collet_core::IdSource::suffix(&mut collet_core::RandomIds)
    ));
    let mut session = Session::create(&dir, "Mirror").expect("creates");
    if session.use_kernel(KernelChoice::Occt).is_err() {
        let required = std::env::var("COLLET_REQUIRE_KERNELS").unwrap_or_default();
        assert!(!required.contains("occt"), "occt is required");
        return;
    }
    let (part, _) = plate(&mut session, "Plate", "8 mm", None);
    let assembly = id(&run(
        &mut session,
        "assembly.create",
        json!({"name": "Pair"}),
    ));
    let seed = id(&run(
        &mut session,
        "component.insert",
        json!({"assembly": assembly, "document": part,
               "pose": {"position": [10.0, 10.0, 5.0], "rotation": [1.0, 0.0, 0.0, 0.0]}}),
    ));
    run(
        &mut session,
        "component.pattern",
        json!({"assembly": assembly, "components": [seed], "shape": {
            "kind": "mirror", "point": [0.0, 0.0, 0.0], "normal": [1.0, 0.0, 0.0],
            "flip": 0}}),
    );
    let got = run(&mut session, "assembly.get", json!({"assembly": assembly}));
    // The 40 mm plate fills x 10 to 50, so its mirror image starts at -50.
    let x = got["components"][1]["pose"]["position"][0].as_f64();
    assert_eq!(x, Some(-50.0), "{got}");
}
