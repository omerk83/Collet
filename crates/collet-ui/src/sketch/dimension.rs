//! Smart Dimension, the value field of a dimension, and dimensions drawn in the view.
//!
//! A dimension is added with `sketch.add` and changed with `sketch.set_dimension`; the
//! value field takes any expression, parameter names included (`width / 2`). Where a
//! dimension is placed is kept in the file (`"at"`, an offset from its anchor). A driven
//! dimension (`"driven": true`) shows what the sketch measures and is never solved for.

use eframe::egui;
use glam::DVec2;
use serde_json::{Value, json};

use super::equation;
use super::geometry::Shape;
use super::measure::{self, Annotation, Measure};
use super::scale;
use super::{Asking, Contents, Dimensioning, Editor, Menu, Typing};
use crate::Model;
use crate::actions::Action;
use crate::property::widgets;

/// How far, in points, a dimension that nobody placed sits off its geometry.
const GAP: f64 = 22.0;

/// The name of a stored dimension: its `name`, or `D<position>` (counting from 1).
pub fn name_of(item: &Value, position: usize) -> String {
    item["name"]
        .as_str()
        .map_or_else(|| format!("D{}", position + 1), str::to_owned)
}

/// What hovering a dimension tells: its name, and the expression if it is more than a number
/// (`D2 = D1 * 2`, as another expression would write it).
fn hint(item: &Value, position: usize) -> String {
    let name = name_of(item, position);
    match equation_of(item) {
        Some(expr) => format!("{name} = {expr}"),
        None => name,
    }
}

/// The expression of a driving dimension that uses another dimension or a parameter (it is
/// driven by an equation), as typed. `None` for a plain number or a driven dimension.
pub fn equation_of(item: &Value) -> Option<&str> {
    if is_driven(item) {
        return None;
    }
    let expr = item["value"].as_str()?;
    collet_core::Expr::parse(expr)
        .is_ok_and(|e| !e.idents().is_empty())
        .then_some(expr)
}

/// The mark SolidWorks puts before the text of a dimension that an equation drives.
pub const SIGMA: &str = "\u{3a3} ";

/// A dimension as drawn this frame.
pub struct Placed {
    /// Its id.
    pub id: String,
    /// What is drawn.
    pub annotation: Annotation,
    /// Its text.
    pub text: String,
    /// Where its text is on screen, for picking.
    pub rect: egui::Rect,
    /// True for a driven dimension.
    pub driven: bool,
    /// Its name (`D1`) and, if it is not a plain number, its expression, for the hover text.
    pub hint: String,
}

/// Where a stored dimension was placed: the offset from its anchor, if it has one.
pub fn stored_offset(item: &Value) -> Option<DVec2> {
    let at = item.get("at")?.as_array()?;
    Some(DVec2::new(at.first()?.as_f64()?, at.get(1)?.as_f64()?))
}

/// True for a driven dimension.
pub fn is_driven(item: &Value) -> bool {
    item.get("driven").is_some()
}

/// An offset as the file keeps it: hundredths of a millimetre are enough.
fn offset_json(offset: DVec2) -> Value {
    let round = |x: f64| (x * 100.0).round() / 100.0;
    json!([round(offset.x), round(offset.y)])
}

/// The middle of the sketch, which unplaced dimensions keep away from.
fn middle(shapes: &[Shape]) -> DVec2 {
    let points: Vec<DVec2> = shapes.iter().flat_map(|s| s.geom.polyline()).collect();
    if points.is_empty() {
        return DVec2::ZERO;
    }
    points.iter().copied().sum::<DVec2>() / points.len() as f64
}

/// Where the dimension measuring `measure` is placed: as placed by hand (`offset` from its
/// anchor), or by default.
pub fn place(measure: &Measure, offset: Option<DVec2>, shapes: &[Shape], px: f64) -> DVec2 {
    match offset {
        Some(offset) => measure.anchor() + offset,
        None => measure.default_place(GAP * px, middle(shapes)),
    }
}

fn font() -> egui::FontId {
    egui::FontId::proportional(13.0)
}

