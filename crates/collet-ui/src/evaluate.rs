//! Evaluate tools: Measure (R10-3), as SolidWorks' Tools > Evaluate > Measure.
//!
//! A floating panel that shows what the selection measures, with a choice of distance mode
//! (normal, centre-to-centre, minimum). The status bar keeps its short reading (R8-10).

use collet_app_core::measure::{DistanceMode, Reading};
use collet_core::shown::Shown;
use eframe::egui;
use serde_json::json;

use crate::Model;
use crate::actions::Action;
use crate::view3d::View3d;
use collet_app_core::Picked;

/// The Measure tool's state.
#[derive(Debug, Clone, Default)]
pub struct MeasureTool {
    /// True while the panel is open.
    pub open: bool,
    /// How a distance between two picks is taken.
    pub mode: DistanceMode,
    /// What the kernel was last asked about, and its answer.
    asked: Option<(u64, Vec<Picked>)>,
    answer: Option<Reading>,
    /// The question still being worked on.
    waiting: Option<u64>,
}

impl MeasureTool {
    /// Opens the panel.
    pub fn open(&mut self) {
        self.open = true;
    }

    /// Draws the panel when it is open.
    pub fn show(&mut self, ctx: &egui::Context, model: &mut Model, view: &View3d) {
        if !self.open {
            return;
        }
        let reading = self.reading(model, view);
        let mut open = self.open;
        egui::Window::new("Measure")
            // Clear of the menu and ribbon.
            .default_pos(egui::pos2(300.0, 200.0))
            .open(&mut open)
            .resizable(true)
            .default_width(280.0)
            .show(ctx, |ui| {
                crate::property::theme::colors(ui.visuals_mut());
                ui.label("Select faces, edges or vertices in the view.");
                ui.add_space(4.0);
                ui.label("Distance:");
                ui.horizontal(|ui| {
                    for mode in DistanceMode::ALL {
                        ui.radio_value(&mut self.mode, mode, mode.label());
                    }
                });
                ui.separator();
                let items = &model.selection.items;
                if items.is_empty() {
                    ui.weak("Nothing selected.");
                    return;
                }
                for named in items {
                    ui.label(format!(
                        "{}: {}",
                        kind_word(named.kind),
                        crate::names::readable(model, &named.name)
                    ));
                }
                ui.separator();
                if self.waiting.is_some() {
                    ui.spinner();
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(50));
                }
                match reading {
                    Some(reading) => {
                        let unit = model.length_unit();
                        ui.strong(reading.text(unit));
                        if let Reading::Distance {
                            parts: Some([x, y, z]),
                            ..
                        } = reading
                        {
                            ui.label(format!("ΔX = {:.4} {}", x / unit.scale(), unit.symbol()));
                            ui.label(format!("ΔY = {:.4} {}", y / unit.scale(), unit.symbol()));
                            ui.label(format!("ΔZ = {:.4} {}", z / unit.scale(), unit.symbol()));
                        }
                    }
                    None => {
                        ui.weak("No measurement for this selection and mode.");
                    }
                }
            });
        self.open = open;
    }

    /// The reading for the selection. Two picks under Minimum, or with no reading from their
    /// geometry alone, are measured by the kernel, which knows where faces and edges end.
    fn reading(&mut self, model: &mut Model, view: &View3d) -> Option<Reading> {
        let plain = view.reading_with(&model.selection, self.mode);
        let two = model.selection.items.len() == 2;
        // While a panel is open the view may show a preview, and the kernel may be busy.
        if !two || model.editing.is_some() || (plain.is_some() && self.mode != DistanceMode::Min) {
            return plain;
        }
        let Some(picks) = view.picked(&model.selection) else {
            return plain;
        };
        let asked = (model.revision, picks);
        let limit = model.patience();
        let session = model.session.as_mut()?;
        // Asked once per selection, not once a frame; the answer may take a few frames.
        if self.asked.as_ref() != Some(&asked) {
            let two = (asked.1[0].clone(), asked.1[1].clone());
            self.answer = None;
            self.waiting = session.submit_question(None, Some(two));
            if let Some(job) = self.waiting
                && let Some(built) = session.wait_answer(job, limit)
            {
                (self.answer, self.waiting) = (built.distance, None);
            }
            self.asked = Some(asked);
        } else if let Some(job) = self.waiting
            && let Some(built) = session.poll_answer()
            && built.job == job
        {
            (self.answer, self.waiting) = (built.distance, None);
        }
        self.answer.or(plain)
    }
}

fn kind_word(kind: collet_viewport::Kind) -> &'static str {
    match kind {
        collet_viewport::Kind::Face => "Face",
        collet_viewport::Kind::Edge => "Edge",
        collet_viewport::Kind::Vertex => "Vertex",
    }
}

/// Tools > Evaluate > Mass Properties (R10-4): what the rebuilt part weighs, from the report.
#[derive(Debug, Clone, Default)]
pub struct MassTool {
    /// True while the panel is open.
    pub open: bool,
    name: String,
    density: String,
    print: crate::print_mass::PrintMass,
}

