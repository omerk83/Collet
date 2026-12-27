//! The views on the sheet: asking for their lines, drawing them, and placing, moving and
//! deleting them by mouse.

use std::collections::BTreeMap;
use std::sync::Arc;

use collet_app_core::{
    Arrow, Drawing, Drawn, FlatCurve, ProjectedView, SheetViewInfo, Style, View, view_options,
};
use collet_core::ViewId;
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Shape, Stroke};
use serde_json::{Value, json};

use super::Picked;
use super::canvas::{INK, Map};
use super::tools::{self, Tool};
use crate::Model;

/// The box of a view with no lines yet, in millimetres.
const EMPTY: [f64; 2] = [30.0, 30.0];

/// What the window holds of one view.
pub(crate) struct Art {
    pub(crate) info: SheetViewInfo,
    pub(crate) view: Option<Arc<ProjectedView>>,
    pub(crate) drawn: Option<Drawn>,
    pub(crate) error: Option<String>,
}

/// What the next click on the sheet does.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) enum Mode {
    /// Picks and drags.
    #[default]
    Idle,
    /// Places the front, top and right views.
    Standard,
    /// Placing the flat pattern of the sheet metal part.
    FlatPattern,
    /// Places a view looking from a named side.
    Named(&'static str),
    /// Places a view folded out of `from`, on the side the pointer is.
    Projected(ViewId),
    /// Picks the edge of `from` to look square at.
    Edge(ViewId),
    /// Places the view that looks square at the edge picked.
    Auxiliary(ViewId, Value, [[f64; 2]; 2]),
    /// A tool drawing on a view.
    Tool(Tool),
}

impl Mode {
    /// What to tell the person while it lasts.
    pub(crate) fn hint(&self) -> Option<&'static str> {
        Some(match self {
            Mode::Idle => return None,
            Mode::Standard => "Click where the front view goes. Esc leaves.",
            Mode::Named(_) => "Click where the view goes. Esc leaves.",
            Mode::FlatPattern => "Click where the flat pattern goes. Esc leaves.",
            Mode::Projected(_) => "Move to a side of the view and click. Esc leaves.",
            Mode::Edge(_) => "Click a straight edge of the view. Esc leaves.",
            Mode::Auxiliary(..) => "Click where the new view goes, square to the edge. Esc leaves.",
            Mode::Tool(tool) => tool.hint(),
        })
    }
}

/// The views of the sheet shown.
#[derive(Default)]
pub(crate) struct Views {
    pub(crate) art: BTreeMap<ViewId, Art>,
    /// The views of the job, in the order its answers count them.
    order: Vec<ViewId>,
    job: Option<u64>,
    /// Views of the job not answered yet.
    waiting: usize,
    /// What the lines on screen were asked for: nothing is projected again while it holds.
    pub(crate) key: Option<String>,
    /// The kernel was busy: ask at a later frame.
    again: bool,
    pub(crate) mode: Mode,
    /// The view being dragged, and how far in millimetres.
    drag: Option<(ViewId, [f64; 2])>,
}

/// Draws the lines of a view again, with what the sheet adds to them.
fn redraw(art: &mut Art) {
    art.drawn = art.view.as_ref().map(|v| art.info.draw(v));
}

/// True for a flat pattern view.
pub(crate) fn is_flat(view: &View) -> bool {
    serde_json::to_value(&view.view).is_ok_and(|kind| kind["kind"] == "flat_pattern")
}

/// The view `view` is made from.
pub(crate) fn parent_of(view: &View) -> Option<ViewId> {
    let kind = serde_json::to_value(&view.view).ok()?;
    serde_json::from_value(kind.get("from")?.clone()).ok()
}

