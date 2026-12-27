//! Configurations in the window: added from the tree, edited in the design table, activated
//! by double-click.

mod common;

use collet_ui::actions::Action;
use collet_ui::sketch;
use common::sketching::{at, empty, press, settle};
use eframe::egui;
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use serde_json::{Value, json};

fn listed(harness: &mut Harness<'_, collet_ui::App>) -> Value {
    let part = harness.state_mut().model_mut().tree().expect("a tree")["parts"][0]["id"].clone();
    let session = harness.state_mut().model_mut().session.as_mut();
    session
        .expect("open")
        .run(
            collet_app_core::Actor::User,
            "configuration.list",
            json!({"part": part}),
        )
        .expect("lists")
}

fn type_into(harness: &mut Harness<'_, collet_ui::App>, label: &str, text: &str) {
    harness
        .get_by_role_and_label(Role::TextInput, label)
        .click();
    harness.run();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    harness.run();
    harness
        .get_by_role_and_label(Role::TextInput, label)
        .type_text(text);
    harness.run();
    harness.key_press(egui::Key::Enter);
    settle(harness);
}

fn double_click(harness: &mut Harness<'_, collet_ui::App>, pos: egui::Pos2) {
    // The harness steps a quarter of a second a frame.
    harness
        .ctx
        .options_mut(|o| o.input_options.max_double_click_delay = 2.0);
    harness.hover_at(pos);
    settle(harness);
    for _ in 0..2 {
        for pressed in [true, false] {
            harness.event(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
        }
        harness.step();
    }
    settle(harness);
}

#[test]
fn a_configuration_is_added_edited_in_the_table_and_activated() {
    let folder = empty("configs", &[("wall", "3 mm")]);
    let mut harness = common::harness(Some(folder), false);
    settle(&mut harness);
    harness.get_by_label("Configurations (Default)").click();
    settle(&mut harness);
    press(&mut harness, Role::Button, "Add configuration");
    assert_eq!(
        listed(&mut harness)["configurations"][0]["configuration"]["name"],
        "Config1"
    );

    press(&mut harness, Role::Button, "Design table…");
    press(&mut harness, Role::ComboBox, "Add column");
    harness.get_by_label("$VALUE@wall@equations").click();
    settle(&mut harness);
    type_into(&mut harness, "$VALUE@wall@equations of Config1", "5 mm");
    let list = listed(&mut harness);
    let parameters = &list["configurations"][0]["configuration"]["parameters"];
    assert_eq!(
        parameters.as_object().and_then(|p| p.values().next()),
        Some(&json!("5 mm"))
    );
    type_into(&mut harness, "Name of Config1", "Thick");
    assert_eq!(
        listed(&mut harness)["configurations"][0]["configuration"]["name"],
        "Thick"
    );

    // The table is closed, then a double-click on its name in the tree.
    harness.state_mut().model_mut().configurations.table = None;
    settle(&mut harness);
    let row = harness.get_by_role_and_label(Role::Button, "Thick").rect();
    double_click(&mut harness, row.center());
    assert!(listed(&mut harness)["active"].is_string());
    harness.get_by_label("Configurations (Thick)");
}

#[test]
fn a_dimension_and_a_feature_are_changed_for_this_configuration() {
    let folder = empty("config-scope", &[]);
    let mut harness = common::harness(Some(folder), false);
    settle(&mut harness);
    let part = harness.state_mut().model_mut().tree().expect("a tree")["parts"][0]["id"].clone();
    let run = |harness: &mut Harness<'_, collet_ui::App>, command: &str, params: Value| {
        let model = harness.state_mut().model_mut();
        let done = model.apply(Action::run(command, params)).expect(command);
        settle(harness);
        done
    };
    let profile = run(
        &mut harness,
        "feature.create",
        json!({"part": part, "type": "builtin/sketch", "definition": {
            "plane": {"datum": "XY"},
            "entities": [
                {"id": "e_a", "line": {"from": [-10, 0], "to": [10, 0]}},
                {"id": "e_b", "line": {"from": [10, 0], "to": [10, 10]}},
                {"id": "e_c", "line": {"from": [10, 10], "to": [-10, 10]}},
                {"id": "e_d", "line": {"from": [-10, 10], "to": [-10, 0]}}
            ],
            "constraints": [
                {"id": "c_k1", "coincident": ["e_a.end", "e_b.start"]},
                {"id": "c_k2", "coincident": ["e_b.end", "e_c.start"]},
                {"id": "c_k3", "coincident": ["e_c.end", "e_d.start"]},
                {"id": "c_k4", "coincident": ["e_d.end", "e_a.start"]}
            ],
            "dimensions": [{"id": "c_d", "distance": {"of": ["e_a"]}, "value": "20", "at": [0, 5]}]
        }}),
    )["id"]
        .clone();
    let extrude = run(
        &mut harness,
        "feature.create",
        json!({"part": part, "type": "builtin/extrude",
               "definition": {"profile": {"sketch": profile}, "depth": "3"}}),
    )["id"]
        .clone();
    let config = run(
        &mut harness,
        "configuration.create",
        json!({"part": part, "name": "Long"}),
    )["id"]
        .clone();
    run(
        &mut harness,
        "configuration.activate",
        json!({"part": part, "id": config}),
    );
    let depth = |harness: &mut Harness<'_, collet_ui::App>, configuration: Option<&Value>| {
        let mut params = json!({"part": part, "id": extrude});
        if let Some(c) = configuration {
            params["configuration"] = c.clone();
        }
        let session = harness.state_mut().model_mut().session.as_mut();
        let got = session
            .expect("open")
            .run(collet_app_core::Actor::User, "feature.get", params)
            .expect("got");
        got["definition"]["depth"].clone()
    };

    let row = harness.state_mut().model_mut().rows()[1].clone();
    harness.state_mut().model_mut().start_edit(&row);
    settle(&mut harness);
    // The choice sits under the panel's cards, past the bottom of a small window.
    harness
        .get_by_role_and_label(Role::ComboBox, "Configurations: All configurations")
        .scroll_to_me();
    settle(&mut harness);
    press(
        &mut harness,
        Role::ComboBox,
        "Configurations: All configurations",
    );
    harness.get_by_label("This configuration").click();
    settle(&mut harness);
    type_into(&mut harness, "Depth", "8");
    harness
        .get_by_role_and_label(Role::Button, "OK")
        .scroll_to_me();
    settle(&mut harness);
    press(&mut harness, Role::Button, "OK");
    assert_eq!(depth(&mut harness, Some(&config)), "8");
    assert_eq!(depth(&mut harness, None), "3");

    // The sketch's dimension, typed in the sketch while the configuration is active.
    let sketch = profile.as_str().expect("an id").to_owned();
    let part = part.as_str().expect("an id").to_owned();
    harness.state_mut().model_mut().edit_sketch(&part, &sketch);
    settle(&mut harness);
    // A double-click on the dimension's text.
    let model = harness.state_mut().model_mut();
    let contents = sketch::contents(model).expect("a sketch");
    let measure =
        sketch::measure::Measure::of(&contents.dimensions[0], &contents.shapes).expect("measures");
    let place = measure.anchor() + glam::DVec2::new(0.0, 5.0);
    let text = measure.annotation(place, 0.1).text_at;
    let pos = at(&harness, text.x, text.y);
    double_click(&mut harness, pos);
    press(
        &mut harness,
        Role::ComboBox,
        "Configurations: All configurations",
    );
    harness.get_by_label("This configuration").click();
    settle(&mut harness);
    type_into(&mut harness, "Dimension value", "30");
    let value = |model: &mut collet_ui::model::Model, configuration: Option<&Value>| {
        let mut params = json!({"part": part, "id": sketch});
        if let Some(c) = configuration {
            params["configuration"] = c.clone();
        }
        let session = model.session.as_mut().expect("open");
        let got = session
            .run(collet_app_core::Actor::User, "feature.get", params)
            .expect("got");
        got["definition"]["dimensions"][0]["value"].clone()
    };
    let model = harness.state_mut().model_mut();
    assert_eq!(value(model, Some(&config)), "30");
    assert_eq!(value(model, None), "20");
}

