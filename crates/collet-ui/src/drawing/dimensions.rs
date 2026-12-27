//! Dimensions on the sheet: reading what they say, painting them, picking and dragging them,
//! and the tool that places one by clicking, as SolidWorks' Smart Dimension does.

use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

use collet_app_core::{
    DimensionView, Drawing, FlatCurve, Label, Piece, SheetAnnotation, SheetDimension, SheetItem,
    SheetPart, ViewTarget, extent, read_annotations, read_dimensions, view_targets,
};
use collet_core::{AnnotationId, DimensionId, ViewId};
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Shape, Stroke, Vec2};
use serde_json::{Value, json};

use super::Picked;
use super::canvas::{INK, Map};
use super::views::Mode;
use crate::Model;

/// Something of a view that was clicked for a dimension. Places are on the sheet.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Pick {
    anchor: Value,
    shape: &'static str,
    points: Vec<[f64; 2]>,
    radius: Option<f64>,
    /// A circle drawn whole, so that it takes a diameter.
    whole: bool,
}

/// The dimensions of the sheet shown, and what can be dimensioned on it.
#[derive(Default)]
pub(crate) struct Dimensions {
    /// What `read` and `targets` were read for.
    key: String,
    read: Vec<SheetDimension>,
    targets: BTreeMap<ViewId, Vec<Pick>>,
    /// The features behind each model, read once.
    parts: BTreeMap<String, Rc<SheetPart>>,
    /// The notes and symbols of the sheet shown.
    notes: Vec<SheetAnnotation>,
    /// The dimension being dragged, and how far in millimetres.
    drag: Option<(DimensionId, [f64; 2])>,
}

/// The box round what `picks` of one view point at, from the view's position.
pub(super) fn measured(picks: &[Pick], origin: [f64; 2]) -> Option<[[f64; 2]; 2]> {
    let points = picks.iter().flat_map(|p| {
        let radius = p.radius.unwrap_or(0.0);
        p.points.iter().map(move |at| (*at, radius))
    });
    let (low, high) = extent(points)?;
    let from = |p: [f64; 2]| [p[0] - origin[0], p[1] - origin[1]];
    Some([from(low), from(high)])
}

impl Dimensions {
    /// Reads everything again at the next frame.
    pub(crate) fn forget(&mut self) {
        self.key.clear();
        self.parts.clear();
    }

    pub(crate) fn annotations(&self) -> &[SheetAnnotation] {
        &self.notes
    }

    pub(crate) fn annotation(&self, id: &AnnotationId) -> Option<&SheetAnnotation> {
        self.notes.iter().find(|a| &a.id == id)
    }

    pub(crate) fn of(&self, id: &DimensionId) -> Option<&SheetDimension> {
        self.read.iter().find(|d| &d.id == id)
    }
}