/// The way an auxiliary view lies from its parent, a unit direction on the sheet: square to
/// the edge folded about. It is read off the directions the two look in.
fn folded(view: &View, art: &BTreeMap<ViewId, Art>) -> Option<[f64; 2]> {
    let kind = serde_json::to_value(&view.view).ok()?;
    if kind["kind"] != json!("auxiliary") {
        return None;
    }
    let own = art.get(&view.id)?.view.as_ref()?.view.toward;
    let parent = &art.get(&parent_of(view)?)?.view.as_ref()?.view;
    let (r, t) = (parent.right, parent.toward);
    let up = [
        t[1] * r[2] - t[2] * r[1],
        t[2] * r[0] - t[0] * r[2],
        t[0] * r[1] - t[1] * r[0],
    ];
    let along = |a: [f64; 3]| own[0] * a[0] + own[1] * a[1] + own[2] * a[2];
    unit([along(r), along(up)])
}

fn unit([x, y]: [f64; 2]) -> Option<[f64; 2]> {
    let long = x.hypot(y);
    (long > 1e-9).then(|| [x / long, y / long])
}

/// `by`, kept to the line `square`.
fn onto_line(by: [f64; 2], square: [f64; 2]) -> [f64; 2] {
    let far = by[0] * square[0] + by[1] * square[1];
    [square[0] * far, square[1] * far]
}

impl Views {
    /// The box of a view on the sheet: lower left and upper right.
    pub(crate) fn boxed(art: &Art, position: [f64; 2]) -> ([f64; 2], [f64; 2]) {
        let scale = f64::from(art.info.scale.0) / f64::from(art.info.scale.1);
        let half = match art.drawn.as_ref().and_then(Drawn::bounds) {
            Some((low, high)) => [
                (high[0] - low[0]) * scale / 2.0,
                (high[1] - low[1]) * scale / 2.0,
            ],
            None => [EMPTY[0] / 2.0, EMPTY[1] / 2.0],
        };
        (
            [position[0] - half[0], position[1] - half[1]],
            [position[0] + half[0], position[1] + half[1]],
        )
    }

    /// True while lines are on their way.
    pub(crate) fn busy(&self) -> bool {
        self.again || self.waiting > 0
    }
}

impl Model {
    /// Asks for the lines of the sheet shown, keeping what is on screen until they arrive.
    pub(crate) fn request_views(&mut self) {
        let Some(drawing) = self.drawing_document() else {
            return;
        };
        let (Some(state), Some(session)) = (&mut self.drawing, &mut self.session) else {
            return;
        };
        let views = &mut state.views;
        // What the bend notes of a flat pattern view are written in.
        let unit = session.working_snapshot().project.units.length.symbol();
        // Moving, scaling and line options need no new projection.
        let shown: Vec<_> = drawing.views_on(&state.sheet).collect();
        let key = json!([
            state.sheet,
            drawing.projection_on(&state.sheet),
            unit,
            // A bend table takes the notes off its view.
            drawing
                .tables
                .iter()
                .filter(|t| t.kind == "bend")
                .map(|t| &t.view)
                .collect::<Vec<_>>(),
            shown
                .iter()
                .map(|v| json!([
                    v.id,
                    v.source,
                    v.view,
                    v.crop,
                    v.breaks,
                    v.broken_out,
                    v.exploded
                ]))
                .collect::<Vec<_>>()
        ])
        .to_string();
        let failed = views.art.values().any(|a| a.error.is_some());
        if views.key.as_ref() == Some(&key) && !failed {
            let sheet_scale = drawing.sheet(&state.sheet).map(|s| s.scale);
            for view in shown {
                let Some(art) = views.art.get_mut(&view.id) else {
                    continue;
                };
                art.info.position = view.position;
                let scale = view.scale.or(sheet_scale).unwrap_or(art.info.scale);
                // Arrows, hatching and breaks are sized on the paper.
                if scale != art.info.scale {
                    art.info.scale = scale;
                    redraw(art);
                }
                let options = view_options(&view.display);
                if options != art.info.options {
                    art.info.options = options;
                    redraw(art);
                }
            }
            return;
        }
        views.again = false;
        match session.submit_sheet(&state.doc, &state.sheet) {
            Ok(Some((job, infos))) => {
                views.job = Some(job);
                views.key = Some(key);
                views.order = infos.iter().map(|i| i.id.clone()).collect();
                views.waiting = infos.len();
                let mut old = std::mem::take(&mut views.art);
                for info in infos {
                    let art = match old.remove(&info.id) {
                        Some(mut art) => {
                            // What changed about it is drawn from the lines already there.
                            art.info = info;
                            art.error = None;
                            redraw(&mut art);
                            art
                        }
                        None => Art {
                            info,
                            view: None,
                            drawn: None,
                            error: None,
                        },
                    };
                    views.art.insert(art.info.id.clone(), art);
                }
            }
            Ok(None) => views.waiting = 0,
            Err(why) if why.contains("ask again") => views.again = true,
            Err(why) => {
                views.waiting = 0;
                self.problem = Some(why);
            }
        }
    }

