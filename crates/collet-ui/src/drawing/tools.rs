//! The tools that derive a view by drawing on another: section, detail, crop, break and
//! broken-out section, as SolidWorks has them.

use collet_app_core::{Angle, Drawing, section_side};
use collet_core::ViewId;
use eframe::egui::{self, Color32, Pos2, Shape, Stroke};
use serde_json::{Value, json};

use super::State;
use super::canvas::Map;
use super::dimensions::{Pick, highlight, holds, smart_kind};
use super::views::{Mode, Onto, Views};
use crate::Model;

/// A drawing tool part way through: what was clicked so far, in the view's own coordinates.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Tool {
    /// The corners of a cutting line; a half or aligned section takes three.
    Cut {
        turn: Turn,
        on: Option<ViewId>,
        points: Vec<[f64; 2]>,
    },
    /// The cutting line is drawn: the next click places the section.
    Section { from: ViewId, line: Vec<[f64; 2]> },
    /// A circle, centre then rim, for a detail view or a crop.
    Circle {
        crop: bool,
        on: Option<(ViewId, [f64; 2])>,
    },
    /// The circle is drawn: the next click places the detail.
    Detail {
        from: ViewId,
        centre: [f64; 2],
        radius: f64,
    },
    /// The two break lines of a break, upright or level.
    Break {
        upright: bool,
        on: Option<(ViewId, f64)>,
    },
    /// A dimension: the things picked, all on one view. `kind` is `None` for Smart
    /// Dimension, which works out what is meant.
    Dimension {
        kind: Option<&'static str>,
        view: Option<ViewId>,
        picks: Vec<Pick>,
    },
    /// Where a parts list or hole table of `view` goes.
    Table { kind: &'static str, view: ViewId },
    /// A note or symbol of `kind`: what it points at, if anything, then where it goes.
    Mark {
        kind: &'static str,
        on: Option<(ViewId, Pick)>,
    },
    /// A balloon: what it points at, then where it goes.
    Balloon { on: Option<(ViewId, Pick)> },
    /// The outline of a broken-out section.
    Pocket {
        on: Option<ViewId>,
        points: Vec<[f64; 2]>,
    },
}

/// How a cutting line turns.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Turn {
    /// Not at all: a full section.
    Straight,
    /// Once, at a right angle: a half section.
    Square,
    /// Once, by less: an aligned section.
    Angled,
}

impl Tool {
    pub(crate) fn hint(&self) -> &'static str {
        match self {
            Tool::Cut { points, turn, .. } => match (points.len(), turn) {
                (0, _) => "Click where the cutting line starts, on a view. Esc leaves.",
                (1, Turn::Straight) => "Click where the cutting line ends.",
                (1, _) => "Click where the cutting line turns.",
                (_, Turn::Square) => "Click the side the half section is seen from.",
                _ => "Click where the second leg of the line ends.",
            },
            Tool::Section { .. } => "Click where the section goes. Esc leaves.",
            Tool::Circle { on: None, .. } => {
                "Click the middle of the circle, on a view. Esc leaves."
            }
            Tool::Circle { .. } => "Click the edge of the circle.",
            Tool::Detail { .. } => "Click where the detail goes. Esc leaves.",
            Tool::Break { on: None, .. } => "Click where the break starts, on a view. Esc leaves.",
            Tool::Break { .. } => "Click where the break ends.",
            Tool::Dimension { picks, kind, .. } => match (picks.len(), kind) {
                (0, _) => "Click what to dimension on a view. Esc leaves.",
                (1, Some(kind)) if holds(kind) == 2 => "Click the second thing.",
                (1, None) => "Click where the text goes, or a second thing.",
                _ => "Click where the text goes.",
            },
            Tool::Table { .. } => "Click where the top left corner of the table goes. Esc leaves.",
            Tool::Mark { kind, on: None } if super::annotations::needs_anchor(kind) => {
                "Click what it points at. Esc leaves."
            }
            Tool::Mark { on: None, .. } => {
                "Click what it points at, or an empty place of the sheet. Esc leaves."
            }
            Tool::Mark { .. } => "Click where it goes.",
            Tool::Balloon { on: None } => "Click what the balloon points at. Esc leaves.",
            Tool::Balloon { .. } => "Click where the balloon goes.",
            Tool::Pocket { points, .. } if points.len() < 3 => {
                "Click round the area to break out. Esc leaves."
            }
            Tool::Pocket { .. } => "Click the first point, or press Enter, to close the area.",
        }
    }
}

