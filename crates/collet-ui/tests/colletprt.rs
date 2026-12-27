//! A part in one `.colletprt` file: Save As to a file, close, open it again, the tree is the
//! same; the recent list and File > Open take the file; a folder project still opens.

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

use crate::common::project;

/// Answers every file or folder question from a list, in order; `None` once it is empty.
#[derive(Clone, Default)]
struct Script(Rc<RefCell<VecDeque<PathBuf>>>);

impl Folders for Script {
    fn pick(&mut self, _title: &str, _start: Option<&Path>) -> Option<PathBuf> {
        self.0.borrow_mut().pop_front()
    }
}

fn window(project: PathBuf, settings: &Path) -> (Harness<'static, App>, Script) {
    let options = Options {
        project: Some(project),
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

fn click(harness: &mut Harness<'_, App>, label: &str) {
    harness.get_by_label(label).click();
    harness.run();
    harness.run();
}

/// File, then an entry of it.
fn file(harness: &mut Harness<'_, App>, entry: &str) {
    click(harness, "File");
    // The menu's entry comes first; the closable panels' tabs also have buttons named Close.
    harness
        .get_all_by_label_contains(entry)
        .next()
        .expect("an entry")
        .click();
    harness.run();
    harness.run();
}

fn tree(harness: &mut Harness<'_, App>) -> serde_json::Value {
    harness.state_mut().model_mut().tree().expect("open")
}

#[test]
fn save_as_a_colletprt_close_and_open_it_again() {
    let root = std::env::temp_dir().join(format!("collet-prt-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("makes");
    let settings = root.join("settings.json");
    let folder = project("colletprt-folder");
    let (mut harness, script) = window(folder.clone(), &settings);
    let before = tree(&mut harness);

    let part = root.join("Block.colletprt");
    script.0.borrow_mut().push_back(part.clone());
    file(&mut harness, "Save As…");
    assert_eq!(
        harness.state().model().folder.as_deref(),
        Some(part.as_path())
    );
    assert!(part.is_file(), "the file is written");
    assert_eq!(tree(&mut harness), before);
    let bytes = std::fs::read(&part).expect("file");

    file(&mut harness, "Close");
    assert!(harness.state().model().session.is_none());
    // The file is the first of the recent projects, and opens from there.
    let recent = harness.state().files().recent()[0].clone();
    assert_eq!(recent, part.canonicalize().expect("exists"));
    script.0.borrow_mut().push_back(part.clone());
    file(&mut harness, "Open…");
    assert_eq!(tree(&mut harness), before);
    assert!(
        !harness
            .state()
            .model()
            .session
            .as_ref()
            .expect("open")
            .is_dirty()
    );

    // A second window cannot write the same file.
    assert!(matches!(
        collet_app_core::Session::open_exclusive(&part),
        Err(collet_app_core::SessionError::Lock(_))
    ));
    // Saving without a change leaves the bytes alone.
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::S);
    harness.run();
    assert_eq!(std::fs::read(&part).expect("file"), bytes);

    // The folder it came from still opens.
    file(&mut harness, "Close");
    script.0.borrow_mut().push_back(folder.clone());
    file(&mut harness, "Open…");
    assert_eq!(tree(&mut harness), before);
    drop(harness);
    for path in [root, folder] {
        // Temporary folder; Windows may still hold a file of the closed window open.
        let _ = std::fs::remove_dir_all(path);
    }
}
