//! File > Open takes a project file (`project.json`) or a project folder; any other file is
//! refused with a message and the open project stays. Folders go through the same seam.

mod common;

use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use collet_app_core::KernelChoice;
use collet_ui::files::Folders;
use collet_ui::{App, Options};
use eframe::egui;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;

use crate::common::{notice, project};

/// Answers the dialogs from a list, in order; `None` once it is empty (cancelled).
#[derive(Clone, Default)]
struct Script(Rc<RefCell<VecDeque<PathBuf>>>);

impl Script {
    fn then(&self, path: &Path) {
        self.0.borrow_mut().push_back(path.to_owned());
    }
}

impl Folders for Script {
    fn pick(&mut self, _title: &str, _start: Option<&Path>) -> Option<PathBuf> {
        self.0.borrow_mut().pop_front()
    }
}

fn scratch(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("collet-open-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).expect("makes");
    folder.canonicalize().expect("exists")
}

fn window(settings: &Path) -> (Harness<'static, App>, Script) {
    let options = Options {
        project: None,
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

/// File, then an entry of it (its label ends with its keys, if it has some).
fn file(harness: &mut Harness<'_, App>, entry: &str) {
    harness.get_by_label("File").click();
    harness.run();
    harness.run();
    // With no project open the centre has the same button: the menu's is drawn last.
    harness
        .get_all_by_label_contains(entry)
        .last()
        .expect("an entry")
        .click();
    harness.run();
    harness.run();
}

/// The open project's folder, canonical so that it compares with `canonicalize()` on every
/// platform (on Windows a temp path can be an 8.3 short name the app keeps as given).
fn opened(harness: &Harness<'_, App>) -> Option<PathBuf> {
    let folder = harness.state().model().folder.clone()?;
    Some(folder.canonicalize().unwrap_or(folder))
}

#[test]
fn a_picked_project_file_opens_its_folder() {
    let root = scratch("file");
    let settings = root.join("settings.json");
    let a = project("open-file");
    let (mut harness, script) = window(&settings);

    script.then(&a.join("project.json"));
    file(&mut harness, "Open…");
    assert_eq!(opened(&harness), Some(a.canonicalize().expect("exists")));
    assert_eq!(notice(&harness), "Opened Shell");

    drop(harness);
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&root);
    // Temporary folder; Windows may still hold a file of the closed window open.
    let _ = std::fs::remove_dir_all(&a);
}

#[test]
fn a_picked_folder_still_opens() {
    let root = scratch("folder");
    let settings = root.join("settings.json");
    let a = project("open-folder");
    let (mut harness, script) = window(&settings);

    script.then(&a);
    file(&mut harness, "Open…");
    assert_eq!(opened(&harness), Some(a.canonicalize().expect("exists")));

    // Open Folder takes a folder as before.
    let b = project("open-folder-b");
    script.then(&b);
    file(&mut harness, "Open Folder…");
    assert_eq!(opened(&harness), Some(b.canonicalize().expect("exists")));

    drop(harness);
    for folder in [root, a, b] {
        // Temporary folder; Windows may still hold a file of the closed window open.
        let _ = std::fs::remove_dir_all(&folder);
    }
}

#[test]
fn another_file_is_refused_and_the_open_project_stays() {
    let root = scratch("refuse");
    let settings = root.join("settings.json");
    let a = project("open-refuse");
    let (mut harness, script) = window(&settings);
    script.then(&a);
    file(&mut harness, "Open…");

    let other = root.join("notes.txt");
    std::fs::write(&other, "not a project").expect("writes");
    script.then(&other);
    file(&mut harness, "Open…");
    assert!(
        notice(&harness).contains("is not a project"),
        "{}",
        notice(&harness)
    );
    assert_eq!(opened(&harness), Some(a.canonicalize().expect("exists")));
    // The problem dialog is open; it is closed before the next step.
    assert!(harness.state().model().report_open);
    // The panels' tabs have close buttons too; the dialog is drawn after them.
    harness
        .query_all_by_label("Close")
        .last()
        .expect("the dialog's Close")
        .click();
    harness.run();
    harness.run();

    // A project file that is not called project.json is refused too.
    let renamed = root.join("project.bak");
    std::fs::copy(a.join("project.json"), &renamed).expect("copies");
    script.then(&renamed);
    file(&mut harness, "Open…");
    assert!(notice(&harness).contains("is not a project"));
    assert_eq!(opened(&harness), Some(a.canonicalize().expect("exists")));

    drop(harness);
    for folder in [root, a] {
        // Temporary folder; Windows may still hold a file of the closed window open.
        let _ = std::fs::remove_dir_all(&folder);
    }
}
