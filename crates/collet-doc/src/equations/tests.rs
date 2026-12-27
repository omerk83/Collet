#![allow(clippy::unwrap_used)]
use std::sync::Arc;

use serde_json::json;

use super::*;
use crate::eval::parameter_values;
use crate::model::{Feature, FeatureType, Parameter};

fn sketch(name: &str, dimensions: serde_json::Value) -> Arc<Feature> {
    let definition = json!({ "entities": [], "dimensions": dimensions });
    Arc::new(Feature::new(
        FeatureType::builtin("sketch"),
        name,
        definition.as_object().cloned().unwrap_or_default(),
    ))
}

fn extrude(name: &str, depth: &str) -> Arc<Feature> {
    let definition = json!({ "depth": depth });
    Arc::new(Feature::new(
        FeatureType::builtin("extrude"),
        name,
        definition.as_object().cloned().unwrap_or_default(),
    ))
}

fn dim(id: &str, name: Option<&str>, value: &str) -> serde_json::Value {
    let mut item = json!({ "id": id, "distance": { "of": ["e_a1"] }, "value": value });
    if let Some(name) = name {
        item["name"] = json!(name);
    }
    item
}

fn evaluated(features: Vec<Arc<Feature>>) -> (Equations, ParameterValues, Project, Part) {
    let mut project = Project::new("P");
    project.parameters = vec![Parameter::new("wall", "3 mm")];
    let mut part = Part::new("A", "parts/a");
    part.features = features;
    let values = parameter_values(&project, Some(&part));
    let eq = equations(&project, &part, &values);
    (eq, values, project, part)
}

fn value_of(eq: &Equations, key: &str) -> Result<f64, String> {
    eq.entries
        .iter()
        .find(|e| e.key() == key)
        .map(|e| e.value.clone().map(|q| q.value))
        .unwrap_or_else(|| Err(format!("no entry {key}")))
}

#[test]
fn a_dimension_may_use_another_of_the_same_sketch_in_any_order() {
    let (eq, ..) = evaluated(vec![sketch(
        "Sketch1",
        json!([
            dim("c_2", None, "D2 * 2"),
            dim("c_3", None, "30 mm"),
            dim("c_4", Some("width"), "wall + D1 / 4"),
        ]),
    )]);
    // The first has no name: D1 by position. D2 is the second.
    assert_eq!(value_of(&eq, "D1@Sketch1"), Ok(60.0));
    assert_eq!(value_of(&eq, "D2@Sketch1"), Ok(30.0));
    assert_eq!(value_of(&eq, "width@Sketch1"), Ok(18.0));
    assert_eq!(eq.linked().count(), 2);
}

#[test]
fn a_plain_number_is_in_the_project_unit_and_keeps_its_kind() {
    let (eq, ..) = evaluated(vec![sketch(
        "Sketch1",
        json!([dim("c_1", None, "10"), dim("c_2", None, "D1 + 5 mm")]),
    )]);
    assert_eq!(value_of(&eq, "D1@Sketch1"), Ok(10.0));
    assert_eq!(value_of(&eq, "D2@Sketch1"), Ok(15.0));
}

#[test]
fn later_sketches_and_features_see_earlier_sketches_only() {
    let (eq, values, _, _) = evaluated(vec![
        sketch("Sketch1", json!([dim("c_1", None, "20 mm")])),
        extrude("Boss", "D1@Sketch1 / 2"),
        sketch(
            "Base plate",
            json!([
                dim("c_1", None, "\"D1@Sketch1\" * 3"),
                dim("c_2", None, "D5@Sketch1"),
                dim("c_3", None, "D1@Later"),
            ]),
        ),
        sketch("Later", json!([dim("c_1", None, "1 mm")])),
    ]);
    assert_eq!(value_of(&eq, "D1@Base plate"), Ok(60.0));
    assert!(
        value_of(&eq, "D2@Base plate")
            .unwrap_err()
            .contains("no dimension `D5`")
    );
    assert!(
        value_of(&eq, "D3@Base plate")
            .unwrap_err()
            .contains("comes later")
    );

    // The extrude (position 1) sees Sketch1 but not Base plate.
    let scope = eq.scope(&values, 1);
    assert_eq!(scope.get("D1@Sketch1"), Some(Quantity::mm(20.0)));
    assert_eq!(scope.get("D1@Base plate"), None);
    assert!(
        scope
            .why_missing("D1@Base plate")
            .unwrap()
            .contains("comes later")
    );
    // A plain name outside a sketch of its own is a parameter.
    assert_eq!(scope.get("wall"), Some(Quantity::mm(3.0)));
    assert_eq!(scope.get("D1"), None);
}