    /// Takes in the views finished since the last frame. True while some are on their way,
    /// and when one has just come: the sheet was painted before it did.
    pub(crate) fn follow_views(&mut self) -> bool {
        if self.drawing.as_ref().is_some_and(|s| s.views.again) {
            self.request_views();
        }
        let (Some(state), Some(session)) = (&mut self.drawing, &mut self.session) else {
            return false;
        };
        let views = &mut state.views;
        let mut came = false;
        for done in session.poll_drawing() {
            if Some(done.job) != views.job {
                continue;
            }
            let Some(art) = views
                .order
                .get(done.index)
                .and_then(|id| views.art.get_mut(id))
            else {
                continue;
            };
            views.waiting = views.waiting.saturating_sub(1);
            came = true;
            match done.view {
                Ok(view) => {
                    art.view = Some(Arc::new(view));
                    redraw(art);
                }
                Err(why) => {
                    art.drawn = None;
                    art.view = None;
                    art.error = Some(why);
                }
            }
        }
        came || views.busy()
    }

    /// Deletes the view picked, with the views derived from it.
    pub(crate) fn delete_picked_view(&mut self) {
        let Some(state) = &self.drawing else {
            return;
        };
        if state.format.is_some() {
            self.delete_format_item();
            return;
        }
        match state.picked.clone() {
            Picked::View(id) => self.delete_view(id),
            Picked::Dimension(id) => {
                self.drawing_command("dimension.delete", json!({"dimension": id}));
            }
            Picked::Table(id) => self.drawing_command("table.delete", json!({"table": id})),
            Picked::Annotation(id) => {
                self.drawing_command("annotation.delete", json!({"annotation": id}));
            }
            Picked::Balloon(id) => {
                self.drawing_command("balloon.delete", json!({"balloon": id}));
            }
            _ => {}
        }
    }

    /// Starts placing views, or stops.
    pub(crate) fn place_views(&mut self, mode: Mode) {
        if let Some(state) = &mut self.drawing {
            state.views.mode = mode;
            state.editing = None;
        }
    }
}

/// The side of `from` the point `at` is on, and where a view of it goes there.
fn side(from: [f64; 2], at: [f64; 2]) -> (&'static str, [f64; 2]) {
    let (dx, dy) = (at[0] - from[0], at[1] - from[1]);
    if dx.abs() > 2.0 * dy.abs() {
        let name = if dx < 0.0 { "left" } else { "right" };
        (name, [at[0], from[1]])
    } else if dy.abs() > 2.0 * dx.abs() {
        let name = if dy < 0.0 { "down" } else { "up" };
        (name, [from[0], at[1]])
    } else {
        let name = match (dx < 0.0, dy < 0.0) {
            (true, false) => "up_left",
            (false, false) => "up_right",
            (true, true) => "down_left",
            (false, true) => "down_right",
        };
        let far = (dx.abs() + dy.abs()) / 2.0;
        let along = [far * dx.signum(), far * dy.signum()];
        (name, [from[0] + along[0], from[1] + along[1]])
    }
}

