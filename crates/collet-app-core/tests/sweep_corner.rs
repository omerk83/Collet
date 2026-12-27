//! Sweeps along a path with a sharp corner, and paths that do not start at the profile
//! (issues 256 and 257).
#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use collet_doc::{Feature, FeatureType, Object, Part, Project};
use collet_kernel_api::{Curve2, Plane};
use collet_rebuild::{
    Engine, FeatureError, FeatureKind, FeatureSet, Freedom, ModelingApi, Options, Sketch, Status,
};
use collet_sketch::{entities_from_json, regions};
use serde_json::json;

struct Along {
    path: Vec<Curve2>,
}

impl FeatureKind for Along {
    fn type_name(&self) -> &str {
        "builtin/along"
    }
    fn label(&self) -> &str {
        "Along"
    }
    fn check(&self, definition: Object) -> Result<Object, String> {
        Ok(definition)
    }
    fn build(&self, feature: &Feature, api: &mut dyn ModelingApi) -> Result<(), FeatureError> {
        // A 4 x 2 rectangle on the YZ plane, about the origin.
        let entities = entities_from_json(&json!([
            {"id": "e_1", "line": {"from": [-2, -1], "to": [2, -1]}},
            {"id": "e_2", "line": {"from": [2, -1], "to": [2, 1]}},
            {"id": "e_3", "line": {"from": [2, 1], "to": [-2, 1]}},
            {"id": "e_4", "line": {"from": [-2, 1], "to": [-2, -1]}}
        ]))
        .map_err(|e| FeatureError::invalid(e.to_string()))?;
        let found = regions(&entities, 1e-6).map_err(|e| FeatureError::invalid(e.to_string()))?;
        let sketch = Sketch {
            feature: feature.id.clone(),
            plane: Plane::new([0.0; 3], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]).unwrap(),
            entities,
            freedom: Freedom::default(),
            space: None,
        };
        for body in api.sweep(&sketch, &found, &self.path, Plane::XY)? {
            api.add_body(body)?;
        }
        Ok(())
    }
}

/// The volume of the swept body, or the feature's error.
fn sweep(path: Vec<Curve2>) -> Result<f64, String> {
    let kernel = collet_kernel_occt::open().unwrap();
    let project = Project::new("Corner");
    let mut part = Part::new("Along", "parts/along/part.json");
    part.features.push(Arc::new(Feature::new(
        FeatureType::builtin("along"),
        "Along",
        json!({}).as_object().unwrap().clone(),
    )));
    let kinds = Arc::new(FeatureSet::new().with(Arc::new(Along { path })));
    let mut engine = Engine::new(kernel, kinds);
    let state = engine
        .rebuild(&project, &part, &Options::default())
        .unwrap();
    if let Status::Error(error) = &state.features[0].status {
        return Err(error.to_string());
    }
    let body = &state.bodies()[0];
    assert_eq!(body.names.unverified_faces(), 0);
    let validity = engine.kernel().check(body.kernel).unwrap();
    assert!(validity.valid && validity.closed, "{validity:?}");
    Ok(engine.kernel().mass_properties(body.kernel).unwrap().volume)
}

#[test]
fn corners_are_mitred_and_the_path_must_meet_the_profile() {
    if collet_kernel_occt::open().is_none() {
        let required = std::env::var("COLLET_REQUIRE_KERNELS").unwrap_or_default();
        assert!(
            !required.split(',').any(|k| k.trim() == "occt"),
            "COLLET_REQUIRE_KERNELS names occt, but this build does not have it"
        );
        return;
    }
    let line = |from, to| Curve2::Line { from, to };
    // Along X, then a right angle along Y: the area times the two legs.
    let corner = vec![
        line([0.0, 0.0], [30.0, 0.0]),
        line([30.0, 0.0], [30.0, 20.0]),
    ];
    let v = sweep(corner).unwrap();
    assert!((v - 8.0 * 50.0).abs() < 1e-6 * v, "{v}");
    // Drawn from the far end towards the profile: run from the profile.
    let v = sweep(vec![line([25.0, 0.0], [0.0, 0.0])]).unwrap();
    assert!((v - 8.0 * 25.0).abs() < 1e-6 * v, "{v}");
    // Neither end on the profile's plane.
    let error = sweep(vec![line([13.7, 0.0], [42.4, 0.0])]).unwrap_err();
    assert!(error.contains("profile's plane"), "{error}");
}
