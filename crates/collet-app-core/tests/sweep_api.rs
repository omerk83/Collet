//! `ModelingApi::sweep` through `collet_rebuild::Engine` on OpenCASCADE and `Shuffled`, verifying
//! closed-form volume, face classes, validity, and naming stability across face renumbering.
#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::f64::consts::PI;
use std::sync::Arc;

use collet_doc::{Feature, FeatureType, Object, Part, Project};
use collet_kernel_api::{Curve2, FaceId, KernelAdapter, Plane, shuffle::Shuffled};
use collet_rebuild::{
    Engine, FeatureError, FeatureKind, FeatureSet, Freedom, ModelingApi, Options, Sketch,
};
use collet_sketch::{entities_from_json, regions};
use serde_json::json;

struct ElbowFeature;

impl FeatureKind for ElbowFeature {
    fn type_name(&self) -> &str {
        "builtin/elbow"
    }
    fn label(&self) -> &str {
        "Elbow"
    }
    fn check(&self, definition: Object) -> Result<Object, String> {
        Ok(definition)
    }
    fn build(&self, feature: &Feature, api: &mut dyn ModelingApi) -> Result<(), FeatureError> {
        let profile_plane = Plane::new([30.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0])
            .ok_or_else(|| FeatureError::invalid("bad plane"))?;
        let entities = entities_from_json(&json!([
            {"id": "e_c1", "circle": {"center": [0.0, 0.0], "radius": 5.0}}
        ]))
        .map_err(|e| FeatureError::invalid(e.to_string()))?;
        let regs = regions(&entities, 1e-6).map_err(|e| FeatureError::invalid(e.to_string()))?;
        let sketch = Sketch {
            feature: feature.id.clone(),
            plane: profile_plane,
            entities,
            freedom: Freedom::default(),
            space: None,
        };
        let path = [Curve2::Arc {
            from: [30.0, 0.0],
            to: [0.0, 30.0],
            center: [0.0, 0.0],
            ccw: true,
        }];
        let made = api.sweep(&sketch, &regs, &path, Plane::XY)?;
        for body in made {
            api.add_body(body)?;
        }
        Ok(())
    }
}

fn build_elbow(
    project: &Project,
    part: &Part,
    kernel: Box<dyn KernelAdapter>,
) -> (f64, BTreeMap<String, usize>, usize, Vec<String>) {
    let kinds = Arc::new(FeatureSet::new().with(Arc::new(ElbowFeature)));
    let mut engine = Engine::new(kernel, kinds);
    let state = engine.rebuild(project, part, &Options::default()).unwrap();
    assert!(state.is_clean(), "expected clean rebuild");
    let bodies = state.bodies();
    assert_eq!(bodies.len(), 1);
    let body = &bodies[0];
    let validity = engine.kernel().check(body.kernel).unwrap();
    assert!(validity.valid && validity.closed);
    let vol = engine.kernel().mass_properties(body.kernel).unwrap().volume;
    let mut classes: BTreeMap<String, usize> = BTreeMap::new();
    for f in &body.topology.faces {
        *classes.entry(f.surface.class().to_owned()).or_default() += 1;
    }
    let mut names: Vec<String> = (0..body.topology.faces.len())
        .map(|i| body.names.face(FaceId(i as u32)).unwrap().name.to_string())
        .collect();
    names.sort();
    (vol, classes, body.names.unverified_faces(), names)
}

#[test]
fn modeling_api_sweep_elbow_is_valid_and_name_stable_under_shuffled() {
    let Some(k0) = collet_kernel_occt::open() else {
        let required = std::env::var("COLLET_REQUIRE_KERNELS").unwrap_or_default();
        assert!(
            !required.split(',').any(|k| k.trim() == "occt"),
            "COLLET_REQUIRE_KERNELS names occt, but this build does not have it"
        );
        return;
    };
    let project = Project::new("SweepTest");
    let mut part = Part::new("Elbow", "parts/elbow/part.json");
    let feature = Feature::new(
        FeatureType::builtin("elbow"),
        "Elbow",
        json!({}).as_object().unwrap().clone(),
    );
    part.features.push(Arc::new(feature));

    let (vol0, classes0, unverified0, names0) = build_elbow(&project, &part, k0);
    let expected = PI * PI * 25.0 * 30.0 / 2.0;
    assert!(
        (vol0 - expected).abs() < 1e-4 * expected,
        "vol {vol0} != {expected}"
    );
    assert_eq!(classes0.get("plane").copied(), Some(2));
    assert_eq!(classes0.get("torus").copied(), Some(1));
    assert_eq!(unverified0, 0, "all sweep face names should be verified");

    for seed in [7u64, 42, 999] {
        let k = Box::new(Shuffled::new(collet_kernel_occt::open().unwrap(), seed));
        let (vol, classes, unverified, names) = build_elbow(&project, &part, k);
        assert!((vol - vol0).abs() < 1e-6);
        assert_eq!(classes, classes0);
        assert_eq!(unverified, 0);
        assert_eq!(names, names0, "names changed under Shuffled seed {seed}");
    }
}
