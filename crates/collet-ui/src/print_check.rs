//! Tools > Evaluate > Check for 3D Printing (15-4a): overhangs, wall thickness and bed fit
//! (`print.check`), and print time and filament from OrcaSlicer (`print.slice_estimate`),
//! which runs on another thread so that the window stays usable.

use collet_core::shown::Shown;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use collet_app_core::Actor;
use collet_app_core::printcheck::{self, EstimateResult, SliceJob};
use eframe::egui;
use serde_json::{Value, json};

use crate::Model;
use crate::names::Names;

/// The key of the settings file that holds the printer and the slicer settings files.
const KEY: &str = "print_check";
/// The `up` values of the commands, with their names.
pub(crate) const UP: [(&str, &str); 6] = [
    ("z", "+Z (as modelled)"),
    ("-z", "-Z (upside down)"),
    ("x", "+X"),
    ("-x", "-X"),
    ("y", "+Y"),
    ("-y", "-Y"),
];

/// The Check for 3D Printing panel.
#[derive(Debug)]
pub struct PrintCheckTool {
    /// True while the panel is open.
    pub open: bool,
    /// Where the printer is remembered; `None` in tests.
    file: Option<PathBuf>,
    up: usize,
    angle: String,
    wall: String,
    bed: [String; 3],
    machine: String,
    process: String,
    filament: String,
    /// The last check, what it looked at, and its result.
    checked: Option<(Subject, Result<Value, String>)>,
    /// What the last estimate sliced.
    sliced: Option<Value>,
    estimate: Option<Result<Value, String>>,
    running: Option<(SliceJob, Receiver<Result<EstimateResult, String>>)>,
}

impl PrintCheckTool {
    /// The panel, with the printer the settings file `file` remembers.
    pub fn new(file: Option<&Path>) -> PrintCheckTool {
        let saved = file.map_or(Value::Null, |f| crate::settings::read_key(f, KEY));
        let text = |v: &Value, default: &str| v.as_str().unwrap_or(default).to_owned();
        PrintCheckTool {
            open: false,
            file: file.map(Path::to_owned),
            up: 0,
            angle: text(&saved["angle"], "45"),
            wall: text(&saved["wall"], "0.8"),
            bed: [
                text(&saved["bed"][0], "220"),
                text(&saved["bed"][1], "220"),
                text(&saved["bed"][2], "250"),
            ],
            machine: text(&saved["machine"], ""),
            process: text(&saved["process"], ""),
            filament: text(&saved["filament"], ""),
            checked: None,
            sliced: None,
            estimate: None,
            running: None,
        }
    }

    /// Opens the panel.
    pub fn open(&mut self) {
        self.open = true;
    }

    /// Sets the thinnest wall the next check accepts, as typed in its field.
    pub fn set_min_wall(&mut self, text: &str) {
        text.clone_into(&mut self.wall);
    }

    /// The last check's result, if it worked.
    pub fn result(&self) -> Option<&Value> {
        self.checked.as_ref()?.1.as_ref().ok()
    }

    fn remember(&self) {
        let Some(file) = &self.file else {
            return;
        };
        let value = json!({KEY: {
            "angle": self.angle, "wall": self.wall, "bed": self.bed,
            "machine": self.machine, "process": self.process, "filament": self.filament,
        }});
        // A settings file that cannot be written only means the printer is asked again.
        let _ = crate::settings::write_keys(file, &value);
    }

    fn part(model: &Model) -> Option<Value> {
        let report = &model.display.as_ref()?.report;
        let selected = model.selected_row().map(|row| row.part);
        match selected {
            Some(part) => Some(json!(part)),
            None => Some(report["parts"][0]["id"].clone()).filter(|id| id.is_string()),
        }
    }

    /// The name of part `id`, and whether the project has several.
    fn part_name(model: &Model, id: &Value) -> Option<(String, bool)> {
        let parts = model.display.as_ref()?.report["parts"].as_array()?;
        let part = parts.iter().find(|p| p["id"] == *id)?;
        Some((part["name"].as_str()?.to_owned(), parts.len() > 1))
    }

    fn check(&mut self, model: &mut Model) {
        let number = |text: &str, name: &str| {
            text.trim()
                .replace(',', ".")
                .parse::<f64>()
                .map_err(|_| format!("{name} is not a number."))
        };
        let params = || -> Result<Value, String> {
            Ok(json!({
                "part": Self::part(model).ok_or("Open a part to check it.")?,
                "up": UP[self.up].0,
                "overhang_angle": number(&self.angle, "The overhang angle")?,
                "min_wall": number(&self.wall, "The thinnest wall")?,
                "bed": [
                    number(&self.bed[0], "Bed X")?,
                    number(&self.bed[1], "Bed Y")?,
                    number(&self.bed[2], "Bed height")?,
                ],
            }))
        };
        let result = params().and_then(|params| {
            let session = model.session.as_mut().ok_or("No project is open.")?;
            session
                .run(Actor::User, printcheck::CHECK, params)
                .map_err(|e| e.to_string())
        });
        let subject = Subject {
            revision: model.revision,
            part: Self::part(model).unwrap_or_default(),
        };
        self.checked = Some((subject, result));
        self.remember();
    }

