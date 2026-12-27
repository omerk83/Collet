//! Sketch Text: what the text is being typed as, its fields in the left pane, and changing a
//! text that is selected (ADR-0038).

use collet_sketch::{Align, TextSpec};
use eframe::egui;
use glam::DVec2;
use serde_json::json;

use super::Contents;
use super::geometry::Geom;
use crate::model::Model;

/// The fields of the Sketch Text panel, as typed.
#[derive(Debug, Clone, PartialEq)]
pub struct Fields {
    /// The text.
    pub string: String,
    /// Height of a capital, mm.
    pub height: String,
    /// Degrees counter-clockwise.
    pub angle: String,
    /// The bold face.
    pub bold: bool,
    /// Where the anchor is along each line.
    pub align: Align,
}

impl Default for Fields {
    fn default() -> Self {
        Fields {
            string: "Text".to_owned(),
            height: "5".to_owned(),
            angle: "0".to_owned(),
            bold: false,
            align: Align::Left,
        }
    }
}

impl Fields {
    /// The fields showing `spec`.
    pub fn of(spec: &TextSpec) -> Self {
        Fields {
            string: spec.string.clone(),
            height: spec.height.to_string(),
            angle: spec.angle.to_string(),
            bold: spec.bold,
            align: spec.align,
        }
    }

    /// What is typed. A number that cannot be read is left for the command to refuse.
    pub fn spec(&self) -> TextSpec {
        let number = |text: &str| text.trim().parse().unwrap_or(f64::NAN);
        TextSpec {
            string: self.string.clone(),
            height: number(&self.height),
            angle: number(&self.angle),
            bold: self.bold,
            align: self.align,
        }
    }

    /// The fields. True if one changed.
    pub fn show(&mut self, ui: &mut egui::Ui) -> bool {
        let before = self.clone();
        let name = ui.label("Text");
        ui.add(
            egui::TextEdit::multiline(&mut self.string)
                .desired_rows(2)
                .desired_width(f32::INFINITY),
        )
        .labelled_by(name.id);
        for (label, value) in [("Height", &mut self.height), ("Angle", &mut self.angle)] {
            ui.horizontal(|ui| {
                let name = ui.label(label);
                ui.add(egui::TextEdit::singleline(value).desired_width(70.0))
                    .labelled_by(name.id);
            });
        }
        ui.checkbox(&mut self.bold, "Bold");
        ui.horizontal_wrapped(|ui| {
            for (align, label) in [
                (Align::Left, "Left"),
                (Align::Center, "Center"),
                (Align::Right, "Right"),
            ] {
                ui.selectable_value(&mut self.align, align, label);
            }
        });
        *self != before
    }
}

/// A text entity's JSON, without its id.
pub fn to_json(at: DVec2, spec: &TextSpec) -> serde_json::Value {
    let number = |n: f64| if n.is_finite() { json!(n) } else { json!("?") };
    let mut body = json!({
        "at": [at.x, at.y],
        "string": spec.string,
        "height": number(spec.height),
    });
    if spec.angle != 0.0 {
        body["angle"] = number(spec.angle);
    }
    if spec.bold {
        body["bold"] = json!(true);
    }
    if spec.align != Align::Left {
        body["align"] = json!(spec.align.name());
    }
    json!({ "text": body })
}

/// The left pane's fields for the one selected text, with Apply.
pub fn panel(ui: &mut egui::Ui, model: &mut Model, contents: &Contents, selected: &[String]) {
    let [id] = selected else {
        return;
    };
    let Some(Geom::Text { at, spec }) = contents
        .shapes
        .iter()
        .find(|s| s.id == *id)
        .map(|s| s.geom.clone())
    else {
        return;
    };
    let Some(editor) = &mut model.sketch.editor else {
        return;
    };
    // Typing is kept while the same text stays selected and unchanged underneath.
    let stale = editor
        .text
        .as_ref()
        .is_none_or(|(of, was, _)| of != id || *was != spec);
    if stale {
        editor.text = Some((id.clone(), spec.clone(), Fields::of(&spec)));
    }
    let Some((_, _, fields)) = &mut editor.text else {
        return;
    };
    ui.add_space(6.0);
    ui.strong("Sketch Text");
    fields.show(ui);
    let typed = fields.spec();
    if ui
        .add_enabled(typed != spec, egui::Button::new("Apply"))
        .clicked()
    {
        let mut entity = to_json(at, &typed);
        entity["id"] = json!(id);
        model.sketch_command("sketch.move", json!({ "entities": [entity] }));
    }
}