/// A broken-out section waiting for its depth.
pub(crate) struct Depth {
    view: ViewId,
    outline: Vec<[f64; 2]>,
    typed: String,
}

/// The frame of a view on the sheet, from its lines on screen.
fn onto(views: &Views, id: &ViewId) -> Option<Onto> {
    let art = views.art.get(id)?;
    Some(Onto::of(art, art.info.position))
}

/// Where the sheet point `at` is on view `id`, in the view's own coordinates.
fn on_view(views: &Views, id: &ViewId, at: [f64; 2]) -> Option<[f64; 2]> {
    let onto = onto(views, id)?;
    let art = views.art.get(id)?;
    let shown = [
        onto.middle[0] + (at[0] - onto.at[0]) / onto.scale,
        onto.middle[1] + (at[1] - onto.at[1]) / onto.scale,
    ];
    Some(art.info.unplaced(shown))
}

fn screen(views: &Views, map: &Map, id: &ViewId, p: [f64; 2]) -> Option<Pos2> {
    let onto = onto(views, id)?;
    Some(map.to_screen(onto.sheet(views.art.get(id)?.info.placed(p))))
}

/// The view of the sheet under the sheet point `at`.
fn view_at(
    views: &Views,
    drawing: &Drawing,
    state_sheet: &[ViewId],
    at: [f64; 2],
) -> Option<ViewId> {
    state_sheet
        .iter()
        .rev()
        .find(|id| {
            let (Some(art), Some(view)) = (views.art.get(*id), drawing.view(id)) else {
                return false;
            };
            let (low, high) = Views::boxed(art, view.position);
            (low[0]..=high[0]).contains(&at[0]) && (low[1]..=high[1]).contains(&at[1])
        })
        .cloned()
}

/// `p`, level or upright from `from` when it is nearly so.
fn snapped(from: [f64; 2], p: [f64; 2]) -> [f64; 2] {
    let (dx, dy) = (p[0] - from[0], p[1] - from[1]);
    // About five degrees.
    if dy.abs() < 0.09 * dx.abs() {
        [p[0], from[1]]
    } else if dx.abs() < 0.09 * dy.abs() {
        [from[0], p[1]]
    } else {
        p
    }
}

/// The third corner of a half section: square to the first leg, as far as `p` is that way.
fn square(a: [f64; 2], b: [f64; 2], p: [f64; 2]) -> [f64; 2] {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let long = dx.hypot(dy).max(1e-9);
    let n = [-dy / long, dx / long];
    let far = (p[0] - b[0]) * n[0] + (p[1] - b[1]) * n[1];
    [b[0] + n[0] * far, b[1] + n[1] * far]
}

fn angle_of(drawing: &Drawing, sheet: &collet_core::SheetId) -> Angle {
    if drawing.projection_on(sheet) == "first_angle" {
        Angle::First
    } else {
        Angle::Third
    }
}

/// Which side of the line `from`-`to` of view `id` the sheet point `at` is on: true for the
/// other side than the one the command takes by itself.
pub(crate) fn other_side(
    drawing: &Drawing,
    sheet: &collet_core::SheetId,
    parent: [f64; 2],
    from: [f64; 2],
    to: [f64; 2],
    at: [f64; 2],
) -> bool {
    section_side(from, to, false, angle_of(drawing, sheet))
        .is_some_and(|s| (at[0] - parent[0]) * s[0] + (at[1] - parent[1]) * s[1] < 0.0)
}