/// Where each view stands while `drag` is under way: the one dragged, and those that go
/// along as the command will move them.
fn positions(
    drawing: &Drawing,
    drag: Option<&(ViewId, [f64; 2])>,
    art: &BTreeMap<ViewId, Art>,
) -> BTreeMap<ViewId, [f64; 2]> {
    let mut out: BTreeMap<ViewId, [f64; 2]> = drawing
        .views
        .iter()
        .map(|v| (v.id.clone(), v.position))
        .collect();
    let Some((id, by)) = drag else {
        return out;
    };
    let Some(view) = drawing.view(id) else {
        return out;
    };
    let by = held(view, *by, art);
    let mut queue = vec![(id.clone(), by)];
    let mut done = vec![id.clone()];
    while let Some((moved, by)) = queue.pop() {
        if let Some(p) = out.get_mut(&moved) {
            *p = [p[0] + by[0], p[1] + by[1]];
        }
        for child in &drawing.views {
            let Ok(kind) = serde_json::to_value(&child.view) else {
                continue;
            };
            if kind["from"] != json!(moved) || done.contains(&child.id) {
                continue;
            }
            let step = match kind["direction"].as_str() {
                Some("left" | "right") => [0.0, by[1]],
                Some("up" | "down") => [by[0], 0.0],
                Some(_) => continue,
                None => by,
            };
            done.push(child.id.clone());
            queue.push((child.id.clone(), step));
        }
    }
    out
}

/// A projected, auxiliary or section view only moves along its own line.
fn held(view: &View, by: [f64; 2], art: &BTreeMap<ViewId, Art>) -> [f64; 2] {
    if let Some(square) = folded(view, art) {
        return onto_line(by, square);
    }
    let kind = serde_json::to_value(&view.view).unwrap_or_default();
    match kind["direction"].as_str() {
        Some("left" | "right") => [by[0], 0.0],
        Some("up" | "down") => [0.0, by[1]],
        _ => match (kind["line"][0].as_array(), kind["line"][1].as_array()) {
            // Square to a level or upright cutting line.
            (Some(a), Some(b)) if a[1] == b[1] => [0.0, by[1]],
            (Some(a), Some(b)) if a[0] == b[0] => [by[0], 0.0],
            _ => by,
        },
    }
}

/// Where a point of a view's own drawing is on the sheet.
pub(crate) struct Onto {
    pub(crate) at: [f64; 2],
    pub(crate) middle: [f64; 2],
    pub(crate) scale: f64,
}

impl Onto {
    /// The frame of `art` placed at `at`.
    pub(crate) fn of(art: &Art, at: [f64; 2]) -> Onto {
        Onto {
            at,
            middle: art
                .drawn
                .as_ref()
                .and_then(Drawn::bounds)
                .map_or([0.0; 2], |(l, h)| {
                    [(l[0] + h[0]) / 2.0, (l[1] + h[1]) / 2.0]
                }),
            scale: f64::from(art.info.scale.0) / f64::from(art.info.scale.1),
        }
    }

    pub(crate) fn sheet(&self, p: [f64; 2]) -> [f64; 2] {
        [
            self.at[0] + (p[0] - self.middle[0]) * self.scale,
            self.at[1] + (p[1] - self.middle[1]) * self.scale,
        ]
    }
}

fn points(map: &Map, onto: &Onto, curve: &FlatCurve) -> Vec<Pos2> {
    let screen = |p: [f64; 2]| map.to_screen(onto.sheet(p));
    match curve {
        FlatCurve::Line { from, to } => vec![screen(*from), screen(*to)],
        FlatCurve::Polyline(points) => points.iter().map(|p| screen(*p)).collect(),
        FlatCurve::Arc {
            center,
            radius,
            start,
            sweep,
        } => {
            let across = *radius * onto.scale * f64::from(map.zoom);
            let n = (sweep.abs() * across.sqrt() * 3.0).ceil().clamp(8.0, 360.0) as u32;
            (0..=n)
                .map(|i| {
                    let a = start + sweep * f64::from(i) / f64::from(n);
                    screen([center[0] + radius * a.cos(), center[1] + radius * a.sin()])
                })
                .collect()
        }
    }
}

