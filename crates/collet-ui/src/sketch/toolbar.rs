//! The Sketch tab of the ribbon, grouped as in the owner's design: leaving the sketch, Smart
//! Dimension, what draws, what edits, and relations.

use eframe::egui;

use super::edit::{Edit, Editing};
use super::tools::{Drawing, Tool};
use super::{Dimensioning, contents, drawing_id, edit_id, entities_of, space};
use crate::Model;
use crate::ribbon::{tool_button, variants_button};
use crate::shortcuts::Bindings;

/// What a click on the tab asks for.
enum Ask {
    Exit,
    Dimension,
    Draw(Tool),
    Edit(Edit),
    Construction,
    AddRelation,
    ShowRelations,
}

/// The Sketch tab of the ribbon (and the sketch tools of the single-row layout).
pub fn ribbon(ui: &mut egui::Ui, model: &mut Model, large: bool, keys: &Bindings) {
    if model.sketch.space.is_some() {
        space::ribbon(ui, model, large, keys);
        return;
    }
    let open = model.sketch.editor.is_some();
    if !open {
        let start = model.session.is_some();
        let choosing = model.sketch.choosing.is_some();
        let hint = keys.hint(
            "sketch.start",
            "Starts a sketch on the selected plane or planar face",
        );
        if tool_button(ui, "Sketch", "sketch", &hint, choosing, start, large) {
            model.start_sketch();
        }
        let hint = keys.hint(
            "sketch.start3d",
            "Starts a sketch of lines in space, for frames",
        );
        if tool_button(ui, "3D Sketch", "sketch", &hint, false, start, large) {
            model.start_sketch_3d();
        }
        // The tools show greyed, so that the tab says what a sketch offers.
        if large {
            ui.separator();
            tools(ui, model, large, keys);
        }
        return;
    }
    let Some(ask) = tools(ui, model, large, keys) else {
        return;
    };
    apply(model, ask);
}

/// Draws the tools, greyed outside a sketch, and returns the one clicked.
fn tools(ui: &mut egui::Ui, model: &Model, large: bool, keys: &Bindings) -> Option<Ask> {
    // More tools than any other tab: closer together.
    ui.spacing_mut().button_padding.x = if large { 4.0 } else { 3.0 };
    ui.spacing_mut().item_spacing.x = 2.0;
    let editor = model.sketch.editor.as_ref();
    let open = editor.is_some();
    let drawing = editor.and_then(|e| e.tool());
    let editing = editor.and_then(|e| e.editing.as_ref().map(|e| e.edit));
    let mut ask = None;
    let button = |ui: &mut egui::Ui, label: &str, icon: &str, id: &str, hint: &str, on: bool| {
        let hint = keys.hint(id, hint);
        tool_button(ui, label, icon, &hint, on, open, large)
    };

    if open {
        let hint = "Leaves the sketch and keeps what was drawn";
        if button(ui, "Exit Sketch", "exit-sketch", "sketch.exit", hint, true) {
            ask = Some(Ask::Exit);
        }
        ui.separator();
    }
    let on = editor.is_some_and(|e| e.dimensioning.is_some());
    let hint = "Dimensions what you click: a line, two points or lines, a circle or an arc";
    if button(
        ui,
        "Smart Dimension",
        "dimension",
        "sketch.dimension",
        hint,
        on,
    ) {
        ask = Some(Ask::Dimension);
    }
    ui.separator();

    let flyout = |ui: &mut egui::Ui, list: &[Tool]| {
        let entries: Vec<_> = list
            .iter()
            .map(|t| {
                let hint = keys.hint(drawing_id(*t), t.hint());
                (t.label(), t.icon(), hint, drawing == Some(*t))
            })
            .collect();
        variants_button(ui, &entries, open, large).map(|i| Ask::Draw(list[i]))
    };
    for tool in Tool::ALL {
        match tool {
            Tool::Rectangle => ask = flyout(ui, &[Tool::Rectangle, Tool::CenterRectangle]).or(ask),
            Tool::CenterRectangle => {}
            _ => {
                let hint = keys.hint(drawing_id(tool), tool.hint());
                let on = drawing == Some(tool);
                if tool_button(ui, tool.label(), tool.icon(), &hint, on, open, large) {
                    ask = Some(Ask::Draw(tool));
                }
            }
        }
    }
    ui.separator();

    let flyout = |ui: &mut egui::Ui, list: &[Edit]| {
        let entries: Vec<_> = list
            .iter()
            .map(|t| {
                let hint = keys.hint(edit_id(*t), t.hint());
                (t.label(), t.icon(), hint, editing == Some(*t))
            })
            .collect();
        variants_button(ui, &entries, open, large).map(|i| Ask::Edit(list[i]))
    };
    for tool in Edit::ALL {
        match tool {
            Edit::Slot => {
                let slots = [Edit::Slot, Edit::CenterSlot, Edit::ArcSlot];
                ask = flyout(ui, &slots).or(ask);
            }
            Edit::Convert => ask = flyout(ui, &[Edit::Convert, Edit::Intersect]).or(ask),
            Edit::CenterSlot | Edit::ArcSlot | Edit::Intersect => {}
            _ => {
                let hint = keys.hint(edit_id(tool), tool.hint());
                let on = editing == Some(tool);
                if tool_button(ui, tool.label(), tool.icon(), &hint, on, open, large) {
                    ask = Some(Ask::Edit(tool));
                }
            }
        }
    }
    let hint = keys.hint(
        "sketch.construction",
        "Turns the selected entities into construction geometry, or back",
    );
    if tool_button(
        ui,
        "Construction Geometry",
        "construction",
        &hint,
        false,
        open,
        large,
    ) {
        ask = Some(Ask::Construction);
    }
    ui.separator();

    let hint = "Puts the tool down: click entities, then a relation in the left pane";
    if tool_button(ui, "Add Relation", "add-relation", hint, false, open, large) {
        ask = Some(Ask::AddRelation);
    }
    let hint = keys.hint(
        "sketch.relations",
        "Shows the marks of every relation, not only of what is hovered or selected",
    );
    let on = model.sketch.show_relations;
    if tool_button(ui, "Show Relations", "relation", &hint, on, open, large) {
        ask = Some(Ask::ShowRelations);
    }
    ask
}

