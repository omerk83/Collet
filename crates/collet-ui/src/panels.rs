//! The panels around the 3D view.
//!
//! They show the rebuild report of the session (its JSON, the same that `collet-cli rebuild`
//! prints), so they cannot disagree with it.

use collet_core::shown::Shown;
use collet_viewport::{Kind, Preset};
use eframe::egui;
use serde_json::Value;

use crate::Model;
use crate::tree::badge;

pub(crate) fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

pub(crate) fn list(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

/// The parts of the last build.
pub(crate) fn parts(model: &Model) -> &[Value] {
    model
        .display
        .as_ref()
        .map_or(&[], |d| list(&d.report["parts"]))
}

/// What the gestures of `preset` are, in a sentence.
pub fn describe(preset: Preset) -> &'static str {
    match preset {
        Preset::SolidWorks => {
            "Middle button turns; with Ctrl it pans, with Shift it zooms, with Alt it rolls. \
             Wheel towards you magnifies."
        }
        Preset::Onshape => {
            "Right button turns; with Ctrl it pans. Middle button pans. Wheel away from you \
             magnifies."
        }
        Preset::Blender => {
            "Middle button turns; with Shift it pans, with Ctrl it zooms. Wheel away from you \
             magnifies."
        }
    }
}

fn row(ui: &mut egui::Ui, what: &str, value: impl Into<egui::WidgetText>) {
    ui.label(what);
    ui.label(value);
    ui.end_row();
}

/// The word for a kind of thing in a body.
fn kind(kind: Kind) -> &'static str {
    match kind {
        Kind::Face => "Face",
        Kind::Edge => "Edge",
        Kind::Vertex => "Vertex",
    }
}

/// Details: the selected feature, or the bodies if nothing is selected.
pub fn details(ui: &mut egui::Ui, model: &mut Model) {
    egui::Frame::NONE.inner_margin(6.0).show(ui, |ui| {
        let names = crate::names::Names::of(model);
        let kinds = model.session.as_ref().map_or_else(Vec::new, |s| s.kinds());
        let selected = model.selected.as_deref().and_then(|id| {
            parts(model)
                .iter()
                .flat_map(|part| list(&part["features"]))
                .find(|feature| text(&feature["id"]) == id)
        });
        if let Some(feature) = selected {
            ui.strong(text(&feature["name"]));
            egui::Grid::new("feature details")
                .num_columns(2)
                .show(ui, |ui| {
                    let kind = text(&feature["type"]);
                    let label = kinds.iter().find(|k| k.type_name == kind);
                    row(ui, "Type", label.map_or(kind, |k| k.label.as_str()));
                    row(
                        ui,
                        "State",
                        badge(text(&feature["status"])).unwrap_or("built"),
                    );
                });
            if let Some(message) = feature["message"].as_str() {
                crate::copy::error_wrapped(ui, &names.readable(message));
            }
            for warning in list(&feature["warnings"]) {
                ui.colored_label(ui.visuals().warn_fg_color, names.readable(text(warning)));
            }
            let references = list(&feature["references"]);
            if !references.is_empty() {
                ui.add_space(6.0);
                ui.label("References");
                for reference in references {
                    let outcome = text(&reference["outcome"]);
                    let name = names.readable(text(&reference["name"]));
                    let line = format!("{name}: {outcome}");
                    if outcome == "exact" {
                        ui.weak(line);
                    } else {
                        ui.colored_label(ui.visuals().warn_fg_color, line);
                    }
                }
            }
            return;
        }
        if !model.selection.items.is_empty() {
            ui.strong(match model.selection.items.len() {
                1 => "1 selected".to_owned(),
                n => format!("{n} selected"),
            });
            for named in &model.selection.items {
                ui.label(format!(
                    "{}: {}",
                    kind(named.kind),
                    names.readable(&named.name)
                ));
            }
            ui.add_space(6.0);
        }
        let mut any = false;
        for part in parts(model) {
            for (index, body) in list(&part["bodies"]).iter().enumerate() {
                any = true;
                ui.strong(format!("{}, body {}", text(&part["name"]), index + 1));
                egui::Grid::new(("body details", text(&part["id"]), index))
                    .num_columns(2)
                    .show(ui, |ui| {
                        if let Some(volume) = body["volume"].as_f64() {
                            row(ui, "Volume", Shown(model.length_unit()).volume(volume, 3));
                        }
                        if let Some(area) = body["area"].as_f64() {
                            row(ui, "Surface", Shown(model.length_unit()).area(area, 3));
                        }
                        row(ui, "Faces", body["faces"].to_string());
                        row(ui, "Edges", body["edges"].to_string());
                        let valid = match body["valid"].as_bool() {
                            Some(true) => "closed and valid",
                            Some(false) => "not valid",
                            None => "not checked",
                        };
                        row(ui, "Solid", valid);
                        let unverified = body["unverified_names"].as_u64().unwrap_or(0);
                        if unverified > 0 {
                            row(ui, "Unverified names", unverified.to_string());
                        }
                    });
                ui.add_space(6.0);
            }
        }
        if !any && model.session.is_some() {
            ui.weak("No body yet.");
        }
    });
}