/// The dimensions of `contents`, measured on `shapes` and laid out for this frame.
pub fn placed(
    ui: &egui::Ui,
    contents: &Contents,
    shapes: &[Shape],
    px: f64,
    unit: collet_core::Unit,
    to_screen: &dyn Fn(DVec2) -> egui::Pos2,
) -> Vec<Placed> {
    let mut placed = Vec::new();
    for (position, item) in contents.dimension_list().iter().enumerate() {
        let (Some(id), Some(measure)) = (item["id"].as_str(), Measure::of(item, shapes)) else {
            continue;
        };
        let at = place(&measure, stored_offset(item), shapes, px);
        let annotation = measure.annotation(at, px);
        let mut text = measure::label(&measure, unit);
        if equation_of(item).is_some() {
            text.insert_str(0, SIGMA);
        }
        let size = ui
            .painter()
            .layout_no_wrap(text.clone(), font(), egui::Color32::WHITE)
            .size();
        let rect = egui::Rect::from_center_size(to_screen(annotation.text_at), size).expand(2.0);
        placed.push(Placed {
            id: id.to_owned(),
            annotation,
            text,
            rect,
            driven: is_driven(item),
            hint: hint(item, position),
        });
    }
    placed
}

/// Draws one dimension. `background` is the view's, behind the text.
pub fn draw(
    painter: &egui::Painter,
    to_screen: &dyn Fn(DVec2) -> egui::Pos2,
    annotation: &Annotation,
    text: &str,
    colour: egui::Color32,
    background: egui::Color32,
) {
    let stroke = egui::Stroke::new(1.0, colour);
    for line in &annotation.lines {
        let points: Vec<egui::Pos2> = line.iter().map(|p| to_screen(*p)).collect();
        painter.add(egui::Shape::line(points, stroke));
    }
    for (tip, along) in &annotation.arrows {
        let tip_on = to_screen(*tip);
        let back = to_screen(*tip - *along);
        let dir = (tip_on - back).normalized();
        if !dir.x.is_finite() {
            continue;
        }
        let side = egui::vec2(-dir.y, dir.x);
        let base = tip_on - dir * 8.0;
        painter.add(egui::Shape::convex_polygon(
            vec![tip_on, base + side * 2.5, base - side * 2.5],
            colour,
            egui::Stroke::NONE,
        ));
    }
    let at = to_screen(annotation.text_at);
    let galley = painter.layout_no_wrap(text.to_owned(), font(), colour);
    let rect = egui::Rect::from_center_size(at, galley.size()).expand(1.5);
    painter.rect_filled(rect, 2.0, background);
    painter.galley(rect.shrink(1.5).min, galley, colour);
}

/// Takes a click of Smart Dimension on `pick` (what is under the pointer, if anything) at
/// sketch point `at`: another pick, or the place of the dimension, which opens its value
/// field.
pub fn click(
    editor: &mut Editor,
    pick: Option<String>,
    at: DVec2,
    shapes: &[Shape],
    unit: collet_core::Unit,
) {
    let Some(dimensioning) = editor.dimensioning.as_mut() else {
        return;
    };
    let picks = &mut dimensioning.picks;
    if let Some(pick) = pick
        && picks.len() < 2
        && !picks.contains(&pick)
    {
        picks.push(pick);
        return;
    }
    if !measure::complete(picks, shapes) {
        return;
    }
    let Some(dimension) = measure::propose(picks, shapes, at, dimensioning.lock) else {
        picks.clear();
        return;
    };
    let Some(measured) = Measure::of(&dimension, shapes) else {
        picks.clear();
        return;
    };
    editor.typing = Some(Typing {
        offset: at - measured.anchor(),
        text: measure::typed(&measured, unit),
        dimension,
        edit: None,
        focused: false,
        caret_at_end: false,
    });
    // The lock was for this dimension only.
    *dimensioning = Dimensioning::default();
}

