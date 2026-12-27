//! The Flat pattern window (Tools > Flatten, as SolidWorks' Flatten): a sheet metal body laid
//! flat with its bend lines, the bend rule and its presets, and the export to DXF.

use std::path::{Path, PathBuf};

use collet_app_core::bend_presets::{BendPresets, PresetRule};
use collet_app_core::{Actor, BendTableRow, FlatCurve, FlatSheet, flat_bounds};
use collet_core::shown::Shown;
use collet_viewport::Kind;
use eframe::egui;
use serde_json::{Value, json};

use crate::Model;
use crate::actions::Notice;

/// Where the rule comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    Flange,
    KFactor,
    Allowance,
    Deduction,
    Table,
}

const SOURCES: [(Source, &str); 5] = [
    (Source::Flange, "From the base flange"),
    (Source::KFactor, "K-factor"),
    (Source::Allowance, "Bend allowance"),
    (Source::Deduction, "Bend deduction"),
    (Source::Table, "Bend table"),
];

/// What the shown pattern was made from.
type Asked = (u64, Option<String>, Option<Value>, Option<PresetRule>);

/// The Flat pattern window.
#[derive(Debug)]
pub struct FlattenTool {
    /// True while it is open.
    pub open: bool,
    folder: Option<PathBuf>,
    source: Source,
    k_factor: String,
    length: String,
    /// Thickness, radius, angle and allowance of each table line, as typed.
    table: Vec<[String; 4]>,
    preset: String,
    /// Millimetres per unit of the lengths typed above; `None` before the window is shown.
    typed_in: Option<f64>,
    asked: Option<Asked>,
    answer: Option<Result<FlatSheet, String>>,
    problem: Option<String>,
}

impl FlattenTool {
    /// The window, with the presets kept in `folder`.
    pub fn new(folder: Option<PathBuf>) -> Self {
        Self {
            open: false,
            folder,
            source: Source::Flange,
            k_factor: "0.44".to_owned(),
            length: String::new(),
            table: vec![Default::default()],
            preset: String::new(),
            typed_in: None,
            asked: None,
            answer: None,
            problem: None,
        }
    }

    /// Opens the window.
    pub fn open(&mut self) {
        self.open = true;
        self.asked = None;
    }

    /// The pattern on show, if the body could be laid flat.
    pub fn sheet(&self) -> Option<&FlatSheet> {
        self.answer.as_ref()?.as_ref().ok()
    }

    /// Rewrites the typed lengths in the unit now shown, so that they keep their size when
    /// the part's units change or a part in other units is opened.
    fn keep_sizes(&mut self, mm_per_unit: f64) {
        let Some(old) = self.typed_in.replace(mm_per_unit) else {
            return;
        };
        if old == mm_per_unit {
            return;
        }
        let convert = |text: &mut String| {
            if let Ok(x) = text.trim().replace(',', ".").parse::<f64>() {
                *text = round(x * old / mm_per_unit).to_string();
            }
        };
        convert(&mut self.length);
        for [thickness, radius, _angle, allowance] in &mut self.table {
            for cell in [thickness, radius, allowance] {
                convert(cell);
            }
        }
    }

    /// The rule typed; `None` for the base flange's. Lengths are typed in the part's unit.
    fn rule(&self, mm_per_unit: f64) -> Result<Option<PresetRule>, String> {
        let number = |text: &str, what: &str| {
            text.trim()
                .replace(',', ".")
                .parse::<f64>()
                .map_err(|_| format!("{what} is not a number."))
        };
        Ok(Some(match self.source {
            Source::Flange => return Ok(None),
            Source::KFactor => PresetRule::KFactor(number(&self.k_factor, "The K-factor")?),
            Source::Allowance => {
                PresetRule::Allowance(number(&self.length, "The allowance")? * mm_per_unit)
            }
            Source::Deduction => {
                PresetRule::Deduction(number(&self.length, "The deduction")? * mm_per_unit)
            }
            Source::Table => PresetRule::Table(
                self.table
                    .iter()
                    .filter(|row| row.iter().any(|cell| !cell.trim().is_empty()))
                    .map(|[t, r, a, b]| {
                        Ok(BendTableRow {
                            thickness: number(t, "A thickness")? * mm_per_unit,
                            radius: number(r, "A radius")? * mm_per_unit,
                            angle: number(a, "An angle")?,
                            allowance: number(b, "An allowance")? * mm_per_unit,
                        })
                    })
                    .collect::<Result<_, String>>()?,
            ),
        }))
    }

