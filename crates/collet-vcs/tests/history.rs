//! The history on a real repository in a temporary folder.

use std::path::PathBuf;

use collet_vcs::{
    Files, Git2Store, History, MergeOutcome, NewEntry, Resolution, Side, VersionStore,
};

fn temp(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("collet-vcs-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).expect("makes");
    folder
}

fn files(pairs: &[(&str, &str)]) -> Files {
    pairs
        .iter()
        .map(|(n, t)| ((*n).to_owned(), (*t).to_owned()))
        .collect()
}

fn user(label: &str) -> NewEntry {
    NewEntry::new(label, "user")
}

#[test]
fn a_hundred_edits_make_a_hundred_entries() {
    let dir = temp("hundred");
    let mut store = Git2Store::open_history(&dir).expect("opens");
    assert!(store.head().expect("head").is_none());
    assert!(store.log(10).expect("log").is_empty());
    for n in 0..100 {
        let f = files(&[
            ("project.json", "{}"),
            ("parts/a/part.json", &format!("{{\"n\":{n}}}")),
        ]);
        store
            .record(&user(&format!("Edit {n}")), &f)
            .expect("records");
    }
    let log = store.log(1000).expect("log");
    assert_eq!(log.len(), 100);
    assert_eq!(log[0].label, "Edit 99");
    assert_eq!(log[99].label, "Edit 0");
    assert_eq!(log[0].actor, "user");
    assert_eq!(log[0].parents, vec![log[1].id.clone()]);
    let first = store.files_at(&log[99].id).expect("files");
    assert_eq!(first["parts/a/part.json"], "{\"n\":0}");
    assert_eq!(store.log(5).expect("log").len(), 5);
    std::fs::remove_dir_all(dir).expect("cleanup");
}

#[test]
fn the_actor_is_kept_and_the_history_reopens() {
    let dir = temp("reopen");
    {
        let mut store = Git2Store::open_history(&dir).expect("opens");
        store
            .record(
                &NewEntry::new("Make it longer\nsecond line", "agent:claude/sonnet"),
                &files(&[("project.json", "{}")]),
            )
            .expect("records");
    }
    // As a package does it: files only, so empty folders are gone.
    for sub in [
        "objects/info",
        "objects/pack",
        "refs/heads",
        "refs/tags",
        "info",
    ] {
        let _ = std::fs::remove_dir(dir.join(sub));
    }
    let store = Git2Store::open_history(&dir).expect("reopens");
    let log = store.log(10).expect("log");
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].label, "Make it longer second line");
    assert_eq!(log[0].actor, "agent:claude/sonnet");
    std::fs::remove_dir_all(dir).expect("cleanup");
}

#[test]
fn nothing_is_written_until_the_first_entry() {
    let dir = temp("lazy");
    let store = Git2Store::open_history(&dir).expect("opens");
    assert!(!store.has_entries());
    assert_eq!(std::fs::read_dir(&dir).expect("reads").count(), 0);
    std::fs::remove_dir_all(dir).expect("cleanup");
}

#[test]
fn restore_adds_an_entry_and_deletes_nothing() {
    let dir = temp("restore");
    let mut store = Git2Store::open_history(&dir).expect("opens");
    let a = store
        .record(&user("A"), &files(&[("f.json", "1")]))
        .expect("a");
    store
        .record(&user("B"), &files(&[("f.json", "2")]))
        .expect("b");
    let restored = store.restore(&a, "user").expect("restores");
    let log = store.log(10).expect("log");
    assert_eq!(log.len(), 3);
    assert_eq!(log[0].id, restored);
    assert_eq!(log[0].label, "Restore: A");
    assert_eq!(store.files_at(&restored).expect("files")["f.json"], "1");
    // The state before the restore is still there.
    assert_eq!(store.files_at(&log[1].id).expect("files")["f.json"], "2");
    std::fs::remove_dir_all(dir).expect("cleanup");
}