fn mark(painter: &egui::Painter, path: Vec<Pos2>, color: Color32) {
    painter.add(Shape::line(path, Stroke::new(2.0, color)));
}

/// A circle on screen round `centre` through `rim`.
fn circle(painter: &egui::Painter, centre: Pos2, rim: Pos2, color: Color32) {
    painter.circle_stroke(centre, centre.distance(rim), Stroke::new(2.0, color));
}

/// What a tool does with the pointer at sheet point `at`; `clicked` moves it on.
#[allow(clippy::too_many_arguments)]
pub(crate) fn act(
    ui: &egui::Ui,
    painter: &egui::Painter,
    map: &Map,
    state: &mut State,
    drawing: &Drawing,
    pointer: Pos2,
    clicked: bool,
    ask: &mut Option<(&str, Value)>,
) {
    let Mode::Tool(mut tool) = state.views.mode.clone() else {
        return;
    };
    let accent = ui.visuals().selection.bg_fill;
    let at = map.to_sheet(pointer);
    let shown: Vec<ViewId> = drawing
        .views_on(&state.sheet)
        .map(|v| v.id.clone())
        .collect();
    if let Tool::Dimension { kind, view, picks } = &mut tool {
        dimension(
            painter, map, state, drawing, pointer, clicked, ask, *kind, view, picks, accent,
        );
        state.views.mode = Mode::Tool(tool);
        return;
    }
    let views = &state.views;
    let under = view_at(views, drawing, &shown, at);
    let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
    // The tool is done with: back to picking.
    let mut done = false;
    let mut depth = None;
    match &mut tool {
        Tool::Cut { turn, on, points } => {
            let id = on.clone().or(under);
            let Some(id) = id else {
                return;
            };
            let Some(mut p) = on_view(views, &id, at) else {
                return;
            };
            if let [first] = points[..] {
                p = snapped(first, p);
            } else if let [first, corner] = points[..]
                && *turn == Turn::Square
            {
                p = square(first, corner, p);
            }
            let path: Vec<Pos2> = points
                .iter()
                .chain([&p])
                .filter_map(|q| screen(views, map, &id, *q))
                .collect();
            mark(painter, path, accent);
            if clicked && points.last() != Some(&p) {
                points.push(p);
                *on = Some(id.clone());
                if points.len() == if *turn == Turn::Straight { 2 } else { 3 } {
                    tool = Tool::Section {
                        from: id,
                        line: points.clone(),
                    };
                }
            }
        }
        Tool::Section { from, line } => {
            let Some(parent) = drawing.view(from) else {
                state.views.mode = Mode::Idle;
                return;
            };
            let (a, b) = (line[0], line[1]);
            let level = (a[1] - b[1]).abs() < 1e-9;
            let upright = (a[0] - b[0]).abs() < 1e-9;
            let mut position = [
                if level { parent.position[0] } else { at[0] },
                if upright { parent.position[1] } else { at[1] },
            ];
            // A half section is seen from the side its second leg was drawn to, so it can
            // only be put on the side that goes with that.
            let half = line.get(2).filter(|c| square(a, b, **c) == **c).map(|c| {
                let third = section_side(a, b, false, Angle::Third);
                third.is_some_and(|s| (c[0] - b[0]) * s[0] + (c[1] - b[1]) * s[1] < 0.0)
            });
            if let Some(flip) = half
                && let Some(s) = section_side(a, b, flip, angle_of(drawing, &state.sheet))
            {
                let [x, y] = parent.position;
                let far = (position[0] - x) * s[0] + (position[1] - y) * s[1];
                if far < 0.0 {
                    position = [
                        position[0] - 2.0 * far * s[0],
                        position[1] - 2.0 * far * s[1],
                    ];
                }
            }
            let path: Vec<Pos2> = line
                .iter()
                .filter_map(|q| screen(views, map, from, *q))
                .collect();
            mark(painter, path, accent);
            ghost(painter, map, views, from, position, accent);
            if clicked {
                let flip = half.unwrap_or_else(|| {
                    other_side(drawing, &state.sheet, parent.position, a, b, position)
                });
                *ask = Some((
                    "view.add",
                    json!({"kind": {"kind": "section", "from": from, "line": line,
                                    "flip": flip},
                           "position": position}),
                ));
                done = true;
            }
        }
        Tool::Circle { crop, on } => {
            if let Some((id, centre)) = on.clone() {
                let (Some(p), Some(middle)) =
                    (on_view(views, &id, at), screen(views, map, &id, centre))
                else {
                    return;
                };
                circle(painter, middle, pointer, accent);
                let radius = (p[0] - centre[0]).hypot(p[1] - centre[1]);
                if clicked && radius > 1e-6 {
                    if *crop {
                        *ask = Some((
                            "view.set",
                            json!({"view": id, "crop":
                                   {"shape": "circle", "centre": centre, "radius": radius}}),
                        ));
                        done = true;
                    } else {
                        tool = Tool::Detail {
                            from: id,
                            centre,
                            radius,
                        };
                    }
                }
            } else if clicked
                && let Some(id) = under
                && let Some(centre) = on_view(views, &id, at)
            {
                *on = Some((id, centre));
            }
        }
        Tool::Detail {
            from,
            centre,
            radius,
        } => {
            let rim = [centre[0] + *radius, centre[1]];
            if let (Some(middle), Some(rim)) = (
                screen(views, map, from, *centre),
                screen(views, map, from, rim),
            ) {
                circle(painter, middle, rim, accent);
            }
            painter.circle_stroke(pointer, 20.0, Stroke::new(1.0, accent));
            if clicked {
                *ask = Some((
                    "view.add",
                    json!({"kind": {"kind": "detail", "from": from, "centre": centre,
                                    "radius": radius},
                           "position": at}),
                ));
                done = true;
            }
        }
        Tool::Break { upright, on } => {
            let axis = usize::from(!*upright);
            let id = on.as_ref().map(|o| o.0.clone()).or(under);
            let Some(id) = id else {
                return;
            };
            let Some(p) = on_view(views, &id, at) else {
                return;
            };
            let Some(view) = drawing.view(&id) else {
                return;
            };
            let Some(art) = views.art.get(&id) else {
                return;
            };
            let (low, high) = Views::boxed(art, view.position);
            let line = |painter: &egui::Painter, q: [f64; 2]| {
                if let Some(c) = screen(views, map, &id, q) {
                    let (a, b) = if *upright {
                        let (top, bottom) = (map.to_screen(high).y, map.to_screen(low).y);
                        (egui::pos2(c.x, top), egui::pos2(c.x, bottom))
                    } else {
                        let (left, right) = (map.to_screen(low).x, map.to_screen(high).x);
                        (egui::pos2(left, c.y), egui::pos2(right, c.y))
                    };
                    mark(painter, vec![a, b], accent);
                }
            };
            line(painter, p);
            if let Some((_, first)) = on {
                let mut q = p;
                q[axis] = *first;
                line(painter, q);
                if clicked && (p[axis] - *first).abs() > 1e-6 {
                    let (from, to) = (first.min(p[axis]), first.max(p[axis]));
                    let runs = if *upright { "vertical" } else { "horizontal" };
                    let mut breaks = json!(view.breaks);
                    if let Some(all) = breaks.as_array_mut() {
                        all.push(json!({"runs": runs, "from": from, "to": to}));
                    }
                    *ask = Some(("view.set", json!({"view": id, "breaks": breaks})));
                    done = true;
                }
            } else if clicked {
                *on = Some((id.clone(), p[axis]));
            }
        }
        Tool::Dimension { .. } => return,
        Tool::Table { kind, view } => {
            painter.circle_stroke(pointer, 4.0, Stroke::new(1.0, accent));
            if clicked {
                *ask = Some((
                    "table.add",
                    json!({"kind": kind, "view": view, "position": at}),
                ));
                done = true;
            }
        }
        Tool::Mark { kind, on } => {
            let mut params = super::annotations::new_of(kind, drawing);
            if let Some((id, pick)) = on.clone() {
                highlight(painter, map, &pick, accent);
                painter.circle_stroke(pointer, 4.0, Stroke::new(1.0, accent));
                if clicked && let Some(view) = drawing.view(&id) {
                    params["view"] = json!(id);
                    params["anchor"] = pick.anchor().clone();
                    params["position"] =
                        json!([at[0] - view.position[0], at[1] - view.position[1]]);
                    *ask = Some(("annotation.add", params));
                    done = true;
                }
            } else if let Some((id, pick)) = state.dimensions.under(map, None, pointer) {
                highlight(painter, map, &pick, accent);
                if clicked {
                    *on = Some((id, pick));
                }
            } else if clicked && !super::annotations::needs_anchor(kind) {
                params["position"] = json!(at);
                *ask = Some(("annotation.add", params));
                done = true;
            }
        }
        Tool::Balloon { on } => {
            if let Some((id, pick)) = on.clone() {
                highlight(painter, map, &pick, accent);
                painter.circle_stroke(pointer, 6.0 * map.zoom, Stroke::new(1.0, accent));
                if clicked && let Some(view) = drawing.view(&id) {
                    let position = [at[0] - view.position[0], at[1] - view.position[1]];
                    *ask = Some((
                        "balloon.add",
                        json!({"view": id, "anchor": pick.anchor(), "position": position}),
                    ));
                    // The tool stays on for the next one.
                    *on = None;
                }
            } else if let Some((id, pick)) = state.dimensions.under(map, None, pointer) {
                highlight(painter, map, &pick, accent);
                if clicked {
                    *on = Some((id, pick));
                }
            }
        }
        Tool::Pocket { on, points } => {
            let id = on.clone().or(under);
            let Some(id) = id else {
                return;
            };
            let Some(p) = on_view(views, &id, at) else {
                return;
            };
            let path: Vec<Pos2> = points
                .iter()
                .chain([&p])
                .filter_map(|q| screen(views, map, &id, *q))
                .collect();
            mark(painter, path, accent);
            let back = points
                .first()
                .and_then(|q| screen(views, map, &id, *q))
                .is_some_and(|q| q.distance(pointer) < 8.0);
            if points.len() >= 3 && (enter || (clicked && back)) {
                depth = Some(Depth {
                    view: id,
                    outline: points.clone(),
                    typed: "5".to_owned(),
                });
                done = true;
            } else if clicked && points.last() != Some(&p) {
                points.push(p);
                *on = Some(id);
            }
        }
    }
    state.views.mode = if done { Mode::Idle } else { Mode::Tool(tool) };
    if depth.is_some() {
        state.depth = depth;
    }
}

