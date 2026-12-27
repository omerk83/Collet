//! The equations manager (Tools > Equations, as in SolidWorks): the global variables and
//! every equation of the project, what uses each, and what is broken.
//!
//! It shows the `equations.list` query and changes things with `parameter.*`,
//! `sketch.set_dimension` and `feature.edit`, like everything else.

use crate::property::handles::default_in;
use collet_app_core::Actor;
use collet_core::shown::Shown;
use eframe::egui;
use serde_json::{Value, json};

use super::{Typing, shown};
use crate::Model;
use crate::actions::Action;

/// The window's state.
#[derive(Debug, Default)]
pub struct Manager {
    /// The document's unit of length, for the values.
    unit: Option<collet_core::Unit>,
    /// Whether the window is shown.
    pub open: bool,
    /// The `equations.list` answer and the build it was asked for.
    listed: Option<(u64, Value)>,
    /// The field being typed in: what it is, and the text so far.
    field: Option<(String, String)>,
    /// The rows that add a global variable.
    typing: Typing,
}

/// A text field that takes its value when it is left, unless Escape drops it. Returns the
/// new text if it changed.
fn field(
    ui: &mut egui::Ui,
    typed: &mut Option<(String, String)>,
    key: String,
    current: &str,
    label: String,
    width: f32,
) -> Option<String> {
    let mine = typed.as_ref().is_some_and(|(k, _)| *k == key);
    let mut text = match typed {
        Some((_, text)) if mine => text.clone(),
        _ => current.to_owned(),
    };
    let response = ui.add_sized(
        [width, 20.0],
        egui::TextEdit::singleline(&mut text).id_salt(("equations field", &key)),
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, &label));
    if response.lost_focus() {
        *typed = None;
        let dropped = ui.input(|input| input.key_pressed(egui::Key::Escape));
        let text = text.trim();
        return (!dropped && text != current).then(|| text.to_owned());
    }
    if response.has_focus() {
        *typed = Some((key, text));
    }
    None
}

/// The value of a row, or "no value" with the reason on hover.
fn evaluated(ui: &mut egui::Ui, row: &Value, unit: Shown) {
    match row["error"].as_str() {
        Some(error) => {
            ui.colored_label(ui.visuals().error_fg_color, "no value")
                .on_hover_text(error);
        }
        None => {
            ui.label(shown(&row["value"], unit));
        }
    }
}

