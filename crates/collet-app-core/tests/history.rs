//! The version history of a session: entries per committed step, kept inside the file.

use std::path::PathBuf;

use collet_app_core::session::Session;
use collet_commands::Actor;
use collet_vcs::VersionStore;
use serde_json::json;

fn scratch(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("collet-hist-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).expect("makes");
    folder
}

fn log(session: &Session) -> Vec<collet_vcs::Entry> {
    session
        .history()
        .expect("history")
        .store()
        .expect("store")
        .log(10_000)
        .expect("log")
}

#[test]
fn a_hundred_edits_are_a_hundred_entries_and_survive_the_file() {
    let dir = scratch("package");
    let file = dir.join("part.colletprt");
    let mut session = Session::create(&file, "Demo").expect("creates");
    let part = session
        .run(Actor::User, "part.create", json!({"name": "P0"}))
        .expect("runs")["id"]
        .clone();
    for n in 1..100 {
        session
            .run(
                Actor::User,
                "part.rename",
                json!({"part": part, "name": format!("P{n}")}),
            )
            .expect("runs");
    }
    // A hundred steps, and the state the project started with.
    let entries = log(&session);
    assert_eq!(entries.len(), 101);
    assert_eq!(entries[0].label, "Rename part");
    assert_eq!(entries[100].label, "Start");
    assert!(entries.iter().all(|e| e.actor == "user"));

    // Undo records nothing; the next step records the state it leaves.
    session.undo().expect("undoes");
    assert_eq!(log(&session).len(), 101);
    session
        .run(
            Actor::Agent,
            "part.rename",
            json!({"part": part, "name": "Agent"}),
        )
        .expect("runs");
    let entries = log(&session);
    assert_eq!(entries.len(), 102);
    assert_eq!(entries[0].actor, "agent");

    session.save().expect("saves");
    let saved = std::fs::read(&file).expect("file");
    session.close().expect("closes");

    // The history travels in the file.
    let mut again = Session::open(&file).expect("opens");
    assert_eq!(log(&again).len(), 102);
    let history = again.history().expect("history");
    let store = history.store().expect("store");
    let first = log_first(&*store);
    assert!(
        store
            .files_at(&first)
            .expect("files")
            .contains_key("project.json")
    );
    drop(store);
    // Unchanged history: the same bytes.
    again.save().expect("saves");
    assert_eq!(std::fs::read(&file).expect("file"), saved);
    again.close().expect("closes");
    std::fs::remove_dir_all(dir).expect("cleanup");
}

fn log_first(store: &impl VersionStore) -> collet_vcs::EntryId {
    store.log(10_000).expect("log").pop().expect("entry").id
}

#[test]
fn a_folded_run_is_one_entry_and_a_new_project_has_no_history_files() {
    let dir = scratch("fold");
    let file = dir.join("part.colletprt");
    let mut session = Session::create(&file, "Demo").expect("creates");
    // Nothing recorded yet, nothing written: an untouched file stays what it was.
    let before = std::fs::read(&file).expect("file");
    session.save().expect("saves");
    assert_eq!(std::fs::read(&file).expect("file"), before);

    let part = session
        .run(Actor::User, "part.create", json!({"name": "P"}))
        .expect("runs")["id"]
        .clone();
    for n in 0..4 {
        session
            .run(
                Actor::User,
                "part.rename",
                json!({"part": part, "name": format!("S{n}")}),
            )
            .expect("runs");
    }
    assert_eq!(log(&session).len(), 6);
    assert!(session.fold(4, "Sketch1").expect("folds"));
    session
        .history()
        .expect("history")
        .flush()
        .expect("flushes");
    let entries = log(&session);
    assert_eq!(entries.len(), 3, "start, the part, the folded sketch");
    assert_eq!(entries[0].label, "Sketch1");
    session.discard().expect("discards");
    std::fs::remove_dir_all(dir).expect("cleanup");
}

#[test]
fn restore_and_branches_work_on_a_session_history() {
    let dir = scratch("branch");
    let file = dir.join("part.colletprt");
    let mut session = Session::create(&file, "Demo").expect("creates");
    session
        .run(Actor::User, "part.create", json!({"name": "A"}))
        .expect("runs");
    let history = session.history().expect("history");
    let mut store = history.store().expect("store");
    let start = log_first(&*store);
    store.name_version(&start, "Empty", "").expect("names");
    store.create_branch("idea", None).expect("branches");
    let restored = store.restore(&start, "user").expect("restores");
    assert_eq!(store.log(10).expect("log").len(), 3);
    assert_eq!(store.head().expect("head"), Some(restored));
    drop(store);
    session.discard().expect("discards");
    std::fs::remove_dir_all(dir).expect("cleanup");
}

#[test]
fn a_project_folder_keeps_its_history_in_its_own_git_repository() {
    let dir = scratch("folder");
    let mut session = Session::create(&dir.join("proj"), "Demo").expect("creates");
    session
        .run(Actor::User, "part.create", json!({"name": "A"}))
        .expect("runs");
    session.save().expect("saves");
    assert_eq!(log(&session).len(), 2);
    assert!(dir.join("proj/.git").is_dir());
    session.close().expect("closes");
    let again = Session::open(&dir.join("proj")).expect("opens");
    assert_eq!(log(&again).len(), 2);
    drop(again);
    std::fs::remove_dir_all(dir).expect("cleanup");
}

#[test]
fn save_as_a_package_takes_the_history_along() {
    let dir = scratch("saveas");
    let mut session = Session::create(&dir.join("one.colletprt"), "Demo").expect("creates");
    session
        .run(Actor::User, "part.create", json!({"name": "A"}))
        .expect("runs");
    session
        .save_as(&dir.join("two.colletprt"))
        .expect("saves as");
    assert_eq!(log(&session).len(), 2);
    session
        .run(Actor::User, "part.create", json!({"name": "B"}))
        .expect("runs");
    session.save().expect("saves");
    session.close().expect("closes");
    let again = Session::open(&dir.join("two.colletprt")).expect("opens");
    assert_eq!(log(&again).len(), 3);
    drop(again);
    std::fs::remove_dir_all(dir).expect("cleanup");
}