fn apply(model: &mut Model, ask: Ask) {
    if matches!(ask, Ask::Exit) {
        model.exit_sketch(true);
        return;
    }
    if matches!(ask, Ask::ShowRelations) {
        model.sketch.show_relations = !model.sketch.show_relations;
        return;
    }
    if matches!(ask, Ask::Construction) {
        // A toggle, as SolidWorks' button: all construction if any is not.
        let contents = contents(model);
        let selected = model
            .sketch
            .editor
            .as_ref()
            .map(|e| entities_of(&e.selected))
            .unwrap_or_default();
        let all = contents.is_some_and(|c| {
            selected
                .iter()
                .filter_map(|id| c.shapes.iter().find(|s| s.id == *id))
                .all(|s| s.construction)
        });
        model.set_construction(!all);
        return;
    }
    let Some(editor) = &mut model.sketch.editor else {
        return;
    };
    match ask {
        Ask::Dimension => {
            editor.dimensioning = editor.dimensioning.is_none().then(Dimensioning::default);
            editor.drawing = None;
            editor.editing = None;
            editor.typing = None;
            editor.selected.clear();
            model.repeat_asked = Some("sketch.dimension".to_owned());
        }
        Ask::Draw(tool) => {
            let on = editor.tool() == Some(tool);
            editor.drawing = (!on).then(|| Drawing::new(tool));
            editor.editing = None;
            editor.dimensioning = None;
            editor.selected.clear();
            model.repeat_asked = Some(drawing_id(tool).to_owned());
        }
        Ask::Edit(tool) => {
            let on = editor.editing.as_ref().map(|e| e.edit) == Some(tool);
            editor.editing = (!on).then(|| Editing::new(tool, &editor.selected));
            editor.drawing = None;
            editor.dimensioning = None;
            editor.selected.clear();
            model.repeat_asked = Some(edit_id(tool).to_owned());
        }
        Ask::AddRelation => {
            editor.drawing = None;
            editor.editing = None;
            editor.dimensioning = None;
            editor.typing = None;
        }
        Ask::Exit | Ask::Construction | Ask::ShowRelations => {}
    }
}