impl Model {
    /// Reads the dimensions of the sheet shown if anything they depend on has changed, and,
    /// while the dimension tool is on, what it can pick.
    pub(crate) fn follow_dimensions(&mut self) {
        let Some(drawing) = self.drawing_document() else {
            return;
        };
        let (Some(state), Some(session)) = (&mut self.drawing, &mut self.session) else {
            return;
        };
        let picking = matches!(
            state.views.mode,
            Mode::Tool(
                super::tools::Tool::Dimension { .. }
                    | super::tools::Tool::Balloon { .. }
                    | super::tools::Tool::Mark { .. }
            )
        );
        let shown: Vec<_> = drawing
            .views_on(&state.sheet)
            .filter(|v| {
                picking
                    || drawing.dimensions.iter().any(|d| d.view == v.id)
                    || drawing
                        .annotations
                        .iter()
                        .any(|a| a.view.as_ref() == Some(&v.id))
            })
            .filter_map(|v| {
                let art = state.views.art.get(&v.id)?;
                Some((v, art, Arc::clone(art.view.as_ref()?)))
            })
            .collect();
        let key = json!([
            picking,
            state.sheet,
            drawing.annotations,
            drawing.sheet(&state.sheet).map(|s| [s.width, s.height]),
            drawing.dimensions,
            shown
                .iter()
                .map(|(v, art, projected)| json!([
                    v,
                    art.info.position,
                    art.info.scale,
                    format!("{:p}", Arc::as_ptr(projected))
                ]))
                .collect::<Vec<_>>()
        ])
        .to_string();
        if state.dimensions.key == key {
            return;
        }
        state.dimensions.key = key;
        state.dimensions.read.clear();
        state.dimensions.notes.clear();
        state.dimensions.targets.clear();
        let unit = session.working_snapshot().project.units.length;
        // Text with no place of its own is put clear of the lines, inside the paper.
        let Some(paper) = drawing.sheet(&state.sheet).map(|s| [s.width, s.height]) else {
            return;
        };
        // Those on the sheet itself, with no view.
        let own = read_annotations(&drawing, &state.sheet, None, paper, &[]);
        state.dimensions.notes.extend(own);
        for (view, art, projected) in &shown {
            let source = json!(view.source).to_string();
            let parts = match state.dimensions.parts.get(&source) {
                Some(parts) => Rc::clone(parts),
                None => match session.sheet_part(&view.source) {
                    Ok(parts) => {
                        let parts = Rc::new(parts);
                        state.dimensions.parts.insert(source, Rc::clone(&parts));
                        parts
                    }
                    Err(why) => {
                        self.problem = Some(why);
                        continue;
                    }
                },
            };
            let placed = DimensionView::new(view, projected, &art.info, &parts, paper);
            let read = read_dimensions(&drawing, std::slice::from_ref(&placed), unit);
            let beside: Vec<_> = read.iter().flat_map(|d| d.items.clone()).collect();
            state.dimensions.read.extend(read);
            let notes = read_annotations(&drawing, &state.sheet, Some(&placed), paper, &beside);
            state.dimensions.notes.extend(notes);
            if picking {
                let whole = whole_circles(art);
                let mut picks: Vec<Pick> = view_targets(&placed)
                    .into_iter()
                    .filter_map(|t| pick(t, &whole))
                    .collect();
                // A hole's two edges lie on one another and one is drawn: both are whole.
                let full: Vec<_> = picks
                    .iter()
                    .filter(|p| p.whole && p.shape == "circle")
                    .map(|p| (p.points.clone(), p.radius))
                    .collect();
                for p in picks.iter_mut().filter(|p| p.shape == "circle") {
                    p.whole |= full.iter().any(|(at, r)| {
                        p.radius.zip(*r).is_some_and(|(a, b)| (a - b).abs() < 1e-6)
                            && at
                                .iter()
                                .zip(&p.points)
                                .all(|(a, b)| (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-6)
                    });
                }
                state.dimensions.targets.insert(view.id.clone(), picks);
            }
        }
    }
}

/// The anchors whose arcs add up to a whole turn.
fn whole_circles(art: &super::views::Art) -> Vec<String> {
    let (Some(view), Some(drawn)) = (&art.view, &art.drawn) else {
        return Vec::new();
    };
    let mut turned: BTreeMap<String, f64> = BTreeMap::new();
    for stroke in &drawn.strokes {
        let (FlatCurve::Arc { sweep, .. }, Some(curve)) = (&stroke.curve, stroke.source) else {
            continue;
        };
        let part = view.projection.curves.get(curve).map(|c| c.part);
        let anchor = part
            .and_then(|p| view.lines(p))
            .and_then(|l| l.anchor_of(curve));
        if let Some(anchor) = anchor {
            *turned.entry(anchor.to_string()).or_default() += sweep.abs();
        }
    }
    turned
        .into_iter()
        .filter(|(_, sweep)| *sweep > std::f64::consts::TAU - 1e-3)
        .map(|(anchor, _)| anchor)
        .collect()
}

fn pick(target: ViewTarget, whole: &[String]) -> Option<Pick> {
    if target.points.is_empty() {
        return None;
    }
    Some(Pick {
        whole: whole.contains(&target.anchor.anchor),
        anchor: json!(target.anchor),
        shape: target.shape,
        points: target.points,
        radius: target.radius,
    })
}

/// How far in screen points `p` is from a target: points win over the lines they are on.
fn far(map: &Map, pick: &Pick, p: Pos2) -> Option<f32> {
    let at = |q: [f64; 2]| map.to_screen(q);
    let distance = match (pick.shape, pick.points.as_slice()) {
        ("line", [a, b]) => super::views::from_segment(p, at(*a), at(*b)) + 3.0,
        ("circle", [c]) => {
            let r = pick.radius.unwrap_or(0.0) as f32 * map.zoom;
            (at(*c).distance(p) - r).abs() + 3.0
        }
        (_, [c, ..]) => at(*c).distance(p),
        _ => return None,
    };
    (distance < 9.0).then_some(distance)
}

impl Dimensions {
    /// The thing of view `view` (any view if `None`) under the pointer.
    pub(super) fn under(
        &self,
        map: &Map,
        view: Option<&ViewId>,
        p: Pos2,
    ) -> Option<(ViewId, Pick)> {
        self.targets
            .iter()
            .filter(|(id, _)| view.is_none_or(|v| v == *id))
            .flat_map(|(id, picks)| picks.iter().map(move |pick| (id, pick)))
            .filter_map(|(id, pick)| Some((far(map, pick, p)?, id, pick)))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, id, pick)| (id.clone(), pick.clone()))
    }
}

