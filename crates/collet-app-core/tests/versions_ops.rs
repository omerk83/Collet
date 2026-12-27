//! Restore, switch, merge and compare through the session (R6-5): the whole document is
//! replaced by the registry command `document.replace`, as one undo step.

use std::path::PathBuf;

use collet_app_core::compare::{ChangeKind, Scope};
use collet_app_core::merge_view::{MergeChoice, MergeSide};
use collet_app_core::session::{MergeReport, Session};
use collet_commands::Actor;
use collet_vcs::{Resolution, Side};
use serde_json::{Value, json};

fn scratch(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("collet-vops-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).expect("makes");
    folder
}

fn open(name: &str) -> (Session, PathBuf, Value) {
    let dir = scratch(name);
    let mut session = Session::create(&dir.join("p.colletprt"), "Demo").expect("creates");
    let part = session
        .run(Actor::User, "part.create", json!({"name": "A"}))
        .expect("runs")["id"]
        .clone();
    (session, dir, part)
}

fn part_names(session: &Session) -> Vec<String> {
    session
        .bus()
        .committed()
        .project
        .parts()
        .map(|p| p.name.clone())
        .collect()
}

fn rename(session: &mut Session, part: &Value, name: &str) {
    session
        .run(
            Actor::User,
            "part.rename",
            json!({"part": part, "name": name}),
        )
        .expect("renames");
}

#[test]
fn restore_puts_an_old_state_back_as_a_new_entry_and_undo_undoes_it() {
    let (mut session, dir, part) = open("restore");
    rename(&mut session, &part, "B");
    rename(&mut session, &part, "C");
    let log = session.log(100).expect("log");
    // Newest first: C, B, A (the part was made as "A"), Start.
    let target = log[2].id.clone();
    let before = log.len();
    session.restore_version(&target).expect("restores");
    assert_eq!(part_names(&session), vec!["A"]);
    // History only grows.
    assert_eq!(session.log(100).expect("log").len(), before + 1);
    // One undo step, and the registry holds the command.
    assert!(session.bus().registry().get("document.replace").is_some());
    session.undo().expect("undoes");
    assert_eq!(part_names(&session), vec!["C"]);
    std::fs::remove_dir_all(dir).expect("cleanup");
}

#[test]
fn switching_branches_swaps_the_whole_document() {
    let (mut session, dir, part) = open("switch");
    let main = session.branches().expect("branches")[0].name.clone();
    session.create_branch("side", None).expect("branch");
    rename(&mut session, &part, "OnMain");
    session.switch_branch("side").expect("switches");
    assert_eq!(part_names(&session), vec!["A"]);
    rename(&mut session, &part, "OnSide");
    session.switch_branch(&main).expect("switches back");
    assert_eq!(part_names(&session), vec!["OnMain"]);
    let current: Vec<_> = session
        .branches()
        .expect("branches")
        .into_iter()
        .filter(|b| b.current)
        .map(|b| b.name)
        .collect();
    assert_eq!(current, vec![main]);
    std::fs::remove_dir_all(dir).expect("cleanup");
}

#[test]
fn a_clean_merge_and_a_conflicting_one() {
    let (mut session, dir, part) = open("merge");
    session.create_branch("side", None).expect("branch");
    // Main adds a part; the side renames the first.
    session
        .run(Actor::User, "part.create", json!({"name": "Second"}))
        .expect("runs");
    session.switch_branch("side").expect("switches");
    rename(&mut session, &part, "Renamed");
    let main = session
        .branches()
        .expect("branches")
        .into_iter()
        .find(|b| b.name != "side")
        .expect("main")
        .name;
    session.switch_branch(&main).expect("back");
    let report = session.merge_branch("side", &[]).expect("merges");
    assert!(
        matches!(report, MergeReport::Merged { failing: 0 }),
        "{report:?}"
    );
    let mut names = part_names(&session);
    names.sort();
    assert_eq!(names, vec!["Renamed", "Second"]);

    // Both sides rename the same part differently: a conflict until it is settled.
    session.create_branch("other", None).expect("branch");
    rename(&mut session, &part, "Mine");
    session.switch_branch("other").expect("switches");
    rename(&mut session, &part, "Theirs");
    session.switch_branch(&main).expect("back");
    let MergeReport::Conflicts(conflicts) = session.merge_branch("other", &[]).expect("merges")
    else {
        panic!("expected a conflict");
    };
    assert_eq!(conflicts.len(), 1);
    let resolutions: Vec<Resolution> = conflicts
        .iter()
        .map(|c| Resolution {
            path: c.path.clone(),
            pointer: c.pointer.clone(),
            side: Side::Theirs,
        })
        .collect();
    session
        .merge_branch("other", &resolutions)
        .expect("settles");
    assert!(part_names(&session).contains(&"Theirs".to_owned()));
    std::fs::remove_dir_all(dir).expect("cleanup");
}

#[test]
fn a_merge_preview_shows_all_three_projects_and_changes_nothing() {
    let (mut session, dir, part) = open("preview");
    let main = session.branches().expect("branches")[0].name.clone();
    assert_eq!(session.preview_merge(&main, &[]).expect("previews"), None);
    session.create_branch("side", None).expect("branch");
    rename(&mut session, &part, "Mine");
    session.switch_branch("side").expect("switches");
    rename(&mut session, &part, "Theirs");
    session
        .run(Actor::User, "part.create", json!({"name": "Plate"}))
        .expect("runs");
    session.switch_branch(&main).expect("back");
    let entries = session.log(100).expect("log").len();

    let screen = session
        .preview_merge("side", &[])
        .expect("previews")
        .expect("something to merge");
    assert_eq!(screen.conflicts.len(), 1);
    assert_eq!(
        (
            screen.conflicts[0].mine.as_str(),
            screen.conflicts[0].theirs.as_str()
        ),
        ("Mine", "Theirs")
    );
    let names = |side: &MergeSide| -> Vec<String> {
        side.comparison
            .changes
            .iter()
            .map(|c| c.name.clone())
            .collect()
    };
    let theirs = screen.side(MergeChoice::Theirs).expect("opens");
    assert_eq!(names(theirs), ["Theirs", "Plate"]);
    // Unsettled, the merged project keeps my value and still gains their new part.
    let merged = screen.side(MergeChoice::Merged).expect("opens");
    assert_eq!(names(merged), ["Plate"]);
    let settled = Resolution {
        path: screen.conflicts[0].conflict.path.clone(),
        pointer: screen.conflicts[0].conflict.pointer.clone(),
        side: Side::Theirs,
    };
    let screen = session
        .preview_merge("side", &[settled])
        .expect("previews")
        .expect("something to merge");
    let merged = screen.side(MergeChoice::Merged).expect("opens");
    assert_eq!(names(merged), ["Theirs", "Plate"]);

    assert_eq!(part_names(&session), vec!["Mine"]);
    assert_eq!(session.log(100).expect("log").len(), entries);
    std::fs::remove_dir_all(dir).expect("cleanup");
}

#[test]
fn comparing_lists_what_changed() {
    let (mut session, dir, part) = open("compare");
    let first = session.log(10).expect("log")[0].id.clone();
    rename(&mut session, &part, "Bracket");
    session
        .run(Actor::User, "part.create", json!({"name": "Plate"}))
        .expect("runs");
    let newest = session.log(10).expect("log")[0].id.clone();
    let result = session.compare(&first, &newest).expect("compares");
    let find = |name: &str| result.changes.iter().find(|c| c.name == name);
    let added = find("Plate").expect("added part");
    assert_eq!((added.kind, added.scope), (ChangeKind::Added, Scope::Part));
    let renamed = find("Bracket").expect("renamed part");
    assert_eq!(renamed.kind, ChangeKind::Changed);
    assert!(renamed.detail.contains("renamed from A"));
    std::fs::remove_dir_all(dir).expect("cleanup");
}

#[test]
fn undoing_a_merge_lets_the_branch_be_merged_again() {
    let (mut session, dir, part) = open("remerge");
    let main = session.branches().expect("branches")[0].name.clone();
    session.create_branch("side", None).expect("branch");
    session.switch_branch("side").expect("switches");
    rename(&mut session, &part, "FromSide");
    session.switch_branch(&main).expect("switches back");
    session
        .run(Actor::User, "part.create", json!({"name": "OnMain"}))
        .expect("runs");

    let merged = |session: &mut Session| {
        let report = session.merge_branch("side", &[]).expect("merges");
        assert!(matches!(report, MergeReport::Merged { .. }), "{report:?}");
    };
    merged(&mut session);
    let entries = session.log(100).expect("log").len();
    session.undo().expect("undoes");
    assert!(session.log(100).expect("log").len() < entries);
    session.redo().expect("redoes");
    assert_eq!(session.log(100).expect("log").len(), entries);
    assert!(matches!(
        session.merge_branch("side", &[]).expect("runs"),
        MergeReport::UpToDate
    ));

    // A later edit, both steps undone, then merged again.
    rename(&mut session, &part, "Later");
    session.undo().expect("undoes the edit");
    session.undo().expect("undoes the merge");
    assert!(part_names(&session).contains(&"A".to_owned()));
    merged(&mut session);
    assert!(part_names(&session).contains(&"FromSide".to_owned()));
    std::fs::remove_dir_all(dir).expect("cleanup");
}