/// A line of `width` millimetres, dashed by `dash` and `gap` millimetres unless they are 0.
fn line(painter: &egui::Painter, map: &Map, path: Vec<Pos2>, width: f32, dash: f32, gap: f32) {
    let stroke = Stroke::new((width * map.zoom).max(1.0), INK);
    if dash > 0.0 && dash * map.zoom >= 2.0 {
        painter.extend(Shape::dashed_line(
            &path,
            stroke,
            dash * map.zoom,
            gap * map.zoom,
        ));
    } else {
        painter.add(Shape::line(path, stroke));
    }
}

fn paint(painter: &egui::Painter, map: &Map, onto: &Onto, drawn: &Drawn) {
    for s in &drawn.strokes {
        let (width, dash, gap) = match s.style {
            Style::Visible => (0.5, 0.0, 0.0),
            Style::Phantom => (0.25, 6.0, 1.5),
            Style::Hidden => (0.25, 3.0, 1.5),
        };
        line(painter, map, points(map, onto, &s.curve), width, dash, gap);
    }
    for curve in &drawn.thin {
        line(painter, map, points(map, onto, curve), 0.25, 0.0, 0.0);
    }
    for curve in &drawn.cutting {
        line(painter, map, points(map, onto, curve), 0.7, 12.0, 1.5);
    }
    for arrow in &drawn.arrows {
        // Sized on the paper, whatever the view's scale.
        let head = Arrow {
            tip: onto.sheet(arrow.tip),
            way: arrow.way,
        };
        let corners = head.corners(Arrow::LENGTH).map(|p| map.to_screen(p));
        painter.add(Shape::convex_polygon(corners.to_vec(), INK, Stroke::NONE));
    }
    for h in &drawn.hatch {
        let path = vec![
            map.to_screen(onto.sheet(h.from)),
            map.to_screen(onto.sheet(h.to)),
        ];
        line(painter, map, path, 0.18, 0.0, 0.0);
    }
    // Centre lines reach a little past what they are the axis of.
    let past = 2.0 / onto.scale.max(1e-9);
    for axis in &drawn.axes {
        let d = [axis.to[0] - axis.from[0], axis.to[1] - axis.from[1]];
        let long = d[0].hypot(d[1]).max(1e-9);
        let e = [d[0] / long * past, d[1] / long * past];
        let from = [axis.from[0] - e[0], axis.from[1] - e[1]];
        let to = [axis.to[0] + e[0], axis.to[1] + e[1]];
        let path = points(map, onto, &FlatCurve::Line { from, to });
        line(painter, map, path, 0.18, 6.0, 1.5);
    }
    for mark in &drawn.marks {
        let [x, y] = mark.center;
        let r = mark.radius + past;
        for (from, to) in [([x - r, y], [x + r, y]), ([x, y - r], [x, y + r])] {
            let path = points(map, onto, &FlatCurve::Line { from, to });
            line(painter, map, path, 0.18, 6.0, 1.5);
        }
    }
}

/// The caption under a view and the letters of the sections and details taken from it,
/// where the export puts them.
fn lettering(painter: &egui::Painter, map: &Map, onto: &Onto, info: &SheetViewInfo, at: Rect) {
    const HEIGHT: f64 = 3.5;
    let font = egui::FontId::proportional((HEIGHT as f32 * 1.4 * map.zoom).max(6.0));
    let words = |p: Pos2, text: &str| {
        painter.text(p, egui::Align2::CENTER_CENTER, text, font.clone(), INK);
    };
    for cut in &info.cuts {
        for (end, [sx, sy]) in cut.ends() {
            let [x, y] = onto.sheet(info.placed(end));
            words(map.to_screen([x - sx * 11.0, y - sy * 11.0]), &cut.label);
        }
    }
    for (region, letter) in &info.callouts {
        let outline = region.outline();
        let Some(FlatCurve::Arc { center, radius, .. }) = outline.first() else {
            continue;
        };
        let [x, y] = onto.sheet(info.placed(*center));
        let by = (radius * onto.scale + 1.0) * std::f64::consts::FRAC_1_SQRT_2;
        words(map.to_screen([x + by + 2.0, y + by + HEIGHT / 2.0]), letter);
    }
    if let Some(caption) = &info.caption {
        let below = egui::vec2(0.0, 6.0 * map.zoom);
        words(at.center_bottom() + below, caption);
    }
}

