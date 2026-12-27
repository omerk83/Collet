//! The tree of sheets and views, the properties of what is picked, and the toolbar.

use std::collections::BTreeMap;

use collet_app_core::formats::PAPERS;
use collet_app_core::{ORIENTATIONS, PROJECTIONS, Scale, Sheet, View};
use eframe::egui;
use serde_json::{Value, json};

use super::Picked;
use crate::Model;
use crate::property::theme;
use crate::property::widgets::{card, check};

/// Text typed into a box of the Details panel and not taken yet.
#[derive(Debug, Default)]
pub struct Typing(BTreeMap<String, String>);

/// A property's row: its words on the left and the control on the right, as in the
/// design; above each other where the panel has the window's own look.
pub(crate) fn field_row<R>(
    ui: &mut egui::Ui,
    label: &str,
    control: impl FnOnce(&mut egui::Ui, egui::Id) -> R,
) -> R {
    // Side by side where there is room for both; a narrow panel stacks them.
    if !theme::on(ui) || ui.available_width() < 210.0 {
        let label = ui.label(label);
        return control(ui, label.id);
    }
    ui.horizontal(|ui| {
        let width = (ui.available_width() * 0.42).floor();
        let size = egui::vec2(width, theme::HEIGHT);
        let layout = egui::Layout::left_to_right(egui::Align::Center);
        let words = ui
            .allocate_ui_with_layout(size, layout, |ui| {
                ui.set_min_width(width);
                ui.add(egui::Label::new(label).wrap())
            })
            .inner;
        control(ui, words.id)
    })
    .inner
}

/// A one-line box holding `now`. Gives the new text once it is taken (Enter, or a click
/// elsewhere); Escape leaves it as it was.
/// [`line`] for several lines of text, taken when the box is left.
pub(crate) fn lines(
    ui: &mut egui::Ui,
    typing: &mut Typing,
    key: String,
    label: &str,
    now: &str,
    take_focus: bool,
) -> Option<String> {
    let mut text = typing
        .0
        .get(&key)
        .cloned()
        .unwrap_or_else(|| now.to_owned());
    let edit = field_row(ui, label, |ui, label| {
        ui.add(egui::TextEdit::multiline(&mut text).desired_width(f32::INFINITY))
            .labelled_by(label)
    });
    if take_focus {
        // All of it selected, so that typing replaces it.
        edit.request_focus();
        let mut state = egui::TextEdit::load_state(ui.ctx(), edit.id).unwrap_or_default();
        let all = egui::text::CCursorRange::two(
            egui::text::CCursor::new(0),
            egui::text::CCursor::new(text.chars().count()),
        );
        state.cursor.set_char_range(Some(all));
        state.store(ui.ctx(), edit.id);
    }
    if edit.changed() {
        typing.0.insert(key.clone(), text);
    }
    if !edit.lost_focus() {
        return None;
    }
    typing.0.remove(&key).filter(|typed| typed != now)
}

impl Typing {
    /// Keeps what has been typed into the box `key`.
    pub(crate) fn put(&mut self, key: String, text: String) {
        self.0.insert(key, text);
    }

    /// What has been typed into the box `key` and not yet taken.
    pub(crate) fn take(&mut self, key: &str) -> Option<String> {
        self.0.remove(key)
    }
}

pub(crate) fn line(
    ui: &mut egui::Ui,
    typing: &mut Typing,
    key: String,
    label: &str,
    now: &str,
) -> Option<String> {
    hinted(ui, typing, key, label, now, "")
}

/// [`line`] with a `hint` shown while the box is empty.
fn hinted(
    ui: &mut egui::Ui,
    typing: &mut Typing,
    key: String,
    label: &str,
    now: &str,
    hint: &str,
) -> Option<String> {
    let mut text = typing
        .0
        .get(&key)
        .cloned()
        .unwrap_or_else(|| now.to_owned());
    let edit = field_row(ui, label, |ui, label| {
        ui.add(
            egui::TextEdit::singleline(&mut text)
                .hint_text(hint)
                .desired_width(f32::INFINITY),
        )
        .labelled_by(label)
    });
    if edit.changed() {
        typing.0.insert(key.clone(), text.clone());
    }
    if !edit.lost_focus() {
        return None;
    }
    let typed = typing.0.remove(&key)?;
    let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
    (!escape && typed != now).then_some(typed)
}

/// `1:2` or `2:1`, as SolidWorks writes a scale.
fn parse_scale(text: &str) -> Option<Scale> {
    let (a, b) = text.split_once(':')?;
    let scale = Scale(a.trim().parse().ok()?, b.trim().parse().ok()?);
    scale.check().ok()?;
    Some(scale)
}

