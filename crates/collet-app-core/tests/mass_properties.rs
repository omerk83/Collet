//! Mass properties (R10-4): a box and a cylinder against closed forms, to 1e-6 relative.
#![allow(clippy::unwrap_used)]

use std::f64::consts::PI;

use collet_app_core::{KernelChoice, Session};
use collet_commands::Actor;
use serde_json::{Value, json};

fn rel(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-6 * b.abs().max(1.0)
}

fn measure(entities: Value, depth: &str) -> Option<Value> {
    if !KernelChoice::Occt.available() {
        let required = std::env::var("COLLET_REQUIRE_KERNELS").unwrap_or_default();
        assert!(!required.split(',').any(|k| k.trim() == "occt"));
        eprintln!("skipped: no OpenCASCADE kernel");
        return None;
    }
    let dir = std::env::temp_dir().join(format!("collet-mass-{}-{depth}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut session = Session::create(&dir, "Mass").unwrap();
    session.use_kernel(KernelChoice::Occt).unwrap();
    let part = session
        .run(Actor::Cli, "part.create", json!({"name": "P"}))
        .unwrap()["id"]
        .clone();
    let sketch = session
        .run(
            Actor::Cli,
            "feature.create",
            json!({"part": part, "type": "builtin/sketch",
                   "definition": {"plane": {"datum": "XY"}, "entities": entities}}),
        )
        .unwrap();
    session
        .run(
            Actor::Cli,
            "feature.create",
            json!({"part": part, "type": "builtin/extrude",
                   "definition": {"profile": {"sketch": sketch["id"]}, "depth": depth}}),
        )
        .unwrap();
    Some(session.rebuild()["parts"][0]["mass_properties"].clone())
}

#[test]
fn a_box() {
    // 10 x 20 x 30, from the origin. Density 2 g/cm3 = 0.00124 g/mm3.
    let sides: Vec<Value> = [[0, 0, 10, 0], [10, 0, 10, 20], [10, 20, 0, 20], [0, 20, 0, 0]]
        .iter()
        .enumerate()
        .map(|(i, s)| json!({"id": format!("e_a{}", i + 1), "line": {"from": [s[0], s[1]], "to": [s[2], s[3]]}}))
        .collect();
    let Some(m) = measure(json!(sides), "30 mm") else {
        return;
    };
    let v = 6000.0;
    let mass = v * 0.00124;
    assert!(rel(m["volume"].as_f64().unwrap(), v));
    assert!(rel(m["mass"].as_f64().unwrap(), mass));
    let c = &m["centre_of_mass"];
    assert!(rel(c[0].as_f64().unwrap(), 5.0) && rel(c[1].as_f64().unwrap(), 10.0));
    assert!(rel(c[2].as_f64().unwrap(), 15.0));
    let ic = &m["inertia_at_centre"];
    // I = m (b^2 + c^2) / 12 about each axis.
    assert!(rel(ic[0].as_f64().unwrap(), mass * (400.0 + 900.0) / 12.0));
    assert!(rel(ic[1].as_f64().unwrap(), mass * (100.0 + 900.0) / 12.0));
    assert!(rel(ic[2].as_f64().unwrap(), mass * (100.0 + 400.0) / 12.0));
    // Parallel axis to the origin.
    let io = &m["inertia_at_origin"];
    assert!(rel(
        io[0].as_f64().unwrap(),
        mass * ((400.0 + 900.0) / 12.0 + 100.0 + 225.0)
    ));
    // The product of inertia about the origin: xy = -m x y = -m * 5 * 10.
    assert!(rel(io[3].as_f64().unwrap(), -mass * 50.0));
}

#[test]
fn a_cylinder() {
    // Radius 5, height 20, standing on the origin.
    let Some(m) = measure(
        json!([{"id": "e_c1", "circle": {"center": [0, 0], "radius": 5}}]),
        "20 mm",
    ) else {
        return;
    };
    let v = PI * 25.0 * 20.0;
    let mass = v * 0.00124;
    assert!(rel(m["volume"].as_f64().unwrap(), v));
    let ic = &m["inertia_at_centre"];
    assert!(rel(ic[2].as_f64().unwrap(), mass * 25.0 / 2.0));
    assert!(rel(
        ic[0].as_f64().unwrap(),
        mass * (3.0 * 25.0 + 400.0) / 12.0
    ));
}
