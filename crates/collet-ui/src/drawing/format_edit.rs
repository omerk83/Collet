//! Edit Sheet Format, as SolidWorks has it: the border, title block and notes of a sheet are
//! edited on the sheet itself, with the views out of the way, and saved as a format file to
//! use again.
//!
//! Every change is one `sheet.set_format` command, so undo takes it back.

use std::path::Path;

use collet_app_core::presets::{self, DrawingPresets, FormatFile};
use collet_app_core::{Sheet, SheetFormat, SheetLine, SheetText, formats};
use eframe::egui::{self, Align2, FontId, Pos2, Rect, Sense, Stroke, Vec2};
use serde_json::json;

use super::canvas::{INK, Map, write};
use super::tree::{choice, line};
use crate::Model;
use crate::actions::Notice;

/// Moves and new points land on this grid, millimetres.
const GRID: f64 = 0.5;
/// The narrowest a picture is dragged to, millimetres.
const MIN_PICTURE: f64 = 5.0;
/// How near, in points, the pointer must be to a line or one of its ends.
const NEAR: f32 = 6.0;
/// The most a note added here is tall or a line long, millimetres.
const NEW_HEIGHT: f64 = 3.0;

/// What a text can be linked to, as the title block fills it in.
const LINKS: [(&str, &str); 13] = [
    ("$PRPSHEET:\"Description\"", "Model property"),
    ("$PRP:\"DrawnBy\"", "Drawing property"),
    ("$NAME", "Model name"),
    ("$MATERIAL", "Material"),
    ("$MASS", "Weight"),
    ("$SCALE", "Sheet scale"),
    ("$SIZE", "Paper size"),
    ("$SHEET OF $SHEETS", "Sheet number"),
    ("$UNITS", "Units"),
    ("$TOL1", "Tolerance, one decimal less"),
    ("$TOL2", "Tolerance, middle"),
    ("$TOL3", "Tolerance, finest"),
    ("$TOLANGLE", "Angle tolerance"),
];

/// What is picked while the format is edited: an index into its texts or lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Item {
    Text(usize),
    Line(usize),
    Picture(usize),
}

/// What of a line, or a picture, a drag holds: `To` is a picture's upper-right corner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Grip {
    Whole,
    From,
    To,
}

/// What the next click on the sheet adds.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) enum Adding {
    #[default]
    Nothing,
    Note,
    /// A line, once its first end is placed.
    Line(Option<[f64; 2]>),
}

/// The sheet format being edited.
#[derive(Debug, Default)]
pub(crate) struct FormatEdit {
    pub(crate) picked: Option<Item>,
    pub(crate) adding: Adding,
    /// The item being dragged, and how far in millimetres.
    drag: Option<(Item, Grip, [f64; 2])>,
    /// The note just added: its text box takes the typing.
    focus: bool,
}

fn snap(v: f64) -> f64 {
    (v / GRID).round() * GRID
}

fn snapped(p: [f64; 2]) -> [f64; 2] {
    [snap(p[0]), snap(p[1])]
}

/// `p`, moved onto the end of a line of `format` near it (`near` in millimetres).
fn onto_end(format: &SheetFormat, but: Option<usize>, p: [f64; 2], near: f64) -> [f64; 2] {
    format
        .lines
        .iter()
        .enumerate()
        .filter(|(i, _)| Some(*i) != but)
        .flat_map(|(_, l)| [l.from, l.to])
        .map(|end| ((end[0] - p[0]).hypot(end[1] - p[1]), end))
        .filter(|(far, _)| *far <= near)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map_or_else(|| snapped(p), |(_, end)| end)
}

/// The second end of a line from `from`: level or upright when it is nearly so.
fn straightened(from: [f64; 2], to: [f64; 2], near: f64) -> [f64; 2] {
    if (to[0] - from[0]).abs() <= near {
        [from[0], to[1]]
    } else if (to[1] - from[1]).abs() <= near {
        [to[0], from[1]]
    } else {
        to
    }
}