impl MassTool {
    /// Opens the panel.
    pub fn open(&mut self) {
        self.open = true;
    }

    /// Draws the panel when it is open: the numbers of the selection's part from the last
    /// rebuild.
    pub fn show(&mut self, ctx: &egui::Context, model: &mut Model) {
        if !self.open {
            return;
        }
        let mut open = self.open;
        let mut set = None;
        let current = model.current_part();
        let part = current.as_ref().map(|p| p["id"].clone());
        let mass = current
            .as_ref()
            .map(|p| p["mass_properties"].clone())
            .filter(|m| m.is_object());
        let several = model
            .display
            .as_ref()
            .and_then(|d| d.report["parts"].as_array())
            .is_some_and(|parts| parts.len() > 1);
        let title = match current.as_ref().and_then(|p| p["name"].as_str()) {
            Some(name) if several => format!("Mass Properties - {name}"),
            _ => "Mass Properties".to_owned(),
        };
        egui::Window::new(title)
            .id(egui::Id::unique("collet mass properties"))
            .open(&mut open)
            .resizable(true)
            .default_width(320.0)
            // Clear of the menu and ribbon; the list is longer than a small screen.
            .default_pos(egui::pos2(300.0, 200.0))
            .default_height(420.0)
            .vscroll(true)
            .show(ctx, |ui| {
                crate::property::theme::colors(ui.visuals_mut());
                let Some(m) = mass else {
                    ui.weak("The part has no solid body, or the kernel cannot measure it.");
                    return;
                };
                let n = |v: &serde_json::Value| v.as_f64().unwrap_or(f64::NAN);
                let materials: Vec<&str> = m["materials"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(serde_json::Value::as_str)
                    .collect();
                if materials.is_empty() {
                    ui.label("No material: PLA assumed.");
                } else {
                    ui.label(format!("Material: {}", materials.join(", ")));
                }
                let shown = Shown(model.length_unit());
                ui.label(format!("Density: {}", shown.density(n(&m["density"]), 3)));
                ui.strong(format!("Mass: {}", shown.mass(n(&m["mass"]), 4)));
                ui.label(format!("Volume: {}", shown.volume(n(&m["volume"]), 4)));
                ui.label(format!("Surface area: {}", shown.area(n(&m["area"]), 4)));
                let c = &m["centre_of_mass"];
                ui.label(format!(
                    "Centre of mass: X {}, Y {}, Z {} {}",
                    shown.length_number(n(&c[0]), 4),
                    shown.length_number(n(&c[1]), 4),
                    shown.length_number(n(&c[2]), 4),
                    shown.symbol()
                ));
                for (title, key) in [
                    (
                        "Moments of inertia at the centre of mass",
                        "inertia_at_centre",
                    ),
                    ("Moments of inertia at the origin", "inertia_at_origin"),
                ] {
                    ui.separator();
                    ui.label(format!("{title} ({})", shown.inertia_unit()));
                    let t = &m[key];
                    for (i, name) in ["Ixx", "Iyy", "Izz", "Ixy", "Ixz", "Iyz"]
                        .iter()
                        .enumerate()
                    {
                        ui.label(format!("{name} = {}", shown.inertia_number(n(&t[i]), 4)));
                    }
                }
                ui.separator();
                if let Some(id) = part.as_ref().and_then(serde_json::Value::as_str) {
                    self.print.show(ui, model, id);
                }
                ui.separator();
                ui.label("Custom material for the part");
                ui.horizontal(|ui| {
                    let label = ui.label("Name");
                    ui.add(egui::TextEdit::singleline(&mut self.name).desired_width(130.0))
                        .labelled_by(label.id);
                    let label = ui.label("g/cm³");
                    ui.add(egui::TextEdit::singleline(&mut self.density).desired_width(60.0))
                        .labelled_by(label.id);
                    let density = self.density.trim().parse::<f64>().ok();
                    let ready = !self.name.trim().is_empty() && density.is_some();
                    if ui.add_enabled(ready, egui::Button::new("Apply")).clicked() {
                        set = Some(json!({"part": part, "name": self.name.trim(),
                                          "density": density}));
                    }
                });
            });
        if let Some(params) = set {
            model.pending.push(Action::run("material.set", params));
        }
        self.open = open;
    }
}

/// Tools > Requirements (R10-9): the part's requirements, green when met and red when not,
/// with the measured number beside the limit (ADR-0031).
#[derive(Debug, Clone, Default)]
pub struct RequirementsPanel {
    /// True while the panel is open.
    pub open: bool,
    name: String,
    kind: usize,
    limit: String,
}

const KINDS: [(&str, &str, &str); 13] = [
    ("mass_below", "Mass at most", "g"),
    ("volume_below", "Volume at most", "mm³"),
    ("volume_above", "Volume at least", "mm³"),
    ("body_count", "Number of bodies", ""),
    ("overhang_below", "Overhang area at most", "mm²"),
    ("wall_above", "Thinnest wall at least", "mm"),
    ("footprint_below", "Width on the bed at most", "mm"),
    ("height_below", "Height at most", "mm"),
    ("print_time_below", "Print time at most", "min"),
    ("filament_below", "Filament at most", "g"),
    ("bend_radius_above", "Bend radius at least", "mm"),
    ("flange_above", "Flange length at least", "mm"),
    ("relief_above", "Bend relief at least", "mm"),
];

/// The unit a requirement kind is stored in.
fn unit(kind: &str) -> &'static str {
    KINDS.iter().find(|k| k.0 == kind).map_or("", |k| k.2)
}

