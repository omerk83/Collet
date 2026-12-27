//! Interference, clearance, assembly mass properties and the bill of materials (18-1, 18-4),
//! against closed forms on blocks. The checks that need exact shapes run on OpenCASCADE and
//! skip without it; the bill of materials also runs on the test kernel.

use std::path::{Path, PathBuf};

use collet_app_core::{Actor, Collisions, KernelChoice, Mechanism, Session};
use collet_core::ComponentId;
use serde_json::{Value, json};

/// PLA, g/mm3: what a part without a material weighs.
const PLA: f64 = 1.24e-3;

fn folder(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "collet-checks-{name}-{}",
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

/// A `.colletprt` holding the extrusion of `entities` by `height`.
fn part_of(file: &Path, kernel: KernelChoice, entities: Value, height: f64) -> String {
    let mut session = Session::create(file, "Block").expect("creates");
    session.use_kernel(kernel).expect("kernel");
    let part = run(&mut session, "part.create", json!({"name": "Block"}))["id"]
        .as_str()
        .expect("id")
        .to_owned();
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
               "definition": {"profile": {"sketch": sketch}, "depth": format!("{height} mm"),
                              "operation": "new"}}),
    );
    session.save().expect("saves");
    session.close().expect("closes");
    part
}

/// A `.colletprt` holding one `x` by `y` by `z` block with its corner on the origin.
fn block(file: &Path, kernel: KernelChoice, [x, y, z]: [f64; 3]) -> String {
    let corners = [[0.0, 0.0], [x, 0.0], [x, y], [0.0, y]];
    let entities: Vec<Value> = (0..4)
        .map(|i| {
            json!({"id": format!("e_a{}", i + 1),
                   "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
        })
        .collect();
    part_of(file, kernel, json!(entities), z)
}

fn assembly(file: &Path, kernel: KernelChoice) -> (Session, String) {
    let mut session = Session::create(file, "Stack").expect("creates");
    session.use_kernel(kernel).expect("kernel");
    let id = session
        .assembly_document()
        .expect("an assembly")
        .to_string();
    (session, id)
}

/// Inserts `file` at `position`, turned `angle` degrees about Z.
fn insert(session: &mut Session, asm: &str, file: &str, position: [f64; 3], angle: f64) -> String {
    let half = angle.to_radians() / 2.0;
    run(
        session,
        "component.insert",
        json!({"assembly": asm, "path": file,
               "pose": {"position": position,
                        "rotation": [half.cos(), 0.0, 0.0, half.sin()]}}),
    )["id"]
        .as_str()
        .expect("id")
        .to_owned()
}

fn near(a: &Value, b: f64) {
    let a = a.as_f64().expect("a number");
    assert!((a - b).abs() < 1e-6 * b.abs().max(1.0), "{a} is not {b}");
}

fn list(value: &Value) -> &Vec<Value> {
    value.as_array().expect("a list")
}

#[test]
fn overlaps_gaps_and_contacts_of_blocks() {
    let Some(kernel) = kernel() else { return };
    let dir = folder("interference");
    block(&dir.join("big.colletprt"), kernel, [20.0, 10.0, 5.0]);
    block(&dir.join("small.colletprt"), kernel, [4.0, 4.0, 2.0]);
    let (mut s, asm) = assembly(&dir.join("stack.colletasm"), kernel);
    let a = insert(&mut s, &asm, "big.colletprt", [0.0; 3], 0.0);
    // Overlaps the first by 5 x 10 x 5.
    let b = insert(&mut s, &asm, "big.colletprt", [15.0, 0.0, 0.0], 0.0);
    // Touches the second face to face.
    let c = insert(&mut s, &asm, "big.colletprt", [35.0, 0.0, 0.0], 0.0);
    // 3 mm above the first.
    let d = insert(&mut s, &asm, "small.colletprt", [2.0, 2.0, 8.0], 0.0);
    let digest = s.bus().digest().to_owned();

    let found = run(
        &mut s,
        "assembly.interference",
        json!({"coincidence": true, "clearance": 3.0}),
    );
    assert_eq!(found["checked"], 4);
    assert_eq!(found["skipped"], json!([]));
    let overlaps = list(&found["interferences"]);
    assert_eq!(overlaps.len(), 1, "{found}");
    assert_eq!(overlaps[0]["a"]["component"], json!([a]));
    assert_eq!(overlaps[0]["b"]["component"], json!([b]));
    assert_eq!(overlaps[0]["a"]["name"], "Block<1>");
    near(&overlaps[0]["volume"], 250.0);
    near(&overlaps[0]["centre"][0], 17.5);
    near(&overlaps[0]["centre"][2], 2.5);
    let touching = list(&found["coincidences"]);
    assert_eq!(touching.len(), 1, "{found}");
    assert_eq!(touching[0]["a"]["component"], json!([b]));
    assert_eq!(touching[0]["b"]["component"], json!([c]));
    let close: Vec<(&Value, f64)> = list(&found["clearances"])
        .iter()
        .map(|n| (&n["b"]["component"][0], n["distance"].as_f64().expect("mm")))
        .collect();
    assert!(close.contains(&(&json!(d), 3.0)), "{found}");

    // One component is checked against all the others, two only with each other.
    let one = run(&mut s, "assembly.interference", json!({"components": [d]}));
    assert_eq!(one["interferences"], json!([]));
    let two = run(
        &mut s,
        "assembly.interference",
        json!({"components": [a, b]}),
    );
    assert_eq!(list(&two["interferences"]).len(), 1);
    assert_eq!(s.bus().digest(), digest, "a check changes nothing");
}

#[test]
fn a_part_inside_another_and_a_turned_one_interfere() {
    let Some(kernel) = kernel() else { return };
    let dir = folder("inside");
    block(&dir.join("big.colletprt"), kernel, [20.0, 10.0, 5.0]);
    block(&dir.join("small.colletprt"), kernel, [4.0, 2.0, 2.0]);
    let (mut s, asm) = assembly(&dir.join("stack.colletasm"), kernel);
    insert(&mut s, &asm, "big.colletprt", [0.0; 3], 0.0);
    insert(&mut s, &asm, "small.colletprt", [8.0, 4.0, 1.0], 0.0);
    // Turned a quarter about Z it covers x in [-2, 0]; moved by 1 it shares 1 x 4 x 2.
    insert(&mut s, &asm, "small.colletprt", [1.0, 0.0, 0.0], 90.0);
    let found = run(&mut s, "assembly.interference", json!({}));
    let volumes: Vec<f64> = list(&found["interferences"])
        .iter()
        .map(|o| o["volume"].as_f64().expect("mm3"))
        .collect();
    assert_eq!(volumes.len(), 2, "{found}");
    assert!((volumes[0] - 16.0).abs() < 1e-6, "{volumes:?}");
    assert!((volumes[1] - 8.0).abs() < 1e-6, "{volumes:?}");
}

#[test]
fn assembly_mass_is_that_of_the_solid_the_parts_make() {
    let Some(kernel) = kernel() else { return };
    let dir = folder("mass");
    block(&dir.join("big.colletprt"), kernel, [20.0, 10.0, 5.0]);
    let (mut s, asm) = assembly(&dir.join("stack.colletasm"), kernel);
    insert(&mut s, &asm, "big.colletprt", [0.0; 3], 0.0);
    // Turned half way about Z, it fills x from 20 to 40.
    let second = insert(&mut s, &asm, "big.colletprt", [40.0, 10.0, 0.0], 180.0);
    let found = run(&mut s, "assembly.mass_properties", json!({}));
    // Together: one block of 40 x 10 x 5.
    let m = 2000.0 * PLA;
    near(&found["volume"], 2000.0);
    near(&found["mass"], m);
    for (i, centre) in [20.0, 5.0, 2.5].into_iter().enumerate() {
        near(&found["centre_of_mass"][i], centre);
    }
    near(&found["inertia_at_centre"][0], m * (100.0 + 25.0) / 12.0);
    near(&found["inertia_at_centre"][1], m * (1600.0 + 25.0) / 12.0);
    near(&found["inertia_at_centre"][2], m * (1600.0 + 100.0) / 12.0);
    near(&found["inertia_at_centre"][3], 0.0);
    near(&found["inertia_at_origin"][3], -m * 20.0 * 5.0);
    assert_eq!(found["parts"], 2);

    run(
        &mut s,
        "component.hide",
        json!({"assembly": asm, "components": [second], "hidden": true}),
    );
    near(
        &run(&mut s, "assembly.mass_properties", json!({}))["mass"],
        m / 2.0,
    );
    near(
        &run(
            &mut s,
            "assembly.mass_properties",
            json!({"include_hidden": true}),
        )["mass"],
        m,
    );
}

#[test]
fn a_bill_of_materials_in_its_three_forms_and_as_csv() {
    let kernel = kernel().unwrap_or(KernelChoice::Mock);
    let dir = folder("bom");
    let part = block(&dir.join("plate.colletprt"), kernel, [20.0, 10.0, 5.0]);
    block(&dir.join("pin.colletprt"), kernel, [2.0, 2.0, 10.0]);
    {
        let mut plate = Session::open(&dir.join("plate.colletprt")).expect("opens");
        plate.use_kernel(kernel).expect("kernel");
        for (name, value) in [("Part Number", "PL-001"), ("Description", "Base, plate")] {
            run(
                &mut plate,
                "property.set",
                json!({"part": part, "name": name, "value": value}),
            );
        }
        plate.save().expect("saves");
        plate.close().expect("closes");
        let (mut sub, asm) = assembly(&dir.join("pair.colletasm"), kernel);
        insert(&mut sub, &asm, "pin.colletprt", [0.0; 3], 0.0);
        insert(&mut sub, &asm, "pin.colletprt", [5.0, 0.0, 0.0], 0.0);
        sub.save().expect("saves");
        sub.close().expect("closes");
    }
    let (mut s, asm) = assembly(&dir.join("top.colletasm"), kernel);
    insert(&mut s, &asm, "plate.colletprt", [0.0; 3], 0.0);
    insert(&mut s, &asm, "pair.colletasm", [0.0, 0.0, 20.0], 0.0);
    insert(&mut s, &asm, "pair.colletasm", [0.0, 0.0, 40.0], 0.0);
    let pin = insert(&mut s, &asm, "pin.colletprt", [50.0, 0.0, 0.0], 0.0);

    let pin_mass = 40.0 * PLA;
    let lines = |found: &Value| -> Vec<(String, String, u64)> {
        list(&found["rows"])
            .iter()
            .map(|r| {
                (
                    r["item"].as_str().expect("item").to_owned(),
                    r["part_number"].as_str().expect("number").to_owned(),
                    r["quantity"].as_u64().expect("quantity"),
                )
            })
            .collect()
    };
    let line = |item: &str, number: &str, quantity| (item.to_owned(), number.to_owned(), quantity);

    let top = run(&mut s, "assembly.bom", json!({}));
    assert_eq!(
        lines(&top),
        [
            line("1", "PL-001", 1),
            line("2", "pair", 2),
            line("3", "pin", 1)
        ]
    );
    assert_eq!(top["rows"][0]["description"], "Base, plate");
    near(&top["rows"][0]["unit_mass"], 1000.0 * PLA);
    near(&top["rows"][1]["unit_mass"], 2.0 * pin_mass);
    near(&top["rows"][1]["total_mass"], 4.0 * pin_mass);

    let parts = run(&mut s, "assembly.bom", json!({"type": "parts_only"}));
    assert_eq!(lines(&parts), [line("1", "PL-001", 1), line("2", "pin", 5)]);
    near(&parts["rows"][1]["total_mass"], 5.0 * pin_mass);

    let indented = run(
        &mut s,
        "assembly.bom",
        json!({"type": "indented", "path": "bom.csv"}),
    );
    assert_eq!(
        lines(&indented),
        [
            line("1", "PL-001", 1),
            line("2", "pair", 2),
            line("2.1", "pin", 2),
            line("3", "pin", 1)
        ]
    );
    let csv = std::fs::read_to_string(dir.join("bom.csv")).expect("written");
    assert!(
        csv.starts_with("\u{feff}Item,Part Number,Description,Quantity"),
        "{csv}"
    );
    assert!(csv.contains("1,PL-001,\"Base, plate\",1,"), "{csv}");

    run(
        &mut s,
        "component.suppress",
        json!({"assembly": asm, "components": [pin], "suppressed": true}),
    );
    let after = run(&mut s, "assembly.bom", json!({"type": "parts_only"}));
    assert_eq!(lines(&after), [line("1", "PL-001", 1), line("2", "pin", 4)]);
}

/// What a drag of this session's assembly must not run into, with its mechanism.
fn guarded(session: &mut Session) -> (Mechanism, Collisions) {
    let asm = session.assembly_document().expect("an assembly");
    let shown = session.assembly_display(&asm).expect("builds");
    let mechanism = session.assembly_mechanism(&asm).expect("mates read");
    let copies = shown.state.instances.iter().zip(&shown.bodies);
    let collisions = Collisions::new(
        copies.map(|(i, bodies)| (i.path.clone(), bodies.as_slice())),
        &mechanism.motion().copies,
    );
    (mechanism, collisions)
}

/// Drags the point of `copy` at `from` to `to`; where it ends and whether it was stopped.
fn drag(
    mechanism: &mut Mechanism,
    collisions: &Collisions,
    copy: &[ComponentId],
    from: [f64; 3],
    to: [f64; 3],
) -> ([f64; 3], bool) {
    let grabbed = mechanism.grab(copy, from).expect("there");
    let length = (0..3)
        .map(|i| (to[i] - from[i]).powi(2))
        .sum::<f64>()
        .sqrt();
    let done = collisions.guard(mechanism, length, |m, _, t| {
        let target = std::array::from_fn(|i| from[i] + (to[i] - from[i]) * t);
        m.drag(copy, grabbed, target)
    });
    let at = mechanism.at(copy, grabbed).expect("there");
    (at, done.stopped.is_some())
}

#[test]
fn a_dragged_block_stops_where_it_meets_another() {
    let Some(kernel) = kernel() else { return };
    let dir = folder("stop");
    block(&dir.join("big.colletprt"), kernel, [20.0, 10.0, 5.0]);
    let (mut s, asm) = assembly(&dir.join("stack.colletasm"), kernel);
    insert(&mut s, &asm, "big.colletprt", [0.0; 3], 0.0);
    let moving: ComponentId = insert(&mut s, &asm, "big.colletprt", [30.0, 0.0, 0.0], 0.0)
        .parse()
        .expect("an id");
    let copy = [moving];

    // Straight through the first block: it ends against its right-hand face.
    let (mut mechanism, collisions) = guarded(&mut s);
    let (at, stopped) = drag(
        &mut mechanism,
        &collisions,
        &copy,
        [30.0, 0.0, 0.0],
        [-40.0, 0.0, 0.0],
    );
    assert!(stopped);
    assert!(at[0] >= 20.0 && at[0] < 20.01, "against the face: {at:?}");
    // Pushing on, however little at a time, never gets inside.
    let (mut at, mut near) = (at, at);
    for _ in 0..20 {
        near[0] = at[0] - 0.03;
        at = drag(&mut mechanism, &collisions, &copy, at, near).0;
    }
    assert!(
        at[0] >= 20.0 && at[0] < 20.01,
        "still against the face: {at:?}"
    );
    assert_eq!(interferences(&mut s, &copy[0], at), json!([]));
    // Touching, it can still slide along the face and leave.
    let (at, stopped) = drag(&mut mechanism, &collisions, &copy, at, [at[0], 25.0, 0.0]);
    assert!(!stopped, "{at:?}");
    assert!((at[1] - 25.0).abs() < 1e-3, "{at:?}");
    // Past the end of the first block nothing is in the way.
    let (at, stopped) = drag(&mut mechanism, &collisions, &copy, at, [-40.0, 25.0, 0.0]);
    assert!(!stopped, "{at:?}");
}

#[test]
fn a_hole_turns_and_slides_on_its_pin_without_colliding() {
    let Some(kernel) = kernel() else { return };
    let dir = folder("pin");
    // A pin and a plate with a hole of the same size, both about their own Z axis.
    let circle = |id: &str, r: f64| json!({"id": id, "circle": {"center": [0, 0], "radius": r}});
    part_of(
        &dir.join("pin.colletprt"),
        kernel,
        json!([circle("e_c1", 5.0)]),
        20.0,
    );
    part_of(
        &dir.join("ring.colletprt"),
        kernel,
        json!([circle("e_c1", 5.0), circle("e_c2", 9.0)]),
        5.0,
    );
    let (mut s, asm) = assembly(&dir.join("hinge.colletasm"), kernel);
    insert(&mut s, &asm, "pin.colletprt", [0.0; 3], 0.0);
    let ring: ComponentId = insert(&mut s, &asm, "ring.colletprt", [0.0, 0.0, 5.0], 0.0)
        .parse()
        .expect("an id");
    let copy = [ring];
    let (mut mechanism, collisions) = guarded(&mut s);
    let axis = [0.0, 0.0, 5.0];
    let grabbed = mechanism.grab(&copy, axis).expect("there");
    for _ in 0..7 {
        let done = collisions.guard(&mut mechanism, 3.0, |m, from, to| {
            m.turn(&copy, grabbed, [0.0, 0.0, 1.0], 0.3 * (to - from))
        });
        assert!(done.stopped.is_none(), "turning on the pin");
    }
    let (at, stopped) = drag(&mut mechanism, &collisions, &copy, axis, [0.0, 0.0, 12.0]);
    assert!(!stopped, "sliding along the pin: {at:?}");
    // Sideways, the wall of the hole is in the pin at once.
    let (at, stopped) = drag(&mut mechanism, &collisions, &copy, at, [8.0, 0.0, 12.0]);
    assert!(stopped && at[0] < 0.3, "{at:?}");
}

/// Puts component `id` at `position`, where a drag left it, and checks the assembly.
fn interferences(s: &mut Session, id: &ComponentId, position: [f64; 3]) -> Value {
    let asm = s.assembly_document().expect("an assembly");
    run(
        s,
        "component.move",
        json!({"assembly": asm,
               "poses": {id.as_str(): {"position": position, "rotation": [1.0, 0.0, 0.0, 0.0]}}}),
    );
    run(s, "assembly.interference", json!({}))["interferences"].clone()
}

#[test]
fn round_parts_stop_short_of_each_other() {
    let Some(kernel) = kernel() else { return };
    let dir = folder("round");
    let circle = json!([{"id": "e_c1", "circle": {"center": [0, 0], "radius": 5}}]);
    part_of(&dir.join("pin.colletprt"), kernel, circle, 10.0);
    let (mut s, asm) = assembly(&dir.join("two.colletasm"), kernel);
    insert(&mut s, &asm, "pin.colletprt", [0.0; 3], 0.0);
    let second: ComponentId = insert(&mut s, &asm, "pin.colletprt", [30.0, 1.0, 0.0], 0.0)
        .parse()
        .expect("an id");
    let copy = [second.clone()];
    let (mut mechanism, collisions) = guarded(&mut s);
    let from = [30.0, 1.0, 0.0];
    let (at, stopped) = drag(&mut mechanism, &collisions, &copy, from, [-5.0, 1.0, 0.0]);
    // Axes 1 apart across, radii 5: they would touch at x = sqrt(99).
    let touch = 99.0_f64.sqrt();
    assert!(stopped && at[0] >= touch && at[0] < touch + 0.2, "{at:?}");
    assert_eq!(interferences(&mut s, &second, at), json!([]));
}