/// `format` with `item` moved by `by`; `near` is the reach of a line's ends.
fn moved(format: &SheetFormat, item: Item, grip: Grip, by: [f64; 2], near: f64) -> SheetFormat {
    let mut next = format.clone();
    let shift = |p: [f64; 2]| [p[0] + by[0], p[1] + by[1]];
    match item {
        Item::Picture(i) => {
            if let Some(p) = next.pictures.get_mut(i) {
                if grip == Grip::To {
                    // Keeps its shape: the corner follows whichever way was dragged more.
                    let wider = by[0].max(by[1] * p.width / p.height);
                    let width = snap(p.width + wider).max(MIN_PICTURE);
                    p.height *= width / p.width;
                    p.width = width;
                } else {
                    p.at = snapped(shift(p.at));
                }
            }
        }
        Item::Text(i) => {
            if let Some(text) = next.texts.get_mut(i) {
                text.at = snapped(shift(text.at));
            }
        }
        Item::Line(i) => {
            if let Some(l) = next.lines.get_mut(i) {
                match grip {
                    Grip::Whole => {
                        // Both ends by the same, so the line keeps its length and lean.
                        let by = snapped(by);
                        l.from = [l.from[0] + by[0], l.from[1] + by[1]];
                        l.to = [l.to[0] + by[0], l.to[1] + by[1]];
                    }
                    Grip::From => {
                        let to = onto_end(format, Some(i), shift(l.from), near);
                        l.from = straightened(l.to, to, near);
                    }
                    Grip::To => {
                        let to = onto_end(format, Some(i), shift(l.to), near);
                        l.to = straightened(l.from, to, near);
                    }
                }
            }
        }
    }
    next
}

/// The line under `pointer`, its ends before its middle.
fn line_under(format: &SheetFormat, map: &Map, pointer: Pos2) -> Option<(usize, Grip)> {
    let ends = format.lines.iter().enumerate().flat_map(|(i, l)| {
        [(i, Grip::From, l.from), (i, Grip::To, l.to)]
            .map(|(i, g, p)| (map.to_screen(p).distance(pointer), i, g))
    });
    let middles = format.lines.iter().enumerate().map(|(i, l)| {
        let far = super::views::from_segment(pointer, map.to_screen(l.from), map.to_screen(l.to));
        (far, i, Grip::Whole)
    });
    let nearest = |all: &mut dyn Iterator<Item = (f32, usize, Grip)>| {
        all.filter(|c| c.0 <= NEAR)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|c| (c.1, c.2))
    };
    nearest(&mut { ends }).or_else(|| nearest(&mut { middles }))
}

/// A field name no text of `format` has.
fn free_field(format: &SheetFormat) -> String {
    (1..)
        .map(|n| format!("note_{n}"))
        .find(|name| format.texts.iter().all(|t| &t.field != name))
        .unwrap_or_default()
}

/// Gives a text that links to something a field: only fields are filled in.
fn linked(format: &mut SheetFormat, at: usize) {
    let name = free_field(format);
    if let Some(text) = format.texts.get_mut(at)
        && text.field.is_empty()
        && text.text.contains('$')
    {
        text.field = name;
    }
}

impl Model {
    /// Starts editing the format of the sheet shown.
    pub(crate) fn edit_format(&mut self) {
        if let Some(state) = &mut self.drawing {
            state.format = Some(FormatEdit::default());
            state.picked = super::Picked::Sheet;
            state.editing = None;
            state.views.mode = super::views::Mode::Idle;
        }
    }

    /// Leaves Edit Sheet Format.
    pub(crate) fn exit_format(&mut self) {
        if let Some(state) = &mut self.drawing {
            state.format = None;
        }
    }

    /// Picks the picture about to be added.
    pub(super) fn picked_new_picture(&mut self, at: usize) {
        if let Some(edit) = self.drawing.as_mut().and_then(|s| s.format.as_mut()) {
            edit.picked = Some(Item::Picture(at));
            edit.adding = Adding::Nothing;
        }
    }

    /// Queues the sheet format `next` for the sheet shown.
    pub(super) fn set_format(&mut self, next: &SheetFormat) {
        let sheet = self.drawing.as_ref().map(|s| s.sheet.clone());
        self.drawing_command(
            "sheet.set_format",
            json!({"sheet": sheet, "sheet_format": next}),
        );
    }

