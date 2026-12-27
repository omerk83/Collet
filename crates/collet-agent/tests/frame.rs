//! `frame_from_loads` builds an editable welded frame whose volume matches the closed form.
//! Skipped without OpenCASCADE.
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use collet_agent::ToolLayer;
use collet_app_core::{KernelChoice, Session};
use serde_json::{Value, json};

struct Project {
    folder: PathBuf,
    session: Session,
    layer: ToolLayer,
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

impl Project {
    fn new(name: &str) -> Option<Project> {
        if !KernelChoice::Occt.available() {
            let required = std::env::var("COLLET_REQUIRE_KERNELS").unwrap_or_default();
            assert!(!required.contains("occt"), "this build has no `occt`");
            return None;
        }
        let folder =
            std::env::temp_dir().join(format!("collet-frame-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let mut session = Session::create(&folder, "Frame").expect("creates");
        session.use_kernel(KernelChoice::Occt).expect("kernel");
        let layer = ToolLayer::new(&session);
        Some(Project {
            folder,
            session,
            layer,
        })
    }

    fn call(&mut self, name: &str, args: Value) -> Value {
        let result = self.layer.call(&mut self.session, name, args);
        assert!(!result.is_error, "{name}: {}", result.value);
        result.value
    }

    /// The volume of every body after a rebuild, and whether all features built.
    fn volume(&mut self) -> f64 {
        let report = self.call("rebuild", Value::Null);
        assert_eq!(report["clean"], true, "{report}");
        report["parts"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|p| p["bodies"].as_array().unwrap())
            .map(|b| b["volume"].as_f64().unwrap())
            .sum()
    }
}

fn close(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-6 * b.abs(), "{a} is not {b}");
}

/// Cross-section of an SHS with the corner radii of EN 10219-2 (walls up to 6 mm).
fn area(size: &str) -> f64 {
    let n: Vec<f64> = size
        .trim_start_matches("SHS ")
        .split('x')
        .map(|n| n.parse().unwrap())
        .collect();
    let (b, t) = (n[0], n[2]);
    assert!(t <= 6.0);
    let square = |b: f64, r: f64| b * b - (4.0 - std::f64::consts::PI) * r * r;
    square(b, 2.0 * t) - square(b - 2.0 * t, t)
}

/// The length of steel in a frame `l` by `w`, top at `h`, of a `b` wide tube.
fn steel(l: f64, w: f64, h: f64, b: f64, cross: f64) -> f64 {
    2.0 * (l + w) + 4.0 * (h - b) + cross * (l.min(w) - b)
}

fn loads() -> Value {
    let at = |x: f64, y: f64, kg: f64| json!({"at": [x, y, 850.0], "mass_kg": kg});
    json!([
        at(0.0, 0.0, 10.0),
        at(1200.0, 0.0, 10.0),
        at(1200.0, 600.0, 10.0),
        at(0.0, 600.0, 10.0),
        at(400.0, 300.0, 80.0),
        at(800.0, 250.0, 80.0),
    ])
}

#[test]
fn a_frame_follows_its_parameters() {
    let Some(mut p) = Project::new("loads") else {
        return;
    };
    let made = p.call(
        "frame_from_loads",
        json!({"part": "Bench", "loads": loads()}),
    );
    let result = &made["result"];
    assert_eq!(result["passes"], true, "{result}");
    assert_eq!(result["cross_beams"], 2, "{result}");
    let size = result["size"].as_str().unwrap().to_owned();
    let b: f64 = size[4..].split('x').next().unwrap().parse().unwrap();
    close(
        p.volume(),
        area(&size) * steel(1200.0, 600.0, 850.0, b, 2.0),
    );
    for (name, value) in [
        ("frame_length", "1500 mm"),
        ("frame_width", "700 mm"),
        ("frame_height", "600 mm"),
    ] {
        p.call(
            "parameter_set",
            json!({"part": result["part"], "name": name, "expr": value}),
        );
    }
    close(
        p.volume(),
        area(&size) * steel(1500.0, 700.0, 600.0, b, 2.0),
    );
}

#[test]
fn a_frame_deeper_than_long_and_an_impossible_one() {
    let Some(mut p) = Project::new("deep") else {
        return;
    };
    let at = |x: f64, y: f64| json!({"at": [x, y, 500.0], "mass_kg": 20.0});
    let made = p.call(
        "frame_from_loads",
        json!({"loads": [at(100.0, 100.0), at(500.0, 1100.0), at(300.0, 600.0)],
            "floor_z": -100.0}),
    );
    let size = made["result"]["size"].as_str().unwrap().to_owned();
    let b: f64 = size[4..].split('x').next().unwrap().parse().unwrap();
    close(
        p.volume(),
        area(&size) * steel(400.0, 1000.0, 600.0, b, 1.0),
    );
    let refused = p.layer.call(
        &mut p.session,
        "frame_from_loads",
        json!({"part": "Other", "loads": [at(0.0, 0.0)]}),
    );
    assert!(refused.is_error, "{}", refused.value);
    assert_eq!(p.session.bus().working().project.parts().count(), 1);
}