/// A right-click while a dimension is being placed: it fixes the type the pointer would give
/// it now (aligned, horizontal or vertical), and the next one lets the pointer choose again.
/// Returns what to tell the user, or `None` if nothing was locked or unlocked.
pub fn lock(editor: &mut Editor, at: DVec2, shapes: &[Shape]) -> Option<String> {
    let dimensioning = editor.dimensioning.as_mut()?;
    if dimensioning.lock.take().is_some() {
        return Some("Dimension type unlocked: the pointer chooses it again.".to_owned());
    }
    let Some(orient) = measure::orient_now(&dimensioning.picks, shapes, at) else {
        return Some(
            "This dimension has one type only: there is nothing to lock. Right-click a line, \
             or click two points first."
                .to_owned(),
        );
    };
    dimensioning.lock = Some(orient);
    Some(format!(
        "Dimension type locked: {}. Right-click again to unlock.",
        orient.word()
    ))
}

/// The padlock that follows the pointer while the type of the dimension being placed is
/// locked, with the type's word: the pointer then only places the dimension.
pub fn draw_lock(
    painter: &egui::Painter,
    pointer: egui::Pos2,
    word: &str,
    colour: egui::Color32,
    background: egui::Color32,
) {
    let stroke = egui::Stroke::new(1.5, colour);
    let body = egui::Rect::from_min_size(pointer + egui::vec2(16.0, 18.0), egui::vec2(11.0, 8.0));
    let top = body.center_top();
    // The shackle, a half circle above the body.
    let arc: Vec<egui::Pos2> = (0..=8)
        .map(|i| {
            let a = std::f32::consts::PI * (i as f32) / 8.0;
            top + egui::vec2(-a.cos() * 3.5, -a.sin() * 4.0)
        })
        .collect();
    painter.add(egui::Shape::line(arc, stroke));
    painter.rect_filled(body, 1.5, colour);
    let galley = painter.layout_no_wrap(word.to_owned(), font(), colour);
    let at = body.right_center() + egui::vec2(6.0, -galley.size().y / 2.0);
    let rect = egui::Rect::from_min_size(at, galley.size()).expand(2.0);
    painter.rect_filled(rect, 2.0, background);
    painter.galley(at, galley, colour);
}

/// Opens the value field on the stored dimension `id` (a double-click on it, or "Edit value").
/// A driven dimension has no value to change.
pub fn edit(editor: &mut Editor, contents: &Contents, id: &str, px: f64) {
    let Some(item) = contents.dimension_list().iter().find(|d| d["id"] == id) else {
        return;
    };
    if is_driven(item) {
        return;
    }
    let Some(measured) = Measure::of(item, &contents.shapes) else {
        return;
    };
    let mut dimension = item.clone();
    if let Some(map) = dimension.as_object_mut() {
        map.remove("id");
        map.remove("value");
        map.remove("at");
    }
    editor.typing = Some(Typing {
        offset: stored_offset(item)
            .unwrap_or_else(|| place(&measured, None, &contents.shapes, px) - measured.anchor()),
        text: item["value"].as_str().unwrap_or_default().to_owned(),
        dimension,
        edit: Some(id.to_owned()),
        focused: false,
        caret_at_end: false,
    });
}