    /// Deletes what is picked of the format.
    pub(crate) fn delete_format_item(&mut self) {
        let Some(mut next) = self.drawing_sheet().map(|s| s.sheet_format.clone()) else {
            return;
        };
        let Some(edit) = self.drawing.as_mut().and_then(|s| s.format.as_mut()) else {
            return;
        };
        match edit.picked.take() {
            Some(Item::Text(i)) if i < next.texts.len() => {
                next.texts.remove(i);
            }
            Some(Item::Line(i)) if i < next.lines.len() => {
                next.lines.remove(i);
            }
            Some(Item::Picture(i)) if i < next.pictures.len() => {
                next.pictures.remove(i);
            }
            _ => return,
        }
        self.set_format(&next);
    }

    /// Takes the saved format `file` for the sheet shown, with the paper it was drawn on.
    pub(crate) fn apply_format(&mut self, file: &FormatFile) {
        let sheet = self.drawing.as_ref().map(|s| s.sheet.clone());
        let way = if file.portrait {
            "portrait"
        } else {
            "landscape"
        };
        self.drawing_command(
            "sheet.set_format",
            json!({"sheet": sheet, "sheet_format": file.sheet_format,
                   "paper": file.paper, "orientation": way}),
        );
    }

    fn said(&mut self, text: String, error: bool) {
        self.notice = Some(Notice { text, error });
    }
}