#[test]
fn named_versions_keep_name_note_and_order() {
    let dir = temp("versions");
    let mut store = Git2Store::open_history(&dir).expect("opens");
    let a = store.record(&user("A"), &files(&[("f", "1")])).expect("a");
    let b = store.record(&user("B"), &files(&[("f", "2")])).expect("b");
    for n in 0..11 {
        store
            .name_version(&b, &format!("name {n}"), "")
            .expect("names");
    }
    store
        .name_version(&a, "First release", "for the shop")
        .expect("names");
    assert!(store.name_version(&a, "First release", "").is_err());
    assert!(store.name_version(&a, "  ", "").is_err());
    let versions = store.versions().expect("versions");
    assert_eq!(versions.len(), 12);
    assert_eq!(versions[2].name, "name 2");
    assert_eq!(versions[11].name, "First release");
    assert_eq!(versions[11].note, "for the shop");
    assert_eq!(versions[11].entry, a);
    std::fs::remove_dir_all(dir).expect("cleanup");
}

#[test]
fn branches_hold_their_own_history() {
    let dir = temp("branches");
    let mut store = Git2Store::open_history(&dir).expect("opens");
    let base = store
        .record(&user("base"), &files(&[("f", "0")]))
        .expect("base");
    store.create_branch("idea", None).expect("branch");
    assert!(store.create_branch("idea", None).is_err());
    assert!(store.create_branch("not a name", None).is_err());
    store
        .record(&user("on main"), &files(&[("f", "main")]))
        .expect("main");
    let on_idea = store.switch_branch("idea").expect("switches");
    assert_eq!(on_idea["f"], "0");
    store
        .record(&user("on idea"), &files(&[("f", "idea")]))
        .expect("idea");
    assert_eq!(store.current_branch().expect("branch"), "idea");
    assert_eq!(store.log(10).expect("log").len(), 2);
    let back = store.switch_branch("main").expect("switches");
    assert_eq!(back["f"], "main");
    let branches = store.branches().expect("branches");
    assert_eq!(branches.len(), 2);
    assert!(branches.iter().any(|b| b.name == "main" && b.current));
    assert!(store.switch_branch("nope").is_err());
    store.create_branch("old", Some(&base)).expect("from entry");
    assert_eq!(store.switch_branch("old").expect("switches")["f"], "0");
    std::fs::remove_dir_all(dir).expect("cleanup");
}

const FEATURE: &str = r#"{"name":"Sketch1","entities":[{"id":"e1","line":[0,0]},{"id":"e2","line":[1,1]}],"width":"10 mm","depth":"5 mm"}"#;

fn base_files() -> Files {
    files(&[
        ("project.json", "{\"name\":\"p\"}"),
        ("parts/a/part.json", "{\"features\":[\"f1\",\"f2\"]}"),
        ("parts/a/features/f1.sketch.json", FEATURE),
    ])
}

fn two_branches(name: &str) -> (PathBuf, Git2Store) {
    let dir = temp(name);
    let mut store = Git2Store::open_history(&dir).expect("opens");
    store.record(&user("base"), &base_files()).expect("base");
    store.create_branch("other", None).expect("branch");
    (dir, store)
}

