//! File > Export > STEP… and File > Import STEP…: a part goes out to a file and comes back as
//! one `Imported` feature, one undo step. The kernel questions need OpenCASCADE and are
//! skipped without it unless `COLLET_REQUIRE_KERNELS` names it.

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

use crate::common::{history, names, notice, project};

/// Answers every file question from a list, in order; `None` once it is empty (cancelled).
#[derive(Clone, Default)]
struct Script(Rc<RefCell<VecDeque<PathBuf>>>);

impl Folders for Script {
    fn pick(&mut self, _title: &str, _start: Option<&Path>) -> Option<PathBuf> {
        self.0.borrow_mut().pop_front()
    }
}

fn window(project: PathBuf, kernel: KernelChoice) -> (Harness<'static, App>, Script) {
    let options = Options {
        project: Some(project),
        kernel: Some(kernel),
        settings: None,
    };
    let mut harness = Harness::builder()
        .with_size(egui::vec2(1100.0, 700.0))
        .build_eframe(|cc| App::new(cc, &options));
    let script = Script::default();
    harness.state_mut().set_folders(Box::new(script.clone()));
    harness.run();
    (harness, script)
}

/// File, then an entry of it.
fn file(harness: &mut Harness<'_, App>, entry: &str) {
    harness.get_by_label("File").click();
    harness.run();
    harness.run();
    harness
        .get_all_by_label_contains(entry)
        .last()
        .expect("an entry")
        .click();
    harness.run();
    harness.run();
}

/// File > Export > STEP….
fn export_step(harness: &mut Harness<'_, App>) {
    for label in ["File", "Export", "STEP…"] {
        harness.get_by_label(label).click();
        harness.run();
        harness.run();
    }
}

fn has_occt() -> bool {
    if KernelChoice::Occt.open().is_some() {
        return true;
    }
    let required = std::env::var("COLLET_REQUIRE_KERNELS").unwrap_or_default();
    assert!(
        !required.split(',').any(|k| k.trim() == "occt"),
        "COLLET_REQUIRE_KERNELS names occt, but this build does not have it"
    );
    eprintln!("skipped: this build has no OpenCASCADE kernel (see docs/building.md)");
    false
}

#[test]
fn a_part_goes_out_as_step_and_comes_back_as_one_imported_feature() {
    if !has_occt() {
        return;
    }
    let root = std::env::temp_dir().join(format!("collet-step-ui-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("makes");
    let (mut harness, script) = window(project("step-files"), KernelChoice::Occt);
    let before = history(&harness);
    let features = names(&harness);

    // Cancelling either dialog changes nothing.
    export_step(&mut harness);
    file(&mut harness, "Import STEP…");
    assert_eq!(history(&harness), before);
    assert_eq!(names(&harness), features);

    let step = root.join("Block.step");
    script.0.borrow_mut().push_back(step.clone());
    export_step(&mut harness);
    let text = std::fs::read_to_string(&step).expect("the file is written");
    assert!(text.starts_with("ISO-10303-21;"), "{text:.60}");
    assert_eq!(history(&harness), before, "an export is not an edit");

    script.0.borrow_mut().push_back(step);
    file(&mut harness, "Import STEP…");
    let (steps, digest) = history(&harness);
    assert_eq!(steps, before.0 + 1, "one undo step");
    assert_ne!(digest, before.1);
    let mut expected = features.clone();
    expected.push("Block".to_owned());
    assert_eq!(names(&harness), expected, "{}", notice(&harness));
    let display = harness.state().model().display.as_ref().expect("built");
    assert_eq!(display.bodies.len(), 2, "the block and its imported copy");

    // Undo takes the feature away again.
    let session = harness
        .state_mut()
        .model_mut()
        .session
        .as_mut()
        .expect("open");
    session.undo().expect("undoes");
    harness.state_mut().model_mut().revision += 1;
    assert_eq!(history(&harness).1, before.1);
}

#[test]
fn without_a_kernel_that_reads_step_the_menu_says_so_and_changes_nothing() {
    let root = std::env::temp_dir().join(format!("collet-step-mock-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("makes");
    let (mut harness, script) = window(project("step-mock"), KernelChoice::Mock);
    let before = history(&harness);

    let target = root.join("out.step");
    script.0.borrow_mut().push_back(target.clone());
    export_step(&mut harness);
    assert!(!target.exists());
    assert!(
        notice(&harness).contains("Export STEP"),
        "{}",
        notice(&harness)
    );
    assert!(
        harness
            .state()
            .model()
            .notice
            .as_ref()
            .is_some_and(|n| n.error),
        "an error, not a success"
    );
    // The failure is explained in the problem dialog; close it before going on.
    assert!(harness.state().model().report_open);
    // The panels' tabs have close buttons too; the dialog is drawn after them.
    harness
        .query_all_by_label("Close")
        .last()
        .expect("the dialog's Close")
        .click();
    harness.run();
    harness.run();

    let source = root.join("in.step");
    std::fs::write(&source, "ISO-10303-21;\nEND-ISO-10303-21;\n").expect("writes");
    script.0.borrow_mut().push_back(source);
    file(&mut harness, "Import STEP…");
    assert!(
        notice(&harness).contains("Import STEP"),
        "{}",
        notice(&harness)
    );
    assert_eq!(history(&harness), before);
}
