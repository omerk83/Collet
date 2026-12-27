//! Ellipse and spline profiles swept through `collet_rebuild::Engine` on OpenCASCADE and
//! `Shuffled`: closed-form volumes, validity, one face per sketch curve.
#![allow(clippy::unwrap_used)]

use std::f64::consts::{PI, TAU};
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

/// Volume and sorted face names of the one body made.
fn build(entities: &Value, revolve: bool, kernel: Box<dyn KernelAdapter>) -> (f64, Vec<String>) {
    let project = Project::new("CurvesTest");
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
        revolve,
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
    let bodies = state.bodies();
    assert_eq!(bodies.len(), 1);
    let body = &bodies[0];
    let validity = engine.kernel().check(body.kernel).unwrap();
    assert!(validity.valid && validity.closed, "{validity:?}");
    assert_eq!(body.names.unverified_faces(), 0);
    let mut names: Vec<String> = (0..body.topology.faces.len())
        .map(|i| body.names.face(FaceId(i as u32)).unwrap().name.to_string())
        .collect();
    names.sort();
    let volume = engine.kernel().mass_properties(body.kernel).unwrap().volume;
    (volume, names)
}

/// Twice the signed area and first moment about Y of the region under `points`' spline,
/// closed by the line y = 0, from a fine sampling.
fn under(points: &[[f64; 2]]) -> (f64, f64) {
    let line = collet_sketch::curve::spline_polyline(points, false, 4000);
    line.windows(2).fold((0.0, 0.0), |(area, moment), w| {
        let width = w[1][0] - w[0][0];
        let (a, b) = (w[0][1], w[1][1]);
        let x = w[0][0];
        (
            area + width * (a + b) / 2.0,
            // The integral of x y over a strip with y linear in x.
            moment + width * (x * (a + b) / 2.0 + width * (a + 2.0 * b) / 6.0),
        )
    })
}

#[test]
fn ellipses_and_splines_extrude_and_revolve() {
    if collet_kernel_occt::open().is_none() {
        let required = std::env::var("COLLET_REQUIRE_KERNELS").unwrap_or_default();
        assert!(
            !required.split(',').any(|k| k.trim() == "occt"),
            "COLLET_REQUIRE_KERNELS names occt, but this build does not have it"
        );
        return;
    }
    let open = || collet_kernel_occt::open().unwrap();
    // Semi-axes 8 (turned 30 degrees) and 3; and one whose second axis is the longer.
    let (s, c) = (PI / 6.0).sin_cos();
    let tilted = json!([{"id": "e_e", "ellipse": {
        "center": [20, 0],
        "major": [20.0 + 8.0 * c, 8.0 * s],
        "minor": [20.0 - 3.0 * s, 3.0 * c]
    }}]);
    let tall = json!([{"id": "e_e", "ellipse": {
        "center": [20, 0], "major": [23, 0], "minor": [20, -8]
    }}]);
    // A spline from (10, 0) over to (30, 0), closed by a line; and the same spline drawn
    // the other way.
    let points = [[10.0, 0.0], [14.0, 7.0], [23.0, 5.0], [30.0, 0.0]];
    let cap = |p: Vec<[f64; 2]>| {
        json!([
            {"id": "e_l", "line": {"from": [10, 0], "to": [30, 0]}},
            {"id": "e_s", "spline": {"points": p}}
        ])
    };
    let spline = cap(points.to_vec());
    let back = cap(points.iter().rev().copied().collect());
    // A closed spline through four points, and a plate with an elliptical hole.
    let blob = json!([{"id": "e_b", "spline": {
        "points": [[10, 0], [20, -6], [30, 0], [20, 9]], "closed": true
    }}]);
    let plate = json!([
        {"id": "e_1", "line": {"from": [0, -10], "to": [40, -10]}},
        {"id": "e_2", "line": {"from": [40, -10], "to": [40, 10]}},
        {"id": "e_3", "line": {"from": [40, 10], "to": [0, 10]}},
        {"id": "e_4", "line": {"from": [0, 10], "to": [0, -10]}},
        {"id": "e_e", "ellipse": {"center": [20, 0], "major": [28, 0], "minor": [20, 4]}}
    ]);
    let (area, moment) = under(&points);
    let entities = entities_from_json(&blob).unwrap();
    let blob_area = regions(&entities, 1e-6).unwrap()[0].area();

    // (sketch, revolved, volume, faces)
    let cases = [
        (&tilted, false, PI * 8.0 * 3.0 * 10.0, 3),
        (&tall, false, PI * 8.0 * 3.0 * 10.0, 3),
        (&tilted, true, TAU * 20.0 * PI * 8.0 * 3.0, 1),
        (&spline, false, area * 10.0, 4),
        (&back, false, area * 10.0, 4),
        (&spline, true, TAU * moment, 2),
        (&blob, false, blob_area * 10.0, 3),
        (&plate, false, (800.0 - PI * 32.0) * 10.0, 7),
    ];
    for (i, (sketch, revolve, volume, faces)) in cases.into_iter().enumerate() {
        let (got, names) = build(sketch, revolve, open());
        assert!(
            (got - volume).abs() < 1e-6 * volume,
            "case {i}: volume {got}, not {volume}"
        );
        assert_eq!(names.len(), faces, "case {i}: {names:?}");
        for seed in [7u64, 42] {
            let kernel = Box::new(Shuffled::new(open(), seed));
            assert_eq!(
                build(sketch, revolve, kernel).1,
                names,
                "case {i} seed {seed}"
            );
        }
    }
}