/// How far `p` is from the segment `a` to `b`.
pub(crate) fn from_segment(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let d = b - a;
    let t = ((p - a).dot(d) / d.length_sq().max(1e-9)).clamp(0.0, 1.0);
    (p - (a + d * t)).length()
}

/// The straight edge of a view under `pointer`, as the auxiliary view stores it.
fn edge_under(map: &Map, onto: &Onto, art: &Art, pointer: Pos2) -> Option<(Value, Vec<Pos2>)> {
    let view = art.view.as_ref()?;
    let drawn = art.drawn.as_ref()?;
    let (stroke, path) = drawn
        .strokes
        .iter()
        .filter(|s| matches!(s.curve, FlatCurve::Line { .. }) && s.source.is_some())
        .map(|s| (s, points(map, onto, &s.curve)))
        .map(|(s, p)| (from_segment(pointer, p[0], p[1]), s, p))
        .filter(|(far, _, _)| *far < 6.0)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, s, p)| (s, p))?;
    let curve = stroke.source?;
    let part = view.projection.curves.get(curve)?.part;
    let anchor = view.lines(part)?.anchor_of(curve)?.to_string();
    if !anchor.starts_with("edge ") {
        return None;
    }
    let body = view.model.bodies.get(part)?;
    let mut value = json!({
        "body": {"feature": body.body.key.feature, "slot": body.body.key.slot},
        "anchor": anchor,
    });
    if !body.component.is_empty() {
        value["component"] = json!(body.component);
    }
    Some((value, path))
}

pub(crate) fn outline(map: &Map, low: [f64; 2], high: [f64; 2]) -> Rect {
    Rect::from_two_pos(map.to_screen(low), map.to_screen(high)).expand(4.0)
}