/// Draws the format as it is written, links and all, and takes what the mouse does to it.
pub(crate) fn show(
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    map: &Map,
    model: &mut Model,
    sheet: &Sheet,
    canvas: &egui::Response,
) {
    let Some(state) = model.drawing.as_mut() else {
        return;
    };
    let textures = &mut state.pictures;
    let Some(edit) = state.format.as_mut() else {
        return;
    };
    let near = f64::from(NEAR / map.zoom);
    let accent = ui.visuals().selection.bg_fill;
    let typing = ui.ctx().egui_wants_keyboard_input();
    let format = match edit.drag {
        Some((item, grip, by)) => moved(&sheet.sheet_format, item, grip, by, near),
        None => sheet.sheet_format.clone(),
    };
    let idle = edit.adding == Adding::Nothing;
    let mut over_widget = false;
    let mut picked = None;
    let mut dragged = None;
    let mut dropped = false;
    let sense = if idle {
        Sense::click_and_drag()
    } else {
        Sense::hover()
    };
    // Under the lines and texts, as they print; a text over a picture takes the click.
    for (i, p) in format.pictures.iter().enumerate() {
        super::pictures::paint(ui.ctx(), painter, map, p, textures);
        let rect = super::pictures::rect(map, p);
        let touch = ui.interact(rect, ui.scope_id().with(("format picture", i)), sense);
        touch.widget_info(|| {
            let name = format!("Picture {}", i + 1);
            egui::WidgetInfo::labeled(egui::Role::Button, true, name)
        });
        over_widget |= touch.hovered();
        let chosen = edit.picked == Some(Item::Picture(i));
        if chosen || (idle && touch.hovered()) {
            painter.rect_stroke(
                rect,
                0.0,
                Stroke::new(1.0, accent),
                egui::StrokeKind::Outside,
            );
        }
        if touch.clicked() || touch.drag_started_by(egui::PointerButton::Primary) {
            picked = Some(Some(Item::Picture(i)));
        }
        if touch.dragged_by(egui::PointerButton::Primary) {
            dragged = Some((Item::Picture(i), Grip::Whole, touch.drag_delta()));
        }
        dropped |= touch.drag_stopped();
        if chosen && idle {
            let corner = Rect::from_center_size(rect.right_top(), Vec2::splat(2.0 * NEAR));
            let handle = ui.interact(corner, ui.scope_id().with(("resize", i)), sense);
            handle.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Button, true, "Resize picture")
            });
            over_widget |= handle.hovered();
            painter.circle_filled(rect.right_top(), 4.0, accent);
            if handle.dragged_by(egui::PointerButton::Primary) {
                dragged = Some((Item::Picture(i), Grip::To, handle.drag_delta()));
            }
            dropped |= handle.drag_stopped();
        }
    }
    for (i, l) in format.lines.iter().enumerate() {
        let width = if l.thick { 0.7 } else { 0.25 };
        let picked = edit.picked == Some(Item::Line(i));
        let colour = if picked { accent } else { INK };
        let ends = [map.to_screen(l.from), map.to_screen(l.to)];
        painter.line_segment(ends, Stroke::new((width * map.zoom).max(1.0), colour));
        if picked {
            for end in ends {
                painter.circle_filled(end, 3.5, accent);
            }
        }
    }
    for (i, text) in format.texts.iter().enumerate() {
        let shown = if text.text.is_empty() {
            // An empty field can still be picked and filled.
            format!("<{}>", text.field)
        } else {
            text.text.clone()
        };
        let written = write(ui, painter, map, text, &shown);
        let base = map.to_screen(text.at);
        let rect = written.unwrap_or_else(|| Rect::from_min_size(base, Vec2::splat(6.0)));
        let touch = ui.interact(rect, ui.scope_id().with(("format text", i)), sense);
        touch.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Text {shown}"))
        });
        over_widget |= touch.hovered();
        if edit.picked == Some(Item::Text(i)) || (idle && touch.hovered()) {
            painter.rect_stroke(
                rect,
                0.0,
                Stroke::new(1.0, accent),
                egui::StrokeKind::Outside,
            );
        }
        if touch.clicked() || touch.drag_started_by(egui::PointerButton::Primary) {
            picked = Some(Some(Item::Text(i)));
        }
        if touch.dragged_by(egui::PointerButton::Primary) {
            dragged = Some((Item::Text(i), Grip::Whole, touch.drag_delta()));
        }
        dropped |= touch.drag_stopped();
    }
    let pointer = ui
        .input(|i| i.pointer.hover_pos())
        .filter(|p| canvas.rect.contains(*p));
    let mut command = None;
    match edit.adding {
        Adding::Nothing => {
            // A line across a picture can still be picked.
            let on_line = pointer.is_some_and(|p| line_under(&format, map, p).is_some());
            if !over_widget || on_line {
                let origin = ui.input(|i| i.pointer.press_origin());
                if canvas.drag_started_by(egui::PointerButton::Primary)
                    && let Some((i, grip)) =
                        origin.and_then(|p| line_under(&sheet.sheet_format, map, p))
                {
                    edit.drag = Some((Item::Line(i), grip, [0.0; 2]));
                    picked = Some(Some(Item::Line(i)));
                }
                if canvas.clicked()
                    && let Some(p) = canvas.interact_pointer_pos()
                {
                    picked = Some(line_under(&format, map, p).map(|(i, _)| Item::Line(i)));
                }
            }
            if canvas.dragged_by(egui::PointerButton::Primary)
                && let Some((item @ Item::Line(_), grip, _)) = edit.drag
            {
                dragged = Some((item, grip, canvas.drag_delta()));
            }
            dropped |= canvas.drag_stopped();
        }
        Adding::Note => {
            if let Some(p) = pointer
                && canvas.clicked()
            {
                let mut next = sheet.sheet_format.clone();
                next.texts.push(SheetText {
                    field: String::new(),
                    at: snapped(map.to_sheet(p)),
                    height: NEW_HEIGHT,
                    centred: false,
                    width: 0.0,
                    text: "Note".to_owned(),
                    extra: Default::default(),
                });
                picked = Some(Some(Item::Text(next.texts.len() - 1)));
                edit.adding = Adding::Nothing;
                edit.focus = true;
                command = Some(next);
            }
        }
        Adding::Line(first) => {
            if let Some(p) = pointer {
                let at = onto_end(&sheet.sheet_format, None, map.to_sheet(p), near);
                let at = first.map_or(at, |from| straightened(from, at, near));
                painter.circle_stroke(map.to_screen(at), 3.5, Stroke::new(1.0, accent));
                if let Some(from) = first {
                    painter.line_segment(
                        [map.to_screen(from), map.to_screen(at)],
                        Stroke::new(1.0, accent),
                    );
                }
                if canvas.clicked() {
                    match first {
                        None => edit.adding = Adding::Line(Some(at)),
                        Some(from) if from != at => {
                            let mut next = sheet.sheet_format.clone();
                            next.lines.push(SheetLine {
                                from,
                                to: at,
                                thick: false,
                                extra: Default::default(),
                            });
                            picked = Some(Some(Item::Line(next.lines.len() - 1)));
                            edit.adding = Adding::Nothing;
                            command = Some(next);
                        }
                        Some(_) => {}
                    }
                }
            }
        }
    }
    if let Some((item, grip, delta)) = dragged {
        let by = match edit.drag {
            Some((was, _, by)) if was == item => by,
            _ => [0.0; 2],
        };
        let d = delta / map.zoom;
        edit.drag = Some((item, grip, [by[0] + f64::from(d.x), by[1] - f64::from(d.y)]));
    }
    if let Some(picked) = picked {
        edit.picked = picked;
    }
    if !typing && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        if edit.adding != Adding::Nothing {
            edit.adding = Adding::Nothing;
        } else {
            edit.picked = None;
        }
        edit.drag = None;
    }
    if dropped && let Some((item, grip, by)) = edit.drag.take() {
        let next = moved(&sheet.sheet_format, item, grip, by, near);
        if next != sheet.sheet_format {
            command = Some(next);
        }
    }
    let hint = match edit.adding {
        Adding::Nothing => {
            "Editing the sheet format. Drag text, lines and pictures; Delete removes."
        }
        Adding::Note => "Click where the note goes. Esc leaves.",
        Adding::Line(None) => "Click where the line starts. Esc leaves.",
        Adding::Line(Some(_)) => "Click where the line ends. Esc leaves.",
    };
    painter.text(
        canvas.rect.left_top() + Vec2::splat(8.0),
        Align2::LEFT_TOP,
        hint,
        FontId::proportional(13.0),
        ui.visuals().strong_text_color(),
    );
    if let Some(next) = command {
        model.set_format(&next);
    }
}

