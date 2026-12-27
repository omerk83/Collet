//! The design table and per-configuration parameters (ADR-0039), on the command path alone.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use collet_commands::{Actor, Bus, Registry, Snapshot};
use collet_doc::Project;
use serde_json::{Value, json};

fn bus() -> Bus {
    Bus::new(
        Arc::new(Registry::builtin()),
        Snapshot::new(Project::new("T")),
    )
    .unwrap()
}

fn run(bus: &mut Bus, command: &str, params: Value) -> Value {
    bus.run(Actor::User, command, params)
        .unwrap_or_else(|e| panic!("{command}: {e}"))
}

fn refused(bus: &mut Bus, command: &str, params: Value) -> String {
    let before = bus.digest().to_owned();
    let error = bus.run(Actor::User, command, params).expect_err(command);
    assert_eq!(bus.digest(), before, "{command} changed something");
    error.to_string()
}

/// A part with a parameter `wall`, a sketch whose dimension is `wall * 10` and an extrude.
fn plate(bus: &mut Bus) -> (Value, Value, Value) {
    let part = run(bus, "part.create", json!({"name": "Plate"}))["id"].clone();
    run(
        bus,
        "parameter.set",
        json!({"part": part, "name": "wall", "expr": "3 mm"}),
    );
    let sketch = run(
        bus,
        "feature.create",
        json!({"part": part, "type": "builtin/sketch", "definition": {
            "plane": {"datum": "XY"},
            "entities": [{"id": "e_a", "line": {"from": [0, 0], "to": [30, 0]}}],
            "dimensions": [{"id": "c_w", "distance": {"of": ["e_a"]}, "value": "wall * 10"}]
        }}),
    )["id"]
        .clone();
    let extrude = run(
        bus,
        "feature.create",
        json!({"part": part, "type": "builtin/extrude",
               "definition": {"profile": {"sketch": sketch}, "depth": "wall"}}),
    )["id"]
        .clone();
    (part, sketch, extrude)
}

#[test]
fn the_table_reads_what_the_configurations_say_and_csv_brings_it_back() {
    let mut bus = bus();
    let (part, _, _) = plate(&mut bus);
    run(
        &mut bus,
        "property.set",
        json!({"part": part, "name": "number", "value": "P-0"}),
    );
    let csv = "Configuration,$VALUE@wall@equations,D1@Sketch1,$STATE@Extrude1,depth@Extrude1,\
               $PRP@number,$MATERIAL,$COLOR\n\
               Default,3 mm,wall * 10,U,wall,P-0,,\n\
               Thin,1 mm,,,,P-1,Aluminium 6061-T6,#FF0000\n\
               \"Long, wide\",,200 mm,S,2 * wall,,PLA blend (1.1 g/cm3),\n";
    let done = run(
        &mut bus,
        "configuration.import_csv",
        json!({"part": part, "csv": csv}),
    );
    assert_eq!(done["added"], json!(["Thin", "Long, wide"]));
    assert_eq!(done["ignored"], json!([]));

    let table = run(&mut bus, "configuration.table", json!({"part": part}));
    assert_eq!(table["rows"][0]["cells"][0], "1 mm");
    assert_eq!(table["rows"][0]["cells"][1], Value::Null);
    assert_eq!(table["rows"][1]["cells"][2], "S");
    assert_eq!(table["rows"][1]["cells"][5], "PLA blend (1.1 g/cm3)");
    assert_eq!(table["rows"][0]["cells"][6], "#ff0000");

    // What is exported imports as the same table, and changes nothing.
    let exported = table["csv"].clone();
    let before = bus.digest().to_owned();
    run(
        &mut bus,
        "configuration.import_csv",
        json!({"part": part, "csv": exported}),
    );
    assert_eq!(bus.digest(), before);
    assert_eq!(
        run(&mut bus, "configuration.table", json!({"part": part}))["csv"],
        table["csv"]
    );

    // An empty cell follows Default again.
    run(
        &mut bus,
        "configuration.set_cell",
        json!({"part": part, "id": table["rows"][0]["id"], "column": "$COLOR"}),
    );
    let after = run(&mut bus, "configuration.table", json!({"part": part}));
    assert_eq!(after["columns"].as_array().unwrap().len(), 6);

    // One wrong cell and nothing changes.
    for bad in [
        "Configuration,$STATE@Extrude1\nNew,maybe\n",
        "Configuration,$STATE@Nothing\nNew,S\n",
        "Configuration,D1@Sketch1\nNew,nothing * 2\n",
        "Configuration,$VALUE@wall@equations\nNew,wall +\n",
        "Configuration,$MATERIAL\nNew,Unobtainium\n",
        "Configuration,$COLOR\nA,#000000\na,#000000\n",
        "",
    ] {
        refused(
            &mut bus,
            "configuration.import_csv",
            json!({"part": part, "csv": bad}),
        );
    }
}

