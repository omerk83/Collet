//! Parts lists, hole tables and balloons on the sheet: reading what they say off the window
//! thread, painting them, picking and dragging them, and auto balloon.

use std::rc::Rc;

use collet_app_core::{Drawing, PendingCheck, SheetAnnotation, SheetTables, Suggestions};
use collet_core::{BalloonId, TableId, ViewId};
use eframe::egui::{self, Color32, Rect, Sense, Stroke, Vec2};
use serde_json::{Value, json};

use super::Picked;
use super::canvas::{INK, Map};
use super::dimensions::paint;
use super::views::Mode;
use crate::Model;
use crate::actions::Notice;

/// What was asked about a view, to add at once when it comes.
enum Asked {
    Balloons(PendingCheck<Suggestions>),
    ModelItems(PendingCheck<Value>),
}

/// The tables and balloons of the sheet shown.
#[derive(Default)]
pub(crate) struct Tables {
    /// What `read` was asked for.
    key: String,
    read: Option<Rc<SheetTables>>,
    reading: Option<PendingCheck<SheetTables>>,
    /// Auto balloon or model items under way, and its view.
    suggesting: Option<(Option<ViewId>, Asked)>,
    /// What is being dragged, and how far in millimetres.
    drag: Option<(Picked, [f64; 2])>,
}

impl Tables {
    /// Reads everything again at the next frame.
    pub(crate) fn forget(&mut self) {
        self.key.clear();
    }

    pub(crate) fn read(&self) -> Option<&SheetTables> {
        self.read.as_deref()
    }
}

impl Model {
    /// Asks for what the tables and balloons say when they change, and takes in the answers.
    /// True while some are on their way.
    pub(crate) fn follow_tables(&mut self) -> bool {
        let Some(drawing) = self.drawing_document() else {
            return false;
        };
        let (Some(state), Some(session)) = (&mut self.drawing, &mut self.session) else {
            return false;
        };
        let mut failed = None;
        // What has just come is painted at the next frame.
        let mut came = false;
        if let Some((view, asked)) = &mut state.tables.suggesting {
            let view = view.clone();
            // The command to run and its list, or what to say when there is nothing to add.
            let answer = match asked {
                Asked::Balloons(pending) => pending.poll().map(|answer| {
                    answer.map(|found| {
                        let balloons: Vec<Value> = found
                            .iter()
                            .map(|(anchor, position)| {
                                json!({"anchor": anchor, "position": position})
                            })
                            .collect();
                        (
                            "balloon.add_all",
                            "balloons",
                            balloons,
                            "Every item of the view has a balloon",
                        )
                    })
                }),
                Asked::ModelItems(pending) => pending.poll().map(|answer| {
                    answer.map(|found| {
                        let dimensions = found.as_array().cloned().unwrap_or_default();
                        (
                            "dimension.add_many",
                            "dimensions",
                            dimensions,
                            "There is no model dimension left to add",
                        )
                    })
                }),
            };
            if let Some(answer) = answer {
                state.tables.suggesting = None;
                match answer {
                    Ok((_, _, found, none)) if found.is_empty() => {
                        self.notice = Some(Notice {
                            text: none.to_owned(),
                            error: false,
                        });
                    }
                    Ok((command, list, found, _)) => {
                        // Each model dimension names its own view.
                        let mut params = json!({});
                        if let Some(view) = &view {
                            params["view"] = json!(view);
                        }
                        params[list] = Value::Array(found);
                        self.drawing_command(command, params);
                    }
                    Err(why) => self.problem = Some(why),
                }
                return true;
            }
        }
        if let Some(pending) = &mut state.tables.reading
            && let Some(answer) = pending.poll()
        {
            state.tables.reading = None;
            came = true;
            match answer {
                Ok(read) => state.tables.read = Some(Rc::new(read)),
                Err(why) => failed = Some(why),
            }
        }
        let on: Vec<_> = drawing.views_on(&state.sheet).collect();
        let key = json!([
            state.sheet,
            drawing.tables,
            drawing.balloons,
            // Where the views stand, which balloons and hole tags go by.
            on,
        ])
        .to_string();
        if key != state.tables.key && state.tables.reading.is_none() {
            let any = drawing.tables.iter().any(|t| t.sheet == state.sheet)
                || drawing
                    .balloons
                    .iter()
                    .any(|b| on.iter().any(|v| v.id == b.view));
            if any {
                match session
                    .table_job(&state.doc, Some(&state.sheet))
                    .and_then(|job| session.start_table_job(job))
                {
                    Ok(pending) => {
                        state.tables.key = key;
                        state.tables.reading = pending;
                    }
                    // The kernel is busy: ask at a later frame.
                    Err(why) if why.contains("ask again") => {}
                    Err(why) => {
                        state.tables.key = key;
                        failed = Some(why);
                    }
                }
            } else {
                state.tables.key = key;
                state.tables.read = None;
            }
        }
        if failed.is_some() {
            self.problem = failed;
        }
        let waiting = |s: &Tables| s.reading.is_some() || s.suggesting.is_some();
        came || self.drawing.as_ref().is_some_and(|s| waiting(&s.tables))
    }