fn paper_label(name: &str) -> String {
    match PAPERS.iter().find(|p| p.name == name) {
        Some(p) => {
            let standard = if name.starts_with("iso-") {
                "ISO"
            } else {
                "ASME"
            };
            format!("{standard} {} ({} × {} mm)", p.label, p.long, p.short)
        }
        None => name.to_owned(),
    }
}

/// What the status bar says of the sheet shown: paper, projection and scale.
pub(crate) fn status_words(model: &Model) -> Option<[String; 3]> {
    let drawing = model.drawing_document()?;
    let sheet = model.drawing_sheet()?;
    let paper = match PAPERS.iter().find(|p| p.name == sheet.paper) {
        Some(p) if sheet.paper.starts_with("iso-") => format!("ISO {}", p.label),
        Some(p) => format!("ASME {}", p.label),
        None => format!("{} × {} mm", sheet.width, sheet.height),
    };
    let angle = if drawing.projection_on(&sheet.id) == PROJECTIONS[0] {
        "Third angle"
    } else {
        "First angle"
    };
    Some([paper, angle.to_owned(), format!("Scale {}", sheet.scale)])
}

/// The paper's name without its size.
fn paper_short(name: &str) -> String {
    let label = paper_label(name);
    label.split(" (").next().unwrap_or_default().to_owned()
}

fn sheet_details(ui: &mut egui::Ui, model: &mut Model, sheet: &Sheet, projection: &str) {
    let mut asked: Vec<(&str, Value)> = Vec::new();
    let id = &sheet.id;
    card(ui, "Sheet properties", true, |ui| {
        let Some(state) = &mut model.drawing else {
            return;
        };
        if let Some(name) = line(
            ui,
            &mut state.typing,
            format!("{id} name"),
            "Name",
            &sheet.name,
        ) {
            asked.push(("sheet.set", json!({"sheet": id, "name": name})));
        }
        let portrait = sheet.height > sheet.width;
        let mut paper = sheet.paper.clone();
        field_row(ui, "Paper", |ui, label| {
            egui::ComboBox::from_id_salt("sheet paper")
                .width(ui.available_width())
                .selected_text(if ui.available_width() < 200.0 {
                    paper_short(&paper)
                } else {
                    paper_label(&paper)
                })
                .show_ui(ui, |ui| {
                    for p in PAPERS {
                        ui.selectable_value(&mut paper, p.name.to_owned(), paper_label(p.name));
                    }
                })
                .response
                .labelled_by(label);
        });
        if paper != sheet.paper {
            asked.push(("sheet.set", json!({"sheet": id, "paper": paper})));
        }
        let orientations = [("landscape", "Landscape"), ("portrait", "Portrait")];
        let now = if portrait { "portrait" } else { "landscape" };
        if let Some(orientation) = choice(ui, "Orientation", now, &orientations) {
            asked.push((
                "sheet.set",
                json!({"sheet": id, "orientation": orientation}),
            ));
        }
        if let Some(text) = line(
            ui,
            &mut state.typing,
            format!("{id} scale"),
            "Sheet scale",
            &sheet.scale.to_string(),
        ) {
            match parse_scale(&text) {
                Some(scale) => asked.push(("sheet.set", json!({"sheet": id, "scale": scale}))),
                None => {
                    model.notice = Some(crate::actions::Notice {
                        text: format!("`{text}` is not a scale; write it as 1:2"),
                        error: true,
                    });
                }
            }
        }
        let angles: Vec<(&str, &str)> = PROJECTIONS
            .iter()
            .map(|a| {
                let words = if *a == PROJECTIONS[0] {
                    "Third angle"
                } else {
                    "First angle"
                };
                (*a, words)
            })
            .collect();
        if let Some(angle) = choice(ui, "Projection", projection, &angles) {
            asked.push(("sheet.set", json!({"sheet": id, "projection": angle})));
        }
        super::format_edit::chooser(ui, model, sheet);
        if wide_button(ui, "Edit sheet format") {
            model.edit_format();
        }
    });
    tolerances(ui, model);
    let Some(drawing) = model.drawing_document() else {
        return;
    };
    let Some(state) = &mut model.drawing else {
        return;
    };
    card(ui, "Title block", true, |ui| {
        for problem in state.problems().to_vec() {
            ui.colored_label(ui.visuals().error_fg_color, problem);
        }
        let texts = &sheet.sheet_format.texts;
        for text in texts.iter().filter(|t| !t.field.is_empty()) {
            let now = state.filled(&text.field).unwrap_or("").to_owned();
            let (held, hint) = super::fields::open(&drawing, &text.text);
            if let Some(typed) = hinted(
                ui,
                &mut state.typing,
                format!("{id} field {}", text.field),
                &field_label(&text.field),
                &held,
                &hint,
            ) && let Some(command) =
                super::fields::typed(&drawing, id, &text.field, &text.text, &typed)
            {
                asked.push(command);
            }
            if now != held && !now.is_empty() {
                ui.weak(format!("Shows: {now}"));
            }
        }
    });
    for (command, params) in asked {
        model.drawing_command(command, params);
    }
}