#[test]
fn a_clean_merge_combines_different_fields_and_new_entities() {
    let (dir, mut store) = two_branches("merge-clean");
    // Main changes the width and adds a feature.
    let mut ours = base_files();
    ours.insert(
        "parts/a/features/f1.sketch.json".into(),
        FEATURE.replace("10 mm", "12 mm"),
    );
    ours.insert(
        "parts/a/part.json".into(),
        "{\"features\":[\"f1\",\"f2\",\"f3\"]}".into(),
    );
    ours.insert(
        "parts/a/features/f3.extrude.json".into(),
        "{\"depth\":\"1 mm\"}".into(),
    );
    store.record(&user("main edit"), &ours).expect("ours");
    // The other branch changes the depth and adds a sketch entity.
    store.switch_branch("other").expect("switches");
    let mut theirs = base_files();
    theirs.insert(
        "parts/a/features/f1.sketch.json".into(),
        FEATURE
            .replace("5 mm", "6 mm")
            .replace("]", ",{\"id\":\"e3\",\"line\":[2,2]}]"),
    );
    store.record(&user("other edit"), &theirs).expect("theirs");
    store.switch_branch("main").expect("switches");
    let before = store.log(10).expect("log").len();
    let MergeOutcome::Merged { files, .. } =
        store.merge_branch("other", "user", &[]).expect("merges")
    else {
        panic!("expected a merge");
    };
    let sketch: serde_json::Value =
        serde_json::from_str(&files["parts/a/features/f1.sketch.json"]).expect("json");
    assert_eq!(sketch["width"], "12 mm");
    assert_eq!(sketch["depth"], "6 mm");
    assert_eq!(sketch["entities"].as_array().expect("array").len(), 3);
    assert!(files.contains_key("parts/a/features/f3.extrude.json"));
    assert!(files["parts/a/part.json"].contains("f3"));
    // A merge entry with two parents is on main now.
    let log = store.log(10).expect("log");
    assert_eq!(log[0].parents.len(), 2);
    assert_eq!(log[0].label, "Merge other");
    assert!(log.len() > before);
    // Merging again has nothing to do.
    assert_eq!(
        store.merge_branch("other", "user", &[]).expect("merges"),
        MergeOutcome::UpToDate
    );
    std::fs::remove_dir_all(dir).expect("cleanup");
}

#[test]
fn the_same_field_changed_differently_is_a_conflict_the_user_settles() {
    let (dir, mut store) = two_branches("merge-conflict");
    let edit = |width: &str| {
        let mut f = base_files();
        f.insert(
            "parts/a/features/f1.sketch.json".into(),
            FEATURE.replace("10 mm", width),
        );
        f
    };
    store.record(&user("main"), &edit("12 mm")).expect("ours");
    store.switch_branch("other").expect("switches");
    store
        .record(&user("other"), &edit("15 mm"))
        .expect("theirs");
    store.switch_branch("main").expect("switches");
    let head = store.head().expect("head");
    let MergeOutcome::Conflicts(conflicts) =
        store.merge_branch("other", "user", &[]).expect("merges")
    else {
        panic!("expected a conflict");
    };
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0].path, "parts/a/features/f1.sketch.json");
    assert_eq!(conflicts[0].pointer, "/width");
    assert_eq!(conflicts[0].ours.as_deref(), Some("\"12 mm\""));
    assert_eq!(conflicts[0].theirs.as_deref(), Some("\"15 mm\""));
    assert_eq!(conflicts[0].base.as_deref(), Some("\"10 mm\""));
    // Nothing was recorded.
    assert_eq!(store.head().expect("head"), head);
    let settle = |side| {
        vec![Resolution {
            path: conflicts[0].path.clone(),
            pointer: conflicts[0].pointer.clone(),
            side,
        }]
    };
    let MergeOutcome::Merged { files, .. } = store
        .merge_branch("other", "user", &settle(Side::Theirs))
        .expect("merges")
    else {
        panic!("expected a merge");
    };
    assert!(files["parts/a/features/f1.sketch.json"].contains("15 mm"));
    std::fs::remove_dir_all(dir).expect("cleanup");
}

