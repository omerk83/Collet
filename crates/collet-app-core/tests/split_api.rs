//! `ModelingApi::split` through `collet_rebuild::Engine` on OpenCASCADE and `Shuffled`, verifying
//! closed-form volumes, validity, and naming stability across face renumbering.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use collet_doc::{Feature, FeatureType, Object, Part, Project};
use collet_kernel_api::{Extent, FaceId, KernelAdapter, Plane, shuffle::Shuffled};
use collet_rebuild::{
    Engine, FeatureError, FeatureKind, FeatureSet, Freedom, ModelingApi, Options, Sketch,
};
use collet_sketch::{entities_from_json, regions};
use serde_json::json;

struct SplitBoxFeature;

impl FeatureKind for SplitBoxFeature {
    fn type_name(&self) -> &str {
        "builtin/split_box"
    }
    fn label(&self) -> &str {
        "SplitBox"
    }
    fn check(&self, definition: Object) -> Result<Object, String> {
        Ok(definition)
    }
    fn build(&self, feature: &Feature, api: &mut dyn ModelingApi) -> Result<(), FeatureError> {
        let entities = entities_from_json(&json!([
            {"id": "e_a1", "line": {"from": [0.0, 0.0], "to": [40.0, 0.0]}},
            {"id": "e_a2", "line": {"from": [40.0, 0.0], "to": [40.0, 20.0]}},
            {"id": "e_a3", "line": {"from": [40.0, 20.0], "to": [0.0, 20.0]}},
            {"id": "e_a4", "line": {"from": [0.0, 20.0], "to": [0.0, 0.0]}}
        ]))
        .map_err(|e| FeatureError::invalid(e.to_string()))?;
        let regs = regions(&entities, 1e-6).map_err(|e| FeatureError::invalid(e.to_string()))?;
        let sketch = Sketch {
            feature: feature.id.clone(),
            plane: Plane::XY,
            entities,
            freedom: Freedom::default(),
            space: None,
        };
        let made = api.extrude(&sketch, &regs, Extent::blind(10.0))?;
        api.add_body(made[0])?;
        let cut_plane = Plane::new([10.0, 0.0, 0.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0])
            .ok_or_else(|| FeatureError::invalid("bad plane"))?;
        let halves = api.split(made[0], cut_plane)?;
        assert_eq!(halves.len(), 2);
        Ok(())
    }
}

fn build_split(
    project: &Project,
    part: &Part,
    kernel: Box<dyn KernelAdapter>,
) -> (Vec<f64>, usize, Vec<Vec<String>>) {
    let kinds = Arc::new(FeatureSet::new().with(Arc::new(SplitBoxFeature)));
    let mut engine = Engine::new(kernel, kinds);
    let state = engine.rebuild(project, part, &Options::default()).unwrap();
    assert!(state.is_clean(), "expected clean rebuild");
    let bodies = state.bodies();
    assert_eq!(bodies.len(), 2);
    let mut rows = Vec::new();
    let mut unverified = 0;
    for body in bodies {
        let validity = engine.kernel().check(body.kernel).unwrap();
        assert!(validity.valid && validity.closed);
        let vol = engine.kernel().mass_properties(body.kernel).unwrap().volume;
        unverified += body.names.unverified_faces();
        let mut names: Vec<String> = (0..body.topology.faces.len())
            .map(|i| body.names.face(FaceId(i as u32)).unwrap().name.to_string())
            .collect();
        names.sort();
        rows.push((vol, names));
    }
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    let vols = rows.iter().map(|r| r.0).collect();
    let names = rows.into_iter().map(|r| r.1).collect();
    (vols, unverified, names)
}

#[test]
fn modeling_api_split_is_valid_and_name_stable_under_shuffled() {
    let Some(k0) = collet_kernel_occt::open() else {
        let required = std::env::var("COLLET_REQUIRE_KERNELS").unwrap_or_default();
        assert!(
            !required.split(',').any(|k| k.trim() == "occt"),
            "COLLET_REQUIRE_KERNELS names occt, but this build does not have it"
        );
        return;
    };
    let project = Project::new("SplitTest");
    let mut part = Part::new("SplitBox", "parts/split/part.json");
    let feature = Feature::new(
        FeatureType::builtin("split_box"),
        "SplitBox",
        json!({}).as_object().unwrap().clone(),
    );
    part.features.push(Arc::new(feature));

    let (vols0, unverified0, names0) = build_split(&project, &part, k0);
    assert!((vols0[0] - 2000.0).abs() < 1e-4, "vol0={}", vols0[0]);
    assert!((vols0[1] - 6000.0).abs() < 1e-4, "vol1={}", vols0[1]);
    assert_eq!(unverified0, 0, "all split face names should be verified");

    for seed in [7u64, 42, 999] {
        let k = Box::new(Shuffled::new(collet_kernel_occt::open().unwrap(), seed));
        let (vols, unverified, names) = build_split(&project, &part, k);
        assert!((vols[0] - vols0[0]).abs() < 1e-6);
        assert!((vols[1] - vols0[1]).abs() < 1e-6);
        assert_eq!(unverified, 0);
        assert_eq!(names, names0, "names changed under Shuffled seed {seed}");
    }
}
