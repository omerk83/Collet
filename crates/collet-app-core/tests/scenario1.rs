//! Definition-of-done scenario 1, through commands only: a plate with a through hole and
//! four rounded corners, whose width then changes, and into which a pocket is then inserted
//! before the hole and the fillet. Every reference must stay exact.
//!
//! It runs on OpenCASCADE and on solidcore, each skipped (with a note) in a build without
//! that kernel. The only difference allowed between them is that solidcore's history is
//! derived, so its names are all marked unverified.
#![allow(clippy::unwrap_used)]

use std::f64::consts::PI;

use collet_app_core::{KernelChoice, Modeler, Session};
use collet_commands::Actor;
use collet_kernel_api::shuffle::Shuffled;
use serde_json::{Value, json};

struct Model {
    session: Session,
    part: Value,
    kernel: KernelChoice,
}

impl Model {
    fn new(kernel: KernelChoice) -> Option<Model> {
        let name = kernel.name();
        let dir =
            std::env::temp_dir().join(format!("collet-scenario-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut session = Session::create(&dir, "Scenario").unwrap();
        if session.use_kernel(kernel).is_err() {
            eprintln!("skipped: this build has no `{name}` kernel (see docs/building.md)");
            return None;
        }
        let part = session
            .run(Actor::Cli, "part.create", json!({"name": "Plate"}))
            .unwrap()["id"]
            .clone();
        Some(Model {
            session,
            part,
            kernel,
        })
    }

    fn run(&mut self, command: &str, mut params: Value) -> Value {
        params["part"] = self.part.clone();
        self.session
            .run(Actor::Cli, command, params)
            .unwrap_or_else(|e| panic!("{command}: {e}"))
    }

    fn create(&mut self, kind: &str, definition: Value, before: Option<&str>) -> String {
        self.run(
            "feature.create",
            json!({"type": kind, "definition": definition, "before": before}),
        )["id"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    fn report(&mut self) -> Value {
        self.session.rebuild()["parts"][0].clone()
    }
}

/// A closed rectangle of four lines with the given entity ids, fully constrained by two
/// position dimensions of its first corner and two size dimensions.
fn rectangle(
    ids: [&str; 4],
    at: [f64; 2],
    size: [f64; 2],
    x: &str,
    y: &str,
    w: &str,
    h: &str,
) -> Value {
    let p = [
        at,
        [at[0] + size[0], at[1]],
        [at[0] + size[0], at[1] + size[1]],
        [at[0], at[1] + size[1]],
    ];
    let lines: Vec<Value> = (0..4)
        .map(|i| json!({"id": ids[i], "line": {"from": p[i], "to": p[(i + 1) % 4]}}))
        .collect();
    let mut constraints: Vec<Value> = (0..4)
        .map(|i| {
            json!({"id": format!("c_j{i}"),
                   "coincident": [format!("{}.end", ids[i]), format!("{}.start", ids[(i + 1) % 4])]})
        })
        .collect();
    for (i, rule) in ["horizontal", "vertical", "horizontal", "vertical"]
        .iter()
        .enumerate()
    {
        constraints.push(json!({"id": format!("c_o{i}"), *rule: [ids[i]]}));
    }
    let corner = format!("{}.start", ids[0]);
    let mut dimensions = vec![
        json!({"id": "c_w", "distance": {"of": [ids[0]]}, "value": w}),
        json!({"id": "c_h", "distance": {"of": [ids[1]]}, "value": h}),
    ];
    // A corner on an axis is pinned by a constraint; a distance of zero is not a dimension.
    for (i, (expr, direction)) in [(x, "horizontal"), (y, "vertical")].iter().enumerate() {
        if *expr == "0" {
            let other = if i == 0 { "vertical" } else { "horizontal" };
            constraints.push(json!({"id": format!("c_p{i}"), other: ["origin", corner]}));
        } else {
            dimensions.push(json!({"id": format!("c_p{i}"),
                "distance": {"of": ["origin", corner], "direction": direction}, "value": expr}));
        }
    }
    json!({"entities": lines, "constraints": constraints, "dimensions": dimensions})
}

fn with_plane(mut sketch: Value, plane: Value) -> Value {
    sketch["plane"] = plane;
    sketch
}

fn expected(width: f64, pocket: bool) -> f64 {
    width * 20.0 * 10.0
        - PI * 25.0 * 10.0
        - (4.0 - PI) * 4.0 * 10.0
        - if pocket { 64.0 } else { 0.0 }
}

fn check(model: &mut Model, width: f64, pocket: bool, features: usize) -> Value {
    let report = model.report();
    assert_eq!(report["clean"], json!(true), "{report:#}");
    let statuses: Vec<&str> = report["features"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["status"].as_str().unwrap())
        .collect();
    assert_eq!(statuses, vec!["built"; features], "{report:#}");
    // Every reference resolves exactly: no alias, no split, nothing lost.
    for feature in report["features"].as_array().unwrap() {
        assert!(feature.get("warnings").is_none(), "{feature:#}");
        for reference in feature["references"].as_array().into_iter().flatten() {
            assert_eq!(reference["outcome"], json!("exact"), "{feature:#}");
        }
    }
    let bodies = report["bodies"].as_array().unwrap();
    assert_eq!(bodies.len(), 1);
    let body = &bodies[0];
    let volume = body["volume"].as_f64().unwrap();
    let want = expected(width, pocket);
    assert!(
        (volume - want).abs() < 1e-6,
        "volume {volume}, expected {want}"
    );
    assert_eq!(body["valid"], json!(true));
    // Derived history gives names that work but are marked unverified, every one of them.
    let faces = if pocket { 16 } else { 11 };
    let unverified = match model.kernel {
        KernelChoice::Solidcore => faces,
        _ => 0,
    };
    assert_eq!(body["unverified_names"], json!(unverified), "{body:#}");
    // Six faces of the block, five more for a pocket; the hole and the four fillets.
    let planes = if pocket { 11 } else { 6 };
    assert_eq!(
        body["surfaces"],
        json!({"cylinder": 5, "plane": planes}),
        "{body:#}"
    );
    report
}

#[test]
fn scenario_1_on_opencascade() {
    scenario_1(KernelChoice::Occt);
}

#[test]
fn scenario_1_on_solidcore() {
    scenario_1(KernelChoice::Solidcore);
}

fn scenario_1(kernel: KernelChoice) {
    let Some(mut m) = Model::new(kernel) else {
        return;
    };
    let started = std::time::Instant::now();
    m.run("parameter.set", json!({"name": "width", "expr": "40 mm"}));
    m.run(
        "parameter.set",
        json!({"name": "thickness", "expr": "10 mm"}),
    );

    let s1 = m.create(
        "builtin/sketch",
        with_plane(
            rectangle(
                ["e_a1", "e_a2", "e_a3", "e_a4"],
                [0.0, 0.0],
                [38.0, 21.0],
                "0",
                "0",
                "width",
                "20 mm",
            ),
            json!({"datum": "XY"}),
        ),
        None,
    );
    let e1 = m.create(
        "builtin/extrude",
        json!({"profile": {"sketch": s1}, "depth": "thickness"}),
        None,
    );
    // The hole: a circle on the top face, in the middle, cut through.
    let s2 = m.create(
        "builtin/sketch",
        json!({
            "plane": {"face": format!("{e1}/cap-end")},
            "entities": [{"id": "e_c1", "circle": {"center": [18, 9], "radius": 4}}],
            "dimensions": [
                {"id": "c_x", "distance": {"of": ["origin", "e_c1.center"], "direction": "horizontal"}, "value": "width / 2"},
                {"id": "c_y", "distance": {"of": ["origin", "e_c1.center"], "direction": "vertical"}, "value": "10 mm"},
                {"id": "c_d", "diameter": {"of": ["e_c1"]}, "value": "10 mm"}
            ]
        }),
        None,
    );
    let c1 = m.create(
        "builtin/extrude",
        json!({"profile": {"sketch": s2}, "depth": "thickness + 2 mm",
               "direction": "reverse", "operation": "cut"}),
        None,
    );
    // The four upright edges, each named by the two sides it lies between.
    let corner = |a: &str, b: &str| json!({"edge": {"between": [format!("{e1}/side/{a}"), format!("{e1}/side/{b}")]}});
    let f1 = m.create(
        "builtin/fillet",
        json!({"edges": [corner("e_a1", "e_a2"), corner("e_a2", "e_a3"),
                         corner("e_a3", "e_a4"), corner("e_a4", "e_a1")],
               "radius": "2 mm"}),
        None,
    );
    let first = check(&mut m, 40.0, false, 5);
    let fillet_refs = first["features"][4]["references"].as_array().unwrap().len();
    assert_eq!(fillet_refs, 4);

    // Width 40 -> 60: the hole stays in the middle, the fillets stay on their corners.
    m.run("parameter.set", json!({"name": "width", "expr": "60 mm"}));
    check(&mut m, 60.0, false, 5);

    // A pocket in the front wall, inserted before the hole and the fillet: 8 wide, 4 high,
    // 2 deep, in the middle of the wall. Topology and the kernel's numbering change.
    let s3 = m.create(
        "builtin/sketch",
        with_plane(
            rectangle(
                ["e_p1", "e_p2", "e_p3", "e_p4"],
                [25.0, 2.5],
                [9.0, 5.0],
                "width / 2 - 4 mm",
                "3 mm",
                "8 mm",
                "4 mm",
            ),
            json!({"datum": "XZ"}),
        ),
        Some(&s2),
    );
    let p1 = m.create(
        "builtin/extrude",
        json!({"profile": {"sketch": s3}, "depth": "2 mm", "direction": "reverse", "operation": "cut"}),
        Some(&s2),
    );
    check(&mut m, 60.0, true, 7);

    // N1: a kernel that numbers faces, edges and vertices differently gives the same names
    // for the same geometry, and N3: so does building again.
    let snapshot = m.session.bus().working().clone();
    let names = |m: &mut Model| -> Vec<String> {
        let states = m.session.modeler().rebuild(&snapshot);
        assert!(states[0].is_clean());
        states[0]
            .bodies()
            .iter()
            .flat_map(|b| b.names.listing())
            .collect()
    };
    let reference = names(&mut m);
    let count = |kind: &str| reference.iter().filter(|l| l.starts_with(kind)).count();
    assert_eq!(
        (count("face "), count("edge "), count("vertex ")),
        (16, 38, 24),
        "{reference:#?}"
    );
    assert_eq!(names(&mut m), reference);
    for seed in 1..=5 {
        let inner = kernel.open().unwrap();
        m.session
            .use_modeler(Modeler::on(Box::new(Shuffled::new(inner, seed))));
        assert_eq!(names(&mut m), reference, "seed {seed}");
        check(&mut m, 60.0, true, 7);
    }
    m.session.use_kernel(kernel).unwrap();

    // Suppress the hole: the fillets do not care.
    m.run("feature.suppress", json!({"id": c1, "suppressed": true}));
    let report = m.report();
    let volume = report["bodies"][0]["volume"].as_f64().unwrap();
    assert!(
        (volume - (expected(60.0, true) + PI * 250.0)).abs() < 1e-6,
        "{volume}"
    );
    assert_eq!(report["clean"], json!(true), "{report:#}");
    m.run("feature.suppress", json!({"id": c1, "suppressed": false}));

    // Reorder: the fillet in front of the hole's sketch. Same solid, same names.
    m.run("feature.reorder", json!({"id": f1, "before": s2}));
    check(&mut m, 60.0, true, 7);

    // Delete the pocket and its sketch: back to the plate without it.
    m.run("feature.delete", json!({"id": p1}));
    m.run("feature.delete", json!({"id": s3}));
    check(&mut m, 60.0, false, 5);

    // And all the way back through undo: the first state again, exactly.
    for _ in 0..8 {
        m.session.undo().unwrap();
    }
    check(&mut m, 40.0, false, 5);
    println!("scenario 1 on {}: {:?}", kernel.name(), started.elapsed());
}
