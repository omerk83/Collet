//! Configurations in the window (ADR-0039): the list at the top of each part in the feature
//! tree, as SolidWorks' ConfigurationManager shows it, and the design table.
//!
//! Both show queries (`configuration.list`, `configuration.table`) and change things with
//! commands, like everything else. Import and export of the table go through CSV text; the
//! file (CSV or Excel) is read and written at the edge (`collet_app_core::table_file`).

use std::collections::BTreeMap;

use collet_app_core::{Actor, table_file};
use eframe::egui;
use serde_json::{Value, json};

use crate::actions::{Action, Notice};
use crate::{App, Model};

/// What the list and the design table keep between frames.
#[derive(Debug, Clone, Default)]
pub struct State {
    /// The part whose design table is open.
    pub table: Option<String>,
    /// Columns added to the open table that no configuration differs in yet.
    added: Vec<String>,
    /// The field being typed in: which, and the text so far.
    typing: Option<(String, String)>,
    /// The configuration being renamed in the tree: part, id, name so far.
    renaming: Option<(String, String, String)>,
    /// `configuration.list` of each part, as of a build.
    lists: Option<(u64, BTreeMap<String, Value>)>,
    /// What the dimension box of a sketch last chose.
    sketch_scope: Scope,
    /// Why the last value typed in the table was not taken.
    refused: Option<String>,
    /// `configuration.table` of the open part, as of a build and a choice of columns.
    listed: Option<(u64, String, Vec<String>, Value)>,
}

impl State {
    /// Opens the design table of `part`.
    pub fn open_table(&mut self, part: String) {
        if self.table.as_ref() != Some(&part) {
            self.added.clear();
        }
        self.table = Some(part);
    }
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

/// `configuration.list` of every part of `parts`, asked again after every build.
pub(crate) fn lists(model: &mut Model, parts: &[Value]) -> BTreeMap<String, Value> {
    let revision = model.revision;
    if let Some((at, lists)) = &model.configurations.lists
        && *at == revision
    {
        return lists.clone();
    }
    let Some(session) = model.session.as_mut() else {
        return BTreeMap::new();
    };
    let mut lists = BTreeMap::new();
    for part in parts {
        let id = text(&part["id"]);
        match session.run(Actor::User, "configuration.list", json!({"part": id})) {
            Ok(list) => {
                lists.insert(id.to_owned(), list);
            }
            // While a transaction is open the last answer stands.
            Err(_) => {
                return model
                    .configurations
                    .lists
                    .as_ref()
                    .map(|(_, l)| l.clone())
                    .unwrap_or_default();
            }
        }
    }
    model.configurations.lists = Some((revision, lists.clone()));
    lists
}

/// `Config1`, `Config2`, ...: the first not in use.
fn new_name(taken: &[&str], base: &str) -> String {
    (1..)
        .map(|n| format!("{base}{n}"))
        .find(|name| !taken.iter().any(|t| t.eq_ignore_ascii_case(name)))
        .unwrap_or_default()
}

fn names_of(list: &Value) -> Vec<&str> {
    list["configurations"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|c| text(&c["configuration"]["name"]))
        .collect()
}

fn create(part: &str, name: String, copy_of: Option<&str>) -> Action {
    let mut params = json!({"part": part, "name": name});
    if let Some(source) = copy_of {
        params["copy_of"] = json!(source);
    }
    Action::run("configuration.create", params)
}

/// Which configurations a changed value is for, as in SolidWorks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Scope {
    /// Every configuration; SolidWorks' choice unless another is made.
    #[default]
    All,
    /// The active one only.
    This,
}

/// For a part that has configurations: what the panel or the dimension box needs to say
/// which of them a change is for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Choice {
    /// The active configuration; `None` for Default.
    pub active: Option<String>,
    /// What is chosen.
    pub scope: Scope,
}

impl Choice {
    /// Adds to `feature.edit` parameters which configurations they are for.
    pub(crate) fn write(&self, params: &mut Value) {
        match self.scope {
            Scope::All => params["scope"] = json!("all"),
            Scope::This => {
                params["scope"] = json!("this");
                if let Some(id) = &self.active {
                    params["configuration"] = json!(id);
                }
            }
        }
    }

    /// The drop down that chooses.
    pub(crate) fn show(&mut self, ui: &mut egui::Ui) {
        let text = |scope| match scope {
            Scope::All => "All configurations",
            Scope::This => "This configuration",
        };
        ui.label("Configurations");
        let combo = egui::ComboBox::from_id_salt("configuration scope")
            .selected_text(text(self.scope))
            .show_ui(ui, |ui| {
                for scope in [Scope::All, Scope::This] {
                    ui.selectable_value(&mut self.scope, scope, text(scope));
                }
            });
        let chosen = text(self.scope);
        combo.response.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::Role::ComboBox,
                true,
                format!("Configurations: {chosen}"),
            )
        });
    }
}