/// Draws the views of the sheet and takes what the mouse does with them.
pub(crate) fn show(
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    map: &Map,
    model: &mut Model,
    canvas: &egui::Response,
) {
    let Some(drawing) = model.drawing_document() else {
        return;
    };
    let Some(state) = &mut model.drawing else {
        return;
    };
    let accent = ui.visuals().selection.bg_fill;
    let idle = state.views.mode == Mode::Idle;
    let at = positions(&drawing, state.views.drag.as_ref(), &state.views.art);
    let mut picked = None;
    let mut ended = None;
    let mut ask: Option<(&str, Value)> = None;
    let mut mode = None;
    let mut remove = None;
    let shown: Vec<ViewId> = drawing
        .views_on(&state.sheet)
        .map(|v| v.id.clone())
        .collect();
    for id in &shown {
        let (Some(art), Some(&position), Some(view)) =
            (state.views.art.get(id), at.get(id), drawing.view(id))
        else {
            continue;
        };
        let (low, high) = Views::boxed(art, position);
        let rect = outline(map, low, high);
        let onto = Onto::of(art, position);
        match (&art.drawn, &art.error) {
            // Lines that came back empty would show as nothing at all.
            (Some(drawn), _) if drawn.bounds().is_some() => {
                paint(painter, map, &onto, drawn);
                lettering(painter, map, &onto, &art.info, rect);
                if let Some(projected) = &art.view {
                    for note in art.info.notes(projected, drawn, position) {
                        super::dimensions::paint(ui, painter, map, &note, INK);
                    }
                }
            }
            (drawn, error) => {
                let (words, colour) = match error {
                    Some(why) => (why.as_str(), Color32::DARK_RED),
                    None if drawn.is_some() => (
                        "Nothing to draw: the saved model shows no body.",
                        Color32::DARK_RED,
                    ),
                    None => ("Building…", Color32::GRAY),
                };
                painter.rect_stroke(
                    rect,
                    0.0,
                    Stroke::new(1.0, colour),
                    egui::StrokeKind::Inside,
                );
                // Wrapped, and kept in sight when the view is near an edge.
                let font = egui::FontId::proportional(11.0);
                let galley = painter.layout(words.to_owned(), font, colour, 220.0);
                let sight = painter.clip_rect().shrink(4.0);
                let mut at = rect.center() - galley.size() / 2.0;
                at.x = at.x.min(sight.right() - galley.size().x).max(sight.left());
                painter.galley(at, galley, colour);
            }
        }
        if !art.info.missing.is_empty() {
            painter.text(
                rect.left_top(),
                egui::Align2::LEFT_BOTTOM,
                "⚠ Components are missing",
                egui::FontId::proportional(11.0),
                Color32::DARK_RED,
            );
        }
        let chosen = state.picked == Picked::View(id.clone());
        let sense = if idle {
            Sense::click_and_drag()
        } else {
            Sense::hover()
        };
        let touch = ui.interact(rect, ui.scope_id().with(("view", id)), sense);
        let name = view.name.clone();
        touch.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, true, format!("View {name}"))
        });
        if chosen || touch.hovered() {
            let width = if chosen { 1.5 } else { 1.0 };
            painter.rect_stroke(
                rect,
                0.0,
                Stroke::new(width, accent),
                egui::StrokeKind::Outside,
            );
        }
        if touch.clicked() || touch.drag_started_by(egui::PointerButton::Primary) {
            picked = Some(Picked::View(id.clone()));
        }
        if touch.dragged_by(egui::PointerButton::Primary) {
            let d = touch.drag_delta() / map.zoom;
            let by = match &state.views.drag {
                Some((was, by)) if was == id => *by,
                _ => [0.0; 2],
            };
            state.views.drag = Some((id.clone(), [by[0] + f64::from(d.x), by[1] - f64::from(d.y)]));
        }
        if touch.drag_stopped() {
            ended = Some(id.clone());
        }
        let flat = is_flat(view);
        touch.context_menu(|ui| {
            if !flat && ui.button("Projected view").clicked() {
                picked = Some(Picked::View(id.clone()));
                mode = Some(Mode::Projected(id.clone()));
                ui.close();
            }
            if !flat && ui.button("Auxiliary view").clicked() {
                picked = Some(Picked::View(id.clone()));
                mode = Some(Mode::Edge(id.clone()));
                ui.close();
            }
            if ui.button("Delete view").clicked() {
                remove = Some(id.clone());
                ui.close();
            }
        });
    }
    // Escape ends a drag without moving anything.
    let typing = ui.ctx().egui_wants_keyboard_input();
    if !typing && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        state.views.mode = Mode::Idle;
        state.views.drag = None;
        ended = None;
    }
    if let Some(id) = ended
        && let Some((_, by)) = state.views.drag.take()
        && let Some(view) = drawing.view(&id)
    {
        let by = held(view, by, &state.views.art);
        if by != [0.0; 2] {
            let to = [view.position[0] + by[0], view.position[1] + by[1]];
            // Shown there until the answer comes.
            if let Some(art) = state.views.art.get_mut(&id) {
                art.info.position = to;
            }
            ask = Some(("view.set", json!({"view": id, "position": to})));
        }
    }
    if let Some(picked) = picked {
        state.picked = picked;
    }
    if canvas.clicked() && idle {
        state.picked = Picked::Sheet;
    }
    if let Some(mode) = mode {
        state.views.mode = mode;
    }
    place(ui, painter, map, state, &drawing, canvas, &mut ask);
    if let Some((command, mut params)) = ask {
        if command == "annotation.add" {
            state.picks_new(&drawing);
        }
        if !matches!(command, "view.set" | "dimension.add" | "balloon.add") {
            params["sheet"] = json!(state.sheet);
        }
        model.drawing_command(command, params);
    }
    if let Some(view) = remove {
        model.delete_view(view);
    }
}

