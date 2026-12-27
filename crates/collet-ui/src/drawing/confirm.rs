//! The question before a delete that takes more than what was picked.

use collet_app_core::Drawing;
use collet_core::{SheetId, ViewId};
use eframe::egui;
use serde_json::{Value, json};

use super::views::parent_of;
use crate::Model;

/// A delete waiting for a yes.
pub(crate) struct Confirm {
    words: String,
    command: &'static str,
    params: Value,
}

/// The names of the views made from any of `from`, however far down.
fn derived(drawing: &Drawing, from: &[ViewId]) -> Vec<String> {
    let mut found: Vec<ViewId> = from.to_vec();
    let mut names = Vec::new();
    let mut next = 0;
    while next < found.len() {
        let above = found[next].clone();
        for view in &drawing.views {
            if parent_of(view).as_ref() == Some(&above) && !found.contains(&view.id) {
                found.push(view.id.clone());
                names.push(view.name.clone());
            }
        }
        next += 1;
    }
    names
}

impl Model {
    /// Deletes `view`, asking first if other views are made from it, as SolidWorks does.
    pub(crate) fn delete_view(&mut self, view: ViewId) {
        let Some(drawing) = self.drawing_document() else {
            return;
        };
        let others = derived(&drawing, std::slice::from_ref(&view));
        let params = json!({"view": view});
        if others.is_empty() {
            self.drawing_command("view.delete", params);
            return;
        }
        let name = drawing.view(&view).map_or("", |v| v.name.as_str());
        let words = format!(
            "Delete {name}? These views are made from it and go with it: {}.",
            others.join(", ")
        );
        if let Some(state) = &mut self.drawing {
            state.confirm = Some(Confirm {
                words,
                command: "view.delete",
                params,
            });
        }
    }

    /// Deletes `sheet`, asking first if there are views on it.
    pub(crate) fn delete_sheet(&mut self, sheet: SheetId) {
        let Some(drawing) = self.drawing_document() else {
            return;
        };
        let params = json!({"sheet": sheet});
        let on: Vec<ViewId> = drawing.views_on(&sheet).map(|v| v.id.clone()).collect();
        if on.is_empty() {
            self.drawing_command("sheet.delete", params);
            return;
        }
        let name = drawing.sheet(&sheet).map_or("", |s| s.name.as_str());
        let mut words = format!("Delete {name} and the {} view(s) on it?", on.len());
        let others = derived(&drawing, &on);
        let elsewhere: Vec<&str> = drawing
            .views
            .iter()
            .filter(|v| v.sheet != sheet && others.contains(&v.name))
            .map(|v| v.name.as_str())
            .collect();
        if !elsewhere.is_empty() {
            words += &format!(
                " Views on other sheets made from them go too: {}.",
                elsewhere.join(", ")
            );
        }
        if let Some(state) = &mut self.drawing {
            state.confirm = Some(Confirm {
                words,
                command: "sheet.delete",
                params,
            });
        }
    }

    /// True while a delete waits for an answer.
    pub(crate) fn drawing_confirming(&self) -> bool {
        self.drawing
            .as_ref()
            .is_some_and(|s| s.confirm.is_some() || s.depth.is_some())
    }
}

/// Shows the question, if there is one.
pub(crate) fn show(ctx: &egui::Context, model: &mut Model) {
    let Some(confirm) = model.drawing.as_ref().and_then(|s| s.confirm.as_ref()) else {
        return;
    };
    let words = confirm.words.clone();
    let mut yes = false;
    let shown = egui::Modal::new(egui::Id::unique("collet drawing delete")).show(ctx, |ui| {
        crate::property::theme::colors(ui.visuals_mut());
        ui.set_max_width(360.0);
        ui.label(words);
        ui.horizontal(|ui| {
            yes = ui.button("Delete").clicked();
            if ui.button("Cancel").clicked() {
                ui.close();
            }
        });
    });
    let enter = ctx.input(|i| i.key_pressed(egui::Key::Enter));
    if yes || enter || shown.should_close() {
        let Some(confirm) = model.drawing.as_mut().and_then(|s| s.confirm.take()) else {
            return;
        };
        if yes || enter {
            model.drawing_command(confirm.command, confirm.params);
        }
    }
}
