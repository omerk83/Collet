//! The parameters table: the project's parameters and each part's, with their expressions
//! and what they evaluate to (SolidWorks calls this Equations).
//!
//! The table shows the `model.tree` query and changes parameters with `parameter.set` and
//! `parameter.delete`, like everything else.

pub mod manager;

use crate::property::handles::default_in;
use collet_core::shown::Shown;
use eframe::egui;
use serde_json::{Value, json};

use crate::Model;
use crate::actions::Action;

/// What is being typed in the table.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Typing {
    /// The expression being changed: the owner (a part's id, or `None` for the project),
    /// the parameter's name, and the text so far.
    pub expr: Option<(Option<String>, String, String)>,
    /// The name and expression of a parameter about to be added, per owner.
    pub new: Vec<(Option<String>, String, String)>,
}

/// "Delete and keep the values?": the parameter to delete is used. "Delete, keep values"
/// writes its value into every use (one undo step); "Don't delete" keeps all.
pub(crate) fn keeping(ctx: &egui::Context, model: &mut Model) {
    let Some((params, why)) = model.keep_values.clone() else {
        return;
    };
    // Say what uses it, without the command's advice: this dialog offers its own way.
    let used = why.split(" Or delete it").next().unwrap_or(&why);
    let used = used.split(" Change `").next().unwrap_or(used).to_owned();
    let name = params["name"].as_str().unwrap_or_default().to_owned();
    let mut answer = None;
    egui::Modal::new(egui::Id::unique("parameter delete question")).show(ctx, |ui| {
        crate::property::theme::colors(ui.visuals_mut());
        ui.set_max_width(320.0);
        if crate::shortcuts::take_escape(ui) {
            answer = Some(false);
        }
        ui.heading("Delete and keep the values?");
        ui.label(format!(
            "`{name}` is in use: {used} Everything that uses it keeps its value as a number."
        ));
        ui.horizontal_wrapped(|ui| {
            if ui.button("Delete, keep values").clicked() {
                answer = Some(true);
            }
            if ui.button("Don't delete").clicked() {
                answer = Some(false);
            }
        });
    });
    let Some(delete) = answer else {
        return;
    };
    model.keep_values = None;
    if delete {
        let mut params = params;
        params["keep_values"] = json!(true);
        let _ = model.apply(Action::run("parameter.delete", params));
    }
}

/// A value with its unit, as a person reads it.
fn shown(value: &Value, unit: Shown) -> String {
    let Some(number) = value["value"].as_f64() else {
        return String::new();
    };
    // Enough digits to tell values apart, without a tail of zeros.
    let digits = |x: f64| {
        let text = format!("{x:.6}");
        let text = text.trim_end_matches('0').trim_end_matches('.');
        if text == "-0" {
            "0".to_owned()
        } else {
            text.to_owned()
        }
    };
    match value["dimension"].as_str().unwrap_or_default() {
        "angle" => format!("{} deg", digits(number.to_degrees())),
        dimension @ ("length" | "area" | "volume") => {
            let (factor, symbol) = unit.factor(match dimension {
                "length" => "mm",
                "area" => "mm²",
                _ => "mm³",
            });
            format!("{} {symbol}", digits(number / factor))
        }
        "number" => digits(number),
        other => format!("{} ({other})", digits(number)),
    }
}

/// The width below which the table lays each row out again instead of scrolling sideways:
/// name, expression, value and the Delete button side by side.
const WIDE: f32 = 300.0;

/// Whose parameters a section shows, and what is typed and asked for in it.
struct Section<'a> {
    title: &'a str,
    owner: Option<&'a str>,
    typing: &'a mut Typing,
    actions: &'a mut Vec<Action>,
    unit: Shown,
}