/// The general tolerances the title block states, in the units of the model shown.
fn tolerances(ui: &mut egui::Ui, model: &mut Model) {
    let Some(drawing) = model.drawing_document() else {
        return;
    };
    let Some(state) = &mut model.drawing else {
        return;
    };
    let inch = state.filled("units").is_some_and(|u| u.contains("INCH"));
    let mut next = drawing.tolerances.unwrap_or_default();
    let now = next;
    let mut refused = None;
    // The whole title does not fit a narrow panel.
    let tolerances = if ui.available_width() < 180.0 {
        "Tolerances"
    } else {
        "General tolerances"
    };
    card(ui, tolerances, true, |ui| {
        let names = if inch {
            [".X (in)", ".XX (in)", ".XXX (in)"]
        } else {
            ["X (mm)", "X.X (mm)", "X.XX (mm)"]
        };
        let values = if inch { &mut next.inch } else { &mut next.mm };
        let rows = values
            .iter_mut()
            .zip(names)
            .chain([(&mut next.angle, "Angles (degrees)")]);
        for (value, name) in rows {
            let key = format!("{} tolerance {name}", drawing.id);
            let shown = value.to_string();
            if let Some(typed) = line(ui, &mut state.typing, key, name, &shown) {
                match typed.trim().parse::<f64>() {
                    Ok(v) if v > 0.0 && v <= 1000.0 => *value = v,
                    _ => refused = Some(format!("`{typed}` is not a tolerance")),
                }
            }
        }
    });
    if let Some(text) = refused {
        model.notice = Some(crate::actions::Notice { text, error: true });
    }
    if next != now {
        model.drawing_command("drawing.set", json!({"tolerances": next}));
    }
}

/// `drawn_by` is shown as `Drawn by`.
pub(super) fn field_label(field: &str) -> String {
    let mut words = field.replace('_', " ");
    if let Some(first) = words.get(..1).map(str::to_uppercase) {
        words.replace_range(..1, &first);
    }
    words
}

/// What a combo of `(value, label)` pairs is set to, if the person changed it.
pub(crate) fn choice(
    ui: &mut egui::Ui,
    label: &str,
    now: &str,
    all: &[(&str, &str)],
) -> Option<String> {
    let shown = |v: &str| {
        all.iter()
            .find(|(value, _)| *value == v)
            .map_or_else(|| v.to_owned(), |(_, l)| (*l).to_owned())
    };
    let mut next = now.to_owned();
    field_row(ui, label, |ui, words| {
        egui::ComboBox::from_id_salt(label)
            .width(ui.available_width())
            .selected_text(shown(now))
            .show_ui(ui, |ui| {
                for (value, label) in all {
                    ui.selectable_value(&mut next, (*value).to_owned(), *label);
                }
            })
            .response
            .labelled_by(words);
    });
    (next != now).then_some(next)
}