/// The choice for `part`, if it has configurations.
pub(crate) fn choice(model: &mut Model, part: &str) -> Option<Choice> {
    let session = model.session.as_mut()?;
    let list = session
        .run(Actor::User, "configuration.list", json!({"part": part}))
        .ok()?;
    if list["configurations"].as_array().is_none_or(Vec::is_empty) {
        return None;
    }
    Some(Choice {
        active: list["active"].as_str().map(str::to_owned),
        scope: Scope::default(),
    })
}

/// The drop down of a sketch's dimension box, for a part with configurations.
pub(crate) fn show_for_sketch(ui: &mut egui::Ui, state: &mut State, mut choice: Choice) {
    choice.scope = state.sketch_scope;
    choice.show(ui);
    state.sketch_scope = choice.scope;
}

/// The choice for a changed sketch dimension of `part`, if it has configurations.
pub(crate) fn sketch_choice(model: &mut Model, part: &str) -> Option<Choice> {
    let scope = model.configurations.sketch_scope;
    choice(model, part).map(|c| Choice { scope, ..c })
}

/// The `feature.get` parameters that give feature `id` as its part's active configuration
/// has it.
pub(crate) fn get_params(model: &mut Model, part: &str, id: &str) -> Value {
    let mut params = json!({"part": part, "id": id});
    if let Some(active) = choice(model, part).and_then(|c| c.active) {
        params["configuration"] = json!(active);
    }
    params
}

/// The configurations of one part in the feature tree. Double-click activates one, as in
/// SolidWorks; its menu renames, copies and deletes.
pub(crate) fn rows(
    ui: &mut egui::Ui,
    state: &mut State,
    part: &str,
    list: &Value,
    actions: &mut Vec<Action>,
) {
    let entries: Vec<&Value> = list["configurations"]
        .as_array()
        .into_iter()
        .flatten()
        .collect();
    let active = list["active"].as_str();
    let current = entries
        .iter()
        .find(|e| e["configuration"]["id"].as_str() == active)
        .map_or("Default", |e| text(&e["configuration"]["name"]));
    let names = names_of(list);
    let title = format!("Configurations ({current})");
    let header = egui::CollapsingHeader::new(title)
        .id_salt(("configurations", part))
        .show(ui, |ui| {
            let activate = |id: Option<&str>| {
                let mut params = json!({"part": part});
                if let Some(id) = id {
                    params["id"] = json!(id);
                }
                Action::run("configuration.activate", params)
            };
            let default = ui.selectable_label(active.is_none(), "Default");
            if default.double_clicked() {
                actions.push(activate(None));
            }
            crate::keys::context_menu(&default, |ui| {
                if ui.button("Activate").clicked() {
                    actions.push(activate(None));
                    ui.close();
                }
            });
            for entry in &entries {
                let c = &entry["configuration"];
                let (id, name) = (text(&c["id"]), text(&c["name"]));
                if let Some((_, _, typed)) = state
                    .renaming
                    .as_mut()
                    .filter(|(p, i, _)| p == part && i == id)
                {
                    let field = ui.text_edit_singleline(typed);
                    field.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Configuration name")
                    });
                    if field.lost_focus() {
                        let new = typed.trim().to_owned();
                        if ui.input(|i| i.key_pressed(egui::Key::Enter)) && new != name {
                            actions.push(Action::run(
                                "configuration.rename",
                                json!({"part": part, "id": id, "name": new}),
                            ));
                        }
                        state.renaming = None;
                    } else {
                        field.request_focus();
                    }
                    continue;
                }
                let mut row = ui.selectable_label(active == Some(id), name);
                let problems: Vec<&str> = entry["problems"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .collect();
                if !problems.is_empty() {
                    row = row.on_hover_text(problems.join("\n"));
                }
                if row.double_clicked() {
                    actions.push(activate(Some(id)));
                }
                crate::keys::context_menu(&row, |ui| {
                    if ui.button("Activate").clicked() {
                        actions.push(activate(Some(id)));
                        ui.close();
                    }
                    if ui.button("Rename").clicked() {
                        state.renaming = Some((part.to_owned(), id.to_owned(), name.to_owned()));
                        ui.close();
                    }
                    if ui.button("Copy").clicked() {
                        let copy = new_name(&names, &format!("{name} copy "));
                        actions.push(create(part, copy, Some(id)));
                        ui.close();
                    }
                    if ui.button("Delete").clicked() {
                        actions.push(Action::run(
                            "configuration.delete",
                            json!({"part": part, "id": id}),
                        ));
                        ui.close();
                    }
                });
            }
            ui.horizontal_wrapped(|ui| {
                if ui.small_button("Add configuration").clicked() {
                    actions.push(create(part, new_name(&names, "Config"), None));
                }
                if ui.small_button("Design table…").clicked() {
                    state.open_table(part.to_owned());
                }
            });
        });
    crate::keys::context_menu(&header.header_response, |ui| {
        if ui.button("Add configuration").clicked() {
            actions.push(create(part, new_name(&names, "Config"), None));
            ui.close();
        }
        if ui.button("Design table…").clicked() {
            state.open_table(part.to_owned());
            ui.close();
        }
    });
}