impl Section<'_> {
    /// The parameters of `name` for a command, scoped to the owner.
    fn scope(&self, name: &str) -> Value {
        let mut params = json!({"name": name});
        if let Some(owner) = self.owner {
            params["part"] = json!(owner);
        }
        params
    }

    /// The cells of one parameter: name, expression, value, Delete. `narrow` puts value and
    /// Delete on a line of their own under the name and expression.
    fn parameter(&mut self, ui: &mut egui::Ui, parameter: &Value, narrow: bool) {
        let name = parameter["name"].as_str().unwrap_or_default();
        lines(ui, narrow, |ui| self.expression(ui, parameter));
        lines(ui, narrow, |ui| {
            match parameter["error"].as_str() {
                Some(error) => {
                    ui.colored_label(ui.visuals().error_fg_color, "no value")
                        .on_hover_text(error);
                }
                None => {
                    ui.label(shown(&parameter["value"], self.unit));
                }
            }
            let delete = ui
                .small_button("Delete")
                .on_hover_text(format!("Delete {name}"));
            if delete.clicked() {
                self.actions
                    .push(Action::run("parameter.delete", self.scope(name)));
            }
        });
    }

    /// A parameter's name and the field of its expression.
    fn expression(&mut self, ui: &mut egui::Ui, parameter: &Value) {
        let owner = self.owner;
        let owner_id = owner.map(str::to_owned);
        let name = parameter["name"].as_str().unwrap_or_default();
        let expr = parameter["expr"].as_str().unwrap_or_default();
        ui.label(name);
        let mine = self
            .typing
            .expr
            .as_ref()
            .is_some_and(|(o, n, _)| *o == owner_id && n == name);
        let mut text = match &self.typing.expr {
            Some((_, _, text)) if mine => text.clone(),
            _ => expr.to_owned(),
        };
        let field = ui.add_sized(
            [84.0, 20.0],
            egui::TextEdit::singleline(&mut text).id_salt(("expr", owner, name)),
        );
        field.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::TextInput, true, format!("{name} ="))
        });
        if field.lost_focus() {
            // Leaving the field takes the expression, Escape drops it.
            let dropped = ui.input(|input| input.key_pressed(egui::Key::Escape));
            if !dropped && text.trim() != expr && !text.trim().is_empty() {
                let mut params = self.scope(name);
                params["expr"] = json!(text.trim());
                self.actions.push(Action::run("parameter.set", params));
            }
            self.typing.expr = None;
        } else if field.has_focus() {
            self.typing.expr = Some((owner_id, name.to_owned(), text));
        }
    }

    /// The cells of the row that adds a parameter: name, expression, (nothing), Add.
    /// `narrow` puts Add on a line of its own.
    fn adder(&mut self, ui: &mut egui::Ui, parameters: &[Value], narrow: bool) {
        let (title, owner) = (self.title, self.owner);
        let owner_id = owner.map(str::to_owned);
        let typing = &mut *self.typing;
        let position = typing.new.iter().position(|(o, _, _)| *o == owner_id);
        let index = position.unwrap_or_else(|| {
            typing
                .new
                .push((owner_id.clone(), String::new(), String::new()));
            typing.new.len() - 1
        });
        let (_, name, expr) = &mut typing.new[index];
        let mut enter = false;
        lines(ui, narrow, |ui| {
            let named = ui.add_sized(
                [60.0, 20.0],
                egui::TextEdit::singleline(name)
                    .id_salt(("new name", owner))
                    .hint_text("name"),
            );
            named.widget_info(|| {
                let label = format!("New parameter in {title}");
                egui::WidgetInfo::labeled(egui::Role::TextInput, true, label)
            });
            let valued = ui.add_sized(
                [84.0, 20.0],
                egui::TextEdit::singleline(expr)
                    .id_salt(("new expr", owner))
                    .hint_text(default_in("10 mm", self.unit.0)),
            );
            valued.widget_info(|| {
                let label = format!("Its expression in {title}");
                egui::WidgetInfo::labeled(egui::Role::TextInput, true, label)
            });
            enter = valued.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        });
        // Adding is not changing: a name in use is refused, as SolidWorks does.
        let taken = parameters.iter().any(|p| p["name"] == name.trim());
        let ready = !taken && !name.trim().is_empty() && !expr.trim().is_empty();
        let mut add = false;
        lines(ui, narrow, |ui| {
            if !narrow {
                ui.label("");
            }
            add = ui
                .add_enabled(ready, egui::Button::new("Add").small())
                .clicked();
            if taken {
                let why = format!("{} already exists", name.trim());
                ui.colored_label(ui.visuals().error_fg_color, why);
            }
        });
        if ready && (enter || add) {
            let (name, expr) = (name.trim().to_owned(), expr.trim().to_owned());
            typing.new[index].1.clear();
            typing.new[index].2.clear();
            let mut params = self.scope(&name);
            params["expr"] = json!(expr);
            self.actions.push(Action::run("parameter.set", params));
        }
    }
}