#[test]
fn a_circle_is_an_error_on_the_dimensions_in_it() {
    let (eq, values, ..) = evaluated(vec![sketch(
        "Sketch1",
        json!([
            dim("c_1", None, "D2"),
            dim("c_2", None, "D1 + 1 mm"),
            dim("c_3", None, "5 mm"),
        ]),
    )]);
    assert!(value_of(&eq, "D1@Sketch1").unwrap_err().contains("circle"));
    assert!(value_of(&eq, "D2@Sketch1").is_err());
    assert_eq!(value_of(&eq, "D3@Sketch1"), Ok(5.0));
    // Inside the sketch the failing name says why instead of "unknown name".
    let scope = eq.scope(&values, 0);
    assert!(scope.why_missing("D1").unwrap().contains("circle"));
}

#[test]
fn a_dimension_hides_a_parameter_of_its_name_inside_its_sketch_only() {
    let (eq, values, ..) = evaluated(vec![
        sketch("Sketch1", json!([dim("c_1", Some("wall"), "8 mm")])),
        extrude("Boss", "wall"),
    ]);
    assert_eq!(eq.scope(&values, 0).get("wall"), Some(Quantity::mm(8.0)));
    assert_eq!(eq.scope(&values, 1).get("wall"), Some(Quantity::mm(3.0)));
}

#[test]
fn driven_dimensions_and_equal_sketch_names() {
    let mut driven = dim("c_9", None, "1 mm");
    driven["driven"] = json!(true);
    driven.as_object_mut().unwrap().remove("value");
    let (eq, values, ..) = evaluated(vec![
        sketch("Sketch1", json!([driven, dim("c_1", None, "4 mm")])),
        sketch("Sketch1", json!([dim("c_1", None, "6 mm")])),
        extrude("Boss", "D2@Sketch1"),
    ]);
    // The driven dimension has no value but is counted in the numbering.
    assert_eq!(value_of(&eq, "D2@Sketch1"), Ok(4.0));
    // Two sketches called Sketch1 both have a D1... only D2 exists once; a shared key is
    // ambiguous for a later feature.
    assert_eq!(
        eq.scope(&values, 2).get("D2@Sketch1"),
        Some(Quantity::mm(4.0))
    );
    let (eq, values, ..) = evaluated(vec![
        sketch("S", json!([dim("c_1", None, "4 mm")])),
        sketch("S", json!([dim("c_1", None, "6 mm")])),
        extrude("Boss", "D1@S"),
    ]);
    assert_eq!(eq.scope(&values, 2).get("D1@S"), None);
    assert!(
        eq.scope(&values, 2)
            .why_missing("D1@S")
            .unwrap()
            .contains("two sketches")
    );
    // Each sketch still sees itself.
    assert_eq!(eq.scope(&values, 1).get("D1@S"), Some(Quantity::mm(6.0)));
}

#[test]
fn names_are_numbered_and_checked() {
    let definition =
        json!({"dimensions": [{"id": "c_1"}, {"id": "c_2", "name": "D1"}, {"id": "c_3"}]});
    let names = dimension_names(definition.as_object().unwrap());
    assert_eq!(names, vec!["D1", "D1", "D3"]);
    assert_eq!(next_dimension_name(&["D1".into(), "D2".into()]), "D3");
    assert!(check_dimension_name("D1").is_ok());
    assert!(check_dimension_name("1D").is_err());
    assert!(check_dimension_name("mm").is_err());
}

#[test]
fn a_plain_number_in_a_sum_takes_the_unit_of_the_dimension() {
    // `D1 - 20` and `D1 -10` (SolidWorks): the number is in the project's unit (mm here).
    let (eq, ..) = evaluated(vec![sketch(
        "Sketch1",
        json!([
            dim("c_1", None, "50 mm"),
            dim("c_2", None, "D1-20"),
            dim("c_3", None, "10 + D1"),
        ]),
    )]);
    assert_eq!(value_of(&eq, "D2@Sketch1"), Ok(30.0));
    assert_eq!(value_of(&eq, "D3@Sketch1"), Ok(60.0));
}
