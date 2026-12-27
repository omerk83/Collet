//! The Drawings page of the Options window: what new drawings start from
//! ([`collet_app_core::presets`]).

use std::collections::BTreeMap;
use std::path::Path;

use collet_app_core::presets::{self, DrawingPresets};
use collet_app_core::{PROJECTIONS, formats};
use eframe::egui;

/// What the page holds between frames: the numbers being typed.
#[derive(Debug, Default)]
pub(super) struct Drawings {
    typing: BTreeMap<&'static str, String>,
    problem: Option<String>,
}

impl Drawings {
    pub(super) fn contents(&mut self, ui: &mut egui::Ui, folder: Option<&Path>) {
        let Some(folder) = folder else {
            ui.label("This window keeps no settings.");
            return;
        };
        // Read each frame: the sheet format editor writes it too.
        let before = DrawingPresets::load(folder);
        let mut next = before.clone();
        ui.label("New drawings start with these. Drawings already made keep their own.");
        ui.add_space(6.0);
        ui.strong("General tolerances");
        let t = &mut next.tolerances;
        let [a, b, c] = &mut t.mm;
        let [d, e, f] = &mut t.inch;
        egui::Grid::new("tolerance presets")
            .num_columns(2)
            .show(ui, |ui| {
                for (name, value) in [
                    ("X (mm)", a),
                    ("X.X (mm)", b),
                    ("X.XX (mm)", c),
                    (".X (in)", d),
                    (".XX (in)", e),
                    (".XXX (in)", f),
                    ("Angles (degrees)", &mut t.angle),
                ] {
                    self.number(ui, name, value);
                    ui.end_row();
                }
            });
        if let Some(problem) = &self.problem {
            ui.colored_label(ui.visuals().error_fg_color, problem);
        }
        ui.add_space(6.0);
        ui.strong("Sheet format");
        let saved = presets::saved_formats(folder);
        let standard = "Standard";
        let shown = if saved.contains(&next.sheet_format) {
            next.sheet_format.clone()
        } else {
            standard.to_owned()
        };
        egui::ComboBox::from_label("Format")
            .selected_text(shown)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut next.sheet_format, String::new(), standard);
                for name in &saved {
                    ui.selectable_value(&mut next.sheet_format, name.clone(), name);
                }
            });
        // A saved format brings its paper.
        ui.add_enabled_ui(!saved.contains(&next.sheet_format), |ui| {
            egui::ComboBox::from_label("Paper")
                .selected_text(&next.paper)
                .show_ui(ui, |ui| {
                    for p in formats::PAPERS {
                        ui.selectable_value(&mut next.paper, p.name.to_owned(), p.name);
                    }
                });
            ui.checkbox(&mut next.portrait, "Portrait");
        });
        let angle = |a: &str| {
            if a == PROJECTIONS[0] {
                "Third angle"
            } else {
                "First angle"
            }
        };
        egui::ComboBox::from_label("Projection")
            .selected_text(angle(&next.projection))
            .show_ui(ui, |ui| {
                for a in PROJECTIONS {
                    ui.selectable_value(&mut next.projection, a.to_owned(), angle(a));
                }
            });
        ui.add_space(6.0);
        ui.weak(format!(
            "To make a sheet format, open a drawing and choose Edit sheet format. Saved \
             formats are kept in {}",
            presets::format_folder(folder).display()
        ));
        if next != before
            && let Err(e) = next.save(folder)
        {
            self.problem = Some(format!("These could not be saved: {e}"));
        }
    }

    /// A box holding `value`, taken when it is left.
    fn number(&mut self, ui: &mut egui::Ui, name: &'static str, value: &mut f64) {
        let label = ui.label(name);
        let mut text = self
            .typing
            .get(name)
            .cloned()
            .unwrap_or_else(|| value.to_string());
        let edit = ui
            .add(egui::TextEdit::singleline(&mut text).desired_width(80.0))
            .labelled_by(label.id);
        if edit.changed() {
            self.typing.insert(name, text);
        }
        if !edit.lost_focus() {
            return;
        }
        let Some(typed) = self.typing.remove(name) else {
            return;
        };
        match typed.trim().parse::<f64>() {
            Ok(v) if v > 0.0 && v <= 1000.0 => {
                *value = v;
                self.problem = None;
            }
            _ => self.problem = Some(format!("`{typed}` is not a tolerance")),
        }
    }
}