/// Marks a target on the sheet.
pub(super) fn highlight(painter: &egui::Painter, map: &Map, pick: &Pick, color: Color32) {
    let at = |q: [f64; 2]| map.to_screen(q);
    let stroke = Stroke::new(3.0, color);
    match (pick.shape, pick.points.as_slice()) {
        ("line", [a, b]) => {
            painter.line_segment([at(*a), at(*b)], stroke);
        }
        ("circle", [c]) => {
            let r = pick.radius.unwrap_or(0.0) as f32 * map.zoom;
            painter.circle_stroke(at(*c), r, stroke);
        }
        (_, [c, ..]) => {
            painter.circle_filled(at(*c), 4.0, color);
        }
        _ => {}
    }
}

impl Pick {
    pub(crate) fn anchor(&self) -> &Value {
        &self.anchor
    }

    /// Where the thing is, for choosing the way between two.
    fn middle(&self) -> [f64; 2] {
        let n = self.points.len().max(1) as f64;
        let sum = self
            .points
            .iter()
            .fold([0.0; 2], |s, p| [s[0] + p[0], s[1] + p[1]]);
        [sum[0] / n, sum[1] / n]
    }

    fn direction(&self) -> Option<[f64; 2]> {
        match (self.shape, self.points.as_slice()) {
            ("line", [a, b]) => Some([b[0] - a[0], b[1] - a[1]]),
            _ => None,
        }
    }
}

/// How many things a dimension of `kind` holds.
pub(crate) fn holds(kind: &str) -> usize {
    match kind {
        "length" | "diameter" | "radius" | "hole_callout" => 1,
        _ => 2,
    }
}

/// What Smart Dimension makes of the things picked and where the pointer is.
pub(crate) fn smart_kind(picks: &[Pick], at: [f64; 2]) -> Option<&'static str> {
    match picks {
        [one] => match one.shape {
            "line" => Some("length"),
            "circle" if one.whole => Some("diameter"),
            "circle" => Some("radius"),
            _ => None,
        },
        [a, b] => {
            if let (Some(u), Some(v)) = (a.direction(), b.direction()) {
                let cross = u[0] * v[1] - u[1] * v[0];
                if cross.abs() > 1e-3 * u[0].hypot(u[1]) * v[0].hypot(v[1]) {
                    return Some("angle");
                }
                return Some("distance");
            }
            // Between two places, the side the text goes says which way is measured.
            let (p, q) = (a.middle(), b.middle());
            let within = |k: usize| (p[k].min(q[k])..=p[k].max(q[k])).contains(&at[k]);
            let apart = |k: usize| (p[k] - q[k]).abs() > 1e-6;
            Some(match (within(0), within(1)) {
                (true, false) if apart(0) => "horizontal",
                (false, true) if apart(1) => "vertical",
                _ => "distance",
            })
        }
        _ => None,
    }
}

/// The lines of a label as it is drawn on screen.
fn text(ui: &egui::Ui, painter: &egui::Painter, map: &Map, label: &Label, color: Color32) {
    let (sin, cos) = (label.angle as f32).sin_cos();
    // Screen points run down, sheet millimetres up.
    let up = Vec2::new(-sin, -cos);
    let size = (label.height as f32 * 1.4 * map.zoom).max(6.0);
    for piece in label.pieces() {
        match piece {
            Piece::Letters { at, text } => {
                let galley = ui
                    .fonts_mut(|f| f.layout_no_wrap(text, egui::FontId::proportional(size), color));
                let pos = map.to_screen(at) + up * galley.size().y * 0.78;
                let mut shape = egui::epaint::TextShape::new(pos, galley, color);
                shape.angle = -label.angle as f32;
                painter.add(shape);
            }
            Piece::Stroke(points) => {
                let path = points.iter().map(|p| map.to_screen(*p)).collect();
                painter.add(Shape::line(path, Stroke::new(1.0, color)));
            }
        }
    }
}

pub(super) fn paint(
    ui: &egui::Ui,
    painter: &egui::Painter,
    map: &Map,
    item: &SheetItem,
    color: Color32,
) {
    let stroke = |width: f64| Stroke::new((width as f32 * map.zoom).max(1.0), color);
    match item {
        SheetItem::Line { from, to, pen } => {
            painter.line_segment(
                [map.to_screen(*from), map.to_screen(*to)],
                stroke(pen.width()),
            );
        }
        SheetItem::Arc {
            center,
            radius,
            start,
            sweep,
            pen,
        } => {
            let steps = (sweep.abs() * 24.0).ceil().clamp(8.0, 200.0) as u32;
            let path = (0..=steps)
                .map(|i| {
                    let a = start + sweep * f64::from(i) / f64::from(steps);
                    map.to_screen([center[0] + radius * a.cos(), center[1] + radius * a.sin()])
                })
                .collect();
            painter.add(Shape::line(path, stroke(pen.width())));
        }
        // Dimensions and annotations draw no pictures.
        SheetItem::Picture { .. } => {}
        SheetItem::Polyline { points, pen } => {
            let path = points.iter().map(|p| map.to_screen(*p)).collect();
            painter.add(Shape::line(path, stroke(pen.width())));
        }
        SheetItem::Fill { points } => {
            let path = points.iter().map(|p| map.to_screen(*p)).collect();
            painter.add(Shape::convex_polygon(path, color, Stroke::NONE));
        }
        SheetItem::Text(label) => text(ui, painter, map, label, color),
    }
}

