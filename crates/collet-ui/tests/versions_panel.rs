//! The Versions panel (R6-5, scenario 5): history of edits by the person and the agent, a
//! named version, a branch, restore (one undo step), and comparing two versions with the list
//! of what changed. Pictures in both themes go into the folder `COLLET_PICTURES` names.

mod common;
mod sketching_shared {
    pub use crate::common::sketching::*;
}

use std::path::{Path, PathBuf};

use collet_app_core::{Actor, KernelChoice};
use collet_ui::actions::Action;
use collet_ui::{App, Options};
use eframe::egui;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use serde_json::json;

use crate::common::{harness, history, names, notice, project};
use crate::sketching_shared::settle;

fn rename(harness: &mut Harness<'_, App>, actor: Actor, from: &str, to: &str) {
    let model = harness.state_mut().model_mut();
    let row = model
        .rows()
        .into_iter()
        .find(|r| r.name == from)
        .expect("a feature");
    let session = model.session.as_mut().expect("open");
    session
        .run(
            actor,
            "feature.rename",
            json!({"part": row.part, "id": row.id, "name": to}),
        )
        .expect("renames");
    // As an action does after the commit.
    model.display = Some(session.display());
    model.revision += 1;
    settle(harness);
}

fn open_tab(harness: &mut Harness<'_, App>) {
    harness.get_by_label("Versions").click();
    settle(harness);
}

fn entries(harness: &Harness<'_, App>) -> Vec<(String, String)> {
    let session = harness.state().model().session.as_ref().expect("open");
    session
        .log(100)
        .expect("log")
        .into_iter()
        .map(|e| (e.label, e.actor))
        .collect()
}

#[test]
fn history_name_branch_restore_and_compare() {
    let folder = project("versions-panel");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    open_tab(&mut harness);

    // Two edits by the person and one by the agent.
    rename(&mut harness, Actor::User, "Round corner", "Corner A");
    rename(&mut harness, Actor::User, "Corner A", "Corner B");
    rename(&mut harness, Actor::Agent, "Corner B", "Corner C");
    let log = entries(&harness);
    assert_eq!(log[0].1, "agent");
    assert_eq!(log[1].1, "user");
    // The agent's entry carries a tag; the person's two plain edits sit under one header.
    harness.get_by_label("by Agent");
    harness.get_by_label_contains("edits by you");

    // Name the newest version.
    harness
        .query_all_by_label("Name")
        .next()
        .expect("Name")
        .click();
    settle(&mut harness);
    // Issue 442: the box takes the keys as it opens.
    assert!(harness.get_by_label("Version name").is_focused());
    harness
        .get_by_label("Version name")
        .type_text("Before release");
    settle(&mut harness);
    harness.get_by_label("Save name").click();
    settle(&mut harness);
    harness.get_by_label("Before release");
    let session = harness.state().model().session.as_ref().expect("open");
    assert_eq!(session.versions().expect("versions").len(), 1);

    // A branch: made at the newest entry and switched to; an edit there leaves main alone.
    harness.get_by_label("New branch name").focus();
    harness.run();
    harness
        .get_by_label("New branch name")
        .type_text("thicker plate");
    settle(&mut harness);
    harness.get_by_label("Make branch").click();
    settle(&mut harness);
    assert!(
        notice(&harness).contains("thicker-plate"),
        "{}",
        notice(&harness)
    );
    rename(&mut harness, Actor::User, "Corner C", "On branch");
    assert_eq!(
        names(&harness).last().map(String::as_str),
        Some("On branch")
    );
    let session = harness
        .state_mut()
        .model_mut()
        .session
        .as_mut()
        .expect("open");
    let main = session
        .branches()
        .expect("branches")
        .into_iter()
        .find(|b| !b.current)
        .expect("main")
        .name;
    harness
        .state_mut()
        .model_mut()
        .apply(Action::Version(collet_ui::versions::VersionOp::Switch(
            main,
        )))
        .expect("switches");
    settle(&mut harness);
    assert!(names(&harness).contains(&"Corner C".to_owned()));

    // Compare: the first entry picked, then the second; the list names what changed and the
    // view shows the overlay.
    harness.get_by_label_contains("edits by you").click();
    settle(&mut harness);
    let compares: Vec<_> = harness.query_all_by_label("Compare").collect();
    compares[0].click();
    settle(&mut harness);
    let others: Vec<_> = harness.query_all_by_label("Compare with this").collect();
    // The list scrolls: take an entry that is in view.
    others[1].click();
    settle(&mut harness);
    assert!(
        harness.state().model().compare.is_some(),
        "{}",
        notice(&harness)
    );
    assert!(harness.query_all_by_label_contains("Comparing").count() >= 1);
    assert!(harness.query_all_by_label_contains("renamed from").count() >= 1);
    assert!(harness.state().model().compare.is_some());
    harness.get_by_label("Close comparison").click();
    settle(&mut harness);
    assert!(harness.state().model().compare.is_none());

    // Restore an older entry: one undo step, and undo brings the newer state back.
    let steps = history(&harness).0;
    let restores: Vec<_> = harness.query_all_by_label("Restore").collect();
    restores[0].click();
    settle(&mut harness);
    assert_eq!(history(&harness).0, steps + 1, "{}", notice(&harness));
    assert!(!names(&harness).contains(&"Corner C".to_owned()));
    harness
        .state_mut()
        .model_mut()
        .apply(Action::Undo)
        .expect("undoes");
    settle(&mut harness);
    assert!(names(&harness).contains(&"Corner C".to_owned()));
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&folder);
}

