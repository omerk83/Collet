//! Opening a large assembly (19-5): display meshes come from the cache and the kernel builds
//! a part only when exact geometry is asked for.
//!
//! `COLLET_COMPONENTS` sets the size (60 by default; 500 is the size the task names). Run it
//! with `--nocapture` to see the times.

use std::path::{Path, PathBuf};
use std::time::Instant;

use collet_app_core::{Actor, KernelChoice, Session};
use serde_json::{Value, json};

fn folder() -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "collet-open-{}",
        collet_core::IdSource::suffix(&mut collet_core::RandomIds)
    ));
    std::fs::create_dir_all(&path).expect("makes");
    path
}

fn run(session: &mut Session, command: &str, params: Value) -> Value {
    session
        .run(Actor::Cli, command, params.clone())
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

/// A part file holding a `side` mm square block, `height` mm high.
fn block(file: &Path, side: f64, height: f64) {
    let mut session = Session::create(file, "Block").expect("creates");
    let part = run(&mut session, "part.create", json!({"name": "Block"}))["id"].clone();
    let corners = [[0.0, 0.0], [side, 0.0], [side, side], [0.0, side]];
    let entities: Vec<Value> = (0..4)
        .map(|i| {
            json!({"id": format!("e_a{}", i + 1),
                   "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
        })
        .collect();
    let sketch = run(
        &mut session,
        "feature.create",
        json!({"part": part, "type": "builtin/sketch",
               "definition": {"plane": {"datum": "XY"}, "entities": entities}}),
    )["id"]
        .clone();
    run(
        &mut session,
        "feature.create",
        json!({"part": part, "type": "builtin/extrude",
               "definition": {"profile": {"sketch": sketch}, "depth": format!("{height} mm"),
                              "operation": "new"}}),
    );
    session.save().expect("saves");
    session.close().expect("closes");
}

#[test]
fn a_second_opening_builds_nothing_and_shows_the_same() {
    let size: usize = std::env::var("COLLET_COMPONENTS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(60);
    let dir = folder();
    // A height of this run's own, so that nothing is in the cache beforehand.
    let height = 1.0 + f64::from(std::process::id() % 100_000) / 1e5;
    let parts = 10;
    for i in 0..parts {
        block(&dir.join(format!("p{i}.colletprt")), 4.0 + i as f64, height);
    }
    let file = dir.join("many.colletasm");
    let mut session = Session::create(&file, "Many").expect("creates");
    let assembly = session.assembly_document().expect("an assembly");
    let started = Instant::now();
    for i in 0..size {
        let position = [20.0 * (i % 25) as f64, 20.0 * (i / 25) as f64, 0.0];
        run(
            &mut session,
            "component.insert",
            json!({"assembly": assembly, "path": format!("p{}.colletprt", i % parts),
                   "pose": {"position": position, "rotation": [1.0, 0.0, 0.0, 0.0]}}),
        );
    }
    println!("inserted {size} in {:?}", started.elapsed());
    session.save().expect("saves");
    session.close().expect("closes");

    let open = || {
        let started = Instant::now();
        let mut session = Session::open(&file).expect("opens");
        let shown = session.assembly_display(&assembly).expect("shows");
        session.assembly_solve(&assembly).expect("solves");
        println!("opened {size} in {:?}", started.elapsed());
        let built = session.features_built();
        (session, shown, built)
    };
    let (session, first, built) = open();
    assert!(built > 0, "nothing was cached yet");
    assert_eq!(first.bodies.len(), size);
    session.close().expect("closes");
    let (mut session, second, built) = open();
    assert_eq!(built, 0, "the second opening uses the cache");
    assert_eq!(second.bodies, first.bodies);

    // Exact geometry on demand, and kept for the next check.
    let mass = run(&mut session, "assembly.mass_properties", json!({}));
    let occt = KernelChoice::default() == KernelChoice::Occt;
    if occt {
        let expected: f64 = (0..size)
            .map(|i| (4.0 + (i % parts) as f64).powi(2) * height)
            .sum();
        let volume = mass["volume"].as_f64().expect("a volume");
        assert!((volume - expected).abs() < 1e-6 * expected, "{volume}");
        assert!(session.features_built() > 0);
        // A check on its own thread, twice: the second takes over the first's kernel.
        for _ in 0..2 {
            let mut pending = session
                .start_check("assembly.mass_properties", json!({}))
                .expect("starts")
                .expect("has a kernel");
            let answer = loop {
                if let Some(answer) = pending.poll() {
                    break answer.expect("checks");
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            };
            assert_eq!(answer["volume"], mass["volume"]);
        }
    }
    session.close().expect("closes");
    let _ = std::fs::remove_dir_all(dir);
}