/// The value field, at `pos` on screen. Enter or OK adds or changes the dimension; Cancel
/// (or Escape) closes it.
pub fn value_field(ui: &egui::Ui, model: &mut Model, pos: egui::Pos2) {
    // The name the dimension has or will get, shown under the field.
    let names = super::contents(model).map(|c| {
        let list = c.dimension_list();
        let all: Vec<String> = list
            .iter()
            .enumerate()
            .map(|(i, d)| name_of(d, i))
            .collect();
        (
            list.iter()
                .map(|d| d["id"].as_str().map(str::to_owned))
                .collect::<Vec<_>>(),
            all,
        )
    });
    // What the dropdown of an equation lists: this sketch's dimensions, and (once the word
    // typed has an `@`) those of the sketches before it.
    let (own_list, other_list) = equation_candidates(model);
    // A dimension that exists can get a value of its own in a configuration; a new one is
    // in all of them.
    let choice = model
        .sketch
        .editor
        .as_ref()
        .filter(|e| e.typing.as_ref().is_some_and(|t| t.edit.is_some()))
        .map(|e| e.part.clone())
        .and_then(|part| crate::configurations::choice(model, &part));
    let Some(typing) = model.sketch.editor.as_mut().and_then(|e| e.typing.as_mut()) else {
        return;
    };
    let name = names.map(|(ids, all)| match &typing.edit {
        Some(edit) => ids
            .iter()
            .position(|id| id.as_deref() == Some(edit))
            .map(|i| all[i].clone())
            .unwrap_or_default(),
        None => (1..)
            .map(|n| format!("D{n}"))
            .find(|n| !all.contains(n))
            .unwrap_or_default(),
    });
    let mut done = None;
    egui::Area::new(egui::Id::unique("sketch dimension value"))
        .fixed_pos(pos + egui::vec2(12.0, 12.0))
        .order(egui::Order::Foreground)
        .show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                crate::property::theme::set(ui, true);
                crate::property::theme::apply(ui);
                ui.set_max_width(220.0);
                let label = ui.label("Dimension value");
                let mut output = egui::TextEdit::singleline(&mut typing.text)
                    .desired_width(140.0)
                    .id(egui::Id::unique("sketch dimension field"))
                    .show(ui);
                let field = egui::Response::clone(&output.response).labelled_by(label.id);
                if !typing.focused {
                    // The field opens with its text selected: typing replaces it. After a
                    // click on another dimension it continues where the name was put.
                    field.request_focus();
                    let range = if typing.caret_at_end {
                        let end = typing.text.chars().count();
                        egui::text::CCursorRange::one(egui::text::CCursor::new(end))
                    } else {
                        egui::text::CCursorRange::select_all_str(&typing.text)
                    };
                    output.state.cursor.set_char_range(Some(range));
                    output.state.store(ui.ctx(), field.id);
                    typing.focused = true;
                    typing.caret_at_end = false;
                }
                if equation::is_equation(&typing.text) {
                    let shown = equation::matching(&typing.text, &own_list, &other_list);
                    if shown.is_empty() {
                        ui.weak("No dimension matches. Type D1@Sketch1 for another sketch.");
                    }
                    for candidate in shown.into_iter().take(8) {
                        let label = format!("{}  =  {}", candidate.name, candidate.value);
                        if ui.selectable_label(false, label).clicked() {
                            typing.text = equation::complete(&typing.text, &candidate.name);
                            typing.focused = false;
                            typing.caret_at_end = true;
                        }
                    }
                } else if typing.text.trim().is_empty() {
                    ui.weak("Type a value, or = to start an equation.");
                }
                if let Some(name) = &name {
                    ui.weak(format!("{name}. Click another dimension to use its value."));
                }
                if let Some(choice) = choice {
                    crate::configurations::show_for_sketch(ui, &mut model.configurations, choice);
                }
                let entered = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                ui.horizontal_wrapped(|ui| {
                    if widgets::mark(ui, true, "OK", true, 24.0) || entered {
                        done = Some(true);
                    }
                    if widgets::mark(ui, false, "Cancel", true, 24.0) {
                        done = Some(false);
                    }
                });
                crate::property::theme::set(ui, false);
            });
        });
    match done {
        Some(true) => commit(model),
        Some(false) => {
            if let Some(editor) = &mut model.sketch.editor {
                editor.typing = None;
            }
        }
        None => {}
    }
}

/// The dimensions an equation may use: those of the sketch being edited (not the one being
/// typed, not driven ones) and those of the sketches before it in the part, as `D1@Sketch1`.
fn equation_candidates(model: &mut Model) -> (Vec<equation::Candidate>, Vec<equation::Candidate>) {
    let Some(contents) = super::contents(model) else {
        return Default::default();
    };
    let Some(editor) = model.sketch.editor.as_ref() else {
        return Default::default();
    };
    let skip = editor.typing.as_ref().and_then(|t| t.edit.clone());
    let (part, current) = (editor.part.clone(), editor.sketch.clone());
    let own = equation::candidates(&contents.dimensions, skip.as_deref(), None);
    let mut other = Vec::new();
    let earlier: Vec<(String, String)> = model
        .display
        .as_ref()
        .and_then(|d| d.report["parts"].as_array())
        .and_then(|parts| parts.iter().find(|p| p["id"] == part))
        .and_then(|p| p["features"].as_array())
        .map(|features| {
            features
                .iter()
                .take_while(|f| f["id"] != current.as_str())
                .filter(|f| f.get("sketch").is_some())
                .filter_map(|f| {
                    Some((f["id"].as_str()?.to_owned(), f["name"].as_str()?.to_owned()))
                })
                .collect()
        })
        .unwrap_or_default();
    for (id, name) in earlier {
        let params = crate::configurations::get_params(model, &part, &id);
        let stored = model.session.as_mut().and_then(|s| {
            s.run(collet_app_core::Actor::User, "feature.get", params)
                .ok()
        });
        if let Some(stored) = stored {
            other.extend(equation::candidates(
                &stored["definition"]["dimensions"],
                None,
                Some(&name),
            ));
        }
    }
    (own, other)
}

