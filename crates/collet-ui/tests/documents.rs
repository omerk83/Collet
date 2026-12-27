//! Several documents in tabs: opening adds a tab, each keeps its own state, closing and
//! exiting ask about each unsaved one, and a sketch is copied from one to another.

mod common;

use std::path::{Path, PathBuf};

use collet_app_core::Session;
use collet_ui::App;
use collet_ui::files::{Answer, Folders};
use eframe::egui;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;

use crate::common::{harness, names, notice, project};

/// Answers every folder question with one folder.
struct Pick(PathBuf);

impl Folders for Pick {
    fn pick(&mut self, _title: &str, _start: Option<&Path>) -> Option<PathBuf> {
        Some(self.0.clone())
    }
}

/// Two projects, the second one opened on top of the first.
fn two(name: &str) -> (Harness<'static, App>, PathBuf, PathBuf) {
    let a = project(&format!("{name}-a"));
    let b = project(&format!("{name}-b"));
    let mut harness = harness(Some(a.clone()), false);
    harness.run();
    open(&mut harness, &b);
    (harness, a, b)
}

fn open(harness: &mut Harness<'_, App>, folder: &Path) {
    harness
        .state_mut()
        .set_folders(Box::new(Pick(folder.to_owned())));
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::O);
    harness.run();
    harness.run();
}

fn shown(harness: &Harness<'_, App>) -> PathBuf {
    let folder = harness.state().model().folder.clone().expect("open");
    folder.canonicalize().expect("exists")
}

fn full(folder: &Path) -> PathBuf {
    folder.canonicalize().expect("exists")
}

/// Adds a part, so that the document looked at has an unsaved change.
fn change(harness: &mut Harness<'_, App>) {
    harness.get_by_label("Insert").click();
    harness.run();
    harness.get_by_label("New part").click();
    harness.run();
    harness.run();
}

fn next_tab(harness: &mut Harness<'_, App>) {
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Tab);
    harness.run();
    harness.run();
}

fn parts(folder: &Path) -> usize {
    let session = Session::open(folder).expect("opens");
    let count = session.bus().committed().project.parts().count();
    session.discard().expect("discards");
    count
}

fn select(harness: &mut Harness<'_, App>, feature: &str) {
    let row = harness.state().model().rows();
    let row = row.into_iter().find(|r| r.name == feature).expect("a row");
    harness.state_mut().model_mut().selected = Some(row.id);
    harness.run();
}

/// Ctrl+C: what the window put on the clipboard.
fn copy(harness: &mut Harness<'_, App>) -> Option<String> {
    harness.event(egui::Event::Copy);
    harness.step();
    let commands = &harness.output().platform_output.commands;
    let text = commands.iter().find_map(|command| match command {
        egui::OutputCommand::CopyText(text) => Some(text.clone()),
        _ => None,
    });
    harness.run();
    text
}

#[test]
fn opening_adds_a_tab_and_keeps_the_changes_of_the_other() {
    let (mut harness, a, b) = two("tabs-open");
    assert_eq!(harness.state().tabs().len(), 2);
    assert_eq!(shown(&harness), full(&b));
    assert!(!harness.state().asking());

    change(&mut harness);
    next_tab(&mut harness);
    assert_eq!(shown(&harness), full(&a));
    let dirty: Vec<bool> = harness.state().tabs().iter().map(|t| t.dirty).collect();
    assert_eq!(dirty, [false, true]);
    next_tab(&mut harness);
    assert_eq!(shown(&harness), full(&b));
    let session = harness.state().model().session.as_ref().expect("open");
    assert!(session.is_dirty());
    assert_eq!(session.bus().undo_stack().len(), 1, "its history stayed");

    // Opening a document that is open shows its tab.
    open(&mut harness, &a);
    assert_eq!(harness.state().tabs().len(), 2);
    assert_eq!(shown(&harness), full(&a));
}