#[test]
fn parameters_per_configuration_follow_renames_and_guard_what_uses_them() {
    let mut bus = bus();
    let (part, sketch, extrude) = plate(&mut bus);
    run(
        &mut bus,
        "parameter.set",
        json!({"name": "gap", "expr": "1 mm"}),
    );
    let id = run(
        &mut bus,
        "configuration.create",
        json!({"part": part, "name": "Thick"}),
    )["id"]
        .clone();
    let set = run(
        &mut bus,
        "parameter.set",
        json!({"part": part, "configuration": id, "name": "wall", "expr": "gap * 5"}),
    );
    assert_eq!(set["value"]["value"], 5.0);
    run(
        &mut bus,
        "feature.edit",
        json!({"part": part, "id": sketch, "configuration": id,
               "dimensions": {"c_w": "wall * 20"}}),
    );
    run(
        &mut bus,
        "feature.edit",
        json!({"part": part, "id": extrude, "configuration": id,
               "set": {"depth": "wall + gap"}}),
    );

    // Only a configuration uses `gap`, and that is enough to keep it.
    let why = refused(&mut bus, "parameter.delete", json!({"name": "gap"}));
    assert!(why.contains("configuration `Thick`"), "{why}");

    // Renaming rewrites the configuration's expressions too.
    run(
        &mut bus,
        "parameter.rename",
        json!({"name": "gap", "new_name": "slack"}),
    );
    run(
        &mut bus,
        "parameter.rename",
        json!({"part": part, "name": "wall", "new_name": "skin"}),
    );
    run(
        &mut bus,
        "feature.rename",
        json!({"part": part, "id": sketch, "name": "Outline"}),
    );
    let list = run(&mut bus, "configuration.list", json!({"part": part}));
    let made = &list["configurations"][0]["configuration"];
    assert_eq!(
        made["parameters"].as_object().unwrap().values().next(),
        Some(&json!("slack * 5"))
    );
    assert_eq!(
        made["features"][sketch.as_str().unwrap()]["dimensions"]["c_w"],
        "skin * 20"
    );
    assert_eq!(
        made["features"][extrude.as_str().unwrap()]["values"]["depth"],
        "skin + slack"
    );
    assert_eq!(list["configurations"][0]["problems"], json!([]));

    // Removing the configuration's expression follows Default again.
    run(
        &mut bus,
        "parameter.delete",
        json!({"part": part, "configuration": id, "name": "skin"}),
    );
    let list = run(&mut bus, "configuration.list", json!({"part": part}));
    assert!(list["configurations"][0]["configuration"]["parameters"].is_null());
    refused(
        &mut bus,
        "parameter.set",
        json!({"configuration": id, "name": "skin", "expr": "1 mm"}),
    );
}