/// A click on dimension `id` while a value is being typed: its name goes into the text, so
/// that this dimension follows it (`D2 = D1 * 2`). A value that is only a number is replaced
/// by the name; anything else is continued with it. A driven dimension has no value to use,
/// and a dimension cannot use itself.
pub fn insert_name(editor: &mut Editor, contents: &Contents, id: &str) -> Option<String> {
    let typing = editor.typing.as_mut()?;
    if typing.edit.as_deref() == Some(id) {
        return None;
    }
    let position = contents
        .dimension_list()
        .iter()
        .position(|d| d["id"] == id)?;
    let item = &contents.dimension_list()[position];
    if is_driven(item) {
        return Some(
            "A driven dimension only shows a measurement: it cannot be used in an equation."
                .to_owned(),
        );
    }
    let name = name_of(item, position);
    let text = typing.text.trim_start_matches('=').trim().to_owned();
    let literal = collet_core::Expr::parse(&text).is_ok_and(|e| e.idents().is_empty());
    let ends_in_word = text
        .chars()
        .last()
        .is_some_and(|c| c.is_alphanumeric() || c == '_');
    typing.text = if literal || text.is_empty() {
        name
    } else if ends_in_word {
        // `D1-20`, then a click on D2: the word being typed is replaced, not run on.
        equation::complete(&text, &name)
    } else {
        format!("{text}{name}")
    };
    typing.focused = false;
    typing.caret_at_end = true;
    None
}

/// Gives dimension `id` of the open sketch a new value, in the configurations chosen if the
/// part has any.
fn set_value(model: &mut Model, id: &str, value: &str) -> bool {
    let Some(editor) = &model.sketch.editor else {
        return false;
    };
    let (part, sketch) = (editor.part.clone(), editor.sketch.clone());
    let Some(choice) = crate::configurations::sketch_choice(model, &part) else {
        let params = json!({"id": id, "value": value});
        return model
            .sketch_command("sketch.set_dimension", params)
            .is_some();
    };
    let mut params = json!({"part": part, "id": sketch, "dimensions": {id: value}});
    choice.write(&mut params);
    model
        .apply(crate::actions::Action::run("feature.edit", params))
        .is_ok()
}

