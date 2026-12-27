//! File > Properties: the part's custom properties (as SolidWorks's Summary Information), and
//! part templates. A template is a part's settings in a file beside the settings file, so it
//! is there for every project.

use std::path::{Path, PathBuf};

use eframe::egui;
use serde_json::{Value, json};

use crate::Model;
use crate::actions::Action;

/// The property types, as `(stored, shown)`.
const KINDS: [(&str, &str); 4] = [
    ("text", "Text"),
    ("number", "Number"),
    ("yes_no", "Yes or no"),
    ("date", "Date"),
];

/// The window's state.
#[derive(Debug, Clone, Default)]
pub struct PropertiesTool {
    /// True while the window is open.
    pub open: bool,
    /// Where templates are kept; `None` if this window remembers nothing.
    folder: Option<PathBuf>,
    /// The templates there are, by name.
    templates: Vec<String>,
    name: String,
    value: String,
    kind: usize,
    template_name: String,
    /// Why the last template could not be read or written.
    problem: Option<String>,
}

/// The names of the templates in `folder`, sorted.
fn templates(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            Some(name.strip_suffix(".json")?.to_owned())
        })
        .collect();
    names.sort();
    names
}

/// Whether `name` can be a file name on every platform.
fn good_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 60
        && !name.starts_with('.')
        && !name.ends_with('.')
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.'))
}

impl PropertiesTool {
    /// The tool that keeps its templates beside the settings file `settings`.
    pub fn new(settings: Option<&Path>) -> Self {
        Self {
            folder: settings.and_then(Path::parent).map(|p| p.join("templates")),
            ..Self::default()
        }
    }

    /// Keeps templates in `folder`: what a test does in place of a settings folder.
    pub fn keep_templates_in(&mut self, folder: PathBuf) {
        self.folder = Some(folder);
    }

    /// Opens the window.
    pub fn open(&mut self) {
        self.open = true;
        self.problem = None;
        self.templates = self.folder.as_deref().map(templates).unwrap_or_default();
    }

    /// Writes the settings of part `id` as the template `name`.
    fn save(&mut self, model: &mut Model, id: &Value, name: &str) -> Result<(), String> {
        let folder = self
            .folder
            .clone()
            .ok_or("this window has no settings folder")?;
        if !good_name(name) {
            return Err("use letters, digits, spaces, - _ . in the name".to_owned());
        }
        let out = model.apply(Action::run("part.template", json!({"part": id})))?;
        let text = serde_json::to_string_pretty(&out["template"]).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
        std::fs::write(folder.join(format!("{name}.json")), text).map_err(|e| e.to_string())?;
        self.templates = templates(&folder);
        Ok(())
    }

    /// `part.create` for a new part named `part` from the template `name`.
    fn new_part(&self, name: &str, part: &str) -> Result<Action, String> {
        let folder = self
            .folder
            .as_deref()
            .ok_or("this window has no settings folder")?;
        let text = std::fs::read_to_string(folder.join(format!("{name}.json")))
            .map_err(|e| e.to_string())?;
        let template: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        Ok(Action::run(
            "part.create",
            json!({"name": part, "template": template}),
        ))
    }

    /// Draws the window when it is open. It shows the part of the selection.
    pub fn show(&mut self, ctx: &egui::Context, model: &mut Model) {
        if !self.open {
            return;
        }
        let part = model.current_part().filter(|p| p.is_object());
        let several = model
            .display
            .as_ref()
            .and_then(|d| d.report["parts"].as_array())
            .is_some_and(|parts| parts.len() > 1);
        let title = match part.as_ref().and_then(|p| p["name"].as_str()) {
            Some(name) if several => format!("Properties - {name}"),
            _ => "Properties".to_owned(),
        };
        let mut open = self.open;
        let mut set = None;
        let mut delete = None;
        let mut save = false;
        let mut from = None;
        egui::Window::new(title)
            .id(egui::Id::unique("collet properties"))
            .open(&mut open)
            .resizable(true)
            .default_width(380.0)
            .show(ctx, |ui| {
                crate::property::theme::colors(ui.visuals_mut());
                let Some(part) = &part else {
                    ui.weak("Open a part to see its properties.");
                    return;
                };
                let rows = part["properties"].as_array().cloned().unwrap_or_default();
                if rows.is_empty() {
                    ui.weak("No custom properties yet.");
                }
                egui::Grid::new("properties").striped(true).show(ui, |ui| {
                    for row in &rows {
                        let name = row["name"].as_str().unwrap_or("");
                        ui.label(name);
                        match row["error"].as_str() {
                            Some(why) => ui.colored_label(ui.visuals().error_fg_color, why),
                            None => ui.label(row["shown"].as_str().unwrap_or("")),
                        }
                        .on_hover_text(row["value"].as_str().unwrap_or(""));
                        if ui.small_button("Delete").clicked() {
                            delete = Some(name.to_owned());
                        }
                        ui.end_row();
                    }
                });
                ui.separator();
                ui.horizontal(|ui| {
                    let name_label = ui.label("Property");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.name)
                            .hint_text("Property name")
                            .desired_width(110.0),
                    )
                    .labelled_by(name_label.id);
                    let value_label = ui.label("Value");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.value)
                            .hint_text("Value or =expression")
                            .desired_width(130.0),
                    )
                    .labelled_by(value_label.id);
                    let type_label = ui.label("Type");
                    egui::ComboBox::from_id_salt("property-type")
                        .selected_text(KINDS[self.kind].1)
                        .show_ui(ui, |ui| {
                            for (i, kind) in KINDS.iter().enumerate() {
                                ui.selectable_value(&mut self.kind, i, kind.1);
                            }
                        })
                        .response
                        .labelled_by(type_label.id);
                    let ready = !self.name.trim().is_empty();
                    if ui.add_enabled(ready, egui::Button::new("Set")).clicked() {
                        set = Some(json!({"part": part["id"], "name": self.name.trim(),
                            "value": self.value, "type": KINDS[self.kind].0}));
                    }
                });
                ui.separator();
                ui.strong("Part templates");
                if self.folder.is_none() {
                    ui.weak("This window has no settings folder to keep templates in.");
                    return;
                }
                ui.horizontal(|ui| {
                    let template_name_label = ui.label("Template name");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.template_name)
                            .hint_text("Template name")
                            .desired_width(150.0),
                    )
                    .labelled_by(template_name_label.id);
                    let ready = !self.template_name.trim().is_empty();
                    let button = egui::Button::new("Save this part as template");
                    save = ui.add_enabled(ready, button).clicked();
                });
                for name in &self.templates {
                    if ui.button(format!("New part from {name}")).clicked() {
                        from = Some(name.clone());
                    }
                }
                if let Some(problem) = &self.problem {
                    ui.colored_label(ui.visuals().error_fg_color, problem);
                }
            });
        self.open = open;
        if let Some(params) = set {
            // Refused values are reported and stay in the fields.
            if model.apply(Action::run("property.set", params)).is_ok() {
                self.name.clear();
                self.value.clear();
            }
        }
        if let (Some(name), Some(part)) = (delete, &part) {
            model.pending.push(Action::run(
                "property.delete",
                json!({"part": part["id"], "name": name}),
            ));
        }
        if let (true, Some(part)) = (save, &part) {
            let name = self.template_name.trim().to_owned();
            self.problem = self.save(model, &part["id"], &name).err();
        }
        if let Some(template) = from {
            let new = crate::tree::new_part_name(model);
            match self.new_part(&template, &new) {
                Ok(action) => model.pending.push(action),
                Err(why) => self.problem = Some(why),
            }
        }
    }
}
