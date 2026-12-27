//! File > Export writes the part's bodies to an STL or 3MF file (round 6, R6-1), and the
//! detail setting is remembered.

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

#[test]
fn file_export_writes_stl_and_3mf_and_says_so() {
    let root = std::env::temp_dir().join(format!("collet-export-ui-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("makes");
    let (mut harness, script) = window(project("export"), &root.join("settings.json"));

    for (entry, name, magic) in [
        ("3MF…", "block.3mf", &b"PK"[..]),
        ("STL (binary)…", "block.stl", &[][..]),
        ("STL (ASCII)…", "ascii", &b"solid"[..]),
    ] {
        let file = root.join(name);
        script.0.borrow_mut().push_back(file.clone());
        click(&mut harness, "File");
        click(&mut harness, "Export");
        click(&mut harness, entry);
        // A name without the extension gets it.
        let written = if name == "ascii" {
            root.join("ascii.stl")
        } else {
            file
        };
        let bytes = std::fs::read(&written)
            .unwrap_or_else(|e| panic!("{}: {e}; notice: {}", written.display(), notice(&harness)));
        assert!(bytes.starts_with(magic), "{name}");
        assert!(
            notice(&harness).starts_with("Exported 1 body"),
            "{}",
            notice(&harness)
        );
    }

    // Cancelling the dialog writes nothing and says nothing new.
    let before = notice(&harness);
    click(&mut harness, "File");
    click(&mut harness, "Export");
    click(&mut harness, "3MF…");
    assert_eq!(notice(&harness), before);
}

#[test]
fn the_export_detail_is_a_setting_that_is_remembered() {
    let root = std::env::temp_dir().join(format!("collet-export-set-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("makes");
    let settings = root.join("settings.json");
    let (mut harness, _script) = window(project("export-set"), &settings);
    click(&mut harness, "Tools");
    click(&mut harness, "Options…");
    click(&mut harness, "Files and export");
    click(&mut harness, "Fine (0.01 mm)");
    drop(harness);
    let text = std::fs::read_to_string(&settings).expect("settings are saved");
    assert!(text.contains("\"export_detail\": \"fine\""), "{text}");
}
