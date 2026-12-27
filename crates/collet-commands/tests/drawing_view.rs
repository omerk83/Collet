//! Views on a drawing sheet (task 20-2): adding, lining up, deleting and keeping them.

use std::sync::Arc;

use collet_commands::{Actor, Bus, Registry, Snapshot};
use collet_doc::{MemFiles, Project, load, save};
use serde_json::{Value, json};

fn run(bus: &mut Bus, command: &str, params: Value) -> Value {
    bus.run(Actor::User, command, params)
        .unwrap_or_else(|e| panic!("{command}: {e}"))
}

fn refused(bus: &mut Bus, command: &str, params: Value) -> String {
    bus.run(Actor::User, command, params)
        .expect_err(command)
        .to_string()
}

fn made(projection: &str) -> (Bus, Value, Value) {
    let project = Project::new("P");
    let mut bus = Bus::new(Arc::new(Registry::builtin()), Snapshot::new(project)).expect("bus");
    let part = run(&mut bus, "part.create", json!({"name": "Bracket"}))["id"].clone();
    let created = run(
        &mut bus,
        "drawing.create",
        json!({"name": "D", "model": {"document": part}, "projection": projection,
               "paper": "asme-b"}),
    );
    (bus, created["id"].clone(), created["sheet"].clone())
}

fn view(bus: &mut Bus, drawing: &Value, id: &Value) -> Value {
    let got = run(bus, "drawing.get", json!({"drawing": drawing}));
    got["views"]
        .as_array()
        .expect("views")
        .iter()
        .find(|v| &v["id"] == id)
        .cloned()
        .unwrap_or(Value::Null)
}

fn at(bus: &mut Bus, drawing: &Value, id: &Value) -> (f64, f64) {
    let p = view(bus, drawing, id)["position"].clone();
    (p[0].as_f64().expect("x"), p[1].as_f64().expect("y"))
}

#[test]
fn standard_views_line_up_move_together_and_follow_the_projection_angle() {
    for (projection, up, aside, top, right) in [
        ("third_angle", "up", "right", (100.0, 180.0), (200.0, 100.0)),
        ("first_angle", "down", "left", (100.0, 20.0), (0.0, 100.0)),
    ] {
        let (mut bus, drawing, sheet) = made(projection);
        let made = run(
            &mut bus,
            "view.add_standard",
            json!({"drawing": drawing, "sheet": sheet, "position": [100, 100],
                   "spacing": [100, 80]}),
        );
        let (f, t, r) = (&made["front"], &made["top"], &made["right"]);
        assert_eq!(view(&mut bus, &drawing, t)["view"]["direction"], up);
        assert_eq!(view(&mut bus, &drawing, r)["view"]["direction"], aside);
        assert_eq!(at(&mut bus, &drawing, t), top);
        assert_eq!(at(&mut bus, &drawing, r), right);

        // The front view takes the others along, each on its own line.
        run(
            &mut bus,
            "view.set",
            json!({"drawing": drawing, "view": f, "position": [110, 105]}),
        );
        assert_eq!(at(&mut bus, &drawing, t), (top.0 + 10.0, top.1));
        assert_eq!(at(&mut bus, &drawing, r), (right.0, right.1 + 5.0));
        // Turned to the other side, a view moves there, as far off as it was.
        let other = if aside == "right" { "left" } else { "right" };
        let before = at(&mut bus, &drawing, r);
        run(
            &mut bus,
            "view.set",
            json!({"drawing": drawing, "view": r, "direction": other}),
        );
        let after = at(&mut bus, &drawing, r);
        assert_eq!(after.1, before.1);
        assert_eq!(after.0 - 110.0, 110.0 - before.0);
        // A projected view cannot leave its line.
        run(
            &mut bus,
            "view.set",
            json!({"drawing": drawing, "view": t, "position": [7, 150]}),
        );
        assert_eq!(at(&mut bus, &drawing, t), (110.0, 150.0));
    }
}

