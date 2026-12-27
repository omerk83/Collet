//! The File menu: new, open, save as and recent through a folder seam (no dialog opens), the
//! question about unsaved changes with each of its answers, and the start without a project.

mod common;

use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use collet_app_core::{KernelChoice, Session};
use collet_ui::files::{Folders, RECENT};
use collet_ui::{App, Options};
use eframe::egui;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;

use crate::common::{notice, project};

/// Answers the folder questions from a list, in order; `None` once it is empty (cancelled).
#[derive(Clone, Default)]
struct Script(Rc<RefCell<VecDeque<PathBuf>>>);

impl Script {
    fn then(&self, folder: &Path) {
        self.0.borrow_mut().push_back(folder.to_owned());
    }
}

impl Folders for Script {
    fn pick(&mut self, _title: &str, _start: Option<&Path>) -> Option<PathBuf> {
        self.0.borrow_mut().pop_front()
    }
}

fn scratch(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("collet-files-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).expect("makes");
    folder.canonicalize().expect("exists")
}

fn window(project: Option<PathBuf>, settings: &Path) -> (Harness<'static, App>, Script) {
    let options = Options {
        project,
        kernel: Some(KernelChoice::Mock),
        settings: Some(settings.to_owned()),
    };
    let mut harness = Harness::builder()
        .with_size(egui::vec2(1100.0, 700.0))
        .build_eframe(|cc| App::new(cc, &options));
    let script = Script::default();
    harness.state_mut().set_folders(Box::new(script.clone()));
    harness.run();
    (harness, script)
}

fn press(harness: &mut Harness<'_, App>, label: &str) {
    // The panels' tabs have buttons named Close too; a dialog or menu is drawn after them.
    harness
        .query_all_by_label(label)
        .last()
        .unwrap_or_else(|| panic!("no {label}"))
        .click();
    harness.run();
    harness.run();
}

/// File, then an entry of it (whose label ends with its keys, if it has some).
fn file(harness: &mut Harness<'_, App>, entry: &str) {
    press(harness, "File");
    // With no project open the centre has the same button: the menu's is drawn last.
    // Panel tabs have buttons named Close too, but the menu's entry also names its keys.
    let exact = format!("label: {entry:?}");
    let found = harness
        .get_all_by_label_contains(entry)
        .rfind(|node| !format!("{node:?}").contains(&exact))
        .or_else(|| harness.get_all_by_label_contains(entry).next_back())
        .expect("an entry");
    found.click();
    harness.run();
    harness.run();
}

/// Types the new project's name.
fn name(harness: &mut Harness<'_, App>, text: &str) {
    let role = egui::accesskit::Role::TextInput;
    assert!(harness.get_by_role_and_label(role, "Name").is_focused());
    harness.get_by_role_and_label(role, "Name").type_text(text);
    harness.run();
}

/// A button of the question about unsaved changes ("Save" is also on the ribbon).
fn answer(harness: &mut Harness<'_, App>, label: &str) {
    let found = harness
        .get_all_by_label(label)
        .last()
        .expect("the question's button");
    found.click();
    harness.run();
    harness.run();
}

fn opened(harness: &Harness<'_, App>) -> Option<PathBuf> {
    harness.state().model().folder.clone()
}

fn dirty(harness: &Harness<'_, App>) -> bool {
    let session = harness.state().model().session.as_ref();
    session.is_some_and(Session::is_dirty)
}

fn parts(folder: &Path) -> Vec<String> {
    let session = Session::open(folder).expect("opens");
    let names = session
        .bus()
        .committed()
        .project
        .parts()
        .map(|p| p.name.clone())
        .collect();
    session.discard().expect("discards");
    names
}

/// Adds a part through the Insert menu: the project has an unsaved change.
fn change(harness: &mut Harness<'_, App>) {
    press(harness, "Insert");
    press(harness, "New part");
    assert!(dirty(harness));
}

#[test]
fn new_makes_a_project_with_one_part_and_remembers_it() {
    let root = scratch("new");
    let settings = root.join("settings.json");
    let (mut harness, script) = window(None, &settings);
    // Nothing open and nothing recent: the centre says what to do.
    harness.get_by_label("Part");
    harness.get_by_label("Open…");

    press(&mut harness, "Part");
    name(&mut harness, "Bracket");
    harness.run();
    script.then(&root);
    press(&mut harness, "Browse…");
    press(&mut harness, "Create");
    let folder = root.join("Bracket.colletprt");
    assert_eq!(opened(&harness), Some(folder.clone()));
    assert!(!dirty(&harness), "a new project starts saved");
    // The part file is held open by the window, so read the parts from what it shows.
    let tree = harness.state_mut().model_mut().tree().expect("open");
    assert_eq!(tree["parts"][0]["name"], "Bracket");
    assert_eq!(tree["parts"].as_array().map(Vec::len), Some(1));
    assert!(folder.is_file(), "a part is one file, not a folder");
    assert_eq!(
        harness.state().files().recent(),
        std::slice::from_ref(&folder)
    );
    assert_eq!(notice(&harness), "Opened Bracket");
    // A second part from the part's menu in the tree is Part1.
    let header = harness
        .get_all_by_label("Bracket")
        .next()
        .expect("the tree's part");
    header.click_secondary();
    harness.run();
    press(&mut harness, "New part");
    let tree = harness.state_mut().model_mut().tree().expect("open");
    assert_eq!(tree["parts"][1]["name"], "Part1");

    // New over an existing project is refused and changes nothing.
    harness.get_by_label("Undo").click();
    harness.run();
    file(&mut harness, "New…");
    name(&mut harness, "Bracket");
    harness.run();
    press(&mut harness, "Create");
    assert!(
        notice(&harness).starts_with("New project:"),
        "{}",
        notice(&harness)
    );
    assert_eq!(opened(&harness), Some(folder));
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn shortcuts_do_nothing_behind_the_save_question() {
    let root = scratch("behind");
    let settings = root.join("settings.json");
    let a = project("files-behind");
    let (mut harness, _script) = window(Some(a.clone()), &settings);
    change(&mut harness);
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::W);
    harness.run();
    assert!(harness.state().asking());

    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    harness.run();
    let tree = harness.state_mut().model_mut().tree().expect("open");
    assert_eq!(
        tree["parts"].as_array().map(Vec::len),
        Some(2),
        "not undone"
    );
    assert!(harness.state().asking());

    // Escape is the dialog's own key and closes it; then Ctrl+Z works again.
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(!harness.state().asking());
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    harness.run();
    let tree = harness.state_mut().model_mut().tree().expect("open");
    assert_eq!(tree["parts"].as_array().map(Vec::len), Some(1));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn close_asks_about_unsaved_changes_and_each_answer_does_its_part() {
    let root = scratch("open");
    let settings = root.join("settings.json");
    let (a, b) = (project("files-open-a"), project("files-open-b"));
    let (mut harness, script) = window(Some(a.clone()), &settings);
    change(&mut harness);

    // Cancel: nothing happens.
    file(&mut harness, "Close");
    assert!(harness.state().asking());
    harness.get_by_label("Save the changes to Shell before closing it?");
    answer(&mut harness, "Cancel");
    assert!(!harness.state().asking());
    assert_eq!(opened(&harness), Some(a.clone()));
    assert!(dirty(&harness));

    // Don't Save: the change is gone from disk and journal.
    file(&mut harness, "Close");
    answer(&mut harness, "Don't Save");
    assert!(harness.state().model().session.is_none());
    assert_eq!(parts(&a), ["Block"]);
    assert!(
        std::fs::read_dir(a.join(".collet").join("journal"))
            .map(|d| d.count())
            .unwrap_or(0)
            == 0,
        "nothing is left to recover"
    );

    // Save: the change is written before the project closes.
    script.then(&b);
    file(&mut harness, "Open…");
    change(&mut harness);
    file(&mut harness, "Close");
    answer(&mut harness, "Save");
    assert!(harness.state().model().session.is_none());
    assert_eq!(parts(&b), ["Block", "Part1"]);

    // Open Recent opens one again.
    press(&mut harness, "File");
    press(&mut harness, "Open Recent");
    harness
        .get_by_label(&a.file_name().expect("a name").to_string_lossy())
        .click();
    harness.run();
    harness.run();
    assert_eq!(opened(&harness), Some(a.canonicalize().expect("exists")));
    let recent = harness.state().files().recent().to_vec();
    assert_eq!(
        recent,
        [
            a.canonicalize().expect("exists"),
            b.canonicalize().expect("exists")
        ]
    );

    // A folder without a project is refused and the open one stays.
    script.then(&root);
    file(&mut harness, "Open…");
    assert!(notice(&harness).ends_with("holds no project."));
    // The problem dialog is open; it is closed before the next step.
    assert!(harness.state().model().report_open);
    press(&mut harness, "Close");
    assert_eq!(opened(&harness), Some(a.canonicalize().expect("exists")));

    // Close leaves the empty window; started again without a folder, nothing is open and
    // the recent projects are offered.
    file(&mut harness, "Close");
    assert!(harness.state().model().session.is_none());
    harness.get_by_label("Part");
    drop(harness);
    let (mut again, _) = window(None, &settings);
    assert_eq!(opened(&again), None);
    again.get_by_label("Part");
    again
        .get_by_label(&a.canonicalize().expect("exists").display().to_string())
        .click();
    again.run();
    again.run();
    assert_eq!(opened(&again), Some(a.canonicalize().expect("exists")));
    drop(again);
    for folder in [root, a, b] {
        // Temporary folder; Windows may still hold a file of the closed window open.
        let _ = std::fs::remove_dir_all(&folder);
    }
}

#[test]
fn save_as_continues_in_the_copy() {
    let root = scratch("save-as");
    let settings = root.join("settings.json");
    let a = project("files-save-as");
    let (mut harness, script) = window(Some(a.clone()), &settings);
    change(&mut harness);
    let copy = root.join("Copy");
    script.then(&copy);
    file(&mut harness, "Save As…");
    assert_eq!(opened(&harness), Some(copy.clone()));
    assert!(!dirty(&harness));
    assert_eq!(parts(&copy), ["Block", "Part1"]);
    assert_eq!(parts(&a), ["Block"], "the original keeps its last save");
    assert_eq!(harness.state().files().recent()[0], copy);
    // Saving again goes to the copy.
    change(&mut harness);
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::S);
    harness.run();
    assert_eq!(parts(&copy), ["Block", "Part1", "Part2"]);
    drop(harness);
    for folder in [root, a] {
        // Temporary folder; Windows may still hold a file of the closed window open.
        let _ = std::fs::remove_dir_all(&folder);
    }
}

#[test]
fn closing_the_window_asks_first() {
    let root = scratch("quit");
    let settings = root.join("settings.json");
    let a = project("files-quit");
    let (mut harness, _) = window(Some(a.clone()), &settings);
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
    change(&mut harness);
    close(&mut harness);
    assert!(harness.state().asking());
    assert!(!harness.state().quitting());
    answer(&mut harness, "Cancel");
    assert!(!harness.state().quitting());
    close(&mut harness);
    answer(&mut harness, "Save");
    assert!(harness.state().quitting());
    assert_eq!(parts(&a), ["Block", "Part1"]);
    drop(harness);
    for folder in [root, a] {
        // Temporary folder; Windows may still hold a file of the closed window open.
        let _ = std::fs::remove_dir_all(&folder);
    }
}

#[test]
fn the_recent_list_keeps_eight() {
    let root = scratch("recent");
    let settings = root.join("settings.json");
    let folders: Vec<PathBuf> = (0..RECENT + 2)
        .map(|i| {
            let folder = root.join(format!("p{i}"));
            Session::create(&folder, &format!("P{i}"))
                .expect("creates")
                .close()
                .expect("closes");
            folder
        })
        .collect();
    let (mut harness, script) = window(None, &settings);
    for folder in &folders {
        script.then(folder);
        file(&mut harness, "Open…");
    }
    let recent = harness.state().files().recent().to_vec();
    let newest: Vec<PathBuf> = folders.iter().rev().take(RECENT).cloned().collect();
    assert_eq!(recent, newest);
    drop(harness);
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&root);
}

/// The part named after its file takes the new name with Save As, as in SolidWorks.
#[test]
fn save_as_renames_the_part_that_was_named_after_the_file() {
    let root = scratch("save-as-name");
    let settings = root.join("settings.json");
    let (mut harness, script) = window(None, &settings);
    press(&mut harness, "Part");
    name(&mut harness, "Bracket");
    harness.run();
    script.then(&root);
    press(&mut harness, "Browse…");
    press(&mut harness, "Create");
    let copy = root.join("Arm.colletprt");
    script.then(&copy);
    file(&mut harness, "Save As…");
    assert_eq!(opened(&harness), Some(copy.clone()));
    assert!(!dirty(&harness));
    let tree = harness.state_mut().model_mut().tree().expect("open");
    assert_eq!(tree["parts"][0]["name"], "Arm");
    drop(harness);
    let _ = std::fs::remove_dir_all(&root);
}