#[test]
fn a_deleted_feature_against_an_edit_is_a_conflict_and_a_fast_forward_needs_none() {
    let (dir, mut store) = two_branches("merge-delete");
    let mut deleted = base_files();
    deleted.remove("parts/a/features/f1.sketch.json");
    store.record(&user("delete"), &deleted).expect("ours");
    store.switch_branch("other").expect("switches");
    let mut edited = base_files();
    edited.insert(
        "parts/a/features/f1.sketch.json".into(),
        FEATURE.replace("10 mm", "11 mm"),
    );
    store.record(&user("edit"), &edited).expect("theirs");
    store.switch_branch("main").expect("switches");
    let MergeOutcome::Conflicts(conflicts) =
        store.merge_branch("other", "user", &[]).expect("merges")
    else {
        panic!("expected a conflict");
    };
    assert_eq!(conflicts[0].pointer, "");
    assert_eq!(conflicts[0].ours, None);
    // The other direction: a branch that only moved ahead is fast-forwarded.
    let mut store2 = Git2Store::open_history(&temp("ff")).expect("opens");
    store2.record(&user("base"), &base_files()).expect("base");
    store2.create_branch("ahead", None).expect("branch");
    store2.switch_branch("ahead").expect("switches");
    store2.record(&user("more"), &edited).expect("more");
    store2.switch_branch("main").expect("switches");
    let MergeOutcome::Merged { files, .. } =
        store2.merge_branch("ahead", "user", &[]).expect("merges")
    else {
        panic!("expected a fast-forward");
    };
    assert!(files["parts/a/features/f1.sketch.json"].contains("11 mm"));
    assert_eq!(store2.log(10).expect("log").len(), 2);
    std::fs::remove_dir_all(dir).expect("cleanup");
}

#[test]
fn squash_folds_the_newest_entries_unless_something_points_at_them() {
    let dir = temp("squash");
    let mut store = Git2Store::open_history(&dir).expect("opens");
    store
        .record(&user("base"), &files(&[("f", "0")]))
        .expect("base");
    for n in 1..=4 {
        store
            .record(
                &user(&format!("step {n}")),
                &files(&[("f", &n.to_string())]),
            )
            .expect("step");
    }
    let one = store
        .squash(4, &user("Sketch1"), &files(&[("f", "4")]))
        .expect("squash");
    assert!(one.is_some());
    let log = store.log(10).expect("log");
    assert_eq!(log.len(), 2);
    assert_eq!(log[0].label, "Sketch1");
    assert_eq!(log[1].label, "base");
    // More than there are: nothing happens.
    assert!(
        store
            .squash(5, &user("x"), &files(&[("f", "9")]))
            .expect("squash")
            .is_none()
    );
    // A named version protects its entry.
    store.record(&user("a"), &files(&[("f", "5")])).expect("a");
    let b = store.record(&user("b"), &files(&[("f", "6")])).expect("b");
    store.record(&user("c"), &files(&[("f", "7")])).expect("c");
    store.name_version(&b, "keep", "").expect("names");
    assert!(
        store
            .squash(3, &user("x"), &files(&[("f", "7")]))
            .expect("squash")
            .is_none()
    );
    assert_eq!(store.log(10).expect("log").len(), 5);
    std::fs::remove_dir_all(dir).expect("cleanup");
}

#[test]
fn a_project_folder_uses_its_own_git_repository() {
    let dir = temp("folder");
    std::fs::write(dir.join("project.json"), "{}").expect("writes");
    let mut store = Git2Store::open_project(&dir).expect("opens");
    store
        .record(&user("one"), &files(&[("project.json", "{}")]))
        .expect("one");
    assert!(dir.join(".git").is_dir());
    store
        .record(&user("two"), &files(&[("project.json", "{}\n")]))
        .expect("two");
    let reopened = Git2Store::open_project(&dir).expect("reopens");
    assert_eq!(reopened.log(10).expect("log").len(), 2);
    std::fs::remove_dir_all(dir).expect("cleanup");
}

#[test]
fn the_writer_thread_keeps_order_and_reads_see_every_write() {
    let dir = temp("worker");
    let history = History::new(Git2Store::open_history(&dir).expect("opens"));
    for n in 0..20 {
        history
            .record(user(&format!("e{n}")), files(&[("f", &n.to_string())]))
            .expect("queues");
    }
    history
        .squash(3, user("last three"), files(&[("f", "19")]))
        .expect("queues");
    let store = history.store().expect("store");
    let log = store.log(100).expect("log");
    assert_eq!(log.len(), 18);
    assert_eq!(log[0].label, "last three");
    assert_eq!(log[1].label, "e16");
    drop(store);
    drop(history);
    std::fs::remove_dir_all(dir).expect("cleanup");
}