/// One click of the dimension tool: picking things, then placing the text.
#[allow(clippy::too_many_arguments)]
fn dimension(
    painter: &egui::Painter,
    map: &Map,
    state: &State,
    drawing: &Drawing,
    pointer: Pos2,
    clicked: bool,
    ask: &mut Option<(&str, Value)>,
    kind: Option<&'static str>,
    view: &mut Option<ViewId>,
    picks: &mut Vec<Pick>,
    accent: Color32,
) {
    for pick in picks.iter() {
        highlight(painter, map, pick, accent);
    }
    let room = match kind {
        Some(kind) => picks.len() < holds(kind),
        None => picks.len() < 2,
    };
    let under = room
        .then(|| state.dimensions.under(map, view.as_ref(), pointer))
        .flatten()
        .filter(|(_, p)| picks.iter().all(|had| had.anchor() != p.anchor()));
    if let Some((id, pick)) = under {
        highlight(painter, map, &pick, accent);
        if clicked {
            *view = Some(id);
            picks.push(pick);
        }
        return;
    }
    let Some(id) = view.as_ref() else {
        return;
    };
    let at = map.to_sheet(pointer);
    let made = match kind {
        Some(kind) => (picks.len() == holds(kind)).then_some(kind),
        None => smart_kind(picks, at),
    };
    let (Some(made), Some(found)) = (made, drawing.view(id)) else {
        return;
    };
    painter.circle_stroke(pointer, 6.0, Stroke::new(1.0, accent));
    if clicked {
        let anchors: Vec<&Value> = picks.iter().map(Pick::anchor).collect();
        let position = [at[0] - found.position[0], at[1] - found.position[1]];
        *ask = Some((
            "dimension.add",
            json!({
                "view": id, "kind": made, "anchors": anchors, "position": position,
                "measured": super::dimensions::measured(picks, found.position),
            }),
        ));
        // The tool stays on for the next one, as SolidWorks' does.
        picks.clear();
        *view = None;
    }
}

