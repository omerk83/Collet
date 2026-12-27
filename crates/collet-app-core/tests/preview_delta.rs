//! The material a feature adds and removes (WP1 of the tool-previews plan), against closed
//! forms. Needs OpenCASCADE; skipped without it unless `COLLET_REQUIRE_KERNELS` names `occt`.
#![allow(clippy::unwrap_used)]

use collet_app_core::{KernelChoice, Session};
use collet_commands::Actor;
use serde_json::{Value, json};

struct Model {
    session: Session,
    part: Value,
    sketches: u32,
}

impl Model {
    fn new(name: &str) -> Option<Model> {
        let dir = std::env::temp_dir().join(format!("collet-delta-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut session = Session::create(&dir, "Delta").unwrap();
        if session.use_kernel(KernelChoice::Occt).is_err() {
            let required = std::env::var("COLLET_REQUIRE_KERNELS").unwrap_or_default();
            assert!(
                !required.split(',').any(|k| k.trim() == "occt"),
                "COLLET_REQUIRE_KERNELS names occt, but this build does not have it"
            );
            eprintln!("skipped: this build has no OpenCASCADE kernel (see docs/building.md)");
            return None;
        }
        let part = session
            .run(Actor::Cli, "part.create", json!({"name": "P"}))
            .unwrap()["id"]
            .clone();
        Some(Model {
            session,
            part,
            sketches: 0,
        })
    }

    fn create(&mut self, kind: &str, definition: Value) -> String {
        self.session
            .run(
                Actor::Cli,
                "feature.create",
                json!({"part": self.part, "type": kind, "definition": definition}),
            )
            .unwrap_or_else(|e| panic!("{kind}: {e}"))["id"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    /// A sketch of the rectangle `a` to `b` on the XY plane, extruded `depth` mm as `operation`.
    fn extrude(&mut self, a: [f64; 2], b: [f64; 2], depth: f64, operation: &str) -> String {
        let corners = [[a[0], a[1]], [b[0], a[1]], [b[0], b[1]], [a[0], b[1]]];
        self.sketches += 1;
        let n = self.sketches;
        let lines: Vec<Value> = (0..4)
            .map(|i| {
                json!({"id": format!("e_{n}{i}"),
                       "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
            })
            .collect();
        let sk = self.create(
            "builtin/sketch",
            json!({"plane": {"datum": "XY"}, "entities": lines}),
        );
        self.create(
            "builtin/extrude",
            json!({"profile": {"sketch": sk}, "depth": format!("{depth} mm"),
                   "operation": operation}),
        )
    }

    fn delta(&mut self, feature: &str) -> collet_app_core::Delta {
        let built = self.session.preview_now(Some((
            self.part.as_str().unwrap().to_owned(),
            feature.to_owned(),
        )));
        built.delta.expect("a delta")
    }
}

#[test]
fn a_cut_removes_its_volume_and_adds_none() {
    let Some(mut model) = Model::new("cut") else {
        return;
    };
    model.extrude([0.0, 0.0], [40.0, 30.0], 20.0, "new");
    let cut = model.extrude([5.0, 5.0], [15.0, 15.0], 5.0, "cut");
    let delta = model.delta(&cut);
    assert!((delta.removed_volume() - 500.0).abs() < 1e-3, "{delta:?}");
    assert!(delta.added.is_empty(), "{delta:?}");
}

#[test]
fn a_boss_adds_its_volume_and_removes_none() {
    let Some(mut model) = Model::new("boss") else {
        return;
    };
    model.extrude([0.0, 0.0], [40.0, 30.0], 20.0, "new");
    let boss = model.extrude([40.0, 0.0], [50.0, 10.0], 10.0, "join");
    let delta = model.delta(&boss);
    assert!((delta.added_volume() - 1000.0).abs() < 1e-3, "{delta:?}");
    assert!(delta.removed.is_empty(), "{delta:?}");
}

#[test]
fn the_first_extrude_adds_the_whole_block() {
    let Some(mut model) = Model::new("first") else {
        return;
    };
    let first = model.extrude([0.0, 0.0], [40.0, 30.0], 20.0, "new");
    let built = model
        .session
        .preview_now(Some((model.part.as_str().unwrap().to_owned(), first)));
    // The sketch is the feature before it, so the whole block counts as added.
    let delta = built.delta.expect("a delta");
    assert!((delta.added_volume() - 24000.0).abs() < 1e-3, "{delta:?}");
}