fn parts(harness: &Harness<'_, App>) -> Vec<String> {
    let session = harness.state().model().session.as_ref().expect("open");
    let project = &session.bus().committed().project;
    project.parts().map(|p| p.name.clone()).collect()
}

fn run(harness: &mut Harness<'_, App>, op: collet_ui::versions::VersionOp) {
    harness
        .state_mut()
        .model_mut()
        .apply(Action::Version(op))
        .expect("runs");
    settle(harness);
}

#[test]
fn the_merge_screen_shows_the_result_before_accepting() {
    use collet_ui::versions::VersionOp;

    let folder = project("versions-merge");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    open_tab(&mut harness);
    rename(&mut harness, Actor::User, "Round corner", "Corner");
    let session = harness.state().model().session.as_ref().expect("open");
    let main = session.branches().expect("branches")[0].name.clone();
    run(&mut harness, VersionOp::NewBranch("other".to_owned()));
    rename(&mut harness, Actor::User, "Corner", "Theirs corner");
    run(&mut harness, VersionOp::Switch(main));
    rename(&mut harness, Actor::User, "Corner", "My corner");
    let before = entries(&harness).len();

    // A conflicting merge: the screen opens, nothing is merged.
    harness.get_by_label("Merge into current").click();
    settle(&mut harness);
    harness.get_by_label("Merged result");
    harness.get_by_label("Keep mine: My corner");
    assert!(harness.state().model().compare.is_some());
    assert_eq!(entries(&harness).len(), before);

    // Theirs can be looked at, and the choice changes the merged result.
    harness.get_by_label("Theirs").click();
    settle(&mut harness);
    harness.get_by_label("Compared with mine:");
    harness.get_by_label("Merged result").click();
    settle(&mut harness);
    harness.get_by_label("The features and parameters are the same.");
    harness.get_by_label("Take theirs: Theirs corner").click();
    settle(&mut harness);
    assert!(harness.query_all_by_label_contains("renamed from").count() >= 1);
    assert!(names(&harness).contains(&"My corner".to_owned()));

    // Cancel leaves everything as it was; accepting merges with the choice made.
    harness.get_by_label("Cancel merge").click();
    settle(&mut harness);
    assert!(harness.state().model().compare.is_none());
    assert_eq!(entries(&harness).len(), before);
    harness.get_by_label("Merge into current").click();
    settle(&mut harness);
    harness.get_by_label("Take theirs: Theirs corner").click();
    settle(&mut harness);
    harness.get_by_label("Accept merge").click();
    settle(&mut harness);
    assert!(
        names(&harness).contains(&"Theirs corner".to_owned()),
        "{}",
        notice(&harness)
    );
    assert!(harness.state().model().versions.merging.is_none());
    assert!(harness.state().model().compare.is_none());
    assert_eq!(parts(&harness).len(), 1);
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_clean_merge_also_waits_for_accept_and_follows_later_edits() {
    use collet_ui::versions::VersionOp;

    let folder = project("versions-clean-merge");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    open_tab(&mut harness);
    rename(&mut harness, Actor::User, "Round corner", "Corner");
    let session = harness.state().model().session.as_ref().expect("open");
    let main = session.branches().expect("branches")[0].name.clone();
    run(&mut harness, VersionOp::NewBranch("other".to_owned()));
    rename(&mut harness, Actor::User, "Corner", "Theirs corner");
    run(&mut harness, VersionOp::Switch(main));
    run(
        &mut harness,
        VersionOp::PreviewMerge("other".to_owned(), Vec::new()),
    );
    harness.get_by_label("Accept merge");
    assert!(names(&harness).contains(&"Corner".to_owned()));

    // An edit while the screen is open: it is worked out again, now with a conflict.
    rename(&mut harness, Actor::User, "Corner", "My corner");
    harness.get_by_label("Keep mine: My corner");
    harness.get_by_label("Accept merge").click();
    settle(&mut harness);
    assert!(
        names(&harness).contains(&"My corner".to_owned()),
        "{}",
        notice(&harness)
    );
    assert!(harness.state().model().versions.merging.is_none());
    let _ = std::fs::remove_dir_all(&folder);
}

/// Both themes' windows for the pictures.
fn window(theme: &str, folder: &Path) -> Harness<'static, App> {
    let settings = folder.join(".collet").join("ui.json");
    std::fs::write(&settings, json!({"theme": theme}).to_string()).expect("writes");
    let options = Options {
        project: Some(folder.to_owned()),
        kernel: Some(if KernelChoice::Occt.available() {
            KernelChoice::Occt
        } else {
            KernelChoice::Mock
        }),
        settings: Some(settings),
    };
    let mut harness = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .wgpu()
        .build_eframe(|cc| App::new(cc, &options));
    harness.run();
    harness
}

