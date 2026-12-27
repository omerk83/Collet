use super::*;
use serde_json::json;

fn temp() -> PathBuf {
    std::env::temp_dir().join(format!("collet-session-{}", RandomIds.suffix()))
}

#[test]
fn create_edit_save_reopen() {
    let folder = temp();
    let mut session = Session::create(&folder, "Demo").expect("creates");
    assert!(matches!(
        Session::create(&folder, "Again"),
        Err(SessionError::Exists(_))
    ));
    let part = session
        .run(Actor::Cli, "part.create", json!({"name": "Bracket"}))
        .expect("runs")["id"]
        .clone();
    session
        .run(
            Actor::Cli,
            "feature.create",
            json!({"part": part, "type": "builtin/sketch",
                   "definition": {"plane": {"datum": "XY"}}}),
        )
        .expect("runs");
    assert!(session.is_dirty());
    let report = session.save().expect("saves");
    assert_eq!(report.written.len(), 3, "{report:?}");
    assert!(!session.is_dirty());

    // An undo behind the save leaves the files as saved.
    let saved = std::fs::read_to_string(folder.join(PROJECT_FILE)).expect("project file");
    session.undo().expect("undoes");
    assert!(session.is_dirty());
    assert_eq!(
        std::fs::read_to_string(folder.join(PROJECT_FILE)).expect("project file"),
        saved
    );
    session.redo().expect("redoes");
    assert!(!session.is_dirty());
    session
        .run(
            Actor::Cli,
            "part.rename",
            json!({"part": part, "name": "B"}),
        )
        .expect("runs");
    session.undo().expect("undoes");
    assert!(!session.is_dirty(), "back at the saved document");
    session.redo().expect("redoes");
    assert!(session.is_dirty());
    session.undo().expect("undoes");
    let journal = session.journal.clone();
    assert!(journal.exists());
    session.close().expect("closes");
    assert!(!journal.exists(), "a clean close leaves no journal");

    let reopened = Session::open(&folder).expect("opens");
    assert!(reopened.warnings().is_empty());
    let project = &reopened.bus().committed().project;
    assert_eq!(project.name, "Demo");
    assert_eq!(project.parts().next().expect("part").features.len(), 1);
    let ignore = std::fs::read_to_string(folder.join(".gitignore")).expect("gitignore");
    assert_eq!(ignore, "/.collet/\n");
    drop(reopened);
    std::fs::remove_dir_all(&folder).expect("cleanup");
}

fn scratch_file(name: &str) -> PathBuf {
    let folder = temp();
    std::fs::create_dir_all(&folder).expect("makes");
    folder.join(name)
}

#[test]
fn a_colletprt_round_trips_byte_for_byte() {
    let file = scratch_file("bracket.colletprt");
    let mut session = Session::create(&file, "Demo").expect("creates");
    assert!(session.is_exclusive());
    let part = session
        .run(Actor::Cli, "part.create", json!({"name": "Bracket"}))
        .expect("runs")["id"]
        .clone();
    session
        .run(
            Actor::Cli,
            "feature.create",
            json!({"part": part, "type": "builtin/sketch",
                   "definition": {"plane": {"datum": "XY"}}}),
        )
        .expect("runs");
    session.save().expect("saves");
    assert!(session.matches_disk().expect("compares"));
    session.close().expect("closes");
    let work = package::work_folder(&file);
    assert!(!work.exists(), "a clean close removes the working copy");
    let first = std::fs::read(&file).expect("file");

    // Open and save without a change: the same bytes, and the same unpacked and packed.
    let mut again = Session::open(&file).expect("opens");
    assert_eq!(again.path(), file);
    assert_eq!(again.bus().committed().project.parts().count(), 1);
    again.save().expect("saves");
    assert_eq!(std::fs::read(&file).expect("file"), first);
    let repacked = package::pack(again.folder()).expect("packs");
    assert_eq!(repacked, first);
    again.close().expect("closes");
    std::fs::remove_dir_all(file.parent().expect("parent")).expect("cleanup");
}