    /// Balloons every item of the view picked that has none, as SolidWorks' Auto Balloon.
    pub(crate) fn auto_balloon(&mut self, view: ViewId) {
        let (Some(state), Some(session)) = (&mut self.drawing, &mut self.session) else {
            return;
        };
        if state.tables.suggesting.is_some() {
            return;
        }
        match session.start_suggest_balloons(&state.doc, &view) {
            Ok(Some(pending)) => {
                state.tables.suggesting = Some((Some(view), Asked::Balloons(pending)));
            }
            Ok(None) => {}
            Err(why) => self.problem = Some(why),
        }
    }
}

impl Model {
    /// Adds the model's own dimensions to the view picked, or to all views when none is, as
    /// SolidWorks' Model Items.
    pub(crate) fn model_items(&mut self, view: Option<ViewId>) {
        let (Some(state), Some(session)) = (&mut self.drawing, &mut self.session) else {
            return;
        };
        if state.tables.suggesting.is_some() {
            return;
        }
        match session.start_model_dimensions(&state.doc, view.as_ref()) {
            Ok(Some(pending)) => {
                state.tables.suggesting = Some((view, Asked::ModelItems(pending)));
            }
            Ok(None) => {}
            Err(why) => self.problem = Some(why),
        }
    }
}

/// A rectangle of the sheet, from its top left corner.
fn area(map: &Map, at: [f64; 2], size: [f64; 2]) -> Rect {
    Rect::from_two_pos(
        map.to_screen(at),
        map.to_screen([at[0] + size[0], at[1] - size[1]]),
    )
}

fn kind_name(kind: &str) -> &'static str {
    match kind {
        "bom" => "Parts list",
        "bend" => "Bend table",
        "cut_list" => "Cut list",
        _ => "Hole table",
    }
}