/// Adds or changes the dimension of the value field. A value that is not one leaves the field
/// open, with a message that says what to type.
fn commit(model: &mut Model) {
    let Some((text, edit)) = model
        .sketch
        .editor
        .as_ref()
        .and_then(|e| e.typing.as_ref())
        .map(|t| (t.text.clone(), t.edit.clone()))
    else {
        return;
    };
    let own = super::contents(model).map(|c| {
        let list = c.dimension_list();
        let names: Vec<String> = list
            .iter()
            .enumerate()
            .map(|(i, d)| name_of(d, i))
            .collect();
        match &edit {
            Some(id) => list
                .iter()
                .position(|d| d["id"] == *id)
                .map(|i| names[i].clone()),
            None => Some(equation::next_name(&names)),
        }
        .unwrap_or_default()
    });
    let own = own.unwrap_or_default();
    // SolidWorks users type `=` before an equation, or `D2 = D1-10`.
    let checked = equation::normalize(&text, &own).and_then(|value| {
        collet_core::Expr::parse(&value)
            .map(|_| value.clone())
            .map_err(|e| equation::explain(&value, &e.to_string()))
    });
    let value = match checked {
        Ok(value) => value,
        Err(message) => {
            model.say(message, true);
            return;
        }
    };
    // An angle between two lines is at most half a turn; a larger number would be shown as
    // another angle from the one typed.
    let angle = model.sketch.editor.as_ref().is_some_and(|e| {
        e.typing
            .as_ref()
            .is_some_and(|t| t.dimension.get("angle").is_some())
    });
    let number = value.trim_end_matches("deg").trim().parse::<f64>();
    if angle && number.is_ok_and(|v| !(0.0..=180.0).contains(&v)) {
        model.say("An angle between two lines is from 0 to 180 degrees.", true);
        return;
    }
    let Some(typing) = model.sketch.editor.as_mut().and_then(|e| e.typing.take()) else {
        return;
    };
    let broken_before = broken(model);
    match &typing.edit {
        Some(id) => {
            if set_value(model, id, &value) {
                refuse_bad_value(model, typing.clone(), broken_before);
            }
        }
        None => {
            let mut dimension = typing.dimension.clone();
            dimension["at"] = offset_json(typing.offset);
            let mut with_value = dimension.clone();
            with_value["value"] = Value::String(value);
            // The first dimension of a sketch brings the rest to its size, in the same step.
            let moved = scale::to_first(model, &dimension, &with_value["value"]);
            let scaled = !moved.is_empty();
            let added = model.sketch_command(
                "sketch.add",
                json!({ "dimensions": [with_value], "moved": moved }),
            );
            if scaled && added.is_some() {
                model.sketch.fit = true;
            }
            let Some(id) = added
                .as_ref()
                .and_then(|a| a["dimensions"][0].as_str())
                .map(str::to_owned)
            else {
                return;
            };
            if refuse_bad_value(model, typing, broken_before) {
                return;
            }
            // A dimension the sketch cannot meet, or has no use for, may be made driven.
            if over_defines(model, &id)
                && let Some(editor) = &mut model.sketch.editor
            {
                editor.asking = Some(Asking { dimension, id });
            }
        }
    }
}

/// Why the open sketch does not build, if it does not.
fn broken(model: &mut Model) -> Option<String> {
    let contents = super::contents(model)?;
    (contents.definition == super::Definition::Over).then(|| contents.message.unwrap_or_default())
}

/// Takes a value back if the sketch cannot be built with it at all (zero or negative, a
/// name that does not exist), opens its field again and says why. A value that merely
/// disagrees with the rest is over-defining, which is for the user to settle. True if the
/// value was refused.
fn refuse_bad_value(model: &mut Model, typing: Typing, broken_before: Option<String>) -> bool {
    let Some(why) = broken(model) else {
        return false;
    };
    if broken_before.is_some() || why.contains("cannot be") {
        return false;
    }
    let why = crate::names::readable(model, &why);
    if model.apply(Action::Undo).is_err() {
        return false;
    }
    if let Some(editor) = &mut model.sketch.editor {
        editor.typing = Some(Typing {
            focused: false,
            ..typing
        });
    }
    model.say(why, true);
    true
}

/// True if dimension `id`, just added, over-defines the sketch: it contradicts what is
/// there, or adds nothing to it.
fn over_defines(model: &mut Model, id: &str) -> bool {
    let Some(contents) = super::contents(model) else {
        return false;
    };
    let message = contents.message.unwrap_or_default();
    contents.definition == super::Definition::Over
        || (message.contains(&format!("`{id}`")) && message.contains("adds nothing"))
}