#[test]
fn pictures_of_the_versions_panel() {
    let Some(out) = std::env::var_os("COLLET_PICTURES").map(PathBuf::from) else {
        return;
    };
    if !common::can_draw() {
        return;
    }
    for theme in ["light", "dark"] {
        let folder = project(&format!("versions-picture-{theme}"));
        let mut harness = window(theme, &folder);
        open_tab(&mut harness);
        rename(&mut harness, Actor::User, "Round corner", "Corner A");
        rename(&mut harness, Actor::User, "Corner A", "Corner B");
        // The agent makes the block thicker: a changed body in the overlay.
        {
            let model = harness.state_mut().model_mut();
            let row = model
                .rows()
                .into_iter()
                .find(|r| r.name == "Block" && r.feature_type == "builtin/extrude")
                .expect("the extrude");
            let session = model.session.as_mut().expect("open");
            session
                .run(
                    Actor::Agent,
                    "feature.edit",
                    json!({"part": row.part, "id": row.id, "set": {"depth": "14 mm"}}),
                )
                .expect("edits");
            model.display = Some(session.display());
            model.revision += 1;
        }
        settle(&mut harness);
        let first = {
            let session = harness.state().model().session.as_ref().expect("open");
            let log = session.log(100).expect("log");
            (log[1].id.clone(), log[0].id.clone())
        };
        harness
            .state_mut()
            .model_mut()
            .session
            .as_mut()
            .expect("open")
            .name_version(&first.1, "Corner C", "")
            .expect("names");
        harness
            .state_mut()
            .model_mut()
            .apply(Action::Version(collet_ui::versions::VersionOp::Compare(
                first.0, first.1,
            )))
            .expect("compares");
        settle(&mut harness);
        harness.run_ok();
        let picture = harness.render().expect("draws");
        std::fs::create_dir_all(&out).expect("makes");
        picture
            .save(out.join(format!("versions-{theme}.png")))
            .expect("saves");
        // The merge screen, with a conflict.
        let op = collet_ui::versions::VersionOp::CloseCompare;
        run(&mut harness, op);
        let session = harness.state().model().session.as_ref().expect("open");
        let main = session.branches().expect("branches")[0].name.clone();
        use collet_ui::versions::VersionOp;
        run(&mut harness, VersionOp::NewBranch("thicker".to_owned()));
        rename(&mut harness, Actor::User, "Corner B", "Their corner");
        run(&mut harness, VersionOp::Switch(main));
        rename(&mut harness, Actor::User, "Corner B", "My corner");
        run(
            &mut harness,
            VersionOp::PreviewMerge("thicker".to_owned(), Vec::new()),
        );
        harness.run_ok();
        harness
            .render()
            .expect("draws")
            .save(out.join(format!("merge-{theme}.png")))
            .expect("saves");
        drop(harness);
        // Temporary folder; Windows may still hold a file of the closed window open.
        let _ = std::fs::remove_dir_all(&folder);
    }
}