    fn start_estimate(&mut self, model: &mut Model, ctx: &egui::Context) {
        self.remember();
        let mut params = json!({"up": UP[self.up].0});
        for (key, path) in [
            ("machine", &self.machine),
            ("process", &self.process),
            ("filament", &self.filament),
        ] {
            if !path.trim().is_empty() {
                params[key] = json!(path.trim());
            }
        }
        self.sliced = Self::part(model);
        if let Some(part) = &self.sliced {
            params["part"] = part.clone();
        }
        let Some(session) = model.session.as_mut() else {
            return;
        };
        match printcheck::prepare(session, params, &printcheck::installed()) {
            Ok(job) => {
                let (send, receive) = channel();
                let ctx = ctx.clone();
                let running = job.clone();
                std::thread::spawn(move || {
                    let result = running.run();
                    // The panel may be gone by now.
                    let _ = send.send(result);
                    ctx.request_repaint();
                });
                self.estimate = None;
                self.running = Some((job, receive));
            }
            Err(e) => self.estimate = Some(Err(e.to_string())),
        }
    }

    fn poll(&mut self, ctx: &egui::Context, model: &mut Model) {
        let Some((job, receive)) = &self.running else {
            return;
        };
        match receive.try_recv() {
            Ok(result) => {
                if let (Ok(result), Some(session)) = (&result, model.session.as_mut()) {
                    // So that the print-time and filament requirements show the numbers.
                    job.record(session, result);
                    if model.editing.is_none() {
                        model.show_document();
                    }
                }
                self.estimate =
                    Some(result.and_then(|r| serde_json::to_value(r).map_err(|e| e.to_string())));
                self.running = None;
            }
            Err(TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(500)),
            Err(TryRecvError::Disconnected) => {
                self.estimate = Some(Err("The slicing run stopped unexpectedly.".to_owned()));
                self.running = None;
            }
        }
    }

    /// Draws the panel when it is open.
    pub fn show(&mut self, ctx: &egui::Context, model: &mut Model) {
        self.poll(ctx, model);
        if !self.open {
            return;
        }
        let mut open = self.open;
        // With several parts, the title says which one Check looks at, as Mass Properties.
        let title = match Self::part(model).and_then(|id| Self::part_name(model, &id)) {
            Some((name, true)) => format!("Check for 3D Printing - {name}"),
            _ => "Check for 3D Printing".to_owned(),
        };
        egui::Window::new(title)
            .id(egui::Id::unique("print-check"))
            .open(&mut open)
            .resizable(true)
            .default_width(340.0)
            .vscroll(true)
            .show(ctx, |ui| {
                crate::property::theme::colors(ui.visuals_mut());
                self.contents(ui, model)
            });
        self.open = open;
    }

    fn contents(&mut self, ui: &mut egui::Ui, model: &mut Model) {
        let field = |ui: &mut egui::Ui, label: &str, text: &mut String, width: f32| {
            let label = ui.label(label);
            ui.add(egui::TextEdit::singleline(text).desired_width(width))
                .labelled_by(label.id);
        };
        ui.horizontal(|ui| {
            let label = ui.label("Up from the bed");
            egui::ComboBox::from_id_salt("print-up")
                .selected_text(UP[self.up].1)
                .show_ui(ui, |ui| {
                    for (i, up) in UP.iter().enumerate() {
                        ui.selectable_value(&mut self.up, i, up.1);
                    }
                })
                .response
                .labelled_by(label.id);
        });
        ui.horizontal(|ui| {
            field(ui, "Overhang limit °", &mut self.angle, 40.0);
            field(ui, "Thinnest wall mm", &mut self.wall, 40.0);
        });
        ui.horizontal(|ui| {
            field(ui, "Bed mm: X", &mut self.bed[0], 45.0);
            field(ui, "Y", &mut self.bed[1], 45.0);
            field(ui, "Height", &mut self.bed[2], 45.0);
        });
        if ui.button("Check").clicked() {
            self.check(model);
        }
        if let Some((subject, result)) = &self.checked {
            ui.separator();
            if let Some((name, _)) = Self::part_name(model, &subject.part) {
                ui.label(format!("Checked: {name}"));
            }
            if subject.revision != model.revision {
                ui.weak("The model has changed since this check.");
            }
            if Self::part(model).is_some_and(|part| part != subject.part) {
                ui.weak("Another part is selected now; press Check to look at it.");
            }
            match result {
                Ok(result) => show_check(ui, result, &Names::of(model), Shown(model.length_unit())),
                Err(e) => {
                    ui.colored_label(ui.visuals().error_fg_color, e);
                }
            }
        }
        ui.separator();
        ui.label("OrcaSlicer presets (leave empty for a generic printer and PLA)");
        egui::Grid::new("print-profiles").show(ui, |ui| {
            field(ui, "Printer", &mut self.machine, 220.0);
            ui.end_row();
            field(ui, "Process", &mut self.process, 220.0);
            ui.end_row();
            field(ui, "Filament", &mut self.filament, 220.0);
            ui.end_row();
        });
        let idle = self.running.is_none();
        if ui
            .add_enabled(idle, egui::Button::new("Estimate print time"))
            .clicked()
        {
            self.start_estimate(model, ui.ctx());
        }
        if !idle {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Slicing (stopped after 5 minutes)…");
            });
        }
        match &self.estimate {
            Some(Ok(r)) => {
                let sliced = self.sliced.as_ref();
                if let Some((name, _)) = sliced.and_then(|id| Self::part_name(model, id)) {
                    ui.label(format!("Sliced: {name}"));
                }
                if let Some(seconds) = r["time_s"].as_f64() {
                    ui.strong(format!("Print time: {}", duration(seconds)));
                }
                if let Some(grams) = r["filament_g"].as_f64() {
                    let shown = Shown(model.length_unit());
                    ui.strong(format!("Filament: {}", shown.mass(grams, 1)));
                }
                if let Some(metres) = r["filament_m"].as_f64() {
                    ui.label(format!("Filament length: {metres:.2} m"));
                }
            }
            Some(Err(e)) => {
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
            None => {}
        }
    }
}

