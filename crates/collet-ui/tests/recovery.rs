//! The Document Recovery dialog (ADR-0042).

mod common;

use collet_app_core::{Actor, Session, has_recovery};
use egui_kittest::kittest::Queryable as _;
use serde_json::json;

use crate::common::harness;

fn crashed(name: &str) -> std::path::PathBuf {
    let folder =
        std::env::temp_dir().join(format!("collet-ui-recovery-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let mut session = Session::create(&folder, "Crash").expect("creates");
    session
        .run(Actor::User, "part.create", json!({"name": "Bracket"}))
        .expect("runs");
    drop(session);
    folder
}

#[test]
fn recover_shows_the_lost_part_unsaved() {
    let folder = crashed("recover");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    harness.get_by_label_contains("left when Collet stopped unexpectedly");
    harness.get_by_label("Recover").click();
    harness.run();
    harness.get_by_label_contains("Recovered unsaved changes");
    let session = harness.state().model().session.as_ref().expect("open");
    assert!(session.is_dirty());
    assert_eq!(session.bus().committed().project.parts().count(), 1);
    drop(harness);
    assert!(has_recovery(&folder), "still unsaved");
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn discard_drops_it() {
    let folder = crashed("discard");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    harness.get_by_label("Discard").click();
    harness.run();
    assert!(
        !harness
            .state()
            .model()
            .session
            .as_ref()
            .expect("open")
            .is_dirty()
    );
    drop(harness);
    assert!(!has_recovery(&folder));
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_damaged_copy_is_said_in_a_dialog() {
    let folder = crashed("damaged");
    let dir = folder.join(".collet").join("recovery");
    for copy in std::fs::read_dir(&dir).expect("copies") {
        std::fs::write(copy.expect("entry").path(), "{\"ver").expect("truncates");
    }
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    harness.get_by_label_contains("the recovery copy is damaged");
    harness.get_by_label("OK").click();
    harness.run();
    assert!(harness.query_by_label_contains("is damaged").is_none());
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_failing_auto_save_stays_in_front_until_it_works() {
    let folder = crashed("blocked");
    let dir = folder.join(".collet").join("recovery");
    std::fs::remove_dir_all(&dir).expect("removes");
    std::fs::write(&dir, "in the way").expect("blocks");
    let mut harness = harness(Some(folder.clone()), false);
    harness.run();
    let change = |harness: &mut egui_kittest::Harness<'static, collet_ui::App>, name: &str| {
        let session = harness.state_mut().model_mut().session.as_mut();
        session
            .expect("open")
            .run(Actor::User, "part.create", json!({"name": name}))
            .expect("runs");
        harness.run();
    };
    change(&mut harness, "A");
    harness.get_by_label("OK").click();
    harness.run();
    // Read, and still shown.
    harness.get_by_label_contains("Auto-save is not working");
    std::fs::remove_file(&dir).expect("unblocks");
    change(&mut harness, "B");
    assert!(
        harness
            .query_by_label_contains("Auto-save is not working")
            .is_none()
    );
    drop(harness);
    assert!(has_recovery(&folder));
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn started_empty_the_recent_list_says_where_work_waits() {
    let folder = crashed("empty-start");
    let settings = folder.with_extension("settings.json");
    std::fs::write(&settings, json!({"recent": [&folder]}).to_string()).expect("writes");
    let options = collet_ui::Options {
        project: None,
        kernel: Some(collet_app_core::KernelChoice::Mock),
        settings: Some(settings.clone()),
    };
    let mut harness = egui_kittest::Harness::builder()
        .with_size(eframe::egui::vec2(1100.0, 700.0))
        .build_eframe(|cc| collet_ui::App::new(cc, &options));
    harness.run();
    assert!(harness.state().model().session.is_none(), "nothing open");
    harness
        .get_by_label(&format!("{}  (unsaved work to recover)", folder.display()))
        .click();
    harness.run();
    harness.run();
    harness.get_by_label("Recover").click();
    harness.run();
    let session = harness.state().model().session.as_ref().expect("open");
    assert_eq!(session.bus().committed().project.parts().count(), 1);
    drop(harness);
    let _ = std::fs::remove_dir_all(&folder);
    let _ = std::fs::remove_file(&settings);
}