#[test]
fn a_table_value_that_cannot_be_built_is_not_taken() {
    let folder = empty("config-bad-value", &[]);
    let mut harness = common::harness(Some(folder), false);
    settle(&mut harness);
    let part = harness.state_mut().model_mut().tree().expect("a tree")["parts"][0]["id"].clone();
    let run = |harness: &mut Harness<'_, collet_ui::App>, command: &str, params: Value| {
        let model = harness.state_mut().model_mut();
        let done = model.apply(Action::run(command, params)).expect(command);
        settle(harness);
        done
    };
    let corners = [[0, 0], [10, 0], [10, 10], [0, 10]];
    let lines: Vec<Value> = (0..4)
        .map(|i| {
            json!({"id": format!("e_a{i}"),
                   "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
        })
        .collect();
    let profile = run(
        &mut harness,
        "feature.create",
        json!({"part": part, "type": "builtin/sketch",
               "definition": {"plane": {"datum": "XY"}, "entities": lines}}),
    )["id"]
        .clone();
    run(
        &mut harness,
        "feature.create",
        json!({"part": part, "type": "builtin/extrude",
               "definition": {"profile": {"sketch": profile}, "depth": "3"}}),
    );
    let id = run(
        &mut harness,
        "configuration.create",
        json!({"part": part, "name": "Long"}),
    )["id"]
        .clone();
    run(
        &mut harness,
        "configuration.set_cell",
        json!({"part": part, "id": id, "column": "depth@Extrude1", "value": "4"}),
    );
    harness
        .state_mut()
        .model_mut()
        .configurations
        .open_table(part.as_str().expect("an id").to_owned());
    settle(&mut harness);
    let cell = |harness: &mut Harness<'_, collet_ui::App>| {
        listed(harness)["configurations"][0]["configuration"]["features"]
            .as_object()
            .and_then(|f| f.values().next())
            .map(|f| f["values"]["depth"].clone())
    };
    for bad in ["-5 mm", "abc"] {
        type_into(&mut harness, "depth@Extrude1 of Long", bad);
        assert_eq!(cell(&mut harness), Some(json!("4")), "{bad}");
        harness.get_by_label_contains("Not taken. In configuration Long, Extrude1");
    }
    type_into(&mut harness, "depth@Extrude1 of Long", "7");
    assert_eq!(cell(&mut harness), Some(json!("7")));
}
