//! `ModelingApi` move, copy and remove of whole bodies through `collet_rebuild::Engine` on
//! OpenCASCADE and `Shuffled`: closed-form volume and centre, and names that stay.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use collet_doc::{Feature, FeatureType, Object, Part, Project};
use collet_kernel_api::{Extent, FaceId, KernelAdapter, Plane, Transform, shuffle::Shuffled};
use collet_rebuild::{
    Engine, FeatureError, FeatureKind, FeatureSet, Freedom, ModelingApi, Options, Sketch,
};
use collet_sketch::{entities_from_json, regions};
use serde_json::json;

/// A 40 x 20 x 10 box, then what the case does with it.
#[derive(Clone, Copy)]
enum Case {
    Keep,
    Move,
    Copy,
    Remove,
}

struct BoxFeature(Case);

fn shift(x: f64, z: f64) -> Transform {
    Transform {
        rotation: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        translation: [x, 0.0, z],
    }
}

impl FeatureKind for BoxFeature {
    fn type_name(&self) -> &str {
        "builtin/body_box"
    }
    fn label(&self) -> &str {
        "BodyBox"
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
        match self.0 {
            Case::Keep => {}
            Case::Move => {
                let moved = api.move_body(made[0], &shift(100.0, 5.0))?;
                assert_eq!(api.bodies(), vec![moved]);
                assert!(
                    api.remove_body(made[0]).is_err(),
                    "the old handle is used up"
                );
            }
            Case::Copy => {
                let first = api.copy_body(made[0], &shift(50.0, 0.0), [1, 0])?;
                let second = api.copy_body(made[0], &shift(100.0, 0.0), [2, 0])?;
                assert_eq!(api.bodies(), vec![made[0], first, second]);
            }
            Case::Remove => {
                api.remove_body(made[0])?;
                assert!(api.bodies().is_empty());
                assert!(api.move_body(made[0], &shift(1.0, 0.0)).is_err());
            }
        }
        Ok(())
    }
}

/// Volume, centre and sorted face names of each body, in the part's order.
type Rows = Vec<(f64, [f64; 3], Vec<String>)>;

fn build(case: Case, kernel: Box<dyn KernelAdapter>) -> Rows {
    let project = Project::new("BodiesTest");
    let mut part = Part::new("BodyBox", "parts/body/part.json");
    let mut feature = Feature::new(
        FeatureType::builtin("body_box"),
        "BodyBox",
        json!({}).as_object().unwrap().clone(),
    );
    // One id for every run, so names can be compared between runs.
    feature.id = "f_bodies".parse().unwrap();
    part.features.push(Arc::new(feature));
    let kinds = Arc::new(FeatureSet::new().with(Arc::new(BoxFeature(case))));
    let mut engine = Engine::new(kernel, kinds);
    let state = engine
        .rebuild(&project, &part, &Options::default())
        .unwrap();
    assert!(state.is_clean(), "expected clean rebuild");
    let mut rows = Vec::new();
    for body in state.bodies() {
        let validity = engine.kernel().check(body.kernel).unwrap();
        assert!(validity.valid && validity.closed);
        let mass = engine.kernel().mass_properties(body.kernel).unwrap();
        assert_eq!(body.names.unverified_faces(), 0);
        let mut names: Vec<String> = (0..body.topology.faces.len())
            .map(|i| body.names.face(FaceId(i as u32)).unwrap().name.to_string())
            .collect();
        names.sort();
        rows.push((mass.volume, mass.centroid, names));
    }
    rows
}

fn near(row: &(f64, [f64; 3], Vec<String>), centre: [f64; 3]) {
    assert!((row.0 - 8000.0).abs() < 1e-4, "volume {}", row.0);
    for (got, want) in row.1.iter().zip(centre) {
        assert!((got - want).abs() < 1e-6, "centre {:?}", row.1);
    }
}

#[test]
fn move_copy_and_remove_bodies() {
    if collet_kernel_occt::open().is_none() {
        let required = std::env::var("COLLET_REQUIRE_KERNELS").unwrap_or_default();
        assert!(
            !required.split(',').any(|k| k.trim() == "occt"),
            "COLLET_REQUIRE_KERNELS names occt, but this build does not have it"
        );
        return;
    }
    let open = || collet_kernel_occt::open().unwrap();
    let kept = build(Case::Keep, open());
    for seed in [0u64, 7, 42] {
        let kernel = || -> Box<dyn KernelAdapter> {
            if seed == 0 {
                open()
            } else {
                Box::new(Shuffled::new(open(), seed))
            }
        };
        let moved = build(Case::Move, kernel());
        assert_eq!(moved.len(), 1);
        near(&moved[0], [120.0, 10.0, 10.0]);
        assert_eq!(moved[0].2, kept[0].2, "a move keeps the names");

        let copied = build(Case::Copy, kernel());
        assert_eq!(copied.len(), 3);
        near(&copied[0], [20.0, 10.0, 5.0]);
        near(&copied[1], [70.0, 10.0, 5.0]);
        near(&copied[2], [120.0, 10.0, 5.0]);
        assert_eq!(copied[0].2, kept[0].2);
        for name in &copied[1].2 {
            assert!(
                name.contains("/instance/") && name.ends_with("#1"),
                "{name}"
            );
        }
        assert!(copied[2].2.iter().all(|n| n.ends_with("#2")));

        assert!(build(Case::Remove, kernel()).is_empty());
    }
}