/// A text field that hands back what was typed when it loses focus (Escape drops it).
fn field(
    ui: &mut egui::Ui,
    typing: &mut Option<(String, String)>,
    key: String,
    current: &str,
    hint: &str,
    label: String,
) -> Option<String> {
    let mine = typing.as_ref().is_some_and(|(k, _)| *k == key);
    let mut value = match typing {
        Some((_, value)) if mine => value.clone(),
        _ => current.to_owned(),
    };
    let response = ui.add_sized(
        [110.0, 20.0],
        egui::TextEdit::singleline(&mut value)
            .id_salt(("design table", &key))
            .hint_text(hint),
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, &label));
    if response.lost_focus() {
        *typing = None;
        let dropped = ui.input(|i| i.key_pressed(egui::Key::Escape));
        let value = value.trim();
        return (!dropped && value != current).then(|| value.to_owned());
    }
    if response.has_focus() {
        *typing = Some((key, value));
    }
    None
}

fn ask(model: &mut Model, part: &str) -> Option<Value> {
    let revision = model.revision;
    let state = &model.configurations;
    if let Some((at, of, columns, table)) = &state.listed
        && (*at, of.as_str(), columns) == (revision, part, &state.added)
    {
        return Some(table.clone());
    }
    let columns = state.added.clone();
    let session = model.session.as_mut()?;
    match session.run(
        Actor::User,
        "configuration.table",
        json!({"part": part, "columns": columns}),
    ) {
        Ok(table) => {
            model.configurations.listed = Some((revision, part.to_owned(), columns, table.clone()));
            Some(table)
        }
        Err(_) => {
            // A column that no longer exists is dropped; while a transaction is open the
            // last answer stands.
            model.configurations.added.clear();
            let last = model.configurations.listed.as_ref();
            last.filter(|(_, of, _, _)| of == part)
                .map(|(_, _, _, table)| table.clone())
        }
    }
}

fn contents(ui: &mut egui::Ui, model: &mut Model, part: &str) {
    let Some(table) = ask(model, part) else {
        ui.weak("This part has no design table.");
        return;
    };
    let columns: Vec<&Value> = table["columns"].as_array().into_iter().flatten().collect();
    let rows: Vec<&Value> = table["rows"].as_array().into_iter().flatten().collect();
    let names: Vec<&str> = rows.iter().map(|r| text(&r["name"])).collect();
    let mut actions = Vec::new();
    let editable = model.editing.is_none();
    let typing = &mut model.configurations.typing;
    let added = &mut model.configurations.added;
    ui.add_enabled_ui(editable, |ui| {
        ui.horizontal(|ui| {
            if ui.button("Add configuration").clicked() {
                actions.push(create(part, new_name(&names, "Config"), None));
            }
            let add = egui::ComboBox::from_id_salt("design table column")
                .selected_text("Add column")
                .height(300.0)
                .show_ui(ui, |ui| {
                    for header in table["available"].as_array().into_iter().flatten() {
                        let header = text(header);
                        if columns.iter().any(|c| text(&c["header"]) == header) {
                            continue;
                        }
                        if ui.selectable_label(false, header).clicked() {
                            added.push(header.to_owned());
                        }
                    }
                });
            add.response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::ComboBox, editable, "Add column")
            });
            if ui.button("Import…").clicked() {
                actions.push(Action::ImportTable {
                    part: part.to_owned(),
                });
            }
            if ui.button("Export…").clicked() {
                actions.push(Action::ExportTable {
                    part: part.to_owned(),
                    columns: added.clone(),
                });
            }
        });
        ui.separator();
        egui::ScrollArea::both().show(ui, |ui| {
            egui::Grid::new(("design table", part))
                .num_columns(columns.len() + 2)
                .striped(true)
                .show(ui, |ui| {
                    ui.strong("Configuration");
                    for column in &columns {
                        ui.strong(text(&column["header"]));
                    }
                    ui.end_row();
                    ui.weak("Default");
                    for column in &columns {
                        ui.weak(text(&column["default"]));
                    }
                    ui.end_row();
                    for row in &rows {
                        let (id, name) = (text(&row["id"]), text(&row["name"]));
                        let renamed = field(
                            ui,
                            typing,
                            format!("name {id}"),
                            name,
                            "",
                            format!("Name of {name}"),
                        );
                        if let Some(new) = renamed.filter(|n| !n.is_empty()) {
                            actions.push(Action::run(
                                "configuration.rename",
                                json!({"part": part, "id": id, "name": new}),
                            ));
                        }
                        for (i, column) in columns.iter().enumerate() {
                            let header = text(&column["header"]);
                            let typed = field(
                                ui,
                                typing,
                                format!("{id} {header}"),
                                text(&row["cells"][i]),
                                text(&column["default"]),
                                format!("{header} of {name}"),
                            );
                            if let Some(value) = typed {
                                let mut params = json!({"part": part, "id": id, "column": header});
                                if !value.is_empty() {
                                    params["value"] = json!(value);
                                }
                                let problem = model.session.as_mut().and_then(|session| {
                                    session.configuration_problem(
                                        "configuration.set_cell",
                                        params.clone(),
                                    )
                                });
                                if problem.is_none() {
                                    actions.push(Action::run("configuration.set_cell", params));
                                }
                                model.configurations.refused = problem;
                            }
                        }
                        let delete = ui.small_button("Delete");
                        delete.widget_info(|| {
                            let label = format!("Delete {name}");
                            egui::WidgetInfo::labeled(egui::Role::Button, true, label)
                        });
                        if delete.clicked() {
                            actions.push(Action::run(
                                "configuration.delete",
                                json!({"part": part, "id": id}),
                            ));
                        }
                        ui.end_row();
                    }
                });
        });
        if let Some(problem) = &model.configurations.refused {
            let text = format!("Not taken. {problem}");
            ui.colored_label(ui.visuals().error_fg_color, text);
        }
        ui.weak("An empty cell follows Default.");
    });
    model.pending.extend(actions);
}