#[test]
fn a_change_is_for_all_configurations_or_for_this_one() {
    let mut bus = bus();
    let (part, sketch, extrude) = plate(&mut bus);
    let thin = run(
        &mut bus,
        "configuration.create",
        json!({"part": part, "name": "Thin"}),
    )["id"]
        .clone();
    let other = run(
        &mut bus,
        "configuration.create",
        json!({"part": part, "name": "Other"}),
    )["id"]
        .clone();
    let get = |bus: &mut Bus, id: &Value, configuration: Option<&Value>| {
        let mut params = json!({"part": part, "id": id});
        if let Some(c) = configuration {
            params["configuration"] = c.clone();
        }
        run(bus, "feature.get", params)["definition"].clone()
    };

    // This configuration, with Default the active one: the others keep what they had.
    run(
        &mut bus,
        "feature.edit",
        json!({"part": part, "id": extrude, "scope": "this", "set": {"depth": "9 mm", "draft": "2 deg"}}),
    );
    run(
        &mut bus,
        "feature.edit",
        json!({"part": part, "id": sketch, "scope": "this", "dimensions": {"c_w": "50 mm"}}),
    );
    assert_eq!(get(&mut bus, &extrude, None)["depth"], "9 mm");
    for c in [&thin, &other] {
        assert_eq!(get(&mut bus, &extrude, Some(c))["depth"], "wall");
        assert_eq!(get(&mut bus, &extrude, Some(c)).get("draft"), None);
        assert_eq!(
            get(&mut bus, &sketch, Some(c))["dimensions"][0]["value"],
            "wall * 10"
        );
    }
    let table = run(&mut bus, "configuration.table", json!({"part": part}));
    let csv = table["csv"].clone();
    let before = bus.digest().to_owned();
    run(
        &mut bus,
        "configuration.import_csv",
        json!({"part": part, "csv": csv}),
    );
    assert_eq!(bus.digest(), before);

    // This configuration, with one active: only it changes, also when a value is removed.
    run(
        &mut bus,
        "feature.edit",
        json!({"part": part, "id": extrude, "scope": "this", "configuration": thin,
               "set": {"depth": "1 mm", "draft": null}}),
    );
    assert_eq!(get(&mut bus, &extrude, Some(&thin))["depth"], "1 mm");
    assert_eq!(get(&mut bus, &extrude, Some(&other))["depth"], "wall");
    assert_eq!(get(&mut bus, &extrude, None)["depth"], "9 mm");
    assert_eq!(get(&mut bus, &extrude, None)["draft"], "2 deg");

    // All configurations: the values they had of their own are dropped.
    run(
        &mut bus,
        "feature.edit",
        json!({"part": part, "id": extrude, "scope": "all", "set": {"depth": "4 mm"}}),
    );
    run(
        &mut bus,
        "feature.edit",
        json!({"part": part, "id": sketch, "scope": "all", "dimensions": {"c_w": "20 mm"}}),
    );
    for c in [None, Some(&thin), Some(&other)] {
        assert_eq!(get(&mut bus, &extrude, c)["depth"], "4 mm");
        assert_eq!(get(&mut bus, &sketch, c)["dimensions"][0]["value"], "20 mm");
    }

    let both = refused(
        &mut bus,
        "feature.edit",
        json!({"part": part, "id": extrude, "scope": "all", "configuration": thin, "set": {}}),
    );
    assert!(both.contains("not both"), "{both}");
}

#[test]
fn deleting_a_used_parameter_can_keep_its_value_in_every_use() {
    let mut bus = bus();
    let (part, sketch, extrude) = plate(&mut bus);
    run(
        &mut bus,
        "parameter.set",
        json!({"part": part, "name": "lid", "expr": "wall * 2"}),
    );
    let why = refused(
        &mut bus,
        "parameter.delete",
        json!({"part": part, "name": "wall"}),
    );
    assert!(why.contains("keep_values"), "{why}");

    // A configuration with its own value cannot be given one number.
    let id = run(
        &mut bus,
        "configuration.create",
        json!({"part": part, "name": "Thick"}),
    )["id"]
        .clone();
    run(
        &mut bus,
        "parameter.set",
        json!({"part": part, "configuration": id, "name": "wall", "expr": "5 mm"}),
    );
    let keep = json!({"part": part, "name": "wall", "keep_values": true});
    let why = refused(&mut bus, "parameter.delete", keep.clone());
    assert!(why.contains("Thick"), "{why}");
    run(
        &mut bus,
        "parameter.delete",
        json!({"part": part, "configuration": id, "name": "wall"}),
    );

    run(&mut bus, "parameter.delete", keep);
    let stored = bus.committed().project.parts().next().unwrap().clone();
    assert_eq!(stored.parameters.len(), 1);
    assert_eq!(stored.parameters[0].expr, "(3 mm) * 2");
    let definition = |id: &Value| {
        let feature = stored
            .features
            .iter()
            .find(|f| Some(f.id.as_str()) == id.as_str())
            .unwrap();
        serde_json::to_value(&feature.definition).unwrap()
    };
    assert_eq!(definition(&sketch)["dimensions"][0]["value"], "(3 mm) * 10");
    assert_eq!(definition(&extrude)["depth"], "3 mm");

    // One undo step brings the parameter and every use back.
    bus.undo().unwrap();
    let stored = bus.committed().project.parts().next().unwrap().clone();
    assert_eq!(stored.parameters.len(), 2);
}
