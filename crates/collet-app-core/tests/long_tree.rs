//! Task 14-0: how long a part with 300 features takes to rebuild and to edit. The baseline for
//! 14-4, which has to bring an edit under 2 s. Slow, so it runs only when asked:
//!
//! ```text
//! cargo test --release -p collet-app-core --test long_tree -- --ignored --nocapture
//! ```
//!
//! The part is a 260 x 240 x 10 plate with 149 through holes, each its own sketch and cut.
//! Needs OpenCASCADE.
#![allow(clippy::unwrap_used)]

use std::f64::consts::PI;
use std::sync::Arc;
use std::time::Instant;

use collet_core::FeatureId;
use collet_doc::{Feature, FeatureType, Part, Project};
use collet_kernel_api::TessTol;
use collet_rebuild::{Engine, Options, PartState, Status};
use serde_json::{Value, json};

const HOLES: usize = 149;

fn feature(id: &str, kind: &str, definition: Value) -> Arc<Feature> {
    let Value::Object(definition) = definition else {
        panic!("object")
    };
    let mut f = Feature::new(FeatureType(kind.to_owned()), id, definition);
    f.id = FeatureId::parse(id).unwrap();
    Arc::new(f)
}

fn hole_sketch(i: usize, radius: f64) -> Arc<Feature> {
    let centre = [15.0 + 19.0 * (i % 13) as f64, 15.0 + 19.0 * (i / 13) as f64];
    feature(
        &format!("f_s{i}"),
        "builtin/sketch",
        json!({"plane": {"datum": "XY"},
               "entities": [{"id": "e_c1", "circle": {"center": centre, "radius": radius}}]}),
    )
}

fn base(depth: f64) -> Arc<Feature> {
    feature(
        "f_base",
        "builtin/extrude",
        json!({"profile": {"sketch": "f_sk"}, "depth": format!("{depth} mm")}),
    )
}

fn plate() -> Part {
    let corners = [[0.0, 0.0], [260.0, 0.0], [260.0, 240.0], [0.0, 240.0]];
    let sides: Vec<Value> = (0..4)
        .map(|i| json!({"id": format!("e_r{}", i + 1), "line": {"from": corners[i], "to": corners[(i + 1) % 4]}}))
        .collect();
    let mut part = Part::new("Plate", "parts/plate");
    part.features = vec![
        feature(
            "f_sk",
            "builtin/sketch",
            json!({"plane": {"datum": "XY"}, "entities": sides}),
        ),
        base(10.0),
    ];
    for i in 0..HOLES {
        part.features.push(hole_sketch(i, 3.0));
        part.features.push(feature(
            &format!("f_h{i}"),
            "builtin/extrude",
            json!({"profile": {"sketch": format!("f_s{i}")}, "operation": "cut",
                   "end": "through_all"}),
        ));
    }
    part
}

/// Rebuilds, checks that everything built and the volume is right, and prints the time.
fn timed(engine: &mut Engine, part: &Part, what: &str, volume: f64) -> PartState {
    let start = Instant::now();
    let state = engine
        .rebuild(&Project::new("Timing"), part, &Options::default())
        .unwrap();
    let took = start.elapsed();
    let reused = state.features.iter().filter(|f| f.reused).count();
    println!("{what}: {:.2} s, {reused} reused", took.as_secs_f64());
    for f in &state.features {
        assert_eq!(f.status, Status::Built, "{}", f.id);
    }
    let measured: f64 = state
        .bodies()
        .iter()
        .map(|b| engine.kernel().mass_properties(b.kernel).unwrap().volume)
        .sum();
    assert!((measured - volume).abs() < 1e-6 * volume, "{measured}");
    state
}

#[test]
#[ignore = "takes minutes; run by hand with --release"]
fn three_hundred_features() {
    let Some(kernel) = collet_kernel_occt::open() else {
        eprintln!("skipped: this build has no OpenCASCADE kernel (see docs/building.md)");
        return;
    };
    let mut engine = Engine::new(kernel, Arc::new(collet_features::builtin()));
    let mut part = plate();
    assert_eq!(part.features.len(), 300);
    let volume = |depth: f64, odd_radius: f64| {
        let odd = odd_radius * odd_radius;
        depth * (260.0 * 240.0 - PI * (9.0 * (HOLES - 1) as f64 + odd))
    };

    let state = timed(&mut engine, &part, "full rebuild", volume(10.0, 3.0));
    let start = Instant::now();
    for body in state.bodies() {
        engine
            .kernel()
            .tessellate(body.kernel, &TessTol::default())
            .unwrap();
    }
    println!("mesh of the result: {:.2} s", start.elapsed().as_secs_f64());
    timed(&mut engine, &part, "no change", volume(10.0, 3.0));

    let at = |i: usize| 2 + 2 * i;
    part.features[at(HOLES - 1)] = hole_sketch(HOLES - 1, 4.0);
    timed(&mut engine, &part, "edit the last hole", volume(10.0, 4.0));
    part.features[at(HOLES - 1)] = hole_sketch(HOLES - 1, 3.0);
    part.features[at(HOLES / 2)] = hole_sketch(HOLES / 2, 4.0);
    timed(&mut engine, &part, "edit a middle hole", volume(10.0, 4.0));
    part.features[1] = base(12.0);
    timed(&mut engine, &part, "edit the plate", volume(12.0, 4.0));
}