#[test]
fn derived_views_show_their_parents_model_go_with_it_and_reopen() {
    let (mut bus, drawing, sheet) = made("third_angle");
    let front = run(
        &mut bus,
        "view.add",
        json!({"drawing": drawing, "sheet": sheet, "position": [50, 50],
               "kind": {"kind": "named", "orientation": "front"}}),
    )["id"]
        .clone();
    let side = run(
        &mut bus,
        "view.add",
        json!({"drawing": drawing, "sheet": sheet, "position": [150, 0], "scale": [2, 1],
               "kind": {"kind": "projected", "from": front, "direction": "right"},
               "display": {"hidden": "shown"}}),
    )["id"]
        .clone();
    let edge = json!({"body": {"feature": "f_a1b2c3d4", "slot": 0}, "anchor": "edge (x)"});
    let slanted = run(
        &mut bus,
        "view.add",
        json!({"drawing": drawing, "sheet": sheet, "position": [200, 90],
               "kind": {"kind": "auxiliary", "from": side, "edge": edge}}),
    )["id"]
        .clone();
    assert_eq!(at(&mut bus, &drawing, &side), (150.0, 50.0));
    assert_eq!(
        view(&mut bus, &drawing, &side)["display"]["hidden"],
        "shown"
    );
    assert_eq!(
        view(&mut bus, &drawing, &slanted)["source"],
        view(&mut bus, &drawing, &front)["source"]
    );

    run(
        &mut bus,
        "view.set",
        json!({"drawing": drawing, "view": side, "scale": null, "name": "Side",
               "display": {"tangent": "phantom"}}),
    );
    let changed = view(&mut bus, &drawing, &side);
    assert!(changed.get("scale").is_none(), "{changed}");
    assert_eq!(changed["display"]["hidden"], "shown");
    assert_eq!(changed["display"]["tangent"], "phantom");

    for (params, why) in [
        (
            json!({"view": side, "orientation": "top"}),
            "no orientation",
        ),
        (json!({"view": side, "configuration": null}), "parent"),
        (
            json!({"view": front, "display": {"hidden": "dotted"}}),
            "hidden line style",
        ),
    ] {
        let mut params = params;
        params["drawing"] = drawing.clone();
        let said = refused(&mut bus, "view.set", params);
        assert!(said.contains(why), "{said}");
    }

    let mut files = MemFiles::default();
    save(&bus.committed().project, &mut files).expect("saves");
    let again = load(&files).expect("loads");
    let mut twice = MemFiles::default();
    save(&again.project, &mut twice).expect("saves");
    assert_eq!(files, twice);

    // Deleting the front view takes the two derived from it.
    run(
        &mut bus,
        "view.delete",
        json!({"drawing": drawing, "view": front}),
    );
    let got = run(&mut bus, "drawing.get", json!({"drawing": drawing}));
    assert_eq!(got["views"], json!([]));
}

#[test]
fn detail_views_crops_and_breaks_are_checked_and_kept() {
    let (mut bus, drawing, sheet) = made("third_angle");
    let front = run(
        &mut bus,
        "view.add",
        json!({"drawing": drawing, "sheet": sheet, "position": [100, 100], "scale": [1, 2],
               "kind": {"kind": "named", "orientation": "front"}}),
    )["id"]
        .clone();
    let detail = |bus: &mut Bus| {
        run(
            bus,
            "view.add",
            json!({"drawing": drawing, "sheet": sheet, "position": [200, 150],
                   "kind": {"kind": "detail", "from": front, "centre": [5, 0], "radius": 3}}),
        )["id"]
            .clone()
    };
    let (a, b) = (detail(&mut bus), detail(&mut bus));
    assert_eq!(view(&mut bus, &drawing, &a)["view"]["label"], "A");
    assert_eq!(view(&mut bus, &drawing, &b)["view"]["label"], "B");
    // Twice the parent's 1:2.
    assert_eq!(view(&mut bus, &drawing, &a)["scale"], json!([1, 1]));
    run(
        &mut bus,
        "view.set",
        json!({"drawing": drawing, "view": front, "position": [110, 100]}),
    );
    assert_eq!(
        at(&mut bus, &drawing, &a),
        (200.0, 150.0),
        "it stays where it was put"
    );
    run(
        &mut bus,
        "view.set",
        json!({"drawing": drawing, "view": a, "radius": 4, "centre": [6, 1]}),
    );
    assert_eq!(view(&mut bus, &drawing, &a)["view"]["radius"], 4.0);
    let square = json!({"shape": "polygon", "points": [[0, 0], [9, 0], [9, 9], [0, 9]]});
    let span = json!({"runs": "vertical", "from": 10, "to": 40});
    run(
        &mut bus,
        "view.set",
        json!({"drawing": drawing, "view": front, "crop": square, "breaks": [span]}),
    );
    assert_eq!(view(&mut bus, &drawing, &front)["crop"]["shape"], "polygon");
    for (params, why) in [
        (json!({"view": front, "radius": 4}), "detail circle"),
        (json!({"view": a, "radius": 0}), "more than zero"),
        (
            json!({"view": front, "crop": {"shape": "polygon", "points": [[0, 0], [1, 1], [2, 2]]}}),
            "round an area",
        ),
        (
            json!({"view": front, "breaks": [span, {"runs": "vertical", "from": 30, "to": 50}]}),
            "overlap",
        ),
        (
            json!({"view": front, "breaks": [{"runs": "sideways", "from": 1, "to": 2}]}),
            "way for a break",
        ),
    ] {
        let mut params = params.clone();
        params["drawing"] = drawing.clone();
        let error = refused(&mut bus, "view.set", params);
        assert!(error.contains(why), "{error}");
    }
    run(
        &mut bus,
        "view.set",
        json!({"drawing": drawing, "view": front, "crop": null, "breaks": []}),
    );
    assert!(view(&mut bus, &drawing, &front).get("crop").is_none());
    run(
        &mut bus,
        "view.delete",
        json!({"drawing": drawing, "view": front}),
    );
    assert!(
        view(&mut bus, &drawing, &b).is_null(),
        "details go with their view"
    );
}