/// Where a view made from `from` would go, outlined as large as it.
fn ghost(
    painter: &egui::Painter,
    map: &Map,
    views: &Views,
    from: &ViewId,
    position: [f64; 2],
    color: Color32,
) {
    let Some(art) = views.art.get(from) else {
        return;
    };
    let (low, high) = Views::boxed(art, position);
    painter.rect_stroke(
        super::views::outline(map, low, high),
        0.0,
        Stroke::new(1.0, color),
        egui::StrokeKind::Inside,
    );
}

/// Asks the depth of a broken-out section, if one waits for it.
pub(crate) fn show_depth(ctx: &egui::Context, model: &mut Model) {
    let unit = model.length_unit();
    let Some(drawing) = model.drawing_document() else {
        return;
    };
    let Some(state) = &mut model.drawing else {
        return;
    };
    let Some(waiting) = &mut state.depth else {
        return;
    };
    let mut ok = false;
    let modal = egui::Modal::new(egui::Id::unique("collet broken-out depth")).show(ctx, |ui| {
        crate::property::theme::colors(ui.visuals_mut());
        let title = format!("Depth of the broken-out section ({})", unit.symbol());
        let label = ui.label(title);
        ui.text_edit_singleline(&mut waiting.typed)
            .labelled_by(label.id)
            .request_focus();
        ui.horizontal(|ui| {
            ok = ui.button("OK").clicked();
            if ui.button("Cancel").clicked() {
                ui.close();
            }
        });
    });
    ok |= ctx.input(|i| i.key_pressed(egui::Key::Enter));
    let depth = waiting
        .typed
        .trim()
        .trim_end_matches(unit.symbol())
        .trim()
        .parse::<f64>();
    let depth = depth.ok().filter(|d| *d > 0.0 && d.is_finite());
    let depth = depth.map(|d| d * unit.scale());
    if ok && depth.is_none() {
        model.notice = Some(crate::actions::Notice {
            text: format!("The depth is a number of {} more than zero", unit.symbol()),
            error: true,
        });
        return;
    }
    if !ok && !modal.should_close() {
        return;
    }
    let Some(waiting) = state.depth.take() else {
        return;
    };
    let Some((depth, view)) = depth.filter(|_| ok).zip(drawing.view(&waiting.view)) else {
        return;
    };
    let mut pockets = json!(view.broken_out);
    if let Some(all) = pockets.as_array_mut() {
        all.push(json!({"outline": waiting.outline, "depth": depth}));
    }
    model.drawing_command(
        "view.set",
        json!({"view": waiting.view, "broken_out": pockets}),
    );
}