#[test]
fn a_branch_of_a_colletprt_outlives_the_session() {
    let file = scratch_file("branch.colletprt");
    let mut session = Session::create(&file, "Demo").expect("creates");
    session
        .begin(Actor::Agent, "Agent: a part")
        .expect("begins");
    session
        .execute("part.create", json!({"name": "Bracket"}))
        .expect("runs");
    let proposal = session.working_snapshot();
    session
        .commit_to_branch("agent-1", "Agent: a part", &proposal)
        .expect("keeps");
    session.abort().expect("aborts");
    session.close().expect("closes");

    let mut session = Session::open(&file).expect("opens");
    assert_eq!(session.bus().committed().project.parts().count(), 0);
    session
        .switch_branch("agent-1")
        .expect("the branch is in the file");
    assert_eq!(session.bus().committed().project.parts().count(), 1);
}

#[test]
fn a_second_writer_of_a_colletprt_is_refused() {
    let file = scratch_file("locked.colletprt");
    let first = Session::create(&file, "Demo").expect("creates");
    assert!(matches!(
        Session::open(&file),
        Err(SessionError::Lock(LockError::Busy(_)))
    ));
    assert!(matches!(
        Session::open_exclusive(&file),
        Err(SessionError::Lock(LockError::Busy(_)))
    ));
    first.close().expect("closes");
    Session::open_exclusive(&file)
        .expect("free again")
        .close()
        .expect("closes");
    std::fs::remove_dir_all(file.parent().expect("parent")).expect("cleanup");
}

#[test]
fn save_as_turns_a_folder_into_a_colletprt_and_back() {
    let folder = temp();
    let mut session = Session::create(&folder, "Demo").expect("creates");
    session
        .run(Actor::Cli, "part.create", json!({"name": "A"}))
        .expect("runs");
    session.save().expect("saves");
    let file = scratch_file("copy.colletprt");
    session.save_as(&file).expect("saves as");
    assert_eq!(session.path(), file);
    assert!(!session.is_dirty());
    session
        .run(Actor::Cli, "part.create", json!({"name": "B"}))
        .expect("runs");
    session.save().expect("saves");
    let back = temp();
    session.save_as(&back).expect("saves as a folder");
    assert_eq!(session.path(), back);
    session.close().expect("closes");

    let packaged = Session::open(&file).expect("opens the file");
    assert_eq!(packaged.bus().committed().project.parts().count(), 2);
    packaged.close().expect("closes");
    let unpacked = Session::open(&back).expect("opens the folder");
    assert_eq!(unpacked.bus().committed().project.parts().count(), 2);
    drop(unpacked);
    for path in [folder, back, file.parent().expect("parent").to_owned()] {
        std::fs::remove_dir_all(path).expect("cleanup");
    }
}

#[test]
fn save_as_keeps_the_version_history() {
    let labels = |session: &Session| -> Vec<String> {
        let log = session.log(100).expect("log");
        log.into_iter().map(|e| e.label).collect()
    };
    let named = |session: &Session| -> Vec<String> {
        let versions = session.versions().expect("versions");
        versions.into_iter().map(|v| v.name).collect()
    };
    let folder = temp();
    let mut session = Session::create(&folder, "Demo").expect("creates");
    session
        .run(Actor::Cli, "part.create", json!({"name": "A"}))
        .expect("runs");
    session.save().expect("saves");
    let newest = session.log(1).expect("log").remove(0).id;
    session.name_version(&newest, "first", "").expect("names");
    let before = labels(&session);
    assert!(!before.is_empty());

    // Folder to file, file to file, file to folder, folder to folder.
    let file = scratch_file("one.colletprt");
    let other = scratch_file("two.colletprt");
    let (back, again) = (temp(), temp());
    for target in [&file, &other, &back, &again] {
        session.save_as(target).expect("saves as");
        assert_eq!(labels(&session), before, "{}", target.display());
        assert_eq!(named(&session), ["first"], "{}", target.display());
    }
    // The copy goes on from there.
    session
        .run(Actor::Cli, "part.create", json!({"name": "B"}))
        .expect("runs");
    session.save().expect("saves");
    assert_eq!(labels(&session).len(), before.len() + 1);
    session.close().expect("closes");
    for target in [&file, &other] {
        let opened = Session::open(target).expect("opens");
        assert_eq!(labels(&opened), before);
        drop(opened);
        std::fs::remove_dir_all(target.parent().expect("parent")).expect("cleanup");
    }
    for target in [folder, back, again] {
        std::fs::remove_dir_all(target).expect("cleanup");
    }
}