fn view_details(ui: &mut egui::Ui, model: &mut Model, view: &View) {
    let listed = model.drawing_document().is_some_and(|d| {
        let mut tables = d.tables.iter();
        tables.any(|t| t.kind == "bend" && t.view == view.id)
    });
    let Some(state) = &mut model.drawing else {
        return;
    };
    // Read from the model's file once, not at every frame.
    let cached = state.configurations.as_ref();
    if cached.is_none_or(|(of, _)| *of != view.source) {
        let read = model
            .session
            .as_mut()
            .map_or_else(Vec::new, |s| s.drawing_configurations(&view.source));
        state.configurations = Some((view.source.clone(), read));
    }
    let configurations = state
        .configurations
        .as_ref()
        .map_or_else(Vec::new, |c| c.1.clone());
    let id = &view.id;
    let mut asked: Vec<(&str, Value)> = Vec::new();
    let mut refused = None;
    let kind = serde_json::to_value(&view.view).unwrap_or_default();
    card(ui, "View properties", true, |ui| {
        let set = |key: &str, value: Value| ("view.set", json!({"view": id, key: value}));
        if let Some(name) = line(
            ui,
            &mut state.typing,
            format!("{id} name"),
            "Name",
            &view.name,
        ) {
            asked.push(set("name", json!(name)));
        }
        let now = view.scale.map(|s| s.to_string()).unwrap_or_default();
        let label = "View scale (empty: the sheet's)";
        if let Some(text) = line(ui, &mut state.typing, format!("{id} scale"), label, &now) {
            match parse_scale(&text) {
                Some(scale) => asked.push(set("scale", json!(scale))),
                None if text.trim().is_empty() => asked.push(set("scale", Value::Null)),
                None => refused = Some(format!("`{text}` is not a scale; write it as 1:2")),
            }
        }
        let kind = serde_json::to_value(&view.view).unwrap_or_default();
        if kind["kind"] == "named" {
            let now = kind["orientation"].as_str().unwrap_or_default();
            let labels: Vec<String> = ORIENTATIONS.iter().map(|o| field_label(o)).collect();
            let all: Vec<(&str, &str)> = ORIENTATIONS
                .iter()
                .copied()
                .zip(labels.iter().map(String::as_str))
                .collect();
            if let Some(next) = choice(ui, "Orientation", now, &all) {
                asked.push(set("orientation", json!(next)));
            }
        }
        if kind["kind"] == "flat_pattern" {
            let mut flip = kind["flip"] == true;
            if check(ui, &mut flip, "Look from the other side").changed() {
                asked.push(set("flip", json!(flip)));
            }
            // A bend table takes the notes' place.
            let mut notes = kind["notes"] == true;
            ui.add_enabled_ui(!listed, |ui| {
                if ui
                    .scope(|ui| check(ui, &mut notes, "Bend notes"))
                    .inner
                    .on_disabled_hover_text("The bend table lists this view's bends")
                    .changed()
                {
                    asked.push(set("notes", json!(notes)));
                }
            });
            let now = kind["k_factor"]
                .as_f64()
                .map(|k| k.to_string())
                .unwrap_or_default();
            let label = "K-factor (empty: the base flange's)";
            if let Some(text) = line(ui, &mut state.typing, format!("{id} k"), label, &now) {
                match text.trim().parse::<f64>() {
                    Ok(k) => asked.push(set("k_factor", json!(k))),
                    Err(_) if text.trim().is_empty() => asked.push(set("k_factor", Value::Null)),
                    Err(_) => refused = Some(format!("`{text}` is not a K-factor")),
                }
            }
        }
        if kind["kind"] == "auxiliary" {
            let mut flip = kind["flip"] == true;
            if check(ui, &mut flip, "Look from the other side").changed() {
                asked.push(set("flip", json!(flip)));
            }
        }
    });
    let set = |key: &str, value: Value| ("view.set", json!({"view": id, key: value}));
    // A flat pattern has none of these lines.
    if kind["kind"] != "flat_pattern" {
        card(ui, "Display", true, |ui| {
            if let Some(next) = choice(
                ui,
                "Hidden edges",
                &view.display.hidden,
                &[("removed", "Removed"), ("shown", "Shown")],
            ) {
                asked.push(set("display", json!({"hidden": next})));
            }
            if let Some(next) = choice(
                ui,
                "Tangent edges",
                &view.display.tangent,
                &[
                    ("visible", "Visible"),
                    ("phantom", "Phantom"),
                    ("removed", "Removed"),
                ],
            ) {
                asked.push(set("display", json!({"tangent": next})));
            }
            let mut marks = view.display.centre_marks;
            if check(ui, &mut marks, "Centre marks").changed() {
                asked.push(set("display", json!({"centre_marks": marks})));
            }
            let mut lines = view.display.centre_lines;
            if check(ui, &mut lines, "Centre lines").changed() {
                asked.push(set("display", json!({"centre_lines": lines})));
            }
        });
    }
    if !configurations.is_empty() {
        let now = view.source.configuration.as_ref();
        let now = now.map(ToString::to_string).unwrap_or_default();
        let mut all = vec![(String::new(), "Default".to_owned())];
        all.extend(
            configurations
                .iter()
                .map(|(c, name)| (c.to_string(), name.clone())),
        );
        let all: Vec<(&str, &str)> = all.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        if let Some(next) = choice(ui, "Configuration", &now, &all) {
            let next = if next.is_empty() {
                Value::Null
            } else {
                json!(next)
            };
            asked.push(set("configuration", next));
        }
    }
    if let Some(art) = state.views.art.get(id) {
        for problem in art.error.iter().chain(&art.info.missing) {
            ui.colored_label(ui.visuals().error_fg_color, problem);
        }
    }
    let kind = serde_json::to_value(&view.view).unwrap_or_default();
    if matches!(kind["kind"].as_str(), Some("section" | "auxiliary"))
        && ui.button("Flip direction").clicked()
    {
        let flip = !kind["flip"].as_bool().unwrap_or(false);
        asked.push(set("flip", json!(flip)));
    }
    if kind["kind"] == json!("section") {
        let cached = state.components.as_ref();
        if cached.is_none_or(|(of, _)| *of != view.source) {
            let read = model
                .session
                .as_mut()
                .map_or_else(Vec::new, |s| s.drawing_components(&view.source));
            state.components = Some((view.source.clone(), read));
        }
        let components = state.components.as_ref().map_or(&[][..], |c| &c.1);
        if !components.is_empty() {
            ui.label("Leave uncut").on_hover_text(
                "Shown whole in the section, as shafts are. Fasteners and ribs are never cut.",
            );
            let whole: Vec<Value> = kind["uncut"].as_array().cloned().unwrap_or_default();
            for (path, name) in components {
                let path = json!(path);
                let mut on = whole.contains(&path);
                if check(ui, &mut on, name).changed() {
                    let mut next = whole.clone();
                    if on {
                        next.push(path);
                    } else {
                        next.retain(|p| *p != path);
                    }
                    asked.push(set("uncut", json!(next)));
                }
            }
        }
    }
    let of_assembly = view
        .source
        .file
        .as_ref()
        .is_some_and(|f| f.ends_with(".colletasm"));
    if kind["kind"] == json!("named") && of_assembly {
        let mut exploded = view.exploded;
        if check(ui, &mut exploded, "Exploded").changed() {
            asked.push(set("exploded", json!(exploded)));
        }
    }
    if view.crop.is_some() && ui.button("Remove crop").clicked() {
        asked.push(set("crop", Value::Null));
    }
    if !view.breaks.is_empty() && ui.button("Remove breaks").clicked() {
        asked.push(set("breaks", json!([])));
    }
    if !view.broken_out.is_empty() && ui.button("Close broken-out sections").clicked() {
        asked.push(set("broken_out", json!([])));
    }
    ui.separator();
    let remove = ui.button("Delete view").clicked();
    if let Some(text) = refused {
        model.notice = Some(crate::actions::Notice { text, error: true });
    }
    for (command, params) in asked {
        model.drawing_command(command, params);
    }
    if remove {
        model.delete_view(id.clone());
    }
}