/// `1 h 05 min`, or `5 min`.
fn duration(seconds: f64) -> String {
    let minutes = (seconds / 60.0).round() as u64;
    match (minutes / 60, minutes % 60) {
        (0, m) => format!("{m} min"),
        (h, m) => format!("{h} h {m:02} min"),
    }
}

/// What a check looked at.
#[derive(Debug)]
struct Subject {
    /// The build of the model.
    revision: u64,
    /// The part's id.
    part: Value,
}

fn show_check(ui: &mut egui::Ui, result: &Value, names: &Names, shown: Shown) {
    let n = |v: &Value| v.as_f64().unwrap_or(f64::NAN);
    let good = egui::Color32::from_rgb(40, 150, 70);
    let bad = egui::Color32::from_rgb(210, 60, 50);
    let line = |ui: &mut egui::Ui, ok: bool, text: String| {
        ui.colored_label(if ok { good } else { bad }, text);
    };

    let bed = &result["bed"];
    let size = &bed["size"];
    let size = format!(
        "{} x {} x {}",
        shown.length_number(n(&size[0]), 1),
        shown.length_number(n(&size[1]), 1),
        shown.length(n(&size[2]), 1)
    );
    let (fits, turned) = (bed["fits"] == true, bed["fits_turned"] == true);
    let verdict = match (fits, turned) {
        (true, _) => "Fits the bed",
        (false, true) => "Fits the bed after a quarter turn",
        (false, false) => "Does not fit the bed",
    };
    line(ui, fits || turned, format!("{verdict}: {size}"));

    let over = &result["overhang"];
    let area = n(&over["area"]);
    if area > 0.0 {
        line(
            ui,
            false,
            format!(
                "Overhangs over {}°: {} need support",
                n(&over["limit"]),
                shown.area(area, 0)
            ),
        );
        for face in over["faces"].as_array().into_iter().flatten().take(5) {
            ui.label(format!(
                "  {}: {} at {:.0}°",
                face["face"]
                    .as_str()
                    .filter(|f| !f.is_empty())
                    .map_or_else(|| "a face".to_owned(), |f| names.readable(f)),
                shown.area(n(&face["area"]), 0),
                n(&face["angle"])
            ));
        }
    } else {
        line(ui, true, "No overhang needs support".to_owned());
    }

    let walls = &result["walls"];
    let limit = n(&walls["limit"]);
    match walls["thinnest"].as_f64() {
        Some(thinnest) if thinnest < limit - 1e-6 => {
            line(
                ui,
                false,
                format!(
                    "Thinnest wall {}, under {} on {}",
                    shown.length(thinnest, 2),
                    shown.length(limit, 2),
                    shown.area(n(&walls["thin_area"]), 0)
                ),
            );
            if let Some(face) = walls["face"].as_str().filter(|f| !f.is_empty()) {
                ui.label(format!("  from {}", names.readable(face)));
            }
        }
        Some(thinnest) => line(
            ui,
            true,
            format!("Thinnest wall {}", shown.length(thinnest, 2)),
        ),
        None => line(ui, true, "No opposing walls found".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_read_as_hours_and_minutes() {
        assert_eq!(duration(299.0), "5 min");
        assert_eq!(duration(3900.0), "1 h 05 min");
    }

    #[test]
    fn the_printer_is_remembered() {
        let file = std::env::temp_dir().join(format!("collet-print-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let mut tool = PrintCheckTool::new(Some(&file));
        assert_eq!(tool.bed[2], "250");
        tool.bed[2] = "180".to_owned();
        tool.machine = "m.json".to_owned();
        tool.remember();
        let again = PrintCheckTool::new(Some(&file));
        assert_eq!(again.bed[2], "180");
        assert_eq!(again.machine, "m.json");
    }
}
