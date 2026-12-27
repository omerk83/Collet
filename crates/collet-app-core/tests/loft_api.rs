//! `ModelingApi::loft` through `collet_rebuild::Engine` on OpenCASCADE and `Shuffled`, verifying
//! closed-form volume, validity, and naming stability across face renumbering.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use collet_doc::{Feature, FeatureType, Object, Part, Project};
use collet_kernel_api::{FaceId, KernelAdapter, Plane, shuffle::Shuffled};
use collet_rebuild::{
    Engine, FeatureError, FeatureKind, FeatureSet, Freedom, ModelingApi, Options, Sketch,
};
use collet_sketch::{entities_from_json, regions};
use serde_json::json;

struct PrismoidFeature;

impl FeatureKind for PrismoidFeature {
    fn type_name(&self) -> &str {
        "builtin/prismoid"
    }
    fn label(&self) -> &str {
        "Prismoid"
    }
    fn check(&self, definition: Object) -> Result<Object, String> {
        Ok(definition)
    }
    fn build(&self, feature: &Feature, api: &mut dyn ModelingApi) -> Result<(), FeatureError> {
        let square = |half: f64, prefix: &str| {
            entities_from_json(&json!([
                {"id": format!("e_{prefix}1"), "line": {"from": [-half, -half], "to": [half, -half]}},
                {"id": format!("e_{prefix}2"), "line": {"from": [half, -half], "to": [half, half]}},
                {"id": format!("e_{prefix}3"), "line": {"from": [half, half], "to": [-half, half]}},
                {"id": format!("e_{prefix}4"), "line": {"from": [-half, half], "to": [-half, -half]}}
            ]))
            .map_err(|e| FeatureError::invalid(e.to_string()))
        };
        let e0 = square(20.0, "a")?;
        let r0 = regions(&e0, 1e-6).map_err(|e| FeatureError::invalid(e.to_string()))?;
        let s0 = Sketch {
            feature: feature.id.clone(),
            plane: Plane::XY,
            entities: e0,
            freedom: Freedom::default(),
            space: None,
        };
        let e1 = square(10.0, "b")?;
        let r1 = regions(&e1, 1e-6).map_err(|e| FeatureError::invalid(e.to_string()))?;
        let s1 = Sketch {
            feature: feature.id.clone(),
            plane: Plane::new([0.0, 0.0, 30.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0])
                .ok_or_else(|| FeatureError::invalid("bad plane"))?,
            entities: e1,
            freedom: Freedom::default(),
            space: None,
        };
        let made = api.loft(&[(&s0, &r0[0]), (&s1, &r1[0])], true)?;
        for body in made {
            api.add_body(body)?;
        }
        Ok(())
    }
}

fn build_prismoid(
    project: &Project,
    part: &Part,
    kernel: Box<dyn KernelAdapter>,
) -> (f64, usize, Vec<String>) {
    let kinds = Arc::new(FeatureSet::new().with(Arc::new(PrismoidFeature)));
    let mut engine = Engine::new(kernel, kinds);
    let state = engine.rebuild(project, part, &Options::default()).unwrap();
    assert!(state.is_clean(), "expected clean rebuild");
    let bodies = state.bodies();
    assert_eq!(bodies.len(), 1);
    let body = &bodies[0];
    let validity = engine.kernel().check(body.kernel).unwrap();
    assert!(validity.valid && validity.closed);
    let vol = engine.kernel().mass_properties(body.kernel).unwrap().volume;
    let mut names: Vec<String> = (0..body.topology.faces.len())
        .map(|i| body.names.face(FaceId(i as u32)).unwrap().name.to_string())
        .collect();
    names.sort();
    (vol, body.names.unverified_faces(), names)
}

#[test]
fn modeling_api_loft_prismoid_is_valid_and_name_stable_under_shuffled() {
    let Some(k0) = collet_kernel_occt::open() else {
        let required = std::env::var("COLLET_REQUIRE_KERNELS").unwrap_or_default();
        assert!(
            !required.split(',').any(|k| k.trim() == "occt"),
            "COLLET_REQUIRE_KERNELS names occt, but this build does not have it"
        );
        return;
    };
    let project = Project::new("LoftTest");
    let mut part = Part::new("Prismoid", "parts/prismoid/part.json");
    let feature = Feature::new(
        FeatureType::builtin("prismoid"),
        "Prismoid",
        json!({}).as_object().unwrap().clone(),
    );
    part.features.push(Arc::new(feature));

    let (vol0, unverified0, names0) = build_prismoid(&project, &part, k0);
    assert!((vol0 - 28000.0).abs() < 1e-2, "vol {vol0} != 28000");
    assert_eq!(unverified0, 0, "all loft face names should be verified");

    for seed in [7u64, 42, 999] {
        let k = Box::new(Shuffled::new(collet_kernel_occt::open().unwrap(), seed));
        let (vol, unverified, names) = build_prismoid(&project, &part, k);
        assert!((vol - vol0).abs() < 1e-6);
        assert_eq!(unverified, 0);
        assert_eq!(names, names0, "names changed under Shuffled seed {seed}");
    }
}