    /// Fills the fields from a preset.
    fn take(&mut self, name: &str, rule: &PresetRule, mm_per_unit: f64) {
        name.clone_into(&mut self.preset);
        let length = |mm: f64| format!("{}", round(mm / mm_per_unit));
        match rule {
            PresetRule::KFactor(k) => {
                self.source = Source::KFactor;
                self.k_factor = k.to_string();
            }
            PresetRule::Allowance(a) => {
                self.source = Source::Allowance;
                self.length = length(*a);
            }
            PresetRule::Deduction(d) => {
                self.source = Source::Deduction;
                self.length = length(*d);
            }
            PresetRule::Table(rows) => {
                self.source = Source::Table;
                self.table = rows
                    .iter()
                    .map(|r| {
                        [
                            length(r.thickness),
                            length(r.radius),
                            r.angle.to_string(),
                            length(r.allowance),
                        ]
                    })
                    .collect();
                self.table.push(Default::default());
            }
        }
    }

    /// The face the person picked in the view, with its part.
    fn picked(model: &Model) -> (Option<String>, Option<Value>) {
        let face = model
            .selection
            .items
            .iter()
            .find(|item| item.kind == Kind::Face);
        match face {
            Some(face) => (Some(face.part.clone()), Some(face.reference.clone())),
            None => (model.target_part().map(|p| p.to_string()), None),
        }
    }

    fn refresh(&mut self, model: &mut Model) {
        let mm = model.length_unit().scale();
        let rule = match self.rule(mm) {
            Ok(rule) => rule,
            Err(why) => {
                self.asked = None;
                self.answer = Some(Err(why));
                return;
            }
        };
        let (part, face) = Self::picked(model);
        let asked = (model.revision, part.clone(), face.clone(), rule.clone());
        if self.asked.as_ref() == Some(&asked) {
            return;
        }
        let Some(session) = model.session.as_mut() else {
            self.answer = Some(Err("No project is open.".to_owned()));
            return;
        };
        let part = part.and_then(|p| p.parse().ok());
        let rule = rule.map(|r| r.rule());
        self.asked = Some(asked);
        self.answer = Some(
            session
                .flat_pattern(part.as_ref(), face.as_ref(), rule.as_ref())
                .map_err(|e| e.to_string()),
        );
    }

    /// Draws the window when it is open. True if the person asked to export.
    pub(crate) fn show(&mut self, ctx: &egui::Context, model: &mut Model) -> bool {
        if !self.open {
            return false;
        }
        self.keep_sizes(model.length_unit().scale());
        self.refresh(model);
        let mut open = self.open;
        let mut export = false;
        egui::Window::new("Flat pattern")
            .default_pos(egui::pos2(300.0, 160.0))
            .open(&mut open)
            .default_width(520.0)
            .show(ctx, |ui| {
                crate::property::theme::colors(ui.visuals_mut());
                let unit = model.length_unit();
                self.rule_fields(ui, unit.scale(), unit.symbol());
                ui.separator();
                match &self.answer {
                    Some(Ok(sheet)) => {
                        summary(ui, sheet);
                        draw(ui, sheet);
                        export = ui.button("Export DXF…").clicked();
                    }
                    Some(Err(why)) => {
                        if self.source == Source::Flange && why.contains("no base flange") {
                            ui.label("The body has no base flange: choose a bend rule.");
                        } else {
                            ui.label(why);
                        }
                    }
                    None => {}
                }
                ui.weak("Pick a flat face in the view to choose the side shown.");
            });
        self.open = open;
        export
    }