/// The next view under the pointer, placed by a click.
fn place(
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    map: &Map,
    state: &mut super::State,
    drawing: &Drawing,
    canvas: &egui::Response,
    ask: &mut Option<(&str, Value)>,
) {
    let mode = state.views.mode.clone();
    if mode == Mode::Idle {
        return;
    }
    // Only what reaches the sheet: a click on a menu or a window over it is not one.
    let under = ui
        .input(|i| i.pointer.hover_pos())
        .filter(|p| canvas.rect.contains(*p));
    let Some(pointer) = under else {
        return;
    };
    let clicked = canvas.clicked();
    if matches!(mode, Mode::Tool(_)) {
        tools::act(ui, painter, map, state, drawing, pointer, clicked, ask);
        return;
    }
    let at = map.to_sheet(pointer);
    let accent = ui.visuals().selection.bg_fill;
    if let Mode::Edge(from) = &mode {
        let Some(art) = state.views.art.get(from) else {
            return;
        };
        let onto = Onto::of(art, art.info.position);
        if let Some((edge, path)) = edge_under(map, &onto, art, pointer) {
            painter.add(Shape::line(path.clone(), Stroke::new(3.0, accent)));
            // The new view lies square to the edge picked.
            let along = path[1] - path[0];
            if clicked && unit([f64::from(along.y), f64::from(along.x)]).is_some() {
                // The edge in sheet millimetres, as a direction.
                let ends = [[0.0; 2], [f64::from(along.x), -f64::from(along.y)]];
                state.views.mode = Mode::Auxiliary(from.clone(), edge, ends);
            }
        }
        return;
    }
    // Where it would go, outlined as large as the view it is made from.
    let (position, size_of) = match &mode {
        Mode::Projected(from) => {
            let Some(parent) = drawing.view(from) else {
                state.views.mode = Mode::Idle;
                return;
            };
            (side(parent.position, at).1, state.views.art.get(from))
        }
        Mode::Auxiliary(from, _, ends) => {
            let Some(parent) = drawing.view(from) else {
                state.views.mode = Mode::Idle;
                return;
            };
            let by = [at[0] - parent.position[0], at[1] - parent.position[1]];
            // Square to the edge.
            let square = unit([ends[0][1] - ends[1][1], ends[1][0] - ends[0][0]]);
            let by = square.map_or(by, |square| onto_line(by, square));
            let position = [parent.position[0] + by[0], parent.position[1] + by[1]];
            (position, state.views.art.get(from))
        }
        _ => (at, None),
    };
    let size = size_of.map_or(EMPTY, |art| {
        let (low, high) = Views::boxed(art, position);
        [high[0] - low[0], high[1] - low[1]]
    });
    let ghost = outline(
        map,
        [position[0] - size[0] / 2.0, position[1] - size[1] / 2.0],
        [position[0] + size[0] / 2.0, position[1] + size[1] / 2.0],
    );
    painter.rect_stroke(
        ghost,
        0.0,
        Stroke::new(1.0, accent),
        egui::StrokeKind::Inside,
    );
    if !clicked {
        return;
    }
    *ask = Some(match mode {
        Mode::Standard => ("view.add_standard", json!({"position": position})),
        Mode::FlatPattern => (
            "view.add",
            json!({"kind": {"kind": "flat_pattern"}, "position": position}),
        ),
        Mode::Named(orientation) => (
            "view.add",
            json!({"kind": {"kind": "named", "orientation": orientation}, "position": position}),
        ),
        Mode::Projected(from) => {
            let Some(parent) = drawing.view(&from) else {
                return;
            };
            let direction = side(parent.position, at).0;
            (
                "view.add",
                json!({"kind": {"kind": "projected", "from": from, "direction": direction},
                       "position": position}),
            )
        }
        Mode::Auxiliary(from, edge, ends) => {
            let Some(parent) = drawing.view(&from) else {
                return;
            };
            // Put below or above the edge, it is seen from that side.
            let flip = tools::other_side(
                drawing,
                &state.sheet,
                parent.position,
                ends[0],
                ends[1],
                position,
            );
            (
                "view.add",
                json!({"kind": {"kind": "auxiliary", "from": from, "edge": edge, "flip": flip},
                       "position": position}),
            )
        }
        Mode::Idle | Mode::Edge(_) | Mode::Tool(_) => return,
    });
    state.views.mode = Mode::Idle;
}
