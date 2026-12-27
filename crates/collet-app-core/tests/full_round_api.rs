//! `ModelingApi::full_round` through `collet_rebuild::Engine` on OpenCASCADE and `Shuffled`:
//! closed-form volume, validity, and naming that does not depend on how the kernel numbers faces.
#![allow(clippy::unwrap_used)]

use std::f64::consts::PI;
use std::sync::Arc;

use collet_doc::{Feature, FeatureType, Object, Part, Project, Selection};
use collet_kernel_api::{Extent, FaceId, KernelAdapter, Plane, shuffle::Shuffled};
use collet_rebuild::{
    Engine, FeatureError, FeatureKind, FeatureSet, Freedom, ModelingApi, Options, Sketch,
};
use collet_sketch::{entities_from_json, regions};
use serde_json::json;

struct RoundedBlock;

impl FeatureKind for RoundedBlock {
    fn type_name(&self) -> &str {
        "builtin/rounded_block"
    }
    fn label(&self) -> &str {
        "RoundedBlock"
    }
    fn check(&self, definition: Object) -> Result<Object, String> {
        Ok(definition)
    }
    fn build(&self, feature: &Feature, api: &mut dyn ModelingApi) -> Result<(), FeatureError> {
        let entities = entities_from_json(&json!([
            {"id": "e_a1", "line": {"from": [0.0, 0.0], "to": [40.0, 0.0]}},
            {"id": "e_a2", "line": {"from": [40.0, 0.0], "to": [40.0, 10.0]}},
            {"id": "e_a3", "line": {"from": [40.0, 10.0], "to": [0.0, 10.0]}},
            {"id": "e_a4", "line": {"from": [0.0, 10.0], "to": [0.0, 0.0]}}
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
        let made = api.extrude(&sketch, &regs, Extent::blind(20.0))?;
        api.add_body(made[0])?;
        let id = feature.id.to_string();
        let mut pick = |name: &str| -> Result<_, FeatureError> {
            let selection = Selection::from_json(&json!({"face": format!("{id}/{name}")}))
                .map_err(|e| FeatureError::invalid(e.to_string()))?;
            api.select(&selection)?
                .items
                .into_iter()
                .next()
                .ok_or_else(|| FeatureError::invalid(format!("no face {name}")))
        };
        let top = pick("cap-end")?;
        let side1 = pick("side/e_a1")?;
        let side2 = pick("side/e_a3")?;
        api.full_round(top, [side1, side2])
    }
}

fn build(
    project: &Project,
    part: &Part,
    kernel: Box<dyn KernelAdapter>,
) -> (f64, usize, Vec<String>) {
    let kinds = Arc::new(FeatureSet::new().with(Arc::new(RoundedBlock)));
    let mut engine = Engine::new(kernel, kinds);
    let state = engine.rebuild(project, part, &Options::default()).unwrap();
    assert!(state.is_clean(), "expected a clean rebuild");
    let bodies = state.bodies();
    assert_eq!(bodies.len(), 1);
    let body = &bodies[0];
    let validity = engine.kernel().check(body.kernel).unwrap();
    assert!(validity.valid && validity.closed);
    let volume = engine.kernel().mass_properties(body.kernel).unwrap().volume;
    let mut names: Vec<String> = (0..body.topology.faces.len())
        .map(|i| body.names.face(FaceId(i as u32)).unwrap().name.to_string())
        .collect();
    names.sort();
    (volume, body.names.unverified_faces(), names)
}

#[test]
fn a_full_round_is_valid_and_keeps_its_names_when_the_kernel_renumbers() {
    let Some(first) = collet_kernel_occt::open() else {
        let required = std::env::var("COLLET_REQUIRE_KERNELS").unwrap_or_default();
        assert!(
            !required.split(',').any(|k| k.trim() == "occt"),
            "COLLET_REQUIRE_KERNELS names occt, but this build does not have it"
        );
        return;
    };
    let project = Project::new("FullRound");
    let mut part = Part::new("Block", "parts/block/part.json");
    part.features.push(Arc::new(Feature::new(
        FeatureType::builtin("rounded_block"),
        "RoundedBlock",
        json!({}).as_object().unwrap().clone(),
    )));

    let (volume, unverified, names) = build(&project, &part, first);
    let expected = 8000.0 - 2.0 * 40.0 * (25.0 - PI * 25.0 / 4.0);
    assert!((volume - expected).abs() < 1e-4, "volume {volume}");
    assert_eq!(unverified, 0, "every name of the result is verified");
    assert_eq!(names.len(), 6, "five planes and the round: {names:?}");
    assert!(
        names.iter().any(|n| n.ends_with("/cap-end")),
        "the round carries the name of the face it replaced: {names:?}"
    );

    for seed in [7u64, 42, 999] {
        let kernel = Box::new(Shuffled::new(collet_kernel_occt::open().unwrap(), seed));
        let (v, u, n) = build(&project, &part, kernel);
        assert!((v - volume).abs() < 1e-6);
        assert_eq!(u, 0);
        assert_eq!(n, names, "names changed under Shuffled seed {seed}");
    }
}