#[test]
fn a_save_that_never_reached_the_file_is_recovered() {
    let file = scratch_file("crash.colletprt");
    let mut session = Session::create(&file, "Demo").expect("creates");
    session
        .run(Actor::Cli, "part.create", json!({"name": "A"}))
        .expect("runs");
    // The program stops after the working copy is saved and before the file is written.
    save(&session.bus.committed().project, &mut session.files).expect("saves the copy");
    drop(session);

    let recovered = Session::open(&file).expect("opens");
    assert!(recovered.is_dirty());
    assert_eq!(recovered.warnings().len(), 1, "{:?}", recovered.warnings());
    assert_eq!(recovered.bus().committed().project.parts().count(), 1);
    let mut recovered = recovered;
    recovered.save().expect("saves");
    recovered.close().expect("closes");
    let clean = Session::open(&file).expect("opens");
    assert!(clean.warnings().is_empty());
    assert_eq!(clean.bus().committed().project.parts().count(), 1);
    clean.close().expect("closes");
    std::fs::remove_dir_all(file.parent().expect("parent")).expect("cleanup");
}

#[test]
fn an_unsaved_session_keeps_its_journal() {
    let folder = temp();
    let mut session = Session::create(&folder, "Demo").expect("creates");
    session
        .run(Actor::Cli, "part.create", json!({"name": "A"}))
        .expect("runs");
    let journal = session.journal.clone();
    session.close().expect("closes");
    let text = std::fs::read_to_string(&journal).expect("journal stays");
    assert_eq!(
        collet_commands::read(&text).expect("reads").entries.len(),
        1
    );
    std::fs::remove_dir_all(&folder).expect("cleanup");
}

#[test]
fn save_as_moves_the_lock_to_the_copy() {
    let (first, second) = (temp(), temp());
    Session::create(&first, "Demo").expect("creates");
    let mut session = Session::open_exclusive(&first).expect("opens");
    assert!(ProjectLock::is_held(&first));
    session.save_as(&second).expect("saves as");
    assert!(session.is_exclusive());
    assert!(ProjectLock::is_held(&second), "the copy is held");
    assert!(!ProjectLock::is_held(&first), "the original is let go");
    drop(session);
    assert!(!ProjectLock::is_held(&second));
}

#[test]
fn save_as_copies_the_folder_and_continues_in_the_copy() {
    let (first, second) = (temp(), temp());
    let mut session = Session::create(&first, "Demo").expect("creates");
    std::fs::write(first.join("notes.txt"), "kept").expect("writes");
    std::fs::create_dir_all(first.join(".git")).expect("makes");
    session
        .run(Actor::Cli, "part.create", json!({"name": "A"}))
        .expect("runs");
    session.save().expect("saves");
    // An unsaved change goes to the copy, not to the original.
    session
        .run(Actor::Cli, "part.create", json!({"name": "B"}))
        .expect("runs");
    assert!(session.is_dirty());
    let old_journal = session.journal.clone();

    let inner = first.join("inside");
    assert!(session.save_as(&inner).is_err(), "not into itself");
    assert!(!inner.exists());
    session.save_as(&second).expect("saves as");
    assert_eq!(session.folder(), second.as_path());
    assert!(!session.is_dirty());
    assert!(!old_journal.exists(), "the original's journal is gone");
    assert!(session.journal.starts_with(&second));
    assert_eq!(
        std::fs::read_to_string(second.join("notes.txt")).expect("copied"),
        "kept"
    );
    assert!(second.join(".git").join("HEAD").is_file(), "with history");
    assert!(matches!(
        session.save_as(&second),
        Err(SessionError::Exists(_))
    ));

    // From now on edits and saves go to the copy.
    session
        .run(Actor::Cli, "part.create", json!({"name": "C"}))
        .expect("runs");
    session.save().expect("saves");
    session.close().expect("closes");
    let parts = |folder: &Path| {
        let opened = Session::open(folder).expect("opens");
        let names: Vec<String> = opened
            .bus()
            .committed()
            .project
            .parts()
            .map(|p| p.name.clone())
            .collect();
        opened.discard().expect("discards");
        names
    };
    assert_eq!(parts(&first), ["A"]);
    assert_eq!(parts(&second), ["A", "B", "C"]);
    for folder in [first, second] {
        std::fs::remove_dir_all(&folder).expect("cleanup");
    }
}
