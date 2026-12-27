//! Materials and appearances (ADR-0040): mass against hand calculation, the colour each face
//! is drawn in, and the file.
//!
//! Needs OpenCASCADE. Skipped without it unless `COLLET_REQUIRE_KERNELS` names it.
#![allow(clippy::unwrap_used)]

use collet_app_core::{KernelChoice, Session};
use collet_commands::Actor;
use serde_json::{Value, json};

fn close(value: &Value, wanted: f64) {
    let got = value.as_f64().unwrap();
    assert!((got - wanted).abs() < 1e-6, "{got} against {wanted}");
}

fn run(session: &mut Session, command: &str, params: Value) -> Value {
    session
        .run(Actor::Cli, command, params)
        .unwrap_or_else(|e| panic!("{command}: {e}"))
}

/// A 10 mm cube with its corner at (x, 0, 0), as a new body.
fn cube(session: &mut Session, part: &Value, x: f64) -> Value {
    let corners = [[x, 0.0], [x + 10.0, 0.0], [x + 10.0, 10.0], [x, 10.0]];
    let lines: Vec<Value> = (0..4)
        .map(|i| {
            json!({"id": format!("e_a{}", i + 1),
                   "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
        })
        .collect();
    let sketch = run(
        session,
        "feature.create",
        json!({"part": part, "type": "builtin/sketch",
               "definition": {"plane": {"datum": "XY"}, "entities": lines}}),
    );
    run(
        session,
        "feature.create",
        json!({"part": part, "type": "builtin/extrude",
               "definition": {"profile": {"sketch": sketch["id"]}, "depth": "10 mm",
                              "operation": "new"}}),
    )["id"]
        .clone()
}

#[test]
fn mass_and_colours_follow_materials_and_appearances() {
    let dir = std::env::temp_dir().join(format!("collet-materials-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut session = Session::create(&dir, "Mat").unwrap();
    if session.use_kernel(KernelChoice::Occt).is_err() {
        let required = std::env::var("COLLET_REQUIRE_KERNELS").unwrap_or_default();
        assert!(!required.split(',').any(|k| k.trim() == "occt"));
        eprintln!("skipped: this build has no OpenCASCADE kernel");
        return;
    }
    let part = run(&mut session, "part.create", json!({"name": "Pair"}))["id"].clone();
    cube(&mut session, &part, 0.0);
    let second = cube(&mut session, &part, 20.0);

    // Without a material: PLA, 1.24 g per cube.
    let report = session.rebuild();
    close(&report["parts"][0]["mass_properties"]["mass"], 2.48);

    // The part in aluminium 6061 (2.70), the second cube in stainless 304 (8.00).
    run(
        &mut session,
        "material.set",
        json!({"part": part, "name": "Aluminium 6061-T6"}),
    );
    run(
        &mut session,
        "material.set",
        json!({"part": part, "feature": second, "name": "stainless steel 304"}),
    );
    run(
        &mut session,
        "requirement.add",
        json!({"part": part, "name": "Light", "kind": "mass_below", "limit": 10.0}),
    );
    let report = session.rebuild();
    let mass = &report["parts"][0]["mass_properties"];
    close(&mass["mass"], 2.7 + 8.0);
    close(&mass["volume"], 2000.0);
    close(&mass["density"], 5.35);
    // Centres at x = 5 and x = 25.
    let centre = (2.7 * 5.0 + 8.0 * 25.0) / 10.7;
    close(&mass["centre_of_mass"][0], centre);
    close(&mass["centre_of_mass"][1], 5.0);
    // A cube's own inertia is m a²/6; about the common centre the offsets add in y and z.
    let own = (2.7 + 8.0) * 100.0 / 6.0;
    let offsets = 2.7 * (5.0 - centre).powi(2) + 8.0 * (25.0 - centre).powi(2);
    close(&mass["inertia_at_centre"][0], own);
    close(&mass["inertia_at_centre"][1], own + offsets);
    close(&mass["inertia_at_centre"][2], own + offsets);
    let light = &report["parts"][0]["requirements"][0];
    close(&light["measured"], 10.7);
    assert_eq!(light["passed"], false);

    // A custom density, and a name that is not in the library without one.
    run(
        &mut session,
        "material.set",
        json!({"part": part, "name": "Printed", "density": 1.0}),
    );
    close(
        &session.rebuild()["parts"][0]["mass_properties"]["mass"],
        1.0 + 8.0,
    );
    for bad in [
        json!({"part": part, "name": "Unobtainium"}),
        json!({"part": part, "name": "X", "density": -1.0}),
        json!({"part": part, "density": 2.0}),
    ] {
        assert!(session.run(Actor::Cli, "material.set", bad).is_err());
    }

    // Colours: part, then the second cube's body, then a feature, then one face.
    let colour = |hex: &str| collet_app_core::parse_colour(hex).unwrap();
    run(
        &mut session,
        "appearance.set",
        json!({"part": part, "color": "#111111"}),
    );
    run(
        &mut session,
        "body.set_appearance",
        json!({"part": part, "feature": second, "color": "#222222"}),
    );
    run(
        &mut session,
        "appearance.set",
        json!({"part": part, "feature": second, "color": "#333333"}),
    );
    let display = session.display();
    assert_eq!(display.bodies[0].colour, Some(colour("#111111")));
    assert!(display.bodies[0].face_colours.is_empty());
    assert_eq!(display.bodies[1].colour, Some(colour("#222222")));
    let faces = &display.bodies[1].face_colours;
    assert!(faces.iter().all(|c| *c == Some(colour("#333333"))));
    let top = display.bodies[1]
        .faces
        .iter()
        .find(|f| f.name.contains("cap-end"))
        .unwrap()
        .name
        .clone();
    run(
        &mut session,
        "appearance.set",
        json!({"part": part, "face": top, "color": "#444444"}),
    );
    let display = session.display();
    let body = &display.bodies[1];
    for (face, drawn) in body.faces.iter().zip(&body.face_colours) {
        let wanted = if face.name == top {
            "#444444"
        } else {
            "#333333"
        };
        assert_eq!(*drawn, Some(colour(wanted)), "{}", face.name);
    }

    // The file keeps all of it, and saving again changes nothing.
    session.save().unwrap();
    assert!(session.save().unwrap().written.is_empty());
    drop(session);
    let mut session = Session::open(&dir).unwrap();
    session.use_kernel(KernelChoice::Occt).unwrap();
    close(
        &session.rebuild()["parts"][0]["mass_properties"]["mass"],
        9.0,
    );
    assert_eq!(session.display().bodies[1].colour, Some(colour("#222222")));
}

#[test]
fn properties_follow_parameters_and_a_template_starts_a_new_part() {
    let dir = std::env::temp_dir().join(format!("collet-properties-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut session = Session::create(&dir, "Props").unwrap();
    session.use_kernel(KernelChoice::Mock).unwrap();
    let part = run(&mut session, "part.create", json!({"name": "A"}))["id"].clone();
    run(
        &mut session,
        "parameter.set",
        json!({"part": part, "name": "wall", "expr": "3 mm"}),
    );
    run(
        &mut session,
        "material.set",
        json!({"part": part, "name": "PETG"}),
    );
    for (name, value, kind) in [
        ("Part number", "BR-001", "text"),
        ("Twice the wall", "=2 * wall", "text"),
        ("Released", "no", "yes_no"),
        ("Drawn", "2026-12-23", "date"),
        ("Broken", "=nothing + 1", "number"),
    ] {
        run(
            &mut session,
            "property.set",
            json!({"part": part, "name": name, "value": value, "type": kind}),
        );
    }
    for bad in [
        json!({"part": part, "name": "x", "value": "maybe", "type": "yes_no"}),
        json!({"part": part, "name": "x", "value": "23/12/2026", "type": "date"}),
        json!({"part": part, "name": "x", "value": "ten", "type": "number"}),
        json!({"part": part, "name": "x", "value": "1", "type": "colour"}),
    ] {
        assert!(session.run(Actor::Cli, "property.set", bad).is_err());
    }
    // The same name changes the property instead of adding another.
    run(
        &mut session,
        "property.set",
        json!({"part": part, "name": "Part number", "value": "BR-002"}),
    );
    let report = session.rebuild();
    let rows = report["parts"][0]["properties"].as_array().unwrap();
    assert_eq!(rows.len(), 5);
    assert_eq!(rows[0]["shown"], "BR-002");
    assert_eq!(rows[1]["shown"], "6 mm");
    assert!(rows[4]["error"].is_string());
    run(
        &mut session,
        "property.delete",
        json!({"part": part, "name": "Broken"}),
    );

    // The template carries the settings, not the ids.
    let template = run(&mut session, "part.template", json!({"part": part}))["template"].clone();
    let new = run(
        &mut session,
        "part.create",
        json!({"name": "B", "template": template}),
    )["id"]
        .clone();
    let again = run(&mut session, "part.template", json!({"part": new}))["template"].clone();
    assert_eq!(again, template);
    let report = session.rebuild();
    assert_eq!(report["parts"][1]["material"], "PETG");
    assert_eq!(report["parts"][1]["properties"][1]["shown"], "6 mm");

    session.save().unwrap();
    assert!(session.save().unwrap().written.is_empty());
    drop(session);
    let mut session = Session::open(&dir).unwrap();
    session.use_kernel(KernelChoice::Mock).unwrap();
    let report = session.rebuild();
    assert_eq!(report["parts"][0]["properties"][0]["shown"], "BR-002");
}
