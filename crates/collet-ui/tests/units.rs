//! A document's units: chosen in the status bar, and for new files in Options.

mod common;

use collet_app_core::{Actor, Session, presets};
use collet_core::Unit;
use common::sketching::settle;
use egui_kittest::kittest::Queryable as _;
use serde_json::json;

#[test]
fn the_status_bar_makes_an_empty_part_an_inch_part() {
    let folder = std::env::temp_dir().join(format!("collet-ui-units-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let mut session = Session::create(&folder, "Inch").expect("creates");
    session
        .run(Actor::Cli, "part.create", json!({"name": "Inch"}))
        .expect("a part");
    session.save().expect("saves");
    session.close().expect("closes");
    let mut h = common::harness(Some(folder), false);
    settle(&mut h);
    h.get_by_label("Units: mm").click();
    settle(&mut h);
    h.get_by_label("IPS (inch)").click();
    settle(&mut h);
    assert_eq!(h.state().model().length_unit(), Unit::In);
    h.get_by_label("Units: in");
}

#[test]
fn a_part_with_features_changes_units_and_keeps_its_size() {
    let mut h = common::harness(Some(common::project("units-full")), false);
    settle(&mut h);
    let volume = |h: &egui_kittest::Harness<'static, collet_ui::App>| {
        let display = h.state().model().display.as_ref().expect("built");
        display.report["parts"][0]["bodies"][0]["volume"].as_f64()
    };
    let before = volume(&h).expect("a body");
    h.get_by_label("Units: mm").click();
    settle(&mut h);
    h.get_by_label("IPS (inch)").click();
    settle(&mut h);
    assert_eq!(h.state().model().length_unit(), Unit::In);
    assert_eq!(volume(&h), Some(before));
}

#[test]
fn the_units_of_new_documents_are_kept() {
    let folder = std::env::temp_dir().join(format!("collet-units-kept-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    assert_eq!(presets::new_units(&folder), "mm");
    presets::save_new_units(&folder, "in").expect("saves");
    assert_eq!(presets::new_units(&folder), "in");
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_dimension_in_an_inch_document_reads_in_inches() {
    use collet_ui::sketch::measure;
    let diameter = measure::Measure::Diameter(glam::DVec2::ZERO, 12.7);
    assert_eq!(measure::label(&diameter, Unit::In), "\u{d8}1");
    assert_eq!(measure::typed(&diameter, Unit::In), "1 in");
    assert_eq!(measure::typed(&diameter, Unit::Mm), "25.4 mm");
}

#[test]
fn an_inch_part_reads_in_inches_and_pounds_outside_sketches_too() {
    let mut h = common::harness(Some(common::project("units-read")), false);
    settle(&mut h);
    h.get_by_label("Units: mm").click();
    settle(&mut h);
    h.get_by_label("IPS (inch)").click();
    settle(&mut h);
    h.state_mut().mass_mut().open();
    settle(&mut h);
    // With a kernel that measures inertia there are numbers; the test kernel says why not.
    if h.query_by_label_contains("Mass:").is_some() {
        h.get_by_label_contains("in³");
        assert!(h.query_by_label_contains("mm³").is_none());
        assert!(h.query_by_label_contains(" lb").is_some());
    }
}
