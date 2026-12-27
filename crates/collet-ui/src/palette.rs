//! The command palette: every command of the registry, found by typing, with a form made
//! from the command's parameter schema.
//!
//! Nothing here knows any particular command. A command a plugin registers shows up with its
//! label, its description and a field for each parameter, like the built-in ones.

use collet_app_core::CommandKind;
use eframe::egui;
use serde_json::{Map, Value};

use crate::Model;
use crate::actions::Action;

/// How a parameter is typed in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Entry {
    /// Text, taken as it is.
    Text,
    /// A checkbox.
    Flag,
    /// Anything else, written as JSON.
    Json,
}

#[derive(Debug, Clone)]
struct Field {
    name: String,
    description: String,
    required: bool,
    entry: Entry,
    text: String,
    flag: bool,
}

/// The form of one command.
#[derive(Debug, Clone)]
struct Form {
    command: String,
    label: String,
    description: String,
    fields: Vec<Field>,
    problem: Option<String>,
    result: Option<String>,
}

fn entry(schema: &Value) -> Entry {
    let is = |name: &str| match &schema["type"] {
        Value::String(one) => one == name,
        Value::Array(several) => several.iter().any(|t| t == name),
        _ => false,
    };
    if is("string") {
        Entry::Text
    } else if is("boolean") {
        Entry::Flag
    } else {
        Entry::Json
    }
}

impl Form {
    /// The form for a command, with `part` and `id` filled in from what is selected.
    fn of(model: &Model, command: &str) -> Option<Form> {
        let session = model.session.as_ref()?;
        let command = session.bus().registry().get(command)?;
        let selected = model.selected_row();
        let rows = model.rows();
        let only_part = rows
            .first()
            .filter(|first| rows.iter().all(|row| row.part == first.part))
            .map(|row| row.part.clone());
        let required: Vec<&str> = command.params["required"]
            .as_array()
            .map(|names| names.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let empty = Map::new();
        let fields = command.params["properties"]
            .as_object()
            .unwrap_or(&empty)
            .iter()
            .map(|(name, schema)| {
                let text = match name.as_str() {
                    "part" => selected
                        .as_ref()
                        .map(|row| row.part.clone())
                        .or(only_part.clone()),
                    "id" if command.id.starts_with("feature.") => {
                        selected.as_ref().map(|row| row.id.clone())
                    }
                    _ => None,
                };
                Field {
                    name: name.clone(),
                    description: schema["description"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned(),
                    required: required.contains(&name.as_str()),
                    entry: entry(schema),
                    text: text.unwrap_or_default(),
                    flag: false,
                }
            })
            .collect();
        Some(Form {
            command: command.id.clone(),
            label: command.label.clone(),
            description: command.description.clone(),
            fields,
            problem: None,
            result: None,
        })
    }

    /// The parameters as typed, or what is wrong with them.
    fn params(&self) -> Result<Value, String> {
        let mut params = Map::new();
        for field in &self.fields {
            let text = field.text.trim();
            let value = match field.entry {
                Entry::Flag => Value::Bool(field.flag),
                _ if text.is_empty() && !field.required => continue,
                _ if text.is_empty() => return Err(format!("`{}` is needed.", field.name)),
                Entry::Text => Value::String(text.to_owned()),
                Entry::Json => serde_json::from_str(text)
                    .map_err(|e| format!("`{}` is not valid JSON: {e}", field.name))?,
            };
            params.insert(field.name.clone(), value);
        }
        Ok(Value::Object(params))
    }
}

/// The command palette.
#[derive(Debug, Default)]
pub struct Palette {
    open: bool,
    search: String,
    form: Option<Form>,
    focus: bool,
}

impl Palette {
    /// Opens it on the list of commands.
    pub fn open(&mut self) {
        self.open = true;
        self.search.clear();
        self.form = None;
        self.focus = true;
    }

    /// True while it is shown.
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Closes it.
    pub fn close(&mut self) {
        self.open = false;
    }

    /// Shows it, if it is open. A command that changes the document closes it; a query
    /// stays, showing its result.
    pub fn show(&mut self, ctx: &egui::Context, model: &mut Model) {
        if !self.open {
            return;
        }
        let mut open = true;
        egui::Window::new("Commands")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(460.0)
            .anchor(egui::Align2::CENTER_TOP, [0.0, 60.0])
            .show(ctx, |ui| {
                crate::property::theme::colors(ui.visuals_mut());
                match self.form.take() {
                    Some(form) => self.form(ui, model, form),
                    None => self.list(ui, model),
                }
            });
        self.open &= open;
    }

    fn list(&mut self, ui: &mut egui::Ui, model: &Model) {
        let Some(session) = &model.session else {
            ui.weak("No project is open.");
            return;
        };
        let search = ui.add(
            egui::TextEdit::singleline(&mut self.search)
                .hint_text("Search commands")
                .desired_width(f32::INFINITY),
        );
        search.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Search commands")
        });
        if std::mem::take(&mut self.focus) {
            search.request_focus();
        }
        let words: Vec<String> = self
            .search
            .split_whitespace()
            .map(str::to_lowercase)
            .collect();
        let mut chosen = None;
        let enter = ui.input(|input| input.key_pressed(egui::Key::Enter));
        egui::ScrollArea::vertical()
            .max_height(360.0)
            .show(ui, |ui| {
                let mut first = true;
                for command in session.bus().registry().commands() {
                    let hay = format!("{} {}", command.label, command.id).to_lowercase();
                    if !words.iter().all(|word| hay.contains(word)) {
                        continue;
                    }
                    let button = egui::Button::new(&command.label)
                        .right_text(egui::RichText::new(&command.id).weak())
                        .frame(false);
                    let response = ui
                        .add_sized([ui.available_width(), 0.0], button)
                        .on_hover_text(&command.description);
                    // Enter takes the first match.
                    if response.clicked() || (enter && first) {
                        chosen = Some(command.id.clone());
                    }
                    first = false;
                }
                if first {
                    ui.weak("No command matches.");
                }
            });
        if let Some(command) = chosen {
            self.form = Form::of(model, &command);
            self.focus = true;
        }
    }

