//! Standard parts and smart fasteners (19-2): every size builds, volumes match closed forms,
//! and a bolted joint is filled in one step. Skips without OpenCASCADE.

use std::f64::consts::PI;
use std::path::{Path, PathBuf};

use collet_app_core::library::standard_parts;
use collet_app_core::{Actor, KernelChoice, MateOutcome, Session, Status};
use serde_json::{Value, json};

fn folder(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "collet-standard-test-{name}-{}",
        collet_core::IdSource::suffix(&mut collet_core::RandomIds)
    ));
    std::fs::create_dir_all(&path).expect("makes");
    path
}

fn run(session: &mut Session, command: &str, params: Value) -> Value {
    session
        .run(Actor::Cli, command, params.clone())
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

fn kernel() -> Option<KernelChoice> {
    let occt = KernelChoice::named("occt").expect("a kernel name");
    occt.available().then_some(occt)
}

fn assembly(file: &Path, kernel: KernelChoice) -> (Session, String) {
    let mut session = Session::create(file, "Joint").expect("creates");
    session.use_kernel(kernel).expect("kernel");
    let id = session
        .assembly_document()
        .expect("an assembly")
        .to_string();
    (session, id)
}

fn list(value: &Value) -> &Vec<Value> {
    value.as_array().expect("a list")
}

#[test]
fn every_size_of_every_part_builds() {
    let Some(kernel) = kernel() else { return };
    let dir = folder("sizes");
    let mut session = Session::create(&dir.join("all.colletprt"), "All").expect("creates");
    session.use_kernel(kernel).expect("kernel");
    assert_eq!(standard_parts().len(), 7);
    for standard in standard_parts() {
        for size in standard.sizes().0 {
            let name = format!("{} {size}", standard.id);
            let part = run(&mut session, "part.create", json!({"name": name}))["id"].clone();
            run(
                &mut session,
                "feature.create",
                json!({"part": part, "type": standard.script_type(),
                       "definition": {"size": size}}),
            );
        }
    }
    let display = session.display();
    let parts = display.report["parts"].as_array().expect("parts");
    assert_eq!(display.bodies.len(), parts.len(), "one body each");
    for part in parts {
        for feature in part["features"].as_array().expect("features") {
            assert_eq!(feature["status"], json!("built"), "{part}");
        }
    }
    let _ = Status::Built;
}

fn hex(across_flats: f64) -> f64 {
    3f64.sqrt() / 2.0 * across_flats * across_flats
}

/// A 45 degree chamfer of height `c` that narrows radius `r`.
fn chamfered_end(r: f64, c: f64) -> f64 {
    PI * c / 3.0 * (r * r + r * (r - c) + (r - c) * (r - c))
}

#[test]
fn volumes_match_the_tables() {
    let Some(kernel) = kernel() else { return };
    let round = |r: f64, h: f64| PI * r * r * h;
    let shank = |r: f64, l: f64, c: f64| round(r, l - c) + chamfered_end(r, c);
    let cases: [(&str, &str, f64); 7] = [
        (
            "iso4762",
            "M6",
            shank(3.0, 20.0, 0.6) + round(5.0, 6.0) - hex(5.0) * 3.0,
        ),
        ("iso4017", "M6", shank(3.0, 20.0, 0.6) + hex(10.0) * 4.0),
        (
            "iso10642",
            "M6",
            shank(3.0, 20.0 - 3.72, 0.6) + PI * 3.72 / 3.0 * (9.0 + 3.0 * 6.72 + 6.72 * 6.72)
                - hex(4.0) * 2.2,
        ),
        ("iso4032", "M6", (hex(10.0) - PI * 9.0) * 5.2),
        ("iso7089", "M6", PI * (36.0 - 3.2 * 3.2) * 1.6),
        (
            "iso2338",
            "6",
            round(3.0, 20.0 - 2.4) + 2.0 * chamfered_end(3.0, 1.2),
        ),
        (
            "ball-bearing",
            "608",
            round(11.0, 7.0)
                - round(4.0, 7.0)
                - 2.0 * (round(11.0 - 2.1, 1.05) - round(4.0 + 2.1, 1.05)),
        ),
    ];
    let dir = folder("volumes");
    for (part, size, volume) in cases {
        let (mut s, asm) = assembly(&dir.join(format!("{part}.colletasm")), kernel);
        run(
            &mut s,
            "component.insert_standard",
            json!({"assembly": asm, "part": part, "size": size}),
        );
        let found = run(&mut s, "assembly.mass_properties", json!({}));
        let got = found["volume"].as_f64().expect("volume");
        assert!(
            (got - volume).abs() < 1e-6 * volume,
            "{part} {size}: {got} is not {volume}"
        );
    }
    assert!(dir.join("standard-parts/ISO4762-M6x20.colletprt").is_file());
    assert!(dir.join("standard-parts/BALL-608.colletprt").is_file());
}

/// A 60 x 60 x 5 plate with four 6.6 holes, 10 in from the corners.
fn plate(file: &Path, kernel: KernelChoice) {
    drilled(
        file,
        kernel,
        &[[10.0, 10.0], [50.0, 10.0], [50.0, 50.0], [10.0, 50.0]],
    );
}

/// A 60 x 60 x 5 plate with a 6.6 hole at each of `holes`.
fn drilled(file: &Path, kernel: KernelChoice, holes: &[[f64; 2]]) {
    let mut session = Session::create(file, "Plate").expect("creates");
    session.use_kernel(kernel).expect("kernel");
    let part = run(&mut session, "part.create", json!({"name": "Plate"}))["id"].clone();
    let corners = [[0.0, 0.0], [60.0, 0.0], [60.0, 60.0], [0.0, 60.0]];
    let mut entities: Vec<Value> = (0..4)
        .map(|i| {
            json!({"id": format!("e_a{}", i + 1),
                   "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
        })
        .collect();
    for (i, center) in holes.iter().enumerate() {
        entities.push(json!({"id": format!("e_h{i}"),
                             "circle": {"center": center, "radius": 3.3}}));
    }
    let sketch = run(
        &mut session,
        "feature.create",
        json!({"part": part, "type": "builtin/sketch",
               "definition": {"plane": {"datum": "XY"}, "entities": entities}}),
    )["id"]
        .clone();
    run(
        &mut session,
        "feature.create",
        json!({"part": part, "type": "builtin/extrude",
               "definition": {"profile": {"sketch": sketch}, "depth": "5 mm",
                              "operation": "new"}}),
    );
    session.save().expect("saves");
    session.close().expect("closes");
}

/// The mate element of one hole wall of component `component`.
fn hole_of(s: &mut Session, asm: &str, component: &str) -> Value {
    let id = asm.parse().expect("id");
    let shown = s.assembly_display(&id).expect("builds");
    for (instance, bodies) in shown.state.instances.iter().zip(&shown.bodies) {
        if instance.path[0].as_str() != component {
            continue;
        }
        for face in &bodies[0].faces {
            let text = format!("{:?}", face.shape);
            if text.contains("Cylinder") {
                return json!({"component": [component], "face": face.reference["face"]});
            }
        }
    }
    panic!("no hole");
}

#[test]
fn a_bolt_pattern_is_filled_in_one_step() {
    let Some(kernel) = kernel() else { return };
    let dir = folder("joint");
    plate(&dir.join("plate.colletprt"), kernel);
    let (mut s, asm) = assembly(&dir.join("joint.colletasm"), kernel);
    let at = |z: f64| json!({"position": [0.0, 0.0, z], "rotation": [1.0, 0.0, 0.0, 0.0]});
    run(
        &mut s,
        "component.insert",
        json!({"assembly": asm, "path": "plate.colletprt", "pose": at(0.0)}),
    );
    let top = run(
        &mut s,
        "component.insert",
        json!({"assembly": asm, "path": "plate.colletprt", "pose": at(5.0), "fixed": true}),
    )["id"]
        .as_str()
        .expect("id")
        .to_owned();
    let hole = hole_of(&mut s, &asm, &top);
    let steps = s.bus().undo_stack().len();
    let done = run(
        &mut s,
        "component.fasten",
        json!({"assembly": asm, "hole": hole, "washer": true, "nut": true}),
    );
    assert_eq!(done["size"], "M6");
    assert_eq!(done["holes"], 4);
    assert_eq!(list(&done["components"]).len(), 16);
    assert_eq!(list(&done["mates"]).len(), 32);
    assert_eq!(s.bus().undo_stack().len(), steps + 1, "one undo step");

    let id = asm.parse().expect("id");
    let solved = s.assembly_solve(&id).expect("solves");
    for (mate, outcome) in &solved.mates {
        assert!(
            matches!(outcome, MateOutcome::Satisfied | MateOutcome::Redundant),
            "{mate}: {outcome:?}"
        );
    }
    assert!(
        solved.poses.is_empty(),
        "already in place: {:?}",
        solved.poses
    );

    let found = run(&mut s, "assembly.interference", json!({}));
    assert_eq!(found["interferences"], json!([]), "{found}");
    // Two plates, and per hole a screw, two washers and a nut; the stack runs from the nut's
    // washer to the screw head.
    let bom = run(&mut s, "assembly.bom", json!({}));
    assert_eq!(list(&bom["rows"]).len(), 4, "{bom}");

    s.undo().expect("undoes");
    let after = run(&mut s, "assembly.get", json!({"assembly": asm}));
    assert_eq!(list(&after["components"]).len(), 2, "{after}");
}

#[test]
fn a_wrong_request_says_why_and_changes_nothing() {
    let Some(kernel) = kernel() else { return };
    let dir = folder("wrong");
    let (mut s, asm) = assembly(&dir.join("wrong.colletasm"), kernel);
    let digest = s.bus().digest().to_owned();
    for params in [
        json!({"assembly": asm, "part": "nothing"}),
        json!({"assembly": asm, "part": "iso4762", "size": "M7"}),
        json!({"assembly": asm, "part": "iso4032", "length": "4 mm"}),
        json!({"assembly": asm, "part": "iso4762", "length": "4 deg"}),
    ] {
        assert!(
            s.run(Actor::Cli, "component.insert_standard", params.clone())
                .is_err(),
            "{params}"
        );
    }
    let fasten = json!({"assembly": asm, "hole": {"component": [], "face": {"x": 1}}});
    assert!(s.run(Actor::Cli, "component.fasten", fasten).is_err());
    assert_eq!(s.bus().digest(), digest);
}

/// A 40 x 30 x 10 block under XY with an M6 countersunk hole down from its top at (20, 15).
fn countersunk(file: &Path, kernel: KernelChoice) {
    block(file, kernel, "countersink");
}

/// The block of [`countersunk`] with a hole of `kind`.
fn block(file: &Path, kernel: KernelChoice, hole: &str) {
    let mut session = Session::create(file, "Block").expect("creates");
    session.use_kernel(kernel).expect("kernel");
    let part = run(&mut session, "part.create", json!({"name": "Block"}))["id"].clone();
    let corners = [[0.0, 0.0], [40.0, 0.0], [40.0, 30.0], [0.0, 30.0]];
    let outline: Vec<Value> = (0..4)
        .map(|i| {
            json!({"id": format!("e_a{}", i + 1),
                   "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
        })
        .collect();
    let feature = |session: &mut Session, kind: &str, definition: Value| {
        run(
            session,
            "feature.create",
            json!({"part": part, "type": kind, "definition": definition}),
        )["id"]
            .clone()
    };
    let top = json!({"datum": "XY"});
    let sketch = feature(
        &mut session,
        "builtin/sketch",
        json!({"plane": top, "entities": outline}),
    );
    feature(
        &mut session,
        "builtin/extrude",
        json!({"profile": {"sketch": sketch}, "depth": "10 mm", "direction": "reverse"}),
    );
    let points = feature(
        &mut session,
        "builtin/sketch",
        json!({"plane": top, "entities": [{"id": "e_p1", "point": {"at": [20.0, 15.0]}}]}),
    );
    feature(
        &mut session,
        "builtin/hole",
        json!({"points": {"sketch": points}, "size": "M6", "kind": hole}),
    );
    session.save().expect("saves");
    session.close().expect("closes");
}

/// Where the fastener put by `done` sits.
fn position(s: &mut Session, asm: &str, done: &Value) -> [f64; 3] {
    let got = run(s, "assembly.get", json!({"assembly": asm}));
    let id = &done["components"][0];
    let found = list(&got["components"])
        .iter()
        .find(|c| &c["id"] == id)
        .expect("there");
    serde_json::from_value(found["pose"]["position"].clone()).expect("a position")
}

#[test]
fn a_countersunk_screw_is_flush_and_a_rim_picks_the_side() {
    let Some(kernel) = kernel() else { return };
    let dir = folder("sunk");
    countersunk(&dir.join("block.colletprt"), kernel);
    let (mut s, asm) = assembly(&dir.join("sunk.colletasm"), kernel);
    let block = run(
        &mut s,
        "component.insert",
        json!({"assembly": asm, "path": "block.colletprt"}),
    )["id"]
        .as_str()
        .expect("id")
        .to_owned();
    let hole = hole_of(&mut s, &asm, &block);
    let done = run(
        &mut s,
        "component.fasten",
        json!({"assembly": asm, "hole": hole, "screw": "iso10642", "length": "16 mm"}),
    );
    assert_eq!(done["size"], "M6");
    let at = position(&mut s, &asm, &done);
    for (got, want) in at.iter().zip([20.0, 15.0, 0.0]) {
        assert!((got - want).abs() < 1e-6, "{at:?}");
    }
    let found = run(&mut s, "assembly.interference", json!({}));
    assert_eq!(found["interferences"], json!([]), "{found}");
    s.undo().expect("undoes");

    // The rim at the bottom of the hole: the screw goes in from below.
    let id = asm.parse().expect("id");
    let shown = s.assembly_display(&id).expect("builds");
    let rim = shown.bodies[0][0]
        .edges
        .iter()
        .find(|e| {
            let text = format!("{:?}", e.shape);
            text.contains("Circle") && text.contains("-10.0]")
        })
        .expect("a rim at the bottom")
        .reference["edge"]
        .clone();
    let done = run(
        &mut s,
        "component.fasten",
        json!({"assembly": asm, "hole": {"component": [block], "edge": rim}}),
    );
    let at = position(&mut s, &asm, &done);
    assert!((at[2] + 10.0).abs() < 1e-6, "{at:?}");
}

#[test]
fn a_nut_is_never_put_inside_material() {
    let Some(kernel) = kernel() else { return };
    let dir = folder("blocked");
    plate(&dir.join("top.colletprt"), kernel);
    // The lower plate lacks the fourth hole.
    drilled(
        &dir.join("lower.colletprt"),
        kernel,
        &[[10.0, 10.0], [50.0, 10.0], [50.0, 50.0]],
    );
    let (mut s, asm) = assembly(&dir.join("blocked.colletasm"), kernel);
    run(
        &mut s,
        "component.insert",
        json!({"assembly": asm, "path": "lower.colletprt"}),
    );
    let top = run(
        &mut s,
        "component.insert",
        json!({"assembly": asm, "path": "top.colletprt", "fixed": true,
               "pose": {"position": [0.0, 0.0, 5.0], "rotation": [1.0, 0.0, 0.0, 0.0]}}),
    )["id"]
        .as_str()
        .expect("id")
        .to_owned();

    // From a hole that goes through, only the other through holes are its like.
    let through = hole_at(&mut s, &asm, &top, [10.0, 10.0]);
    let done = run(
        &mut s,
        "component.fasten",
        json!({"assembly": asm, "hole": through, "washer": true, "nut": true}),
    );
    assert_eq!(done["holes"], 3);
    let found = run(&mut s, "assembly.interference", json!({}));
    assert_eq!(found["interferences"], json!([]), "{found}");
    s.undo().expect("undoes");

    // The hole over solid material is refused, and nothing is added.
    let blocked = hole_at(&mut s, &asm, &top, [10.0, 50.0]);
    let digest = s.bus().digest().to_owned();
    let refused = s.run(
        Actor::Cli,
        "component.fasten",
        json!({"assembly": asm, "hole": blocked, "nut": true}),
    );
    let why = refused.expect_err("refused").to_string();
    assert!(why.contains("material"), "{why}");
    assert_eq!(s.bus().digest(), digest);
}

/// The mate element of the wall of the hole of `component` whose axis is at `at` (x, y).
fn hole_at(s: &mut Session, asm: &str, component: &str, at: [f64; 2]) -> Value {
    let id = asm.parse().expect("id");
    let shown = s.assembly_display(&id).expect("builds");
    for (instance, bodies) in shown.state.instances.iter().zip(&shown.bodies) {
        if instance.path[0].as_str() != component {
            continue;
        }
        let body = &bodies[0];
        for (i, face) in body.faces.iter().enumerate() {
            if !format!("{:?}", face.shape).contains("Cylinder") {
                continue;
            }
            let near = body
                .mesh
                .triangles
                .iter()
                .zip(&body.mesh.triangle_face)
                .filter(|(_, of)| of.0 as usize == i)
                .all(|(t, _)| {
                    let p = body.mesh.positions[t[0] as usize];
                    (p[0] - at[0]).hypot(p[1] - at[1]) < 4.0
                });
            if near {
                return json!({"component": [component], "face": face.reference["face"]});
            }
        }
    }
    panic!("no hole at {at:?}");
}

#[test]
fn flip_side_seats_the_head_outside_the_stack() {
    let Some(kernel) = kernel() else { return };
    let dir = folder("flipped");
    plate(&dir.join("plate.colletprt"), kernel);
    let (mut s, asm) = assembly(&dir.join("flipped.colletasm"), kernel);
    run(
        &mut s,
        "component.insert",
        json!({"assembly": asm, "path": "plate.colletprt"}),
    );
    let top = run(
        &mut s,
        "component.insert",
        json!({"assembly": asm, "path": "plate.colletprt", "fixed": true,
               "pose": {"position": [0.0, 0.0, 5.0], "rotation": [1.0, 0.0, 0.0, 0.0]}}),
    )["id"]
        .as_str()
        .expect("id")
        .to_owned();
    let hole = hole_at(&mut s, &asm, &top, [10.0, 10.0]);
    let done = run(
        &mut s,
        "component.fasten",
        json!({"assembly": asm, "hole": hole, "flip": true, "nut": true, "all": false}),
    );
    let heights: Vec<f64> = done["components"]
        .as_array()
        .expect("components")
        .iter()
        .map(|id| {
            let id = id.as_str().expect("id").parse().expect("id");
            s.bus()
                .working()
                .project
                .assemblies()
                .next()
                .expect("assembly")
                .component(&id)
                .expect("component")
                .pose
                .position[2]
        })
        .collect();
    // Screw head on the bottom face of the lower plate, nut on the top face of the upper one.
    assert!(heights[0].abs() < 1e-6, "{heights:?}");
    assert!((heights[1] - 10.0).abs() < 1e-6, "{heights:?}");
}

#[test]
fn a_counterbore_takes_the_screw_of_its_hole_on_its_floor() {
    let Some(kernel) = kernel() else { return };
    let dir = folder("bored");
    block(&dir.join("block.colletprt"), kernel, "counterbore");
    let (mut s, asm) = assembly(&dir.join("bored.colletasm"), kernel);
    let part = run(
        &mut s,
        "component.insert",
        json!({"assembly": asm, "path": "block.colletprt"}),
    )["id"]
        .as_str()
        .expect("id")
        .to_owned();
    let id = asm.parse().expect("id");
    let shown = s.assembly_display(&id).expect("builds");
    let body = &shown.bodies[0][0];
    // The widest circle on the top face is the mouth of the counterbore.
    let circles = body.edges.iter().filter_map(|e| {
        let text = format!("{:?}", e.shape);
        let radius: f64 = text
            .split("radius: ")
            .nth(1)?
            .split([',', ' ', '}'])
            .next()?
            .parse()
            .ok()?;
        (text.contains("Circle") && radius > 4.0).then(|| (radius, e.reference["edge"].clone()))
    });
    let mouth = circles
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .expect("a mouth")
        .1;
    let wall = body
        .faces
        .iter()
        .find(|f| {
            let text = format!("{:?}", f.shape);
            text.contains("Cylinder") && text.contains("radius: 5.5")
        })
        .expect("a counterbore wall")
        .reference["face"]
        .clone();
    for hole in [
        json!({"component": [part], "edge": mouth}),
        json!({"component": [part], "face": wall}),
    ] {
        let done = run(
            &mut s,
            "component.fasten",
            json!({"assembly": asm, "hole": hole}),
        );
        assert_eq!(done["size"], "M6", "{hole}");
        let at = position(&mut s, &asm, &done);
        assert!(at[2] < -1.0 && at[2] > -9.0, "{at:?}");
        s.undo().expect("undoes");
    }
}

#[test]
fn a_countersink_takes_the_head_from_its_inner_rim_and_a_head_is_never_buried() {
    let Some(kernel) = kernel() else { return };
    let dir = folder("inner");
    countersunk(&dir.join("block.colletprt"), kernel);
    plate(&dir.join("plate.colletprt"), kernel);
    let (mut s, asm) = assembly(&dir.join("inner.colletasm"), kernel);
    let block = run(
        &mut s,
        "component.insert",
        json!({"assembly": asm, "path": "block.colletprt"}),
    )["id"]
        .as_str()
        .expect("id")
        .to_owned();
    // A plate with no hole there, right under the block (z = -15 to -10).
    run(
        &mut s,
        "component.insert",
        json!({"assembly": asm, "path": "plate.colletprt", "fixed": true,
               "pose": {"position": [0.0, -15.0, -15.0], "rotation": [1.0, 0.0, 0.0, 0.0]}}),
    );
    let id = asm.parse().expect("id");
    let shown = s.assembly_display(&id).expect("builds");
    // The circles of the hole's own radius: the inner rim of the countersink and the far rim.
    let mut rims: Vec<(f64, Value)> = shown.bodies[0][0]
        .edges
        .iter()
        .filter_map(|e| {
            let text = format!("{:?}", e.shape);
            let z: f64 = text
                .split("center: [")
                .nth(1)?
                .split(']')
                .next()?
                .split(", ")
                .nth(2)?
                .parse()
                .ok()?;
            text.contains("radius: 3.3")
                .then(|| (z, e.reference["edge"].clone()))
        })
        .collect();
    rims.sort_by(|a, b| a.0.total_cmp(&b.0));
    let [far, inner] = [&rims[0].1, &rims[rims.len() - 1].1];

    let done = run(
        &mut s,
        "component.fasten",
        json!({"assembly": asm, "hole": {"component": [block], "edge": inner},
               "screw": "iso4762", "length": "8 mm"}),
    );
    let at = position(&mut s, &asm, &done);
    assert!(at[2].abs() < 1e-6, "{at:?}");
    s.undo().expect("undoes");

    // The cone itself, as SolidWorks takes it.
    let shown = s.assembly_display(&id).expect("builds");
    let cone = shown.bodies[0][0]
        .faces
        .iter()
        .find(|f| format!("{:?}", f.shape).contains("Cone"))
        .expect("a cone")
        .reference["face"]
        .clone();
    let done = run(
        &mut s,
        "component.fasten",
        json!({"assembly": asm, "hole": {"component": [block], "face": cone},
               "screw": "iso4762", "length": "8 mm"}),
    );
    let at = position(&mut s, &asm, &done);
    assert!(at[2].abs() < 1e-6, "{at:?}");
    s.undo().expect("undoes");

    let digest = s.bus().digest().to_owned();
    let refused = s.run(
        Actor::Cli,
        "component.fasten",
        json!({"assembly": asm, "hole": {"component": [block], "edge": far}}),
    );
    let why = refused.expect_err("refused").to_string();
    assert!(why.contains("screw head"), "{why}");
    assert_eq!(s.bus().digest(), digest);
}