#[test]
fn a_branch_is_deleted_after_asking() {
    use collet_ui::versions::VersionOp;
    let folder = project("versions-delete");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    open_tab(&mut harness);
    rename(&mut harness, Actor::User, "Round corner", "Corner");
    let session = harness.state().model().session.as_ref().expect("open");
    let main = session.branches().expect("branches")[0].name.clone();
    run(&mut harness, VersionOp::NewBranch("concept-1".to_owned()));
    run(&mut harness, VersionOp::Switch(main));

    let count = |harness: &Harness<'_, App>| {
        let session = harness.state().model().session.as_ref().expect("open");
        session.branches().expect("branches").len()
    };
    harness.get_by_label("Delete…").click();
    settle(&mut harness);
    harness.get_by_label("Keep").click();
    settle(&mut harness);
    assert_eq!(count(&harness), 2);
    harness.get_by_label("Delete…").click();
    settle(&mut harness);
    harness.get_by_label("Delete branch").click();
    settle(&mut harness);
    assert_eq!(count(&harness), 1);
    assert!(harness.query_by_label("concept-1").is_none());
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_named_version_outlives_its_branch() {
    use collet_ui::versions::VersionOp;
    let folder = project("versions-named-off-branch");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    open_tab(&mut harness);
    let session = harness.state().model().session.as_ref().expect("open");
    let main = session.branches().expect("branches")[0].name.clone();
    run(&mut harness, VersionOp::NewBranch("side".to_owned()));
    rename(&mut harness, Actor::User, "Round corner", "On side");
    let session = harness.state().model().session.as_ref().expect("open");
    let kept = session.log(1).expect("log")[0].id.clone();
    run(&mut harness, VersionOp::Name(kept, "Keeper".to_owned()));
    run(&mut harness, VersionOp::Switch(main));
    run(&mut harness, VersionOp::DeleteBranch("side".to_owned()));

    harness.get_by_label("Other named versions");
    harness.get_by_label("Keeper");
    // Compared from that section, it is called by its name (#393).
    harness
        .query_all_by_label("Compare")
        .max_by(|a, b| a.rect().top().total_cmp(&b.rect().top()))
        .expect("a button")
        .click();
    settle(&mut harness);
    harness
        .query_all_by_label("Compare with this")
        .min_by(|a, b| a.rect().top().total_cmp(&b.rect().top()))
        .expect("a button")
        .click();
    settle(&mut harness);
    harness.get_by_label_contains("Comparing \"Keeper\" with");
    harness.get_by_label("Close comparison").click();
    settle(&mut harness);

    // The list's own entries have the button too: the named section comes last.
    let restore = harness
        .query_all_by_label("Restore")
        .max_by(|a, b| a.rect().top().total_cmp(&b.rect().top()));
    restore.expect("a button").click();
    settle(&mut harness);
    assert_eq!(entries(&harness)[0].0, "Restore: Rename feature");
    let rows = harness.state().model().rows();
    let names: Vec<_> = rows.into_iter().map(|r| r.name).collect();
    assert!(names.contains(&"On side".to_owned()), "{names:?}");
    let _ = std::fs::remove_dir_all(&folder);
}