/// "Make this dimension driven?", as SolidWorks asks when a dimension would over-define.
/// "Make driven" takes the dimension back and puts it in again as a driven one (one step in
/// the history); "Leave over-defined" keeps it as it is.
pub fn asking(ui: &egui::Ui, model: &mut Model) {
    let Some(asking) = model.sketch.editor.as_ref().and_then(|e| e.asking.clone()) else {
        return;
    };
    // Undone or removed meanwhile: nothing to ask about.
    let present = super::contents(model)
        .is_some_and(|c| c.dimension_list().iter().any(|d| d["id"] == asking.id));
    if !present {
        if let Some(editor) = &mut model.sketch.editor {
            editor.asking = None;
        }
        return;
    }
    let mut answer = None;
    egui::Area::new(egui::Id::unique("sketch dimension question"))
        .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 48.0))
        .order(egui::Order::Foreground)
        .show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_max_width(300.0);
                ui.strong("Make this dimension driven?");
                ui.label(
                    "It would over-define the sketch. A driven dimension shows the \
                     measured value and does not drive the sketch.",
                );
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Make driven").clicked() {
                        answer = Some(true);
                    }
                    if ui.button("Leave over-defined").clicked() {
                        answer = Some(false);
                    }
                });
            });
        });
    let Some(driven) = answer else {
        return;
    };
    if let Some(editor) = &mut model.sketch.editor {
        editor.asking = None;
    }
    if driven && model.apply(Action::Undo).is_ok() {
        let mut dimension = asking.dimension;
        dimension["driven"] = json!(true);
        model.sketch_command("sketch.add", json!({ "dimensions": [dimension] }));
    }
}

/// "Delete and keep the values?": the dimensions to delete are used by equations. "Delete,
/// keep values" turns those equations into numbers (one undo step); "Don't delete" keeps all.
pub fn freezing(ui: &egui::Ui, model: &mut Model) {
    let Some(freezing) = model
        .sketch
        .editor
        .as_ref()
        .and_then(|e| e.freezing.clone())
    else {
        return;
    };
    // Say which dimension is used by what, without the command's advice.
    let used = freezing
        .message
        .split(';')
        .next()
        .unwrap_or(&freezing.message)
        .to_owned();
    let mut answer = None;
    egui::Area::new(egui::Id::unique("sketch dimension delete question"))
        .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 48.0))
        .order(egui::Order::Foreground)
        .show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_max_width(320.0);
                ui.strong("Delete and keep the values?");
                ui.label(format!(
                    "{used}. The equations that use it keep its value as a number."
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
        });
    let Some(delete) = answer else {
        return;
    };
    if let Some(editor) = &mut model.sketch.editor {
        editor.freezing = None;
    }
    if delete {
        model.sketch_command(
            "sketch.remove",
            json!({"ids": freezing.ids, "freeze_equations": true}),
        );
    }
}

/// Makes the stored dimension `id` driven, or driving again with the value it now measures.
pub fn set_driven(model: &mut Model, contents: &Contents, id: &str, driven: bool) {
    let mut params = json!({"id": id, "driven": driven});
    if !driven
        && let Some(item) = contents.dimension_list().iter().find(|d| d["id"] == id)
        && let Some(measured) = Measure::of(item, &contents.shapes)
    {
        params["value"] = json!(measure::typed(&measured, model.length_unit()));
    }
    model.sketch_command("sketch.set_dimension", params);
}

/// The menu of a dimension, opened by a right-click on it.
pub fn menu(ui: &egui::Ui, model: &mut Model, px: f64) {
    let Some(Menu { id, pos }) = model.sketch.editor.as_ref().and_then(|e| e.menu.clone()) else {
        return;
    };
    let Some(contents) = super::contents(model) else {
        return;
    };
    let Some(item) = contents.dimension_list().iter().find(|d| d["id"] == id) else {
        if let Some(editor) = &mut model.sketch.editor {
            editor.menu = None;
        }
        return;
    };
    let driven = is_driven(item);
    let mut chosen = None;
    let area = egui::Area::new(egui::Id::unique("sketch dimension menu"))
        .fixed_pos(pos)
        .order(egui::Order::Foreground)
        .show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                if ui
                    .add_enabled(!driven, egui::Button::new("Edit value"))
                    .clicked()
                {
                    chosen = Some(0);
                }
                if ui.selectable_label(driven, "Driven").clicked() {
                    chosen = Some(1);
                }
            });
        });
    // A click anywhere else closes it.
    let outside = ui.input(|i| i.pointer.any_pressed())
        && !area.response.contains_pointer()
        && ui.input(|i| i.pointer.primary_pressed());
    if chosen.is_none() && !outside {
        return;
    }
    if let Some(editor) = &mut model.sketch.editor {
        editor.menu = None;
    }
    match chosen {
        Some(0) => {
            if let Some(editor) = &mut model.sketch.editor {
                edit(editor, &contents, &id, px);
            }
        }
        Some(1) => set_driven(model, &contents, &id, !driven),
        _ => {}
    }
}

