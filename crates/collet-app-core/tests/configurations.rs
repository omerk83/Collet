//! Configurations (ADR-0039): ten variants of one part rebuild with volumes and masses against
//! closed forms, switching changes no file, and the values survive saving and undo.
//!
//! The geometry needs OpenCASCADE. Skipped without it unless `COLLET_REQUIRE_KERNELS` names it.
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

fn refused(session: &mut Session, command: &str, params: Value) -> String {
    let before = session.bus().digest().to_owned();
    let error = session.run(Actor::Cli, command, params).expect_err(command);
    assert_eq!(
        session.bus().digest(),
        before,
        "{command} changed something"
    );
    error.to_string()
}

#[test]
fn ten_configurations_rebuild() {
    let dir = std::env::temp_dir().join(format!("collet-configs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut session = Session::create(&dir, "Cfg").unwrap();
    if session.use_kernel(KernelChoice::Occt).is_err() {
        let required = std::env::var("COLLET_REQUIRE_KERNELS").unwrap_or_default();
        assert!(!required.split(',').any(|k| k.trim() == "occt"));
        eprintln!("skipped: this build has no OpenCASCADE kernel");
        return;
    }
    let part = run(&mut session, "part.create", json!({"name": "Block"}))["id"].clone();
    // A 10 x 10 square, its width a driving dimension, extruded 10 mm.
    let corners = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
    let lines: Vec<Value> = (0..4)
        .map(|i| {
            json!({"id": format!("e_a{}", i + 1),
                   "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
        })
        .collect();
    let dimension = "c_width";
    let sketch = run(
        &mut session,
        "feature.create",
        json!({"part": part, "type": "builtin/sketch",
               "definition": {"plane": {"datum": "XY"}, "entities": lines,
                   "constraints": [
                       {"id": "c_c1", "coincident": ["e_a1.end", "e_a2.start"]},
                       {"id": "c_c2", "coincident": ["e_a2.end", "e_a3.start"]},
                       {"id": "c_c3", "coincident": ["e_a3.end", "e_a4.start"]},
                       {"id": "c_c4", "coincident": ["e_a4.end", "e_a1.start"]},
                       {"id": "c_h1", "horizontal": ["e_a1.start", "e_a1.end"]},
                       {"id": "c_v2", "vertical": ["e_a2.start", "e_a2.end"]},
                       {"id": "c_h3", "horizontal": ["e_a3.start", "e_a3.end"]},
                       {"id": "c_v4", "vertical": ["e_a4.start", "e_a4.end"]}],
                   "dimensions": [
                       {"id": dimension, "distance": {"of": ["e_a1"]}, "value": "10 mm"}]}}),
    )["id"]
        .clone();
    let extrude = run(
        &mut session,
        "feature.create",
        json!({"part": part, "type": "builtin/extrude",
               "definition": {"profile": {"sketch": sketch}, "depth": "10 mm",
                              "operation": "new"}}),
    )["id"]
        .clone();
    run(
        &mut session,
        "property.set",
        json!({"part": part, "name": "number", "value": "BR-000"}),
    );

    let mut ids = Vec::new();
    for n in 1..=10 {
        let id = run(
            &mut session,
            "configuration.create",
            json!({"part": part, "name": format!("Depth {n}")}),
        )["id"]
            .clone();
        run(
            &mut session,
            "feature.edit",
            json!({"part": part, "id": extrude, "configuration": id,
                   "set": {"depth": format!("{n} mm")}}),
        );
        ids.push(id);
    }
    let last = ids[9].clone();
    run(
        &mut session,
        "feature.edit",
        json!({"part": part, "id": sketch, "configuration": last,
               "dimensions": {(dimension): "20 mm"}}),
    );
    run(
        &mut session,
        "material.set",
        json!({"part": part, "name": "Aluminium 6061-T6", "configuration": last}),
    );
    run(
        &mut session,
        "property.set",
        json!({"part": part, "name": "number", "value": "BR-010", "configuration": last}),
    );
    session.save().unwrap();

    // Each configuration builds its own block: width x 10 x n.
    for (i, id) in ids.iter().enumerate() {
        run(
            &mut session,
            "configuration.activate",
            json!({"part": part, "id": id}),
        );
        let report = session.rebuild();
        let built = &report["parts"][0];
        assert_eq!(built["clean"], true, "{built}");
        assert_eq!(built["configuration"]["problems"], json!([]));
        let n = (i + 1) as f64;
        let width = if i == 9 { 20.0 } else { 10.0 };
        close(&built["bodies"][0]["volume"], width * 10.0 * n);
        let density = if i == 9 { 2.7 } else { 1.24 };
        close(
            &built["mass_properties"]["mass"],
            width * 10.0 * n * density * 1e-3,
        );
    }
    let report = session.rebuild();
    assert_eq!(report["parts"][0]["properties"][0]["value"], "BR-010");

    // Back to Default: the part as it is, and no file was changed by switching.
    run(
        &mut session,
        "configuration.activate",
        json!({"part": part}),
    );
    let report = session.rebuild();
    close(&report["parts"][0]["bodies"][0]["volume"], 1000.0);
    assert_eq!(report["parts"][0]["properties"][0]["value"], "BR-000");
    assert!(session.matches_disk().unwrap());

    // Suppression in one configuration only.
    run(
        &mut session,
        "feature.suppress",
        json!({"part": part, "id": extrude, "suppressed": true, "configuration": ids[0]}),
    );
    run(
        &mut session,
        "configuration.activate",
        json!({"part": part, "id": ids[0]}),
    );
    assert_eq!(session.rebuild()["parts"][0]["bodies"], json!([]));
    session.undo().unwrap();
    session.undo().unwrap();
    close(
        &session.rebuild()["parts"][0]["bodies"][0]["volume"],
        1000.0,
    );

    // What a configuration cannot do.
    for (command, params) in [
        (
            "configuration.create",
            json!({"part": part, "name": "default"}),
        ),
        (
            "configuration.create",
            json!({"part": part, "name": "depth 1"}),
        ),
        (
            "feature.edit",
            json!({"part": part, "id": extrude, "configuration": ids[0],
                   "set": {"operation": "sideways"}}),
        ),
        (
            "feature.edit",
            json!({"part": part, "id": sketch, "configuration": ids[0],
                   "dimensions": {"c_nothing": "1 mm"}}),
        ),
        (
            "feature.edit",
            json!({"part": part, "id": extrude, "dimensions": {}}),
        ),
        ("feature.suppress", json!({"part": part, "id": extrude})),
        (
            "property.set",
            json!({"part": part, "name": "new", "value": "x", "configuration": ids[0]}),
        ),
    ] {
        refused(&mut session, command, params);
    }

    // A deleted feature's values stay in the file, are ignored and are reported.
    run(
        &mut session,
        "feature.delete",
        json!({"part": part, "id": extrude}),
    );
    let list = run(&mut session, "configuration.list", json!({"part": part}));
    assert_eq!(list["configurations"].as_array().unwrap().len(), 10);
    assert!(
        list["configurations"][0]["problems"][0]
            .as_str()
            .unwrap()
            .contains("no longer exists")
    );

    // Save, reopen: the same files, and a part opens in Default.
    session.save().unwrap();
    drop(session);
    let mut session = Session::open(&dir).unwrap();
    assert!(session.matches_disk().unwrap());
    let again = run(&mut session, "configuration.list", json!({"part": part}));
    assert_eq!(again["configurations"], list["configurations"]);
    assert_eq!(again["active"], Value::Null);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_project_reopens_in_the_configuration_it_was_saved_in() {
    let dir = std::env::temp_dir().join(format!("collet-reopen-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("reopen.colletprt");
    for location in [dir.join("folder"), file] {
        if location.extension().is_none() {
            std::fs::create_dir_all(&location).unwrap();
        }
        let mut session = Session::create(&location, "Cfg").unwrap();
        let part = run(&mut session, "part.create", json!({"name": "Block"}))["id"].clone();
        let id = run(
            &mut session,
            "configuration.create",
            json!({"part": part, "name": "Semi"}),
        )["id"]
            .clone();
        let active = |session: &mut Session| {
            run(session, "configuration.list", json!({"part": part}))["active"].clone()
        };
        run(
            &mut session,
            "configuration.activate",
            json!({"part": part, "id": id}),
        );
        session.save().unwrap();
        drop(session);

        let mut session = Session::open(&location).unwrap();
        assert_eq!(active(&mut session), id);
        assert!(!session.is_dirty());

        // Not saved: recovery brings the switch back with the other changes.
        run(
            &mut session,
            "configuration.activate",
            json!({"part": part}),
        );
        session.save().unwrap();
        run(
            &mut session,
            "configuration.activate",
            json!({"part": part, "id": id}),
        );
        run(
            &mut session,
            "parameter.set",
            json!({"name": "wall", "expr": "2 mm"}),
        );
        drop(session);
        let mut session = Session::open(&location).unwrap();
        assert_eq!(active(&mut session), Value::Null);
        session.recover().unwrap();
        assert_eq!(active(&mut session), id);
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