    fn form(&mut self, ui: &mut egui::Ui, model: &mut Model, mut form: Form) {
        // Typing starts in the first field that is still empty.
        let mut focus = std::mem::take(&mut self.focus);
        ui.strong(&form.label);
        ui.weak(&form.description);
        ui.add_space(6.0);
        egui::Grid::new("command form")
            .num_columns(2)
            .show(ui, |ui| {
                for field in &mut form.fields {
                    let name = if field.required {
                        format!("{} *", field.name)
                    } else {
                        field.name.clone()
                    };
                    let label = ui.label(name).on_hover_text(&field.description);
                    let wanted = focus && field.entry != Entry::Flag && field.text.is_empty();
                    let entered = match field.entry {
                        Entry::Flag => ui.checkbox(&mut field.flag, ""),
                        Entry::Text => ui.text_edit_singleline(&mut field.text),
                        Entry::Json => ui.add(
                            egui::TextEdit::singleline(&mut field.text)
                                .hint_text("JSON")
                                .font(egui::TextStyle::Monospace),
                        ),
                    }
                    .labelled_by(label.id);
                    if wanted {
                        entered.request_focus();
                        focus = false;
                    }
                    ui.end_row();
                }
            });
        if let Some(problem) = &form.problem {
            crate::copy::error(ui, problem);
        }
        if let Some(result) = &form.result {
            egui::ScrollArea::vertical()
                .max_height(240.0)
                .show(ui, |ui| {
                    ui.monospace(result);
                });
        }
        ui.add_space(6.0);
        let mut keep = true;
        ui.horizontal(|ui| {
            if ui.button("Run").clicked() {
                form.result = None;
                form.problem = None;
                let query = model
                    .session
                    .as_ref()
                    .and_then(|s| s.bus().registry().get(&form.command).map(|c| c.kind))
                    == Some(CommandKind::Query);
                self.focus = true;
                let ran = form
                    .params()
                    .and_then(|params| model.apply(Action::run(&form.command, params)));
                match ran {
                    Ok(value) if query => {
                        form.result = serde_json::to_string_pretty(&value).ok();
                    }
                    Ok(_) => {
                        keep = false;
                        self.open = false;
                    }
                    Err(problem) => form.problem = Some(problem),
                }
            }
            if ui.button("Back").clicked() {
                keep = false;
                self.focus = true;
            }
        });
        if keep {
            self.form = Some(form);
        }
    }
}