/// The tools above the panels while the format is edited.
pub(crate) fn ribbon(ui: &mut egui::Ui, model: &mut Model, large: bool) {
    let Some(edit) = model.drawing.as_mut().and_then(|s| s.format.as_mut()) else {
        return;
    };
    let tool = |ui: &mut egui::Ui, named: (&str, &str), on: bool, enabled: bool, hint: &str| {
        super::toolbar::button(ui, large, named, on, enabled, (hint, "")).clicked()
    };
    let adding_note = matches!(edit.adding, Adding::Note);
    let hint = "Click on the sheet where the note goes";
    if tool(ui, ("Add note", "note"), adding_note, true, hint) {
        edit.adding = Adding::Note;
    }
    let adding_line = matches!(edit.adding, Adding::Line(_));
    let hint = "Click where the line starts, then where it ends";
    if tool(ui, ("Add line", "line"), adding_line, true, hint) {
        edit.adding = Adding::Line(None);
    }
    let hint = "A PNG or JPEG file, such as a logo";
    let add_picture = tool(ui, ("Add picture…", "picture"), false, true, hint);
    let picked = edit.picked.is_some();
    if tool(ui, ("Delete", "delete"), false, picked, "") {
        model.delete_format_item();
    }
    ui.separator();
    if tool(ui, ("Exit sheet format", "exit-sketch"), false, true, "") {
        model.exit_format();
    }
    if add_picture {
        model.pending.push(crate::actions::Action::ChoosePicture);
    }
}

/// A number typed into a box; `None` until it is taken, or if it is not one.
fn number(ui: &mut egui::Ui, model: &mut Model, key: &str, label: &str, now: f64) -> Option<f64> {
    let state = model.drawing.as_mut()?;
    let typed = line(
        ui,
        &mut state.typing,
        key.to_owned(),
        label,
        &now.to_string(),
    )?;
    let read = typed.trim().parse::<f64>().ok().filter(|v| v.is_finite());
    if read.is_none() {
        model.said(format!("`{typed}` is not a number"), true);
    }
    read
}