/// A requirement's measured value and limit as the panels write them, and their unit: the
/// document's, converted from the millimetres and grams they are stored in.
pub(crate) fn amounts(
    kind: &str,
    measured: Option<f64>,
    limit: f64,
    shown: Shown,
) -> (Option<String>, String, String) {
    let (factor, symbol) = shown.factor(unit(kind));
    let measured = measured.map(|m| match factor == 1.0 {
        true => format!("{m:.3}"),
        false => shown.number(m / factor, 3),
    });
    let limit = (limit / factor * 1e9).round() / 1e9;
    (measured, limit.to_string(), symbol)
}

impl RequirementsPanel {
    /// Opens the panel.
    pub fn open(&mut self) {
        self.open = true;
    }

    /// Draws the panel when it is open; adding and deleting go through commands.
    pub fn show(&mut self, ctx: &egui::Context, model: &mut Model) {
        if !self.open {
            return;
        }
        let part = model
            .display
            .as_ref()
            .map(|d| d.report["parts"][0].clone())
            .filter(|p| p.is_object());
        let mut commands = Vec::new();
        let mut open = self.open;
        egui::Window::new("Requirements")
            .open(&mut open)
            .resizable(true)
            .default_width(380.0)
            .show(ctx, |ui| {
                crate::property::theme::colors(ui.visuals_mut());
                let Some(part) = part else {
                    ui.weak("Open a part to give it requirements.");
                    return;
                };
                let id = part["id"].clone();
                let shown = Shown(model.length_unit());
                let rows = part["requirements"].as_array().cloned().unwrap_or_default();
                if rows.is_empty() {
                    ui.weak("No requirements yet.");
                }
                for row in &rows {
                    ui.horizontal(|ui| {
                        let met = row["passed"].as_bool().unwrap_or(false);
                        let colour = if met {
                            egui::Color32::from_rgb(40, 150, 70)
                        } else {
                            egui::Color32::from_rgb(210, 60, 50)
                        };
                        let kind = row["kind"].as_str().unwrap_or("");
                        let limit = row["limit"].as_f64().unwrap_or(f64::NAN);
                        let (measured, limit, unit) =
                            amounts(kind, row["measured"].as_f64(), limit, shown);
                        let measured = measured.unwrap_or_else(|| match kind {
                            "print_time_below" | "filament_below" => {
                                "estimate the print first".to_owned()
                            }
                            "bend_radius_above" | "flange_above" | "relief_above" if met => {
                                "no place it applies".to_owned()
                            }
                            _ => "cannot be measured".to_owned(),
                        });
                        let text = format!(
                            "{} {} - {measured} against {limit} {unit}",
                            if met { "Met:" } else { "Not met:" },
                            row["name"].as_str().unwrap_or(""),
                        );
                        ui.colored_label(colour, text);
                        if ui.small_button("Delete").clicked() {
                            commands.push(json!({"part": id, "id": row["id"]}));
                        }
                    });
                }
                ui.separator();
                ui.label("New requirement");
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.name)
                            .hint_text("Name")
                            .desired_width(110.0),
                    );
                    let kind_label = ui.label("Kind");
                    egui::ComboBox::from_id_salt("requirement-kind")
                        .selected_text(KINDS[self.kind].1)
                        .show_ui(ui, |ui| {
                            for (i, kind) in KINDS.iter().enumerate() {
                                ui.selectable_value(&mut self.kind, i, kind.1);
                            }
                        })
                        .response
                        .labelled_by(kind_label.id);
                    ui.add(
                        egui::TextEdit::singleline(&mut self.limit)
                            .hint_text("Limit")
                            .desired_width(70.0),
                    );
                    let (factor, symbol) = shown.factor(unit(KINDS[self.kind].0));
                    ui.label(symbol);
                    let limit = self.limit.trim().parse::<f64>().ok();
                    let limit = limit.map(|l| l * factor);
                    let ready = !self.name.trim().is_empty() && limit.is_some();
                    if ui.add_enabled(ready, egui::Button::new("Add")).clicked() {
                        model.pending.push(Action::run(
                            "requirement.add",
                            json!({"part": id, "name": self.name.trim(),
                                   "kind": KINDS[self.kind].0, "limit": limit}),
                        ));
                        self.name.clear();
                        self.limit.clear();
                    }
                });
            });
        for params in commands {
            model
                .pending
                .push(Action::run("requirement.delete", params));
        }
        self.open = open;
    }
}