/// The Details panel of a drawing, in the look of the feature panels.
pub(crate) fn details(ui: &mut egui::Ui, model: &mut Model) {
    egui::ScrollArea::vertical().show(ui, |ui| {
        theme::pane(ui, |ui| picked_details(ui, model));
    });
}

fn picked_details(ui: &mut egui::Ui, model: &mut Model) {
    let Some(drawing) = model.drawing_document() else {
        return;
    };
    let Some(picked) = model.drawing.as_ref().map(|s| s.picked.clone()) else {
        return;
    };
    match picked {
        Picked::View(id) if drawing.view(&id).is_some() => {
            if let Some(view) = drawing.view(&id) {
                view_details(ui, model, view);
            }
        }
        Picked::Dimension(id) => super::dimension_details::show(ui, model, &drawing, &id),
        Picked::Table(id) => card(ui, "Table", true, |ui| {
            super::tables::table_details(ui, model, &drawing, &id);
        }),
        Picked::Balloon(id) => card(ui, "Balloon", true, |ui| {
            super::tables::balloon_details(ui, model, &id);
        }),
        Picked::Annotation(id) => card(ui, "Annotation", true, |ui| {
            super::annotations::details(ui, model, &drawing, &id);
        }),
        _ => {
            let Some(sheet) = model.drawing_sheet() else {
                return;
            };
            if model.drawing.as_ref().is_some_and(|s| s.format.is_some()) {
                card(ui, "Sheet format", true, |ui| {
                    super::format_edit::details(ui, model, &sheet);
                });
            } else {
                sheet_details(ui, model, &sheet, drawing.projection_on(&sheet.id));
            }
        }
    }
}

/// A button as wide as its card.
fn wide_button(ui: &mut egui::Ui, words: &str) -> bool {
    let width = ui.available_width();
    ui.add(egui::Button::new(words).min_size(egui::vec2(width, theme::HEIGHT)))
        .clicked()
}
