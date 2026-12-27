//! The panels for standard parts (SolidWorks' Toolbox) and Smart Fasteners (task 19-2).

use collet_app_core::library::{standard_part, standard_parts};
use eframe::egui;
use serde_json::{Value, json};

use super::{copy_path, extent};
use crate::Model;
use crate::property::widgets::{group, mark};
use crate::view3d::Named;

const SCREWS: [&str; 3] = ["iso4762", "iso4017", "iso10642"];

/// Which of the two panels, as filled in.
#[derive(Debug, Clone)]
pub(crate) enum Panel {
    Insert {
        part: &'static str,
        /// Empty for the part's usual size.
        size: String,
        length: f64,
    },
    Fasten {
        screw: &'static str,
        /// Empty to fit the hole.
        size: String,
        length: f64,
        washer: bool,
        nut: bool,
        all: bool,
        flip: bool,
    },
}

fn close_others(model: &mut Model) {
    if let Some(state) = &mut model.assembly {
        state.mate = None;
        state.pattern = None;
        state.explode = None;
    }
}

pub(super) fn open_insert(model: &mut Model) {
    close_others(model);
    if let Some(state) = &mut model.assembly {
        state.standard = Some(Panel::Insert {
            part: "iso4762",
            size: String::new(),
            length: 20.0,
        });
    }
}

/// Opens Smart Fasteners, on `hole` if the view's menu was opened on one.
pub(super) fn open_fasten(model: &mut Model, hole: Option<Named>) {
    close_others(model);
    if let Some(named) = hole {
        model.selection.items.clear();
        model.selection.items.push(named);
    }
    if let Some(state) = &mut model.assembly {
        state.standard = Some(Panel::Fasten {
            screw: "iso4762",
            size: String::new(),
            length: 20.0,
            washer: false,
            nut: false,
            all: true,
            flip: false,
        });
    }
}

fn part_name(id: &str) -> &'static str {
    standard_part(id).map_or("?", |p| p.name())
}

/// A choice of size; `usual` is what an empty one stands for.
fn size_box(ui: &mut egui::Ui, part: &str, size: &mut String, usual: &str) {
    let sizes = standard_part(part).map_or(&[][..], |p| p.sizes().0);
    if !size.is_empty() && !sizes.contains(size) {
        size.clear();
    }
    let shown = if size.is_empty() {
        usual.to_owned()
    } else {
        size.clone()
    };
    // The name comes first, as beside every other input.
    ui.horizontal(|ui| {
        let label = ui.label("Size");
        egui::ComboBox::from_id_salt("standard size")
            .selected_text(shown)
            .show_ui(ui, |ui| {
                if ui.selectable_label(size.is_empty(), usual).clicked() {
                    size.clear();
                }
                for each in sizes {
                    if ui.selectable_label(size == each, each).clicked() {
                        size.clone_from(each);
                    }
                }
            })
            .response
            .labelled_by(label.id);
    });
}

fn length_box(ui: &mut egui::Ui, length: &mut f64) {
    ui.horizontal(|ui| {
        ui.label("Length");
        ui.add(
            egui::DragValue::new(length)
                .range(2.0..=300.0)
                .speed(1.0)
                .suffix(" mm"),
        );
    });
}

/// The picked face or edge as a mate element, and the words for it.
fn picked(model: &Model) -> Option<(Value, String)> {
    let named = model.selection.items.last()?;
    let is_face = named.reference.get("face").is_some();
    if !is_face && named.reference.get("edge").is_none() {
        return None;
    }
    let path = copy_path(&named.part);
    let component = path
        .first()
        .and_then(|id| model.assembly_document()?.component(id).cloned())?;
    let what = if is_face { "Face" } else { "Edge" };
    let mut element = named.reference.clone();
    element["component"] = json!(path);
    Some((element, format!("{what} of {}", component.name)))
}

