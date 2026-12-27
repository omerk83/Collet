//! The naming corpus (the `corpus` folder of the repository) on every kernel this build has,
//! with the kernel's own numbering and with other numberings (invariant N1). The runner
//! itself holds every check to a build from nothing (N3) and to the ratchet (N6).
//!
//! A kernel this build does not have is skipped with a note, unless the environment variable
//! `COLLET_REQUIRE_KERNELS` names it: CI sets that where it provides the kernel, so that a
//! broken setup cannot pass by skipping.

use std::path::{Path, PathBuf};

use collet_app_core::KernelChoice;
use collet_cli::corpus::{self, Options};
use serde_json::{Value, json};

fn folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus")
}

fn run(kernel: KernelChoice, renumberings: &[u64]) {
    let name = kernel.name();
    if !kernel.available() {
        let required = std::env::var("COLLET_REQUIRE_KERNELS").unwrap_or_default();
        assert!(
            !required.split(',').any(|k| k.trim() == name),
            "COLLET_REQUIRE_KERNELS names `{name}`, but this build does not have it"
        );
        eprintln!("skipped: this build has no `{name}` kernel (see docs/building.md)");
        return;
    }
    let numberings = std::iter::once(None).chain(renumberings.iter().copied().map(Some));
    for renumber in numberings {
        let started = std::time::Instant::now();
        let options = Options { kernel, renumber };
        let (agrees, report) = corpus::check(&folder(), options, false).expect("the corpus runs");
        assert!(agrees, "{report:#}");
        let cases = report["cases"].as_array().map_or(0, Vec::len);
        assert!(cases >= 3, "{report:#}");
        println!(
            "corpus on {name}, renumbering {renumber:?}: {cases} cases in {:?}",
            started.elapsed()
        );
    }
}

#[test]
fn corpus_on_opencascade() {
    run(KernelChoice::Occt, &[1, 2, 3]);
}

#[test]
fn corpus_on_solidcore() {
    run(KernelChoice::Solidcore, &[1]);
}

/// The runner end to end on the test kernel, which every build has: record, agree, notice a
/// changed name, notice a changed script, refuse a missed volume.
#[test]
fn record_and_compare() {
    let root = std::env::temp_dir().join(format!("collet-corpus-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let case = root.join("block");
    std::fs::create_dir_all(&case).expect("temp folder");
    let lines: Vec<Value> = [[0, 0], [30, 0], [30, 20], [0, 20]]
        .iter()
        .enumerate()
        .map(|(i, from)| {
            let to = [[30, 0], [30, 20], [0, 20], [0, 0]][i];
            json!({"id": format!("e_b{}", i + 1), "line": {"from": from, "to": to}})
        })
        .collect();
    let script = |volume: f64| {
        json!([
            {"command": "part.create", "params": {"name": "Block"}, "as": "part"},
            {"command": "feature.create", "as": "s1", "params": {"part": "$part.id",
                "type": "builtin/sketch",
                "definition": {"plane": {"datum": "XY"}, "entities": lines}}},
            {"command": "feature.create", "as": "e1", "params": {"part": "$part.id",
                "type": "builtin/extrude",
                "definition": {"profile": {"sketch": "$s1.id"}, "depth": "10 mm"}}},
            {"check": "block", "volume": volume}
        ])
    };
    let write = |volume: f64| {
        let text = serde_json::to_string_pretty(&script(volume)).expect("json");
        std::fs::write(case.join(corpus::EDITS), text).expect("writes");
    };
    let options = Options {
        kernel: KernelChoice::Mock,
        renumber: None,
    };
    let check = |record: bool| corpus::check(&root, options, record).expect("runs");
    write(6000.0);

    let (agrees, report) = check(false);
    assert!(!agrees, "nothing is recorded yet: {report:#}");
    let (agrees, report) = check(true);
    assert!(agrees, "{report:#}");
    let names = std::fs::read_to_string(case.join(corpus::NAMES)).expect("recorded");
    assert!(names.starts_with("== block\npart d_part\n"), "{names}");
    assert!(names.contains("    face f_e1/cap-end\n"), "{names}");
    assert!(names.contains("    face f_e1/side/e_b1\n"), "{names}");
    assert!(
        names.contains("valid, volume 6000.000, plane 6\n"),
        "{names}"
    );
    for renumber in [None, Some(1), Some(2)] {
        let options = Options {
            renumber,
            ..options
        };
        let (agrees, report) = corpus::check(&root, options, false).expect("runs");
        assert!(agrees, "{report:#}");
    }

    // A name that changes is noticed, and only OpenCASCADE may record over it.
    let changed = names.replace("face f_e1/cap-end", "face f_e1/top");
    std::fs::write(case.join(corpus::NAMES), changed).expect("writes");
    let (agrees, report) = check(false);
    assert!(!agrees);
    let problems = report["cases"][0]["problems"].to_string();
    assert!(problems.contains("- "), "{problems}");
    assert!(problems.contains("face f_e1/top"), "{problems}");
    assert!(!check(true).0, "the test kernel does not record over names");
    std::fs::write(case.join(corpus::NAMES), &names).expect("writes");
    assert!(check(false).0);

    // A changed script has to be recorded again; a missed closed-form volume is refused.
    write(6000.0000001);
    assert!(!check(false).0);
    assert!(check(true).0);
    write(6001.0);
    let (agrees, report) = check(true);
    assert!(!agrees);
    assert!(
        report.to_string().contains("volume: expected"),
        "{report:#}"
    );
    std::fs::remove_dir_all(&root).expect("cleanup");
}