fn text_details(ui: &mut egui::Ui, model: &mut Model, format: &SheetFormat, at: usize) {
    let Some(text) = format.texts.get(at) else {
        return;
    };
    let Some(state) = model.drawing.as_mut() else {
        return;
    };
    let focus = state
        .format
        .as_mut()
        .is_some_and(|e| std::mem::take(&mut e.focus));
    let key = format!("{} format text {at}", state.sheet);
    let mut next = format.clone();
    ui.strong("Note");
    {
        let label = ui.label("Text");
        let id = ui.scope_id().with((&key, "text"));
        let held = state.typing.take(&format!("{key} text"));
        let mut words = held.unwrap_or_else(|| text.text.clone());
        let edit = ui
            .add(
                egui::TextEdit::singleline(&mut words)
                    .id(id)
                    .desired_width(f32::INFINITY),
            )
            .labelled_by(label.id);
        if focus {
            edit.request_focus();
        }
        if edit.lost_focus() {
            let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
            if !escape && words != text.text {
                next.texts[at].text = words;
                linked(&mut next, at);
            }
        } else if words != text.text {
            state.typing.put(format!("{key} text"), words);
        }
    }
    let links: Vec<(&str, &str)> = std::iter::once(("", "Choose…")).chain(LINKS).collect();
    if let Some(link) = choice(ui, "Insert link", "", &links) {
        let words = &mut next.texts[at].text;
        if words == "Note" {
            words.clear();
        }
        words.push_str(&link);
        linked(&mut next, at);
    }
    if let Some(v) = number(
        ui,
        model,
        &format!("{key} height"),
        "Height (mm)",
        text.height,
    ) {
        next.texts[at].height = v;
    }
    let label = "Widest (mm, 0 for no limit)";
    if let Some(v) = number(ui, model, &format!("{key} width"), label, text.width) {
        next.texts[at].width = v;
    }
    let mut centred = text.centred;
    if ui.checkbox(&mut centred, "Centred").changed() {
        next.texts[at].centred = centred;
    }
    if let Some(state) = model.drawing.as_mut()
        && let Some(name) = line(
            ui,
            &mut state.typing,
            format!("{key} field"),
            "Field name (empty for fixed text)",
            &text.field,
        )
    {
        next.texts[at].field = name.trim().to_owned();
    }
    if next != *format {
        model.set_format(&next);
    }
}

fn line_details(ui: &mut egui::Ui, model: &mut Model, format: &SheetFormat, at: usize) {
    let Some(l) = format.lines.get(at) else {
        return;
    };
    let Some(sheet) = model.drawing.as_ref().map(|s| s.sheet.clone()) else {
        return;
    };
    let mut next = format.clone();
    ui.strong("Line");
    let mut thick = l.thick;
    if ui.checkbox(&mut thick, "Thick").changed() {
        next.lines[at].thick = thick;
    }
    for (label, end, axis) in [
        ("Start X (mm)", 0, 0),
        ("Start Y (mm)", 0, 1),
        ("End X (mm)", 1, 0),
        ("End Y (mm)", 1, 1),
    ] {
        let now = [l.from, l.to][end][axis];
        if let Some(v) = number(ui, model, &format!("{sheet} line {at} {label}"), label, now) {
            let line = &mut next.lines[at];
            let p = if end == 0 {
                &mut line.from
            } else {
                &mut line.to
            };
            p[axis] = v;
        }
    }
    if next != *format {
        model.set_format(&next);
    }
}

/// Whether the format of `sheet` is still the built-in one of its paper, whatever its
/// fields say.
fn standard(sheet: &Sheet) -> bool {
    let without = |mut format: SheetFormat| {
        for text in format.texts.iter_mut().filter(|t| !t.field.is_empty()) {
            text.text.clear();
        }
        format
    };
    let built = formats::built_in(&sheet.paper, sheet.width, sheet.height);
    without(built) == without(sheet.sheet_format.clone())
}

fn picture_details(ui: &mut egui::Ui, model: &mut Model, format: &SheetFormat, at: usize) {
    let Some(p) = format.pictures.get(at) else {
        return;
    };
    let Some(sheet) = model.drawing.as_ref().map(|s| s.sheet.clone()) else {
        return;
    };
    let mut next = format.clone();
    ui.strong("Picture");
    let key = format!("{sheet} picture {at}");
    if let Some(v) = number(ui, model, &format!("{key} width"), "Width (mm)", p.width) {
        if v > 0.0 {
            let changed = &mut next.pictures[at];
            changed.height *= v / changed.width;
            changed.width = v;
        } else {
            model.said("A width is above 0".to_owned(), true);
        }
    }
    ui.label(format!("Height {:.1} mm, in the picture's shape", p.height));
    for (label, axis) in [("Left edge X (mm)", 0), ("Bottom edge Y (mm)", 1)] {
        if let Some(v) = number(ui, model, &format!("{key} {label}"), label, p.at[axis]) {
            next.pictures[at].at[axis] = v;
        }
    }
    if next != *format {
        model.set_format(&next);
    }
}