/// Where a new part goes so that it can be picked: past the right-hand end of the others.
fn beside(model: &Model) -> Option<Value> {
    let (low, high) = extent(&model.display.as_ref()?.bodies)?;
    let gap = 0.2 * (high[0] - low[0]).max(50.0);
    Some(json!({"position": [high[0] + gap, 0.0, 0.0], "rotation": [1.0, 0.0, 0.0, 0.0]}))
}

/// Draws the panel that is open.
pub(super) fn show(ui: &mut egui::Ui, model: &mut Model) {
    let Some(mut panel) = model.assembly.as_ref().and_then(|s| s.standard.clone()) else {
        return;
    };
    let hole = picked(model);
    let (title, ready) = match &panel {
        Panel::Insert { .. } => ("Standard Part", true),
        Panel::Fasten { .. } => ("Smart Fasteners", hole.is_some()),
    };
    let ready = ready && !model.kernel_busy();
    ui.add(egui::Label::new(
        egui::RichText::new(title).strong().size(15.0),
    ));
    let (mut accept, mut cancel) = (false, false);
    ui.horizontal(|ui| {
        accept = mark(ui, true, "OK", ready, 28.0);
        cancel = mark(ui, false, "Cancel", true, 28.0);
    });
    let typing = ui.ctx().egui_wants_keyboard_input();
    ui.input(|i| {
        accept |= ready && !typing && i.key_pressed(egui::Key::Enter);
        cancel |= !typing && i.key_pressed(egui::Key::Escape);
    });
    ui.separator();
    match &mut panel {
        Panel::Insert { part, size, length } => {
            group(ui, "Part", |ui| {
                for each in standard_parts() {
                    if ui.radio(*part == each.id, each.name()).clicked() {
                        *part = each.id;
                        size.clear();
                    }
                }
            });
            group(ui, "Size", |ui| {
                let found = standard_part(part);
                size_box(ui, part, size, found.map_or("", |p| p.sizes().1));
                if found.is_some_and(|p| p.default_length().is_some()) {
                    length_box(ui, length);
                }
            });
        }
        Panel::Fasten {
            screw,
            size,
            length,
            washer,
            nut,
            all,
            flip,
        } => {
            group(ui, "Hole", |ui| match &hole {
                Some((_, words)) => {
                    ui.label(words);
                }
                None => {
                    ui.weak("Click the wall or the rim of a hole.");
                }
            });
            group(ui, "Screw", |ui| {
                for id in SCREWS {
                    if ui.radio(*screw == id, part_name(id)).clicked() {
                        *screw = id;
                    }
                }
                size_box(ui, screw, size, "Fit the hole");
                length_box(ui, length);
            });
            group(ui, "Stack", |ui| {
                ui.add_enabled(*screw != "iso10642", egui::Checkbox::new(washer, "Washers"));
                crate::property::widgets::check(ui, nut, "Nut at the far end");
                crate::property::widgets::check(ui, all, "All like holes on this face");
                crate::property::widgets::check(ui, flip, "Flip side");
            });
        }
    }
    if accept {
        match &panel {
            Panel::Insert { part, size, length } => {
                let mut params = json!({"part": part});
                if !size.is_empty() {
                    params["size"] = json!(size);
                }
                if standard_part(part).is_some_and(|p| p.default_length().is_some()) {
                    params["length"] = json!(format!("{length} mm"));
                }
                if let Some(pose) = beside(model) {
                    params["pose"] = pose;
                }
                model.assembly_command("component.insert_standard", params);
            }
            Panel::Fasten {
                screw,
                size,
                length,
                washer,
                nut,
                all,
                flip,
            } => {
                let Some((element, _)) = hole else {
                    return;
                };
                let mut params = json!({
                    "hole": element,
                    "screw": screw,
                    "length": format!("{length} mm"),
                    "washer": *washer && *screw != "iso10642",
                    "nut": nut,
                    "all": all,
                    "flip": flip,
                });
                if !size.is_empty() {
                    params["size"] = json!(size);
                }
                model.assembly_command("component.fasten", params);
                model.selection.items.clear();
            }
        }
    }
    if let Some(state) = &mut model.assembly {
        state.standard = (!accept && !cancel).then_some(panel);
    }
}