/// The box on screen round a dimension's words.
fn words(map: &Map, dimension: &SheetDimension) -> Rect {
    let mut rect = Rect::NOTHING;
    for item in &dimension.items {
        let SheetItem::Text(label) = item else {
            continue;
        };
        let (sin, cos) = label.angle.sin_cos();
        let advance = label.advance();
        let from = match label.align {
            collet_app_core::Align::Left => 0.0,
            collet_app_core::Align::Centre => -advance / 2.0,
            collet_app_core::Align::Right => -advance,
        };
        for (along, above) in [(from, 0.0), (from + advance, label.height)] {
            rect.extend_with(map.to_screen([
                label.at[0] + along * cos - above * sin,
                label.at[1] + along * sin + above * cos,
            ]));
        }
    }
    if rect.is_positive() {
        rect.expand(4.0)
    } else {
        Rect::from_center_size(map.to_screen(dimension.at), Vec2::splat(12.0))
    }
}

/// Paints the dimensions and takes what the mouse does with them.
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
    let accent = ui.visuals().selection.bg_fill;
    let idle = state.views.mode == Mode::Idle;
    let mut picked = None;
    let mut moved = None;
    for dimension in &state.dimensions.read {
        let chosen = state.picked == Picked::Dimension(dimension.id.clone());
        let color = if dimension.status != "shown" {
            Color32::DARK_RED
        } else if chosen {
            accent
        } else {
            INK
        };
        for item in &dimension.items {
            paint(ui, painter, map, item, color);
        }
        let rect = words(map, dimension);
        let sense = if idle {
            Sense::click_and_drag()
        } else {
            Sense::hover()
        };
        let id = ui.scope_id().with(("dimension", &dimension.id));
        let touch = ui.interact(rect, id, sense);
        let name = dimension.lines.join(" ");
        touch.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Dimension {name}"))
        });
        if chosen || touch.hovered() {
            painter.rect_stroke(
                rect,
                0.0,
                Stroke::new(1.0, accent),
                egui::StrokeKind::Outside,
            );
        }
        if touch.clicked() || touch.drag_started_by(egui::PointerButton::Primary) {
            picked = Some(Picked::Dimension(dimension.id.clone()));
        }
        if touch.dragged_by(egui::PointerButton::Primary) {
            let d = touch.drag_delta() / map.zoom;
            let by = match &state.dimensions.drag {
                Some((was, by)) if *was == dimension.id => *by,
                _ => [0.0; 2],
            };
            let by = [by[0] + f64::from(d.x), by[1] - f64::from(d.y)];
            state.dimensions.drag = Some((dimension.id.clone(), by));
        }
        if let Some((was, by)) = &state.dimensions.drag
            && *was == dimension.id
        {
            let to = rect.translate(Vec2::new(by[0] as f32, -by[1] as f32) * map.zoom);
            painter.rect_stroke(to, 0.0, Stroke::new(1.0, accent), egui::StrokeKind::Inside);
            if touch.drag_stopped() {
                moved = state.dimensions.drag.take();
            }
        }
        if !dimension.status.is_empty()
            && let Some(why) = &dimension.problem
        {
            touch.on_hover_text(why);
        }
    }
    if let Some(picked) = picked {
        state.picked = picked;
    }
    if let Some((id, by)) = moved
        && let Some(found) = drawing.dimensions.iter().find(|d| d.id == id)
    {
        // Dragged from where it shows, which may have followed the model.
        let (Some(read), Some(view)) = (state.dimensions.of(&id), drawing.view(&found.view)) else {
            return;
        };
        let from = |p: [f64; 2]| [p[0] - view.position[0], p[1] - view.position[1]];
        let at = from(read.at);
        let measured = read.measured.map(|(low, high)| [from(low), from(high)]);
        let to = [at[0] + by[0], at[1] + by[1]];
        model.drawing_command(
            "dimension.set",
            json!({"dimension": id, "position": to, "measured": measured}),
        );
    }
}