/// Draws the design table window if it is open.
pub(crate) fn show(ctx: &egui::Context, model: &mut Model) {
    let Some(part) = model.configurations.table.clone() else {
        return;
    };
    let mut open = true;
    egui::Window::new("Design Table")
        .open(&mut open)
        .resizable(true)
        .default_pos([220.0, 130.0])
        .default_width(760.0)
        .default_height(320.0)
        .show(ctx, |ui| {
            crate::property::theme::colors(ui.visuals_mut());
            contents(ui, model, &part)
        });
    if !open {
        model.configurations.table = None;
    }
}

fn notice(text: String, error: bool) -> Option<Notice> {
    Some(Notice { text, error })
}

impl App {
    /// Reads a CSV or Excel design table the person picks into `part`.
    pub(crate) fn import_table(&mut self, part: &str) {
        let start = self.model.folder.clone();
        let Some(path) = self
            .files
            .folders()
            .pick_table("Import design table", start.as_deref())
        else {
            return;
        };
        match table_file::read(&path) {
            Ok(csv) => {
                let params = json!({"part": part, "csv": csv});
                let problem = self.model.session.as_mut().and_then(|session| {
                    session.configuration_problem("configuration.import_csv", params.clone())
                });
                if let Some(problem) = problem {
                    self.model.notice = notice(format!("Nothing imported. {problem}"), true);
                } else if let Ok(done) = self
                    .model
                    .apply(Action::run("configuration.import_csv", params))
                {
                    let ignored: Vec<&str> = done["ignored"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .collect();
                    if !ignored.is_empty() {
                        let what = ignored.join("; ");
                        self.model.notice = notice(format!("Imported, but not {what}"), true);
                    }
                }
            }
            Err(message) => self.model.notice = notice(message, true),
        }
    }

    /// Writes the design table of `part` to the CSV or Excel file the person picks.
    pub(crate) fn export_table(&mut self, part: &str, columns: &[String]) {
        let Some(session) = self.model.session.as_mut() else {
            return;
        };
        let table = session.run(
            Actor::User,
            "configuration.table",
            json!({"part": part, "columns": columns}),
        );
        let table = match table {
            Ok(table) => table,
            Err(e) => {
                self.model.notice = notice(e.to_string(), true);
                return;
            }
        };
        let start = self.model.folder.clone();
        let Some(path) = self.files.folders().pick_table_save(
            "Export design table",
            start.as_deref(),
            "design table",
        ) else {
            return;
        };
        self.model.notice = match table_file::write(&path, text(&table["csv"])) {
            Ok(()) => notice(format!("Design table written to {}", path.display()), false),
            Err(message) => notice(message, true),
        };
    }
}