#[test]
fn section_views_and_pockets_are_checked_and_stay_in_line() {
    let (mut bus, drawing, sheet) = made("third_angle");
    let front = run(
        &mut bus,
        "view.add",
        json!({"drawing": drawing, "sheet": sheet, "position": [100, 100],
               "kind": {"kind": "named", "orientation": "front"}}),
    )["id"]
        .clone();
    let add = |line: Value| {
        json!({"drawing": drawing, "sheet": sheet, "position": [30, 200],
               "kind": {"kind": "section", "from": front, "line": line}})
    };
    let section = run(&mut bus, "view.add", add(json!([[-5, 2], [25, 2]])))["id"].clone();
    assert_eq!(view(&mut bus, &drawing, &section)["view"]["label"], "A");
    // A level line: the section sits over its parent and moves across with it.
    assert_eq!(at(&mut bus, &drawing, &section), (100.0, 200.0));
    run(
        &mut bus,
        "view.set",
        json!({"drawing": drawing, "view": front, "position": [120, 90]}),
    );
    assert_eq!(at(&mut bus, &drawing, &section), (120.0, 200.0));
    run(
        &mut bus,
        "view.set",
        json!({"drawing": drawing, "view": section, "flip": true,
               "line": [[3, -5], [3, 25]]}),
    );
    // Upright now, so beside its parent, as far off as it was above it.
    assert_eq!(at(&mut bus, &drawing, &section), (230.0, 90.0));
    for (line, why) in [
        (json!([[0, 0]]), "two points"),
        (json!([[0, 0], [0, 0]]), "two points"),
        (json!([[0, 0], [5, 0], [2, 3]]), "right angle at most"),
        (json!([[0, 0], [5, 0], [9, 0]]), "make an angle"),
    ] {
        let error = refused(&mut bus, "view.add", add(line));
        assert!(error.contains(why), "{error}");
    }
    let pocket = json!({"outline": [[0, 0], [4, 0], [4, 4]], "depth": 2});
    run(
        &mut bus,
        "view.set",
        json!({"drawing": drawing, "view": front, "broken_out": [pocket]}),
    );
    assert_eq!(
        view(&mut bus, &drawing, &front)["broken_out"][0]["depth"],
        2.0
    );
    for (params, why) in [
        (
            json!({"view": front, "line": [[0, 0], [1, 0]]}),
            "cutting line",
        ),
        (json!({"view": section, "broken_out": [pocket]}), "as well"),
        (
            json!({"view": front, "broken_out": [{"outline": [[0, 0], [4, 0], [4, 4]], "depth": 0}]}),
            "depth",
        ),
    ] {
        let mut params = params.clone();
        params["drawing"] = drawing.clone();
        let error = refused(&mut bus, "view.set", params);
        assert!(error.contains(why), "{error}");
    }
}