/// The saved formats to choose from, `standard` first. What is chosen is applied.
pub(crate) fn chooser(ui: &mut egui::Ui, model: &mut Model, sheet: &Sheet) {
    let Some(folder) = model.config.clone() else {
        return;
    };
    let saved = presets::saved_formats(&folder);
    let name = &sheet.sheet_format.name;
    // A format of its own that is neither: named, so that "Standard" can take it back.
    let now = if saved.contains(name) {
        name.clone()
    } else if standard(sheet) {
        String::new()
    } else {
        "\u{1}".to_owned()
    };
    let mut all = vec![("", "Standard")];
    all.extend(saved.iter().map(|n| (n.as_str(), n.as_str())));
    let own = if formats::paper_named(name).is_some() {
        "Edited".to_owned()
    } else {
        name.clone()
    };
    if now == "\u{1}" {
        all.push(("\u{1}", own.as_str()));
    }
    let Some(next) = choice(ui, "Sheet format", &now, &all) else {
        return;
    };
    if next.is_empty() {
        let id = sheet.id.clone();
        model.drawing_command("sheet.set_format", json!({"sheet": id}));
        return;
    }
    match presets::load_format(&folder, &next) {
        Ok(file) => model.apply_format(&file),
        Err(e) => model.said(e, true),
    }
}

fn file_of(sheet: &Sheet) -> FormatFile {
    FormatFile {
        collet_sheet_format: 1,
        paper: sheet.paper.clone(),
        portrait: sheet.height > sheet.width,
        sheet_format: sheet.sheet_format.clone(),
    }
}

/// Saves the format of `sheet` as `name`, and has the sheet say so.
fn save(model: &mut Model, folder: &Path, sheet: &Sheet, name: &str) {
    let name = name.trim();
    if let Err(e) = presets::save_format(folder, name, &file_of(sheet)) {
        model.said(e, true);
        return;
    }
    if sheet.sheet_format.name != name {
        let mut next = sheet.sheet_format.clone();
        next.name = name.to_owned();
        model.set_format(&next);
    }
    model.said(format!("Saved the sheet format {name}"), false);
}

/// The Details panel while the format is edited.
pub(crate) fn details(ui: &mut egui::Ui, model: &mut Model, sheet: &Sheet) {
    let picked = model
        .drawing
        .as_ref()
        .and_then(|s| s.format.as_ref())
        .and_then(|e| e.picked);
    match picked {
        Some(Item::Text(at)) => text_details(ui, model, &sheet.sheet_format, at),
        Some(Item::Line(at)) => line_details(ui, model, &sheet.sheet_format, at),
        Some(Item::Picture(at)) => picture_details(ui, model, &sheet.sheet_format, at),
        None => {
            ui.strong("Sheet format");
            ui.label("Click a text, line or picture to change it.");
        }
    }
    ui.separator();
    chooser(ui, model, sheet);
    let Some(folder) = model.config.clone() else {
        return;
    };
    let Some(state) = model.drawing.as_mut() else {
        return;
    };
    let key = "format name".to_owned();
    let held = state.typing.take(&key);
    let own = &sheet.sheet_format.name;
    let mut name = held.unwrap_or_else(|| {
        if presets::good_format_name(own).is_ok() {
            own.clone()
        } else {
            String::new()
        }
    });
    let label = ui.label("Save format as");
    ui.add(egui::TextEdit::singleline(&mut name).desired_width(f32::INFINITY))
        .labelled_by(label.id);
    state.typing.put(key, name.clone());
    let mut use_new = false;
    ui.horizontal_wrapped(|ui| {
        if ui.button("Save format").clicked() {
            save(model, &folder, sheet, &name);
        }
        use_new = ui
            .button("Use for new drawings")
            .on_hover_text("Saves it, and new drawings start with it")
            .clicked();
    });
    if use_new {
        save(model, &folder, sheet, &name);
        if presets::good_format_name(name.trim()).is_ok() {
            let mut kept = DrawingPresets::load(&folder);
            kept.sheet_format = name.trim().to_owned();
            if let Err(e) = kept.save(&folder) {
                model.said(e.to_string(), true);
            }
        }
    }
    if ui.button("Exit sheet format").clicked() {
        model.exit_format();
    }
}