/// Draws `cells` on a line of their own if `narrow`, else in the grid row being laid out.
fn lines(ui: &mut egui::Ui, narrow: bool, cells: impl FnOnce(&mut egui::Ui)) {
    if narrow {
        ui.horizontal(cells);
    } else {
        cells(ui);
    }
}

/// One owner's parameters and the row that adds one. Wide enough, they are a grid; narrower,
/// each parameter takes two lines (name and expression; value and Delete), so that nothing is
/// cut off at the side.
fn section(
    ui: &mut egui::Ui,
    title: &str,
    owner: Option<&str>,
    parameters: &[Value],
    typing: &mut Typing,
    actions: &mut Vec<Action>,
    unit: Shown,
) {
    let mut section = Section {
        unit,
        title,
        owner,
        typing,
        actions,
    };
    ui.strong(title);
    if ui.available_width() < WIDE {
        for parameter in parameters {
            section.parameter(ui, parameter, true);
            ui.separator();
        }
        section.adder(ui, parameters, true);
    } else {
        egui::Grid::new(("parameters", owner))
            .num_columns(4)
            .striped(true)
            .show(ui, |ui| {
                for parameter in parameters {
                    section.parameter(ui, parameter, false);
                    ui.end_row();
                }
                section.adder(ui, parameters, false);
                ui.end_row();
            });
    }
    ui.add_space(8.0);
}

/// The sketch dimensions of a part that use other dimensions, as SolidWorks lists them
/// under Equations: `D2@Sketch1 = D1 * 2`, and what that comes to. They are changed in the
/// sketch, where the dimension is.
fn equations(ui: &mut egui::Ui, title: &str, linked: &[Value], unit: Shown) {
    if linked.is_empty() {
        return;
    }
    ui.strong(format!("Equations in {title}"));
    egui::Grid::new(("equations", title))
        .num_columns(2)
        .striped(true)
        .show(ui, |ui| {
            for equation in linked {
                let key = equation["key"].as_str().unwrap_or_default();
                let expr = equation["expr"].as_str().unwrap_or_default();
                ui.label(format!("{key} = {expr}"))
                    .on_hover_text("Change it in the sketch, on the dimension.");
                match equation["error"].as_str() {
                    Some(error) => {
                        ui.colored_label(ui.visuals().error_fg_color, "no value")
                            .on_hover_text(error);
                    }
                    None => {
                        ui.label(shown(&equation["value"], unit));
                    }
                }
                ui.end_row();
            }
        });
    ui.add_space(8.0);
}

/// The panel.
pub fn panel(ui: &mut egui::Ui, model: &mut Model) {
    egui::Frame::NONE.inner_margin(6.0).show(ui, |ui| {
        let Some(tree) = model.tree() else {
            // The feature panel says that nothing is open.
            return;
        };
        let list = |value: &Value| value.as_array().cloned().unwrap_or_default();
        let mut typing = std::mem::take(&mut model.typing);
        let mut actions = Vec::new();
        let unit = Shown(model.length_unit());
        // While a property panel is open the table can be read, not changed.
        if ui.button("Equations…").clicked() {
            model.equations.open = true;
        }
        ui.add_enabled_ui(model.editing.is_none(), |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                let project = list(&tree["parameters"]);
                section(
                    ui,
                    "Project",
                    None,
                    &project,
                    &mut typing,
                    &mut actions,
                    unit,
                );
                for part in list(&tree["parts"]) {
                    let title = part["name"].as_str().unwrap_or_default();
                    let parameters = list(&part["parameters"]);
                    let id = part["id"].as_str();
                    section(ui, title, id, &parameters, &mut typing, &mut actions, unit);
                    equations(ui, title, &list(&part["equations"]), unit);
                }
            });
        });
        model.typing = typing;
        model.pending.extend(actions);
    });
}