    fn rule_fields(&mut self, ui: &mut egui::Ui, mm_per_unit: f64, unit: &str) {
        let mut presets = self
            .folder
            .as_deref()
            .map_or_else(BendPresets::default, BendPresets::load);
        egui::Grid::new("flat rule").num_columns(2).show(ui, |ui| {
            if self.folder.is_some() {
                let label = ui.label("Preset");
                let shown = presets.get(&self.preset).map_or("None", |_| &self.preset);
                let mut chosen = None;
                egui::ComboBox::from_id_salt("flat preset")
                    .selected_text(shown)
                    .show_ui(ui, |ui| {
                        for (name, rule) in &presets.presets {
                            if ui.selectable_label(*name == self.preset, name).clicked() {
                                chosen = Some((name.clone(), rule.clone()));
                            }
                        }
                    })
                    .response
                    .labelled_by(label.id);
                if let Some((name, rule)) = chosen {
                    self.take(&name, &rule, mm_per_unit);
                }
                ui.end_row();
            }
            let label = ui.label("Bend rule");
            let shown = SOURCES
                .iter()
                .find(|s| s.0 == self.source)
                .map_or("", |s| s.1);
            egui::ComboBox::from_id_salt("flat source")
                .selected_text(shown)
                .show_ui(ui, |ui| {
                    for (source, name) in SOURCES {
                        ui.selectable_value(&mut self.source, source, name);
                    }
                })
                .response
                .labelled_by(label.id);
            ui.end_row();
            match self.source {
                Source::KFactor => field(ui, "K-factor", &mut self.k_factor),
                Source::Allowance => {
                    field(ui, &format!("Allowance ({unit})"), &mut self.length);
                }
                Source::Deduction => {
                    field(ui, &format!("Deduction ({unit})"), &mut self.length);
                }
                Source::Flange | Source::Table => {}
            }
        });
        if self.source == Source::Table {
            self.table_fields(ui, unit);
        }
        let Some(folder) = self.folder.clone() else {
            return;
        };
        if self.source == Source::Flange {
            return;
        }
        ui.horizontal(|ui| {
            let label = ui.label("Preset name");
            ui.add(egui::TextEdit::singleline(&mut self.preset).desired_width(140.0))
                .labelled_by(label.id);
            let name = self.preset.trim().to_owned();
            let mut changed = false;
            if ui
                .add_enabled(!name.is_empty(), egui::Button::new("Save preset"))
                .clicked()
            {
                match self.rule(mm_per_unit) {
                    Ok(Some(rule)) => {
                        presets.set(&name, rule);
                        changed = true;
                    }
                    Ok(None) => {}
                    Err(why) => self.problem = Some(why),
                }
            }
            if ui
                .add_enabled(presets.get(&name).is_some(), egui::Button::new("Delete"))
                .clicked()
            {
                presets.remove(&name);
                changed = true;
            }
            if changed {
                self.problem = presets
                    .save(&folder)
                    .err()
                    .map(|e| format!("The presets could not be saved: {e}"));
            }
        });
        if let Some(problem) = &self.problem {
            ui.colored_label(ui.visuals().error_fg_color, problem);
        }
    }

    fn table_fields(&mut self, ui: &mut egui::Ui, unit: &str) {
        egui::Grid::new("flat table").num_columns(4).show(ui, |ui| {
            for head in [
                format!("Thickness ({unit})"),
                format!("Radius ({unit})"),
                "Angle (°)".to_owned(),
                format!("Allowance ({unit})"),
            ] {
                ui.label(head);
            }
            ui.end_row();
            for row in &mut self.table {
                for cell in row {
                    ui.add(egui::TextEdit::singleline(cell).desired_width(80.0));
                }
                ui.end_row();
            }
        });
        if ui.button("Add line").clicked() {
            self.table.push(Default::default());
        }
    }

    /// The parameters of `part.export_flat` for what the window shows, without the path.
    fn parameters(&self, model: &Model) -> Result<Value, String> {
        let (part, face) = Self::picked(model);
        let mut params = json!({});
        if let Some(part) = part {
            params["part"] = json!(part);
        }
        if let Some(face) = face {
            params["face"] = face;
        }
        if let Some(rule) = self.rule(model.length_unit().scale())? {
            let (key, value) = rule.parameter();
            params[key] = value;
        }
        Ok(params)
    }

    /// Writes the pattern shown to `file` with `part.export_flat`.
    pub(crate) fn export(&self, model: &mut Model, file: &Path) {
        let done = self.parameters(model).and_then(|mut params| {
            params["path"] = json!(file.display().to_string());
            let session = model.session.as_mut().ok_or("No project is open.")?;
            session
                .run(Actor::User, "part.export_flat", params)
                .map_err(|e| e.to_string())
        });
        model.notice = Some(match done {
            Ok(_) => Notice {
                text: format!("Flat pattern written to {}", file.display()),
                error: false,
            },
            Err(text) => Notice { text, error: true },
        });
    }
}

/// A number without the noise a unit conversion leaves. Nine places, so that a bend table
/// line still matches its bend after going to inches and back; a number that close to a
/// short one is that short one, so that 2 mm does not come back as 1.999999998.
fn round(x: f64) -> f64 {
    let short = (x * 1e6).round() / 1e6;
    if (x - short).abs() < 2e-8 {
        short
    } else {
        (x * 1e9).round() / 1e9
    }
}