/// Paints the tables and balloons and takes what the mouse does with them.
pub(super) fn show(
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    map: &Map,
    model: &mut Model,
    drawing: &Drawing,
) {
    let Some(state) = &mut model.drawing else {
        return;
    };
    let read = state.tables.read.clone().unwrap_or_default();
    let notes: Vec<SheetAnnotation> = state.dimensions.annotations().to_vec();
    let accent = ui.visuals().selection.bg_fill;
    let idle = state.views.mode == Mode::Idle;
    let mut picked = None;
    let mut moved = None;
    let tables = read.tables.iter().map(|t| {
        let kind = kind_name(&t.kind);
        (
            Picked::Table(t.id.clone()),
            kind.to_owned(),
            &t.items,
            area(map, t.at, t.size),
            t.status == "shown",
            &t.problem,
        )
    });
    let balloons = read.balloons.iter().map(|b| {
        let across = 12.0;
        (
            Picked::Balloon(b.id.clone()),
            format!("Balloon {}", b.item.as_deref().unwrap_or("?")),
            &b.items,
            area(
                map,
                [b.at[0] - across / 2.0, b.at[1] + across / 2.0],
                [across, across],
            ),
            b.status == "shown",
            &b.problem,
        )
    });
    let annotations = notes.iter().map(|a| {
        let (low, high) = a.area;
        (
            Picked::Annotation(a.id.clone()),
            format!("Annotation {}", a.kind),
            &a.items,
            area(map, [low[0], high[1]], [high[0] - low[0], high[1] - low[1]]),
            a.status == "shown",
            &a.problem,
        )
    });
    for (what, name, items, rect, fine, problem) in tables.chain(balloons).chain(annotations) {
        let chosen = state.picked == what;
        let color = if !fine {
            Color32::DARK_RED
        } else if chosen {
            accent
        } else {
            INK
        };
        for item in items {
            paint(ui, painter, map, item, color);
        }
        let sense = if idle {
            Sense::click_and_drag()
        } else {
            Sense::hover()
        };
        let id = ui.scope_id().with((
            "annotation",
            &name,
            rect.min.x.to_bits(),
            rect.min.y.to_bits(),
        ));
        let touch = ui.interact(rect, id, sense);
        touch.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name.clone()));
        if chosen || touch.hovered() {
            painter.rect_stroke(
                rect,
                0.0,
                Stroke::new(1.0, accent),
                egui::StrokeKind::Outside,
            );
        }
        if touch.clicked() || touch.drag_started_by(egui::PointerButton::Primary) {
            picked = Some(what.clone());
        }
        if touch.dragged_by(egui::PointerButton::Primary) {
            let d = touch.drag_delta() / map.zoom;
            let by = match &state.tables.drag {
                Some((was, by)) if *was == what => *by,
                _ => [0.0; 2],
            };
            let by = [by[0] + f64::from(d.x), by[1] - f64::from(d.y)];
            state.tables.drag = Some((what.clone(), by));
        }
        if let Some((was, by)) = &state.tables.drag
            && *was == what
        {
            let to = rect.translate(Vec2::new(by[0] as f32, -by[1] as f32) * map.zoom);
            painter.rect_stroke(to, 0.0, Stroke::new(1.0, accent), egui::StrokeKind::Inside);
            if touch.drag_stopped() {
                moved = state.tables.drag.take();
            }
        }
        if let Some(why) = problem {
            touch.on_hover_text(why);
        }
    }
    if let Some(picked) = picked {
        state.picked = picked;
    }
    let Some((what, by)) = moved else {
        return;
    };
    let to = |p: [f64; 2]| [p[0] + by[0], p[1] + by[1]];
    match what {
        Picked::Table(id) => {
            if let Some(t) = drawing.tables.iter().find(|t| t.id == id) {
                let position = to(t.position);
                model.drawing_command("table.set", json!({"table": id, "position": position}));
            }
        }
        Picked::Balloon(id) => {
            if let Some(b) = drawing.balloons.iter().find(|b| b.id == id) {
                let position = to(b.position);
                model.drawing_command("balloon.set", json!({"balloon": id, "position": position}));
            }
        }
        Picked::Annotation(id) => {
            if let Some(a) = notes.iter().find(|a| a.id == id) {
                // From its view if it has one, else on the sheet.
                let from = a
                    .view
                    .as_ref()
                    .and_then(|v| drawing.view(v))
                    .map_or([0.0, 0.0], |v| v.position);
                let position = to([a.at[0] - from[0], a.at[1] - from[1]]);
                model.drawing_command(
                    "annotation.set",
                    json!({"annotation": id, "position": position}),
                );
            }
        }
        _ => {}
    }
}

/// The properties of the parts list or hole table picked.
pub(super) fn table_details(ui: &mut egui::Ui, model: &mut Model, drawing: &Drawing, id: &TableId) {
    let Some(table) = drawing.tables.iter().find(|t| &t.id == id) else {
        return;
    };
    let problem = model
        .drawing
        .as_ref()
        .and_then(|s| s.tables.read())
        .and_then(|r| r.tables.iter().find(|t| &t.id == id))
        .and_then(|t| t.problem.clone());
    let bom = table.kind == "bom";
    ui.strong(format!("{} properties", kind_name(&table.kind)));
    if let Some(why) = problem {
        ui.colored_label(ui.visuals().error_fg_color, why);
    }
    if bom {
        let now = if table.list.is_empty() {
            "top_level"
        } else {
            &table.list
        };
        let kinds = [
            ("top_level", "Top level only"),
            ("parts_only", "Parts only"),
            ("indented", "Indented"),
        ];
        if let Some(next) = super::tree::choice(ui, "BOM type", now, &kinds) {
            model.drawing_command("table.set", json!({"table": id, "list": next}));
        }
    }
    ui.separator();
    if ui.button("Delete table").clicked() {
        model.drawing_command("table.delete", json!({"table": id}));
    }
}

/// The properties of the balloon picked.
pub(super) fn balloon_details(ui: &mut egui::Ui, model: &mut Model, id: &BalloonId) {
    let read = model
        .drawing
        .as_ref()
        .and_then(|s| s.tables.read())
        .and_then(|r| r.balloons.iter().find(|b| &b.id == id));
    ui.strong("Balloon properties");
    if let Some(balloon) = read {
        ui.label(format!("Item: {}", balloon.item.as_deref().unwrap_or("?")));
        if let Some(why) = &balloon.problem {
            ui.colored_label(ui.visuals().error_fg_color, why);
        }
    }
    ui.separator();
    if ui.button("Delete balloon").clicked() {
        model.drawing_command("balloon.delete", json!({"balloon": id}));
    }
}
