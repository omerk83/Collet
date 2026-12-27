//! Auto-save and crash recovery (ADR-0042). A "crash" is a session dropped without being
//! closed.

use std::path::{Path, PathBuf};

use collet_app_core::{Actor, Session, has_recovery};
use serde_json::json;

fn temp(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("collet-recovery-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    let _ = std::fs::remove_file(&path);
    path
}

fn part(session: &mut Session, name: &str) {
    session
        .run(Actor::User, "part.create", json!({"name": name}))
        .expect("creates a part");
}

fn parts(session: &Session) -> Vec<String> {
    let project = &session.bus().committed().project;
    let mut names: Vec<String> = project.parts().map(|p| p.name.clone()).collect();
    names.sort();
    names
}

fn open(path: &Path) -> Session {
    Session::open_exclusive(path).expect("opens")
}

#[test]
fn a_crash_offers_the_unsaved_work_and_leaves_the_file_alone() {
    let folder = temp("crash");
    let mut session = Session::create(&folder, "Crash").expect("creates");
    part(&mut session, "A");
    session.save().expect("saves");
    part(&mut session, "B");
    session.undo().expect("undoes B");
    // Behind the save: before ADR-0042 this wrote the file.
    session.undo().expect("undoes A");
    part(&mut session, "C");
    let lost = session.bus().digest().to_owned();
    drop(session);
    assert!(has_recovery(&folder));

    let mut again = open(&folder);
    assert_eq!(parts(&again), ["A"], "the saved file is as saved");
    let offered = again.recoverable().expect("offers");
    assert_eq!(offered.digest().expect("digest"), lost);
    again.recover().expect("recovers");
    assert_eq!(parts(&again), ["C"]);
    assert!(again.is_dirty());
    drop(again);

    // A second crash, before any save, loses nothing.
    let mut third = open(&folder);
    assert_eq!(parts(&third), ["A"]);
    third.recover().expect("recovers again");
    third.save().expect("saves");
    third.close().expect("closes");
    assert!(!has_recovery(&folder));
    let last = open(&folder);
    assert_eq!(parts(&last), ["C"]);
    assert!(last.recoverable().is_none());
    assert!(last.warnings().is_empty(), "{:?}", last.warnings());
}

#[test]
fn a_part_that_was_never_saved_in_a_package_is_recovered() {
    let file = temp("never.colletprt");
    let mut session = Session::create(&file, "Never").expect("creates");
    part(&mut session, "A");
    drop(session);
    let bytes = std::fs::read(&file).expect("file");

    // A reader that discards, as `collet-cli tree` does, keeps the work.
    Session::open(&file)
        .expect("opens")
        .discard()
        .expect("ends");

    let mut again = open(&file);
    assert!(parts(&again).is_empty());
    assert!(!again.is_dirty(), "as saved until recovered");
    assert!(again.warnings().is_empty(), "{:?}", again.warnings());
    again.recover().expect("recovers");
    assert_eq!(parts(&again), ["A"]);
    assert_eq!(std::fs::read(&file).expect("file"), bytes, "file untouched");
    again.discard().expect("don't save");
    assert!(open(&file).recoverable().is_none());
}

#[test]
fn nothing_is_left_after_a_save_or_an_undo_back_to_saved() {
    let folder = temp("clean");
    let mut session = Session::create(&folder, "Clean").expect("creates");
    part(&mut session, "A");
    session.undo().expect("undoes");
    drop(session);
    assert!(!has_recovery(&folder));
    let mut session = open(&folder);
    part(&mut session, "B");
    session.save().expect("saves");
    drop(session);
    assert!(!has_recovery(&folder));
}

#[test]
fn discard_removes_the_copy() {
    let folder = temp("discard");
    let mut session = Session::create(&folder, "Discard").expect("creates");
    part(&mut session, "A");
    drop(session);
    let mut again = open(&folder);
    again.discard_recovery().expect("discards");
    assert!(again.recoverable().is_none());
    again.close().expect("closes");
    assert!(!has_recovery(&folder));
}

#[test]
fn work_on_an_older_file_is_kept_and_not_offered() {
    let folder = temp("stale");
    let mut session = Session::create(&folder, "Stale").expect("creates");
    part(&mut session, "A");
    drop(session);
    // The copy is put aside while the file moves on.
    let dir = folder.join(".collet").join("recovery");
    let copy = std::fs::read_dir(&dir)
        .expect("copies")
        .next()
        .expect("one")
        .expect("entry")
        .path();
    let aside = dir.join("aside");
    std::fs::rename(&copy, &aside).expect("aside");
    let mut other = open(&folder);
    part(&mut other, "Other");
    other.save().expect("saves");
    other.close().expect("closes");
    std::fs::rename(&aside, &copy).expect("back");

    let again = open(&folder);
    assert!(again.recoverable().is_none());
    assert!(again.warnings()[0].starts_with("Cannot recover"));
    assert!(copy.with_extension("kept").exists());
}

#[test]
fn a_running_sessions_work_is_not_offered_to_a_reader() {
    let folder = temp("running");
    Session::create(&folder, "Running")
        .expect("creates")
        .close()
        .expect("closes");
    let mut window = open(&folder);
    part(&mut window, "A");
    assert!(!has_recovery(&folder));
    let reader = Session::open(&folder).expect("opens");
    assert!(reader.recoverable().is_none());
}
