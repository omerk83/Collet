//! The exploded view panel: steps that draw the selected component away along an axis. The
//! components do not move in the document.

use collet_core::shown::Shown;
use eframe::egui;
use serde_json::json;

use crate::Model;
use crate::property::widgets::group;

/// The panel as filled in.
#[derive(Debug, Clone)]
pub(crate) struct Panel {
    /// X, Y or Z.
    axis: usize,
    distance: f64,
}

pub(super) fn open(model: &mut Model) {
    if let Some(state) = &mut model.assembly {
        state.mate = None;
        state.pattern = None;
        state.explode = Some(Panel {
            axis: 2,
            distance: 50.0,
        });
        state.exploded = !state.offsets.is_empty();
    }
    model.recompose();
}

pub(super) fn show(ui: &mut egui::Ui, model: &mut Model) {
    let shown = Shown(model.length_unit());
    let Some(mut panel) = model.assembly.as_ref().and_then(|s| s.explode.clone()) else {
        return;
    };
    let Some(assembly) = model.assembly_document() else {
        return;
    };
    let Some(state) = &model.assembly else {
        return;
    };
    let selected = state
        .selected
        .as_ref()
        .and_then(|id| assembly.component(id))
        .map(|c| (c.id.clone(), c.name.clone()));
    let mut exploded = state.exploded;
    ui.add(egui::Label::new(
        egui::RichText::new("Exploded view").strong().size(15.0),
    ));
    let done = ui.button("Done").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape));
    ui.separator();
    let showing = ui
        .add_enabled_ui(!assembly.explode.is_empty(), |ui| {
            crate::property::widgets::check(ui, &mut exploded, "Show exploded").changed()
        })
        .inner;
    let mut add = false;
    group(ui, "Add a step", |ui| {
        ui.label("Component");
        // The other components are picked here, so that no second panel is needed.
        for component in &assembly.components {
            let on = selected.as_ref().is_some_and(|(id, _)| id == &component.id);
            if ui.selectable_label(on, &component.name).clicked()
                && let Some(state) = &mut model.assembly
            {
                state.selected = Some(component.id.clone());
            }
        }
        ui.label("Direction");
        ui.horizontal(|ui| {
            for (i, name) in ["X", "Y", "Z"].iter().enumerate() {
                ui.selectable_value(&mut panel.axis, i, *name);
            }
        });
        ui.horizontal(|ui| {
            let label = ui.label("Distance");
            ui.add(crate::lengths::drag(&mut panel.distance, shown))
                .labelled_by(label.id);
        });
        add = ui
            .add_enabled(selected.is_some(), egui::Button::new("Add step"))
            .clicked();
    });
    group(ui, "Steps", |ui| {
        let mut remove = None;
        for (i, step) in assembly.explode.iter().enumerate() {
            let names: Vec<&str> = step
                .components
                .iter()
                .filter_map(|id| Some(assembly.component(id)?.name.as_str()))
                .collect();
            ui.horizontal(|ui| {
                let [x, y, z] = step.offset.map(|v| shown.length_number(v, 4));
                ui.label(format!(
                    "{}: {} by ({x}, {y}, {z}) {}",
                    i + 1,
                    names.join(", "),
                    shown.symbol()
                ));
                if ui.small_button("×").on_hover_text("Remove").clicked() {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = remove {
            let mut steps = assembly.explode.clone();
            steps.remove(i);
            model.assembly_command("assembly.explode", json!({"steps": steps}));
        }
    });
    if add && let Some((id, _)) = &selected {
        let mut offset = [0.0; 3];
        offset[panel.axis] = panel.distance;
        let mut steps = assembly.explode.clone();
        steps.push(collet_app_core::ExplodeStep {
            components: vec![id.clone()],
            offset,
        });
        model.assembly_command("assembly.explode", json!({"steps": steps}));
        exploded = true;
    }
    if let Some(state) = &mut model.assembly {
        state.exploded = exploded;
        state.explode = (!done).then_some(panel);
        // The view closes exploded only while its panel is open.
        if done {
            state.exploded = false;
        }
    }
    if showing || done || add {
        model.recompose();
    }
}
