//! Sketch text extruded through `collet_rebuild::Engine` on OpenCASCADE and `Shuffled`: the
//! volume is the letters' own area times the depth, and every face has its own name.
#![allow(clippy::unwrap_used)]

use std::f64::consts::TAU;
use std::sync::Arc;

use collet_doc::{Feature, FeatureType, Object, Part, Project};
use collet_kernel_api::{Extent, FaceId, KernelAdapter, Plane, shuffle::Shuffled};
use collet_rebuild::{
    Engine, FeatureError, FeatureKind, FeatureSet, Freedom, ModelingApi, Options, Sketch,
};
use collet_sketch::{entities_from_json, regions};
use serde_json::{Value, json};

struct Swept {
    entities: Value,
    revolve: bool,
}

impl FeatureKind for Swept {
    fn type_name(&self) -> &str {
        "builtin/swept"
    }
    fn label(&self) -> &str {
        "Swept"
    }
    fn check(&self, definition: Object) -> Result<Object, String> {
        Ok(definition)
    }
    fn build(&self, feature: &Feature, api: &mut dyn ModelingApi) -> Result<(), FeatureError> {
        let entities =
            entities_from_json(&self.entities).map_err(|e| FeatureError::invalid(e.to_string()))?;
        let mut regs =
            regions(&entities, 1e-6).map_err(|e| FeatureError::invalid(e.to_string()))?;
        // As features do: the faces inside a hole are not swept.
        regs.retain(|r| r.depth % 2 == 0);
        let sketch = Sketch {
            feature: feature.id.clone(),
            plane: Plane::XY,
            entities,
            freedom: Freedom::default(),
            space: None,
        };
        let made = if self.revolve {
            // About the sketch's Y axis.
            api.revolve(
                &sketch,
                &regs,
                [[0.0, 0.0], [0.0, 1.0]],
                Extent { from: 0.0, to: TAU },
            )?
        } else {
            api.extrude(&sketch, &regs, Extent::blind(10.0))?
        };
        for body in made {
            api.add_body(body)?;
        }
        Ok(())
    }
}

/// Volume of all bodies and their sorted face names.
fn build(entities: &Value, kernel: Box<dyn KernelAdapter>) -> (f64, Vec<String>) {
    let project = Project::new("TextTest");
    let mut part = Part::new("Swept", "parts/swept/part.json");
    let mut feature = Feature::new(
        FeatureType::builtin("swept"),
        "Swept",
        json!({}).as_object().unwrap().clone(),
    );
    feature.id = "f_swept".parse().unwrap();
    part.features.push(Arc::new(feature));
    let kind = Swept {
        entities: entities.clone(),
        revolve: false,
    };
    let kinds = Arc::new(FeatureSet::new().with(Arc::new(kind)));
    let mut engine = Engine::new(kernel, kinds);
    let state = engine
        .rebuild(&project, &part, &Options::default())
        .unwrap();
    let errors: Vec<String> = state
        .features
        .iter()
        .map(|f| format!("{:?}", f.status))
        .collect();
    assert!(state.is_clean(), "{errors:?}");
    let mut volume = 0.0;
    let mut names = Vec::new();
    for body in state.bodies() {
        let validity = engine.kernel().check(body.kernel).unwrap();
        assert!(validity.valid && validity.closed, "{validity:?}");
        assert_eq!(body.names.unverified_faces(), 0);
        for i in 0..body.topology.faces.len() {
            names.push(body.names.face(FaceId(i as u32)).unwrap().name.to_string());
        }
        volume += engine.kernel().mass_properties(body.kernel).unwrap().volume;
    }
    names.sort();
    (volume, names)
}

#[test]
fn text_extrudes_alone_and_as_holes_in_a_plate() {
    if collet_kernel_occt::open().is_none() {
        let required = std::env::var("COLLET_REQUIRE_KERNELS").unwrap_or_default();
        assert!(
            !required.split(',').any(|k| k.trim() == "occt"),
            "COLLET_REQUIRE_KERNELS names occt, but this build does not have it"
        );
        return;
    }
    let open = || collet_kernel_occt::open().unwrap();
    let text = json!({"id": "e_t", "text": {"at": [5, 5], "string": "Bo8 %", "height": 10}});
    let line = |id: &str, a: [i32; 2], b: [i32; 2]| json!({"id": id, "line": {"from": a, "to": b}});
    let plate = json!([
        text,
        line("e_a", [0, 0], [60, 0]),
        line("e_b", [60, 0], [60, 20]),
        line("e_c", [60, 20], [0, 20]),
        line("e_d", [0, 20], [0, 0])
    ]);
    for entities in [json!([text]), plate] {
        let found = regions(&entities_from_json(&entities).unwrap(), 1e-6).unwrap();
        let area: f64 = found
            .iter()
            .filter(|r| r.depth % 2 == 0)
            .map(collet_sketch::Region::area)
            .sum();
        let (volume, names) = build(&entities, open());
        assert!(
            (volume - 10.0 * area).abs() < 1e-6 * volume,
            "volume {volume}, not {}",
            10.0 * area
        );
        let mut unique = names.clone();
        unique.dedup();
        // Each solid has its own two caps; every side face is named once.
        let sides = |n: &[String]| n.iter().filter(|n| n.contains("/side/")).count();
        assert_eq!(sides(&unique), sides(&names), "{names:?}");
        let (shuffled, renamed) = build(&entities, Box::new(Shuffled::new(open(), 1)));
        assert!((shuffled - volume).abs() < 1e-9 * volume);
        assert_eq!(renamed, names);
    }
}