fn field(ui: &mut egui::Ui, name: &str, text: &mut String) {
    let label = ui.label(name);
    ui.add(egui::TextEdit::singleline(text).desired_width(80.0))
        .labelled_by(label.id);
    ui.end_row();
}

/// Size, thickness and bends, in the part's unit.
fn summary(ui: &mut egui::Ui, sheet: &FlatSheet) {
    let shown = Shown(sheet.unit);
    if let Some((low, high)) = flat_bounds(&sheet.pattern) {
        ui.strong(format!(
            "Blank {} x {}, thickness {}",
            shown.length(high[0] - low[0], 3),
            shown.length(high[1] - low[1], 3),
            shown.length(sheet.pattern.thickness, 3),
        ));
    }
    // Sorted so that the list does not depend on the kernel's numbering.
    let mut bends: Vec<String> = sheet
        .pattern
        .bends
        .iter()
        .map(|b| {
            format!(
                "{} {:.1}°, radius {}, allowance {}",
                if b.angle >= 0.0 { "Up" } else { "Down" },
                b.angle.abs().to_degrees(),
                shown.length(b.radius, 3),
                shown.length(b.allowance, 3),
            )
        })
        .collect();
    bends.sort();
    for bend in bends {
        ui.label(bend);
    }
}

/// The blank fitted into a box, outline solid and bend lines dashed.
fn draw(ui: &mut egui::Ui, sheet: &FlatSheet) {
    let Some((low, high)) = flat_bounds(&sheet.pattern) else {
        return;
    };
    let size = egui::vec2(ui.available_width().max(200.0), 300.0);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let span = egui::vec2((high[0] - low[0]) as f32, (high[1] - low[1]) as f32);
    let scale =
        ((rect.width() - 20.0) / span.x.max(1e-3)).min((rect.height() - 20.0) / span.y.max(1e-3));
    let origin = rect.center() + egui::vec2(-span.x, span.y) * scale / 2.0;
    // The sheet's y runs up, the screen's down.
    let place =
        |p: [f64; 2]| origin + egui::vec2((p[0] - low[0]) as f32, -(p[1] - low[1]) as f32) * scale;
    let painter = ui.painter_at(rect);
    let outline = egui::Stroke::new(1.5, ui.visuals().text_color());
    for edge in &sheet.pattern.edges {
        let points: Vec<egui::Pos2> = match &edge.curve {
            FlatCurve::Line { from, to } => vec![place(*from), place(*to)],
            FlatCurve::Polyline(points) => points.iter().map(|p| place(*p)).collect(),
            FlatCurve::Arc {
                center,
                radius,
                start,
                sweep,
            } => (0..=64)
                .map(|i| {
                    let a = start + sweep * f64::from(i) / 64.0;
                    place([center[0] + radius * a.cos(), center[1] + radius * a.sin()])
                })
                .collect(),
        };
        painter.add(egui::Shape::line(points, outline));
    }
    let bend = egui::Stroke::new(1.0, ui.visuals().hyperlink_color);
    for b in &sheet.pattern.bends {
        let points = [place(b.line[0]), place(b.line[1])];
        painter.extend(egui::Shape::dashed_line(&points, bend, 8.0, 4.0));
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn near(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-7, "{a} != {b}");
    }

    #[test]
    fn typed_lengths_keep_their_size_when_the_unit_changes() {
        let mut tool = FlattenTool::new(None);
        tool.keep_sizes(1.0);
        tool.take("ded4", &PresetRule::Deduction(4.0), 1.0);
        tool.keep_sizes(25.4);
        assert_eq!(tool.length, "0.157480315");
        let Some(PresetRule::Deduction(d)) = tool.rule(25.4).unwrap() else {
            panic!("not a deduction");
        };
        near(d, 4.0);
        tool.keep_sizes(1.0);
        near(tool.length.parse().unwrap(), 4.0);

        let row = BendTableRow {
            thickness: 2.0,
            radius: 3.0,
            angle: 90.0,
            allowance: 6.0,
        };
        tool.take("press", &PresetRule::Table(vec![row]), 1.0);
        tool.keep_sizes(25.4);
        let Some(PresetRule::Table(rows)) = tool.rule(25.4).unwrap() else {
            panic!("not a table");
        };
        near(rows[0].thickness, 2.0);
        near(rows[0].radius, 3.0);
        near(rows[0].angle, 90.0);
        near(rows[0].allowance, 6.0);
        tool.keep_sizes(1.0);
        assert_eq!(tool.table[0], ["2", "3", "90", "6"]);
    }
}