#[test]
fn a_tab_closes_alone_and_asks_about_its_own_changes() {
    let (mut harness, a, b) = two("tabs-close");
    change(&mut harness);
    next_tab(&mut harness);
    // Both are called "Shell"; the first button is the first tab's, which is clean.
    let first = harness.query_all_by_label("Close Shell").next();
    first.expect("a close button").click();
    harness.run();
    harness.run();
    assert_eq!(harness.state().tabs().len(), 1);
    assert_eq!(shown(&harness), full(&b));
    assert!(!harness.state().asking());
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::W);
    harness.run();
    assert!(harness.state().asking());
    harness.state_mut().answer(Answer::DontSave);
    harness.run();
    assert!(harness.state().tabs().is_empty());
    harness.get_by_label("Part");
    assert_eq!(parts(&a), 1);
    assert_eq!(parts(&b), 1);
}

#[test]
fn exit_asks_about_every_changed_document_and_cancel_loses_nothing() {
    let (mut harness, a, b) = two("tabs-exit");
    change(&mut harness);
    next_tab(&mut harness);
    change(&mut harness);
    let close = |harness: &mut Harness<'_, App>| {
        let viewport = harness
            .input_mut()
            .viewports
            .entry(egui::ViewportId::ROOT)
            .or_default();
        viewport.events.push(egui::ViewportEvent::Close);
        harness.run();
        harness.run();
    };
    close(&mut harness);
    assert!(harness.state().asking());
    assert_eq!(
        shown(&harness),
        full(&a),
        "the one looked at is asked first"
    );
    harness.state_mut().answer(Answer::DontSave);
    harness.run();
    assert_eq!(shown(&harness), full(&b), "then the next, which is shown");
    harness.state_mut().answer(Answer::Cancel);
    harness.run();
    assert!(!harness.state().quitting());
    let dirty: Vec<bool> = harness.state().tabs().iter().map(|t| t.dirty).collect();
    assert_eq!(dirty, [true, true], "nothing was thrown away yet");

    close(&mut harness);
    harness.state_mut().answer(Answer::Save);
    harness.run();
    harness.state_mut().answer(Answer::DontSave);
    harness.run();
    assert!(harness.state().quitting());
    assert_eq!(parts(&b), 2, "saved");
    assert_eq!(parts(&a), 1, "thrown away");
}

#[test]
fn close_all_leaves_the_empty_window() {
    let (mut harness, a, _) = two("tabs-close-all");
    harness.get_by_label("Window").click();
    harness.run();
    harness.get_by_label("Close All").click();
    harness.run();
    harness.run();
    assert!(harness.state().tabs().is_empty());
    harness.get_by_label("Part");
    // The locks were let go: a project opens again.
    open(&mut harness, &a);
    assert_eq!(harness.state().tabs().len(), 1);
    assert_eq!(shown(&harness), full(&a));
}

#[test]
fn a_sketch_is_copied_from_one_document_to_another() {
    let (mut harness, a, _) = two("tabs-copy");
    select(&mut harness, "Outline");
    let clip = copy(&mut harness).expect("copied");
    assert_eq!(notice(&harness), "Copied Outline.");
    next_tab(&mut harness);
    assert_eq!(shown(&harness), full(&a));
    let before = names(&harness);
    harness.event(egui::Event::Paste(clip));
    harness.run();
    harness.run();
    assert_eq!(notice(&harness), "Pasted as Sketch1.");
    assert_eq!(names(&harness).len(), before.len() + 1);
    let model = harness.state_mut().model_mut();
    let row = model.rows().pop().expect("the pasted sketch");
    let session = model.session.as_mut().expect("open");
    let got = session
        .run(
            collet_app_core::Actor::User,
            "feature.get",
            serde_json::json!({"part": row.part, "id": row.id}),
        )
        .expect("reads");
    assert_eq!(got["definition"]["plane"]["datum"], "XY");
    assert_eq!(
        got["definition"]["entities"].as_array().map(Vec::len),
        Some(4)
    );
    assert_eq!(row.status, "built");

    // Text that is not a copied sketch changes nothing.
    harness.event(egui::Event::Paste("hello".to_owned()));
    harness.run();
    assert_eq!(names(&harness).len(), before.len() + 1);
}

#[test]
fn each_document_keeps_its_own_view() {
    let (mut harness, _, _) = two("tabs-view");
    let camera = |harness: &Harness<'_, App>| *harness.state().view().camera();
    let iso = camera(&harness);
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Num5);
    harness.run();
    let top = camera(&harness);
    assert_ne!(top, iso);
    next_tab(&mut harness);
    assert_ne!(camera(&harness), top);
    next_tab(&mut harness);
    assert_eq!(camera(&harness), top);
}
