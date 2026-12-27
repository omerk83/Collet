//! `part.import_step` keeps the text of a STEP file inside the part and adds one feature that
//! names it by content; `part.export_step` is an effect the session runs.

#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use collet_commands::{Actor, Bus, BusError, Registry, Snapshot};
use collet_core::IdSource;
use collet_doc::{Document, MemFiles, Project, load, save};
use serde_json::{Value, json};

struct Counter(u32);

impl IdSource for Counter {
    fn suffix(&mut self) -> String {
        self.0 += 1;
        format!("t{}", self.0)
    }
}

const STEP: &str = "ISO-10303-21;\nHEADER;\nENDSEC;\nDATA;\nENDSEC;\nEND-ISO-10303-21;\n";

fn bus() -> (Bus, Value) {
    let mut bus = Bus::new(
        Arc::new(Registry::builtin()),
        Snapshot::new(Project::new("Test")),
    )
    .expect("storable");
    bus.set_ids(Box::new(Counter(0)));
    let part = bus
        .run(Actor::User, "part.create", json!({"name": "P"}))
        .expect("creates")["id"]
        .clone();
    (bus, part)
}

fn the_part(bus: &Bus) -> Arc<collet_doc::Part> {
    bus.committed()
        .project
        .documents
        .iter()
        .find_map(|d| match d {
            Document::Part(part) => Some(part.clone()),
            Document::Assembly(_) | Document::Drawing(_) | Document::Other(_) => None,
        })
        .expect("a part")
}

#[test]
fn an_import_is_one_feature_and_one_file_named_by_its_content() {
    let (mut bus, part) = bus();
    let before = bus.undo_stack().len();
    let made = bus
        .run(
            Actor::User,
            "part.import_step",
            json!({"part": part, "content": STEP, "name": "Bracket"}),
        )
        .expect("imports");
    assert_eq!(made["name"], json!("Bracket"));
    assert_eq!(bus.undo_stack().len(), before + 1, "one undo step");
    let part = the_part(&bus);
    let file = made["file"].as_str().expect("a hash");
    assert_eq!(file.len(), 64);
    assert_eq!(part.imports.get(file).map(|t| &**t), Some(STEP));
    let feature = part.features.last().expect("a feature");
    assert_eq!(feature.feature_type.as_str(), "builtin/import");
    assert_eq!(feature.definition["file"], json!(file));

    // The same file twice is one stored file.
    bus.run(
        Actor::User,
        "part.import_step",
        json!({"part": the_part(&bus).id, "content": STEP}),
    )
    .expect("imports again");
    assert_eq!(the_part(&bus).imports.len(), 1);
    assert_eq!(the_part(&bus).features.len(), 2);

    bus.undo().expect("undoes");
    bus.undo().expect("undoes");
    assert!(the_part(&bus).features.is_empty());
}

#[test]
fn what_is_not_a_step_file_is_refused_and_nothing_changes() {
    let (mut bus, part) = bus();
    let digest = bus.digest().to_owned();
    for content in ["solid cube\nendsolid\n", "", "{\"json\": true}"] {
        let error = bus
            .run(
                Actor::User,
                "part.import_step",
                json!({"part": part, "content": content}),
            )
            .expect_err("refused");
        assert!(error.to_string().contains("ISO-10303-21"), "{error}");
    }
    let error = bus
        .run(Actor::User, "part.import_step", json!({"part": part}))
        .expect_err("refused");
    assert!(error.to_string().contains("`path`"), "{error}");
    assert_eq!(bus.digest(), digest);
}

#[test]
fn the_file_is_saved_in_the_part_folder_and_a_deleted_feature_takes_it_along() {
    let (mut bus, part) = bus();
    let made = bus
        .run(
            Actor::User,
            "part.import_step",
            json!({"part": part, "content": STEP}),
        )
        .expect("imports");
    let path = format!("parts/p/imports/{}.step", made["file"].as_str().unwrap());
    let mut files = MemFiles::default();
    save(&bus.committed().project, &mut files).expect("saves");
    assert_eq!(files.files.get(&path).map(String::as_str), Some(STEP));
    let loaded = load(&files).expect("loads").project;
    assert_eq!(loaded, bus.committed().project, "a project round-trips");
    let mut again = MemFiles::default();
    save(&loaded, &mut again).expect("saves");
    assert_eq!(again, files, "and writes the same files");

    bus.run(
        Actor::User,
        "feature.delete",
        json!({"part": part, "id": made["id"]}),
    )
    .expect("deletes");
    save(&bus.committed().project, &mut files).expect("saves");
    assert!(!files.files.contains_key(&path), "the file is not kept");
}

#[test]
fn export_is_an_effect_the_session_runs() {
    let (mut bus, part) = bus();
    let error = bus
        .run(
            Actor::User,
            "part.export_step",
            json!({"part": part, "path": "out.step"}),
        )
        .expect_err("not for the bus");
    assert!(matches!(error, BusError::Effect(_)), "{error}");
}
