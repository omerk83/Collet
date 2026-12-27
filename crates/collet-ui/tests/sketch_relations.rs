//! Relations in the canvas (R4-3): marks show for what is hovered or selected, a click on a
//! mark selects its relation and lights what it ties, Delete removes it in one undo step,
//! and the left pane and the canvas agree.

mod common;

use collet_ui::App;
use common::sketching::{
    click_at, definition, empty, open_sketch, press, rectangle, settle, sketch_on,
};
use eframe::egui;
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use serde_json::{Value, json};

fn stored(harness: &mut Harness<'_, App>) -> Value {
    let (part, sketch) = open_sketch(harness);
    definition(harness, &part, &sketch)
}

/// The id of the stored line from `a` to `b`, either way round.
fn line(definition: &Value, a: [f64; 2], b: [f64; 2]) -> String {
    let near = |v: &Value, p: [f64; 2]| {
        (v[0].as_f64().unwrap_or(f64::NAN) - p[0]).abs() < 1e-3
            && (v[1].as_f64().unwrap_or(f64::NAN) - p[1]).abs() < 1e-3
    };
    definition["entities"]
        .as_array()
        .expect("entities")
        .iter()
        .find(|e| {
            let l = &e["line"];
            (near(&l["from"], a) && near(&l["to"], b)) || (near(&l["from"], b) && near(&l["to"], a))
        })
        .and_then(|e| e["id"].as_str())
        .unwrap_or_else(|| panic!("no line {a:?} {b:?} in {definition}"))
        .to_owned()
}

/// The id of the stored relation `rule` on `entity`.
fn relation(definition: &Value, rule: &str, entity: &str) -> String {
    definition["constraints"]
        .as_array()
        .expect("constraints")
        .iter()
        .find(|c| c[rule] == json!([entity]))
        .and_then(|c| c["id"].as_str())
        .unwrap_or_else(|| panic!("no {rule} on {entity} in {definition}"))
        .to_owned()
}

fn editor_of<'a>(harness: &'a Harness<'_, App>) -> &'a collet_ui::sketch::Editor {
    harness
        .state()
        .model()
        .sketch
        .editor
        .as_ref()
        .expect("in a sketch")
}

/// Where the mark of relation `id` is on screen, if it is shown.
fn mark(harness: &Harness<'_, App>, id: &str) -> Option<egui::Pos2> {
    editor_of(harness)
        .marks()
        .iter()
        .find(|(_, mark)| mark == id)
        .map(|(rect, _)| rect.center())
}

fn undo_depth(harness: &mut Harness<'_, App>) -> usize {
    let session = harness
        .state_mut()
        .model_mut()
        .session
        .as_mut()
        .expect("open");
    session.bus().undo_stack().len()
}

fn constraint_count(definition: &Value) -> usize {
    definition["constraints"].as_array().map_or(0, Vec::len)
}

/// A rectangle with its bottom line selected, so its marks show; the bottom line's id and
/// its horizontal relation's.
fn setup(name: &str) -> (Harness<'static, App>, std::path::PathBuf, String, String) {
    let folder = empty(name, &[]);
    let mut harness = common::harness(Some(folder.clone()), false);
    settle(&mut harness);
    sketch_on(&mut harness, "Top Plane");
    rectangle(&mut harness, (0.0, 0.0), (20.0, 10.0));
    let definition = stored(&mut harness);
    let bottom = line(&definition, [0.0, 0.0], [20.0, 0.0]);
    let horizontal = relation(&definition, "horizontal", &bottom);
    (harness, folder, bottom, horizontal)
}

#[test]
fn marks_show_for_what_is_hovered_and_for_everything_on_request() {
    let (mut harness, folder, _, horizontal) = setup("marks-show");
    // Nothing hovered or selected: no marks.
    harness.hover_at(egui::pos2(5.0, 5.0));
    settle(&mut harness);
    assert!(mark(&harness, &horizontal).is_none());
    // Hovering the line shows its mark.
    let at = common::sketching::at(&harness, 10.0, 0.0);
    harness.hover_at(at);
    settle(&mut harness);
    assert!(mark(&harness, &horizontal).is_some());
    // "Show Relations" shows every relation's mark.
    harness.hover_at(egui::pos2(5.0, 5.0));
    settle(&mut harness);
    press(&mut harness, Role::Button, "Show Relations");
    assert!(mark(&harness, &horizontal).is_some());
    assert!(editor_of(&harness).marks().len() >= 4);
    press(&mut harness, Role::Button, "Show Relations");
    assert!(mark(&harness, &horizontal).is_none());
    std::fs::remove_dir_all(&folder).ok();
}

#[test]
fn clicking_a_mark_selects_the_relation_and_delete_removes_it_in_one_undo_step() {
    let (mut harness, folder, bottom, horizontal) = setup("marks-click");
    let before = constraint_count(&stored(&mut harness));
    let depth = undo_depth(&mut harness);
    click_at(&mut harness, 10.0, 0.0);
    let pos = mark(&harness, &horizontal).expect("the mark of the selected line");
    common::click(&mut harness, pos, egui::Modifiers::NONE);
    let editor = editor_of(&harness);
    assert_eq!(editor.relation.as_deref(), Some(horizontal.as_str()));
    assert!(editor.selected.is_empty(), "{:?}", editor.selected);
    // The left pane lists what the relation ties, and the canvas lights the same thing.
    harness.get_by_label("Selected Relation");
    harness.get_by_role_and_label(Role::Label, "Horizontal");
    harness.get_by_role_and_label(Role::Label, "Line");
    let contents = collet_ui::sketch::contents(harness.state_mut().model_mut()).expect("sketch");
    assert_eq!(
        collet_ui::sketch::relation_ties(&contents, &horizontal),
        [bottom]
    );

    // Delete removes just that relation, with one undo step.
    harness.key_press(egui::Key::Delete);
    settle(&mut harness);
    assert_eq!(constraint_count(&stored(&mut harness)), before - 1);
    assert_eq!(undo_depth(&mut harness), depth + 1);
    assert_eq!(editor_of(&harness).relation, None);
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    settle(&mut harness);
    assert_eq!(constraint_count(&stored(&mut harness)), before);
    std::fs::remove_dir_all(&folder).ok();
}

#[test]
fn a_relation_chosen_in_the_list_is_the_one_lit_and_the_mark_menu_selects_entities() {
    let (mut harness, folder, bottom, horizontal) = setup("marks-menu");
    click_at(&mut harness, 10.0, 0.0);
    // The list of the selection's relations: choosing one selects it, as a mark does.
    harness.get_by_label("Existing Relations");
    // The relation's name in the list (the Add Relations button has the same words).
    harness
        .get_all_by_label("Horizontal")
        .last()
        .expect("the list entry")
        .click();
    settle(&mut harness);
    assert_eq!(
        editor_of(&harness).relation.as_deref(),
        Some(horizontal.as_str())
    );
    // Right-click on the mark: the menu offers Select entities.
    let pos = mark(&harness, &horizontal).expect("the mark");
    harness.hover_at(pos);
    settle(&mut harness);
    for pressed in [true, false] {
        harness.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run();
    }
    settle(&mut harness);
    assert!(harness.query_all_by_label("Delete").count() >= 2);
    harness.get_by_label("Select entities").click();
    settle(&mut harness);
    let editor = editor_of(&harness);
    assert_eq!(editor.selected, [bottom]);
    assert_eq!(editor.relation, None);
    std::fs::remove_dir_all(&folder).ok();
}
