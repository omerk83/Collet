//! The "3D print estimate" section of Mass Properties: what the part weighs printed with
//! walls, solid tops and bottoms, and sparse infill (`print.mass_estimate`), without a slicer.

use collet_app_core::printcheck::{self, MassResult};
use collet_core::shown::Shown;
use eframe::egui;
use serde_json::json;

use crate::Model;
use crate::print_check::UP;

/// The section's settings and its last answer.
#[derive(Debug, Clone)]
pub struct PrintMass {
    perimeters: String,
    line_width: String,
    solid_layers: String,
    layer_height: String,
    infill: String,
    up: usize,
    /// What the answer is for: the model's revision, its triangle count, and the settings.
    of: Option<(u64, usize, String)>,
    answer: Result<MassResult, String>,
}

impl Default for PrintMass {
    fn default() -> Self {
        PrintMass {
            perimeters: "2".to_owned(),
            line_width: "0.45".to_owned(),
            solid_layers: "4".to_owned(),
            layer_height: "0.2".to_owned(),
            infill: "15".to_owned(),
            up: 0,
            of: None,
            answer: Err(String::new()),
        }
    }
}

impl PrintMass {
    /// Draws the section for the part with id `part`.
    pub(crate) fn show(&mut self, ui: &mut egui::Ui, model: &Model, part: &str) {
        egui::CollapsingHeader::new("3D print estimate")
            .default_open(true)
            .show(ui, |ui| {
                egui::Grid::new("print-mass").show(ui, |ui| {
                    for (label, text) in [
                        ("Wall lines", &mut self.perimeters),
                        ("Line width (mm)", &mut self.line_width),
                        ("Top and bottom layers", &mut self.solid_layers),
                        ("Layer height (mm)", &mut self.layer_height),
                        ("Infill (%)", &mut self.infill),
                    ] {
                        let label = ui.label(label);
                        ui.add(egui::TextEdit::singleline(text).desired_width(60.0))
                            .labelled_by(label.id);
                        ui.end_row();
                    }
                    let label = ui.label("Up on the bed");
                    egui::ComboBox::from_id_salt("print-mass-up")
                        .selected_text(UP[self.up].1)
                        .show_ui(ui, |ui| {
                            for (i, (_, name)) in UP.iter().enumerate() {
                                ui.selectable_value(&mut self.up, i, *name);
                            }
                        })
                        .response
                        .labelled_by(label.id);
                    ui.end_row();
                });
                self.refresh(model, part);
                match &self.answer {
                    Ok(r) => {
                        let shown = Shown(model.length_unit());
                        let mass = shown.mass(r.mass_g, 1);
                        ui.strong(format!("Printed mass: about {mass}"));
                        ui.label(format!("Solid: {}", shown.mass(r.solid_mass_g, 1)));
                    }
                    Err(why) => {
                        ui.weak(why);
                    }
                }
                ui.weak("Without supports. The infill pattern hardly changes the mass.");
            });
    }

    fn refresh(&mut self, model: &Model, part: &str) {
        let Some(display) = &model.display else {
            return;
        };
        let triangles = display
            .bodies
            .iter()
            .filter(|b| b.part == part)
            .map(|b| b.mesh.triangles.len())
            .sum();
        let settings = format!(
            "{part} {} {} {} {} {} {}",
            self.perimeters,
            self.line_width,
            self.solid_layers,
            self.layer_height,
            self.infill,
            self.up
        );
        let of = Some((model.revision, triangles, settings));
        if self.of == of {
            return;
        }
        self.of = of;
        self.answer = self.estimate(model, part);
    }

    fn estimate(&self, model: &Model, part: &str) -> Result<MassResult, String> {
        let number = |name: &str, text: &str| {
            text.trim()
                .parse::<f64>()
                .map_err(|_| format!("{name} is not a number."))
        };
        let count = |name: &str, text: &str| {
            text.trim()
                .parse::<u32>()
                .map_err(|_| format!("{name} is not a whole number."))
        };
        let params = serde_json::from_value(json!({
            "perimeters": count("Wall lines", &self.perimeters)?,
            "line_width": number("Line width", &self.line_width)?,
            "solid_layers": count("Top and bottom layers", &self.solid_layers)?,
            "layer_height": number("Layer height", &self.layer_height)?,
            "infill": number("Infill", &self.infill)?,
            "up": UP[self.up].0,
        }))
        .map_err(|e| e.to_string())?;
        let (Some(session), Some(display)) = (&model.session, &model.display) else {
            return Err("Open a part first.".to_owned());
        };
        let project = session.bus().working().effective_project();
        let found = part
            .parse()
            .ok()
            .and_then(|id| project.part(&id))
            .ok_or_else(|| "The part is gone.".to_owned())?;
        printcheck::mass_of(
            found,
            display.bodies.iter().filter(|b| b.part == part),
            &params,
        )
        .map_err(|e| e.to_string())
    }
}