/// The left pane's part for a selected dimension: its value in a field (Enter changes it)
/// and the Driven switch.
pub fn panel(ui: &mut egui::Ui, model: &mut Model, contents: &Contents, selected: &[String]) {
    let Some(item) = selected
        .iter()
        .find_map(|id| contents.dimension_list().iter().find(|d| d["id"] == *id))
    else {
        return;
    };
    let Some(id) = item["id"].as_str() else {
        return;
    };
    let driven = is_driven(item);
    let stored = item["value"].as_str().unwrap_or_default().to_owned();
    let measured = Measure::of(item, &contents.shapes);
    ui.add_space(4.0);
    if driven {
        let shown = measured
            .as_ref()
            .map(|m| measure::label(m, model.length_unit()))
            .unwrap_or_default();
        ui.label(format!("Measured value: {shown}"));
    } else if let Some(editor) = &mut model.sketch.editor {
        let editing = editor
            .value_edit
            .get_or_insert_with(|| (id.to_owned(), stored.clone()));
        if editing.0 != id {
            *editing = (id.to_owned(), stored.clone());
        }
        let label = ui.label("Value");
        let response = ui
            .add(egui::TextEdit::singleline(&mut editing.1).desired_width(140.0))
            .labelled_by(label.id);
        let entered = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let text = editing.1.trim().to_owned();
        if entered && !text.is_empty() && text != stored {
            let position = contents
                .dimension_list()
                .iter()
                .position(|d| d["id"] == id)
                .unwrap_or_default();
            let own = name_of(item, position);
            let checked = equation::normalize(&text, &own).and_then(|value| {
                collet_core::Expr::parse(&value)
                    .map(|_| value.clone())
                    .map_err(|e| equation::explain(&value, &e.to_string()))
            });
            match checked {
                Ok(value) => {
                    model.sketch_command("sketch.set_dimension", json!({"id": id, "value": value}));
                }
                Err(message) => model.say(message, true),
            }
        } else if !response.has_focus() {
            // Not being typed in: show what is stored, however it was changed.
            editor.value_edit = None;
        }
    }
    if let Some(expr) = equation_of(item) {
        ui.weak(format!(
            "{SIGMA}Driven by an equation: {expr}. Type a number to make it a plain value."
        ));
    }
    if !driven && let Some(editor) = &mut model.sketch.editor {
        let position = contents
            .dimension_list()
            .iter()
            .position(|d| d["id"] == id)
            .unwrap_or_default();
        let stored = name_of(item, position);
        let editing = editor
            .name_edit
            .get_or_insert_with(|| (id.to_owned(), stored.clone()));
        if editing.0 != id {
            *editing = (id.to_owned(), stored.clone());
        }
        let label = ui.label("Name");
        let response = ui
            .add(egui::TextEdit::singleline(&mut editing.1).desired_width(140.0))
            .labelled_by(label.id)
            .on_hover_text("Other dimensions use it: D1, or D1@Sketch1 from another sketch");
        let entered = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let text = editing.1.trim().to_owned();
        if entered && !text.is_empty() && text != stored {
            model.sketch_command("sketch.set_dimension", json!({"id": id, "name": text}));
        } else if response.lost_focus() {
            editor.name_edit = None;
        }
    }
    let mut now = driven;
    if ui.checkbox(&mut now, "Driven").clicked() {
        set_driven(model, contents, id, now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_driving_dimension_that_uses_a_name_is_an_equation() {
        let plain = json!({"value": "30 mm"});
        let linked = json!({"value": "D1 / 2"});
        let driven = json!({"driven": true, "value": "D1 / 2"});
        assert_eq!(equation_of(&plain), None);
        assert_eq!(equation_of(&linked), Some("D1 / 2"));
        assert_eq!(equation_of(&driven), None);
        assert_eq!(hint(&linked, 1), "D2 = D1 / 2");
    }
}