fn used_by(ui: &mut egui::Ui, row: &Value) {
    let labels: Vec<&str> = row["used_by"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    if labels.is_empty() {
        ui.weak("not used");
    } else {
        let all = labels.join(", ");
        ui.add(egui::Label::new(&all).truncate())
            .on_hover_text(&all);
    }
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

/// Everything that is wrong: parameters and equations without a value, and features the
/// last build could not make.
fn broken(listed: &Value, report: &Value, names: &dyn Fn(&Value) -> String) -> Vec<String> {
    let mut out = Vec::new();
    for global in listed["globals"].as_array().into_iter().flatten() {
        if let Some(error) = global["error"].as_str() {
            let owner = names(&global["part"]);
            out.push(format!("{owner}: {}: {error}", text(&global["name"])));
        }
    }
    for equation in listed["equations"].as_array().into_iter().flatten() {
        if let Some(error) = equation["error"].as_str() {
            let owner = names(&equation["part"]);
            out.push(format!("{owner}: {}: {error}", text(&equation["label"])));
        }
    }
    for part in report["parts"].as_array().into_iter().flatten() {
        for feature in part["features"].as_array().into_iter().flatten() {
            if feature["status"] == "error" {
                let name = text(&feature["name"]);
                let message = text(&feature["message"]);
                out.push(format!("{}: {name}: {message}", text(&part["name"])));
            }
        }
    }
    out
}

/// The command that gives the expression of an equation the text `expr`.
fn change(model: &mut Model, equation: &Value, expr: &str) -> Option<Action> {
    let (part, feature) = (&equation["part"], &equation["feature"]);
    if let Some(id) = equation["dimension"].as_str() {
        let params = json!({"part": part, "sketch": feature, "id": id, "value": expr});
        return Some(Action::run("sketch.set_dimension", params));
    }
    let pointer = equation["field"].as_str()?;
    let session = model.session.as_mut()?;
    let got = session
        .run(
            Actor::User,
            "feature.get",
            json!({"part": part, "id": feature}),
        )
        .ok()?;
    let mut definition = got["definition"].clone();
    *definition.pointer_mut(pointer)? = json!(expr);
    let key = pointer
        .split('/')
        .nth(1)?
        .replace("~1", "/")
        .replace("~0", "~");
    let mut set = serde_json::Map::new();
    set.insert(key.clone(), definition[key.as_str()].clone());
    let params = json!({"part": part, "id": feature, "set": set});
    Some(Action::run("feature.edit", params))
}

impl Manager {
    fn ask(&mut self, model: &mut Model) -> Option<Value> {
        let session = model.session.as_mut()?;
        let revision = model.revision;
        if self.listed.as_ref().is_none_or(|(r, _)| *r != revision) {
            let asked = session.run(Actor::User, "equations.list", json!({}));
            // While a transaction is open the last answer stands.
            if let Ok(listed) = asked {
                self.listed = Some((revision, listed));
            }
        }
        self.listed.as_ref().map(|(_, listed)| listed.clone())
    }

    /// The globals of one owner: the project (`None`) or a part.
    fn globals(
        &mut self,
        ui: &mut egui::Ui,
        title: &str,
        owner: &Value,
        listed: &Value,
        actions: &mut Vec<Action>,
    ) {
        ui.strong(title);
        let scope = |name: &str| {
            let mut params = json!({"name": name});
            if !owner.is_null() {
                params["part"] = owner.clone();
            }
            params
        };
        egui::Grid::new(("globals", title))
            .num_columns(6)
            .striped(true)
            .show(ui, |ui| {
                ui.weak("Name");
                ui.weak("Value / Equation");
                ui.weak("Evaluates to");
                ui.weak("Used by");
                ui.weak("Comment");
                ui.end_row();
                let rows = listed["globals"].as_array().into_iter().flatten();
                for row in rows.filter(|g| g["part"] == *owner) {
                    let (id, name) = (text(&row["id"]), text(&row["name"]));
                    let (expr, note) = (text(&row["expr"]), text(&row["note"]));
                    let renamed = field(
                        ui,
                        &mut self.field,
                        format!("name {id}"),
                        name,
                        format!("Name of {name}"),
                        90.0,
                    );
                    if let Some(new) = renamed.filter(|n| !n.is_empty()) {
                        let mut params = scope(name);
                        params["new_name"] = json!(new);
                        actions.push(Action::run("parameter.rename", params));
                    }
                    let typed = field(
                        ui,
                        &mut self.field,
                        format!("expr {id}"),
                        expr,
                        format!("Equation of {name}"),
                        150.0,
                    );
                    if let Some(new) = typed.filter(|n| !n.is_empty()) {
                        let mut params = scope(name);
                        params["expr"] = json!(new);
                        actions.push(Action::run("parameter.set", params));
                    }
                    evaluated(ui, row, self.unit());
                    ui.scope(|ui| {
                        ui.set_max_width(180.0);
                        used_by(ui, row);
                    });
                    let commented = field(
                        ui,
                        &mut self.field,
                        format!("note {id}"),
                        note,
                        format!("Comment on {name}"),
                        120.0,
                    );
                    if let Some(new) = commented {
                        let mut params = scope(name);
                        params["expr"] = json!(expr);
                        params["note"] = json!(new);
                        actions.push(Action::run("parameter.set", params));
                    }
                    let delete = ui.small_button("Delete");
                    delete.widget_info(|| {
                        let label = format!("Delete {name}");
                        egui::WidgetInfo::labeled(egui::Role::Button, true, label)
                    });
                    if delete.on_hover_text(format!("Delete {name}")).clicked() {
                        actions.push(Action::run("parameter.delete", scope(name)));
                    }
                    ui.end_row();
                }
                let taken = listed["globals"].as_array().into_iter().flatten();
                let taken: Vec<&Value> = taken.filter(|g| g["part"] == *owner).collect();
                self.adder(ui, title, owner, &taken, actions);
                ui.end_row();
            });
        ui.add_space(8.0);
    }

    fn adder(
        &mut self,
        ui: &mut egui::Ui,
        title: &str,
        owner: &Value,
        globals: &[&Value],
        actions: &mut Vec<Action>,
    ) {
        let owner_id = owner.as_str().map(str::to_owned);
        let hint = default_in("10 mm", self.unit().0);
        let new = &mut self.typing.new;
        let index = new
            .iter()
            .position(|(o, _, _)| *o == owner_id)
            .unwrap_or_else(|| {
                new.push((owner_id.clone(), String::new(), String::new()));
                new.len() - 1
            });
        let (_, name, expr) = &mut new[index];
        let named = ui.add_sized(
            [90.0, 20.0],
            egui::TextEdit::singleline(name)
                .id_salt(("add name", title))
                .hint_text("Add global"),
        );
        named.widget_info(|| {
            let label = format!("New global variable in {title}");
            egui::WidgetInfo::labeled(egui::Role::TextInput, true, label)
        });
        let valued = ui.add_sized(
            [150.0, 20.0],
            egui::TextEdit::singleline(expr)
                .id_salt(("add expr", title))
                .hint_text(hint),
        );
        valued.widget_info(|| {
            let label = format!("Its value in {title}");
            egui::WidgetInfo::labeled(egui::Role::TextInput, true, label)
        });
        let entered = valued.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        // Adding is not changing: a name in use is refused, as SolidWorks does.
        let taken = globals.iter().any(|g| g["name"] == name.trim());
        let ready = !taken && !name.trim().is_empty() && !expr.trim().is_empty();
        let add = ui.add_enabled(ready, egui::Button::new("Add").small());
        add.widget_info(|| {
            let label = format!("Add to {title}");
            egui::WidgetInfo::labeled(egui::Role::Button, ready, label)
        });
        if taken {
            let why = format!("{} already exists", name.trim());
            ui.colored_label(ui.visuals().error_fg_color, why);
        }
        if ready && (entered || add.clicked()) {
            let mut params = json!({"name": name.trim(), "expr": expr.trim()});
            if !owner.is_null() {
                params["part"] = owner.clone();
            }
            name.clear();
            expr.clear();
            actions.push(Action::run("parameter.set", params));
        }
    }

    fn equations(
        &mut self,
        ui: &mut egui::Ui,
        model: &mut Model,
        title: &str,
        part: &Value,
        listed: &Value,
        actions: &mut Vec<Action>,
    ) {
        let rows: Vec<&Value> = listed["equations"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|e| e["part"] == *part)
            .collect();
        if rows.is_empty() {
            return;
        }
        ui.strong(format!("Equations in {title}"));
        egui::Grid::new(("driven", title))
            .num_columns(4)
            .striped(true)
            .show(ui, |ui| {
                ui.weak("Name");
                ui.weak("Value / Equation");
                ui.weak("Evaluates to");
                ui.weak("Used by");
                ui.end_row();
                for row in rows {
                    let label = text(&row["label"]);
                    ui.label(label);
                    let key = format!("{label} {}", text(&row["feature"]));
                    let typed = field(
                        ui,
                        &mut self.field,
                        key,
                        text(&row["expr"]),
                        format!("Equation of {label}"),
                        150.0,
                    );
                    if let Some(new) = typed.filter(|n| !n.is_empty()) {
                        actions.extend(change(model, row, &new));
                    }
                    evaluated(ui, row, self.unit());
                    ui.scope(|ui| {
                        ui.set_max_width(180.0);
                        used_by(ui, row);
                    });
                    ui.end_row();
                }
            });
        ui.add_space(8.0);
    }

    fn unit(&self) -> Shown {
        Shown(self.unit.unwrap_or(collet_core::Unit::Mm))
    }

    fn contents(&mut self, ui: &mut egui::Ui, model: &mut Model) {
        self.unit = Some(model.length_unit());
        let (Some(listed), Some(tree)) = (self.ask(model), model.tree()) else {
            ui.weak("Open a project to see its equations.");
            return;
        };
        let parts: Vec<(Value, String)> = tree["parts"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|p| (p["id"].clone(), text(&p["name"]).to_owned()))
            .collect();
        let owner_name = |id: &Value| {
            let found = parts.iter().find(|(p, _)| p == id);
            found.map_or_else(|| "Project".to_owned(), |(_, name)| name.clone())
        };
        let report = model.display.as_ref().map(|d| d.report.clone());
        let wrong = broken(&listed, &report.unwrap_or_default(), &owner_name);
        if wrong.is_empty() {
            ui.label("Nothing is broken.");
        } else {
            let colour = ui.visuals().error_fg_color;
            ui.colored_label(colour, format!("Broken: {}", wrong.len()));
            for line in &wrong {
                ui.colored_label(colour, line);
            }
        }
        ui.separator();
        let mut actions = Vec::new();
        // While a property panel is open the values can be read, not changed.
        ui.add_enabled_ui(model.editing.is_none(), |ui| {
            egui::ScrollArea::both().show(ui, |ui| {
                self.globals(ui, "Project", &Value::Null, &listed, &mut actions);
                for (id, name) in &parts {
                    self.globals(ui, name, id, &listed, &mut actions);
                    self.equations(ui, model, name, id, &listed, &mut actions);
                }
            });
        });
        model.pending.extend(actions);
    }
}

/// Draws the window if it is open.
pub fn show(ctx: &egui::Context, model: &mut Model) {
    if !model.equations.open {
        return;
    }
    let mut manager = std::mem::take(&mut model.equations);
    let mut open = true;
    egui::Window::new("Equations")
        .open(&mut open)
        .resizable(true)
        .default_pos([200.0, 110.0])
        .default_width(720.0)
        .default_height(420.0)
        .show(ctx, |ui| {
            crate::property::theme::colors(ui.visuals_mut());
            manager.contents(ui, model)
        });
    manager.open = open;
    model.equations = manager;
}