/// The line at the bottom: the project, the kernel and whether the build is clean.
pub fn status(
    ui: &mut egui::Ui,
    model: &Model,
    reading: Option<collet_app_core::measure::Reading>,
) -> Option<&'static str> {
    let mut chosen = None;
    let unit = model.length_unit();
    ui.horizontal(|ui| {
        let Some(display) = &model.display else {
            ui.weak("No project");
            return;
        };
        // The units keep their corner: what is left of them is cut off before reaching it
        // (#420).
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            // The document's units, changed here as in SolidWorks' status bar.
            ui.menu_button(format!("Units: {}", unit.symbol()), |ui| {
                for (symbol, name) in collet_app_core::presets::UNIT_SYSTEMS {
                    if ui.radio(symbol == unit.symbol(), name).clicked() {
                        chosen = Some(symbol);
                        ui.close();
                    }
                }
            });
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.set_clip_rect(ui.clip_rect().intersect(ui.max_rect()));
                if let Some(folder) = &model.folder {
                    ui.label(folder.display().to_string());
                    ui.separator();
                }
                if model.rebuilding() {
                    ui.spinner();
                    ui.label("Rebuilding");
                    ui.separator();
                }
                let kernel = &display.report["kernel"];
                ui.label(format!(
                    "Kernel: {} {}",
                    text(&kernel["id"]),
                    text(&kernel["version"])
                ));
                ui.separator();
                let errors = parts(model)
                    .iter()
                    .flat_map(|part| list(&part["features"]))
                    .filter(|feature| text(&feature["status"]) == "error")
                    .count();
                match errors {
                    0 => ui.label("Built without errors"),
                    1 => ui.colored_label(ui.visuals().error_fg_color, "1 feature in error"),
                    n => ui.colored_label(
                        ui.visuals().error_fg_color,
                        format!("{n} features in error"),
                    ),
                };
                if model.is_drawing()
                    && let Some(words) = crate::drawing::status_words(model)
                {
                    ui.separator();
                    for word in words {
                        ui.label(word);
                    }
                }
                crate::sketch::status(ui, model);
                if let Some(named) = &model.selection.hover {
                    ui.separator();
                    let name = crate::names::readable(model, &named.name);
                    let line = format!("{}: {name}", kind(named.kind));
                    ui.add(egui::Label::new(&line).truncate())
                        .on_hover_text(&line);
                }
                // What is selected, measured, as SolidWorks shows it at the bottom.
                if let Some(reading) = reading {
                    ui.separator();
                    ui.label(reading.text(unit));
                }
                if let (Some(ms), Some(_)) = (model.preview_ms, &model.editing) {
                    ui.separator();
                    ui.label(format!("Preview built in {ms} ms"));
                }
                if let Some(notice) = &model.notice {
                    ui.separator();
                    let text = crate::names::readable(model, &notice.text);
                    if notice.error {
                        // The button comes first: a long message must not push it out of the bar.
                        if model.report_is_current() && ui.small_button("Show problem").clicked() {
                            // The status bar only reads the model; the application opens the dialog.
                            crate::problem::ask_for_details(ui.ctx());
                        }
                        crate::copy::error(ui, &text);
                    } else {
                        ui.add(egui::Label::new(&text).truncate())
                            .on_hover_text(&text);
                    }
                }
            });
        });
    });
    chosen
}
