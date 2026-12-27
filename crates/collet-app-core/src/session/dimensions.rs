//! Reading the dimensions of a drawing off its views (ADR-0062): what each says now, or why
//! it cannot, and what a new one can be attached to.
//!
//! [`SheetPart`] and [`read_dimensions`] take views that are already made, so that the window
//! can hand them the ones its worker projected.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use collet_commands::builtin::drawing_dimension::{
    AnchorsOf, DimensionsOf, ModelDimensionsOf, NewDimension,
};
use collet_commands::{BusError, CommandError};
use collet_core::{Dim, DocId, Expr, FeatureId, SheetId, ViewId};
use collet_doc::{
    AnchorBody, DimensionText, Drawing, DrawingDimension, Project, Source, TopoName, View,
    ViewAnchor, parameter_values,
};
use collet_drawing::{
    Anchor, Bounds, Dimension, Figure, Found, Gap, HoleNote, Item, Layout, Of, Shape, Taken,
    ThreadNote, Unreadable, ViewFrame, ViewLines, Written, broken_point, corner, dimension_items,
    hole_note, place, read, view_items, write,
};
use collet_features::{HoleFacts, hole_facts};
use collet_kernel_api::geom::{P2, V3, cross, dot, norm, scale, sub, unit};
use collet_kernel_api::{Curve, EdgeId, LineSource, Surface};
use collet_naming::{Presence, resolve_edge};
use serde::Serialize;
use serde_json::Value;

mod annotations;
mod model;

pub use annotations::{SheetAnnotation, read_annotations};

use super::Session;
use super::checks::PendingCheck;
use super::sheet_views::SheetViewInfo;
use crate::drawing::{DrawingJob, ModelBody, ProjectedView};
use crate::modeling::Modeler;
use crate::view_spec::ViewSpec;

const HOLE: &str = "builtin/hole";

/// Whether a feature of a body's part is built.
type Built<'a> = dyn Fn(&FeatureId) -> Presence + 'a;

/// The features behind the bodies of a view: for each chain of components, the project and
/// part its body is built from.
#[derive(Debug, Clone, Default)]
pub struct SheetPart {
    /// Components down to the part (empty for a view of a part), its project, with any
    /// configuration applied, and the part.
    pub parts: Vec<(Vec<collet_core::ComponentId>, Arc<Project>, DocId)>,
}

/// One view of a sheet, ready to be dimensioned.
pub struct DimensionView<'a> {
    /// The view's record.
    pub view: &'a View,
    /// Its projection.
    pub projected: &'a ProjectedView,
    /// Where the projection's lines are on the sheet.
    pub frame: ViewFrame,
    /// The spans a break view leaves out, and the width drawn between their sides.
    pub gaps: &'a [Gap],
    /// See `gaps`.
    pub gap_width: f64,
    /// The view's own lines on the sheet, which dimension text keeps off.
    lines: Vec<Item>,
    /// The paper's width and height.
    pub sheet: P2,
    /// What its bodies are built from.
    pub parts: &'a SheetPart,
}

impl<'a> DimensionView<'a> {
    /// The view `record` with its projection, placed as `info` draws it.
    pub fn new(
        record: &'a View,
        projected: &'a ProjectedView,
        info: &'a SheetViewInfo,
        parts: &'a SheetPart,
        sheet: P2,
    ) -> DimensionView<'a> {
        let (frame, gap_width) = info.frame(projected);
        let lines = view_items(&info.draw(projected), &frame);
        DimensionView {
            view: record,
            projected,
            frame,
            gaps: &info.gaps,
            gap_width,
            lines,
            sheet,
            parts,
        }
    }

    /// The box round the view's lines.
    fn bounds(&self) -> Bounds {
        let mut bounds: Option<Bounds> = None;
        for item in &self.lines {
            let points = match item {
                Item::Line { from, to, .. } => vec![*from, *to],
                Item::Arc { center, radius, .. } => vec![
                    [center[0] - radius, center[1] - radius],
                    [center[0] + radius, center[1] + radius],
                ],
                Item::Polyline { points, .. } => points.clone(),
                Item::Fill { .. } | Item::Text(_) | Item::Picture { .. } => continue,
            };
            for p in points {
                let (low, high) = bounds.get_or_insert((p, p));
                *low = [low[0].min(p[0]), low[1].min(p[1])];
                *high = [high[0].max(p[0]), high[1].max(p[1])];
            }
        }
        bounds.unwrap_or((self.view.position, self.view.position))
    }

    /// Where a point of the projection is on the sheet. Values are read from the model, so a
    /// break shortens the drawing and not the number.
    pub fn on_sheet(&self, p: P2) -> P2 {
        self.frame
            .to_sheet(broken_point(p, self.gaps, self.gap_width))
    }

    pub(super) fn shape_on_sheet(&self, shape: Shape) -> Shape {
        match shape {
            Shape::Point(p) => Shape::Point(self.on_sheet(p)),
            Shape::Line { from, to, broken } => Shape::Line {
                from: self.on_sheet(from),
                to: self.on_sheet(to),
                broken,
            },
            Shape::Circle { center, radius } => Shape::Circle {
                center: self.on_sheet(center),
                radius: radius * self.frame.scale,
            },
            Shape::Curve => Shape::Curve,
        }
    }

    /// The body an anchor is on. An aligned section has a body in two pieces; the one that
    /// shows what is held is taken.
    pub(super) fn body(&self, anchor: &ViewAnchor, held: &Anchor) -> Option<usize> {
        let mut pieces = (0..self.projected.model.bodies.len()).filter(|&i| {
            let b = &self.projected.model.bodies[i];
            b.component == anchor.component
                && b.body.key.feature == anchor.body.feature
                && b.body.key.slot == anchor.body.slot
        });
        let first = pieces.next()?;
        let shows = |i: usize| {
            let body = &self.projected.model.bodies[i];
            self.projected.lines(i).is_some_and(|lines| {
                matches!(lines.find(held, &|f| body.presence(f)), Found::Shown { .. })
            })
        };
        std::iter::once(first)
            .chain(pieces)
            .find(|&i| shows(i))
            .or(Some(first))
    }
}

/// What a dimension says now.
#[derive(Debug, Clone, Serialize)]
pub struct SheetDimension {
    /// The dimension.
    pub id: collet_core::DimensionId,
    /// Its view.
    pub view: ViewId,
    /// What it measures.
    pub kind: String,
    /// Millimetres, or degrees for an angle; `None` unless `status` is `shown`.
    pub value: Option<f64>,
    /// What it says, line by line.
    pub lines: Vec<String>,
    /// Deviations or limits written after the first line, upper and lower.
    pub stack: Option<(String, String)>,
    /// In a box: basic.
    pub boxed: bool,
    /// Where its text is on the sheet.
    pub at: P2,
    /// `shown`, or why it has no value: `lost`, `not_in_view`, `ambiguous`, `suspended`,
    /// `approximate`, `not_measurable` or `error`.
    pub status: &'static str,
    /// The reason in words.
    pub problem: Option<String>,
    /// What it is attached to, on the sheet, for drawing its lines.
    #[serde(skip)]
    pub shapes: Vec<Shape>,
    /// The angle of a chamfer, degrees.
    #[serde(skip)]
    pub angle: Option<f64>,
    /// Its lines, arrowheads and text, to draw or write out.
    #[serde(skip)]
    pub items: Vec<Item>,
    /// The box round what is measured, on the sheet.
    #[serde(skip)]
    pub measured: Option<Bounds>,
}

impl SheetDimension {
    /// Lays out what it says around what it holds. One that cannot be read shows `?`.
    fn lay_out(&mut self, view_scale: f64) {
        let written = self.written();
        self.items = dimension_items(&Layout {
            kind: &self.kind,
            shapes: &self.shapes,
            written: &written,
            at: self.at,
            length: self.value.unwrap_or(0.0) * view_scale,
        });
    }
}

fn status_of(why: &Found) -> (&'static str, &'static str) {
    match why {
        Found::Lost | Found::Shown { .. } => ("lost", "the model no longer has what it holds"),
        Found::NotInView => ("not_in_view", "this view does not show what it holds"),
        Found::Ambiguous => ("ambiguous", "what it holds is now several different things"),
        Found::Suspended => (
            "suspended",
            "a feature it depends on is suppressed or rolled back",
        ),
    }
}

/// The box round the lines of a sheet's format, which is its border.
pub(super) fn border(drawing: &Drawing, sheet: &collet_core::SheetId) -> Option<Bounds> {
    let format = &drawing.sheets.iter().find(|s| &s.id == sheet)?.sheet_format;
    let mut ends = format.lines.iter().flat_map(|l| [l.from, l.to]);
    let first = ends.next()?;
    Some(ends.fold((first, first), |(low, high), p| {
        (
            [low[0].min(p[0]), low[1].min(p[1])],
            [high[0].max(p[0]), high[1].max(p[1])],
        )
    }))
}

/// Reads every dimension of `drawing` that is on one of `views`, in the drawing's order.
/// Those without a position of their own are placed clear of the views' lines and of the
/// text of the others.
pub fn read_dimensions(
    drawing: &Drawing,
    views: &[DimensionView<'_>],
    unit: collet_core::Unit,
) -> Vec<SheetDimension> {
    let mut read: Vec<(usize, &DrawingDimension, SheetDimension)> = drawing
        .dimensions
        .iter()
        .filter_map(|d| {
            let at = views.iter().position(|v| v.view.id == d.view)?;
            Some((at, &**d, one(d, &views[at], unit)))
        })
        .collect();
    // Everything on the paper: the lines of every view and the text placed by hand.
    let mut taken = Taken::default();
    for view in views {
        taken.add(&view.lines);
    }
    // One sheet is read at a time.
    if let Some(frame) = views.first().and_then(|v| border(drawing, &v.view.sheet)) {
        taken.keep_within(frame);
    }
    for (_, d, out) in &read {
        if d.position.is_some() {
            taken.add(&out.items);
        }
    }
    // Those that run one way first, the short ones taking the inner rows; then those that
    // hang from a leader and can go any way.
    let mut waiting: Vec<usize> = (0..read.len())
        .filter(|i| read[*i].1.position.is_none() && read[*i].2.status == "shown")
        .collect();
    waiting.sort_by(|a, b| {
        let order = |i: &usize| {
            let out = &read[*i].2;
            let leader = matches!(
                out.kind.as_str(),
                "diameter" | "radius" | "hole_callout" | "chamfer"
            );
            (leader, out.value.unwrap_or(0.0))
        };
        let (a, b) = (order(a), order(b));
        a.0.cmp(&b.0).then(a.1.total_cmp(&b.1))
    });
    for i in waiting {
        let (at, d, out) = &mut read[i];
        let view = &views[*at];
        let written = out.written();
        let layout = Layout {
            kind: &out.kind,
            shapes: &out.shapes,
            written: &written,
            at: out.at,
            length: out.value.unwrap_or(0.0) * view.frame.scale,
        };
        out.at = place(&layout, view.bounds(), &taken, view.sheet);
        out.finish(d, unit, view.frame.scale);
        taken.add(&out.items);
    }
    read.into_iter().map(|(_, _, out)| out).collect()
}

impl SheetDimension {
    /// A dimension as it shows before anything is read: `?` where its text goes.
    fn unread(d: &DrawingDimension, view: &View, problem: String) -> SheetDimension {
        let mut out = SheetDimension {
            id: d.id.clone(),
            view: d.view.clone(),
            kind: d.kind.clone(),
            value: None,
            lines: vec!["?".to_owned()],
            stack: None,
            boxed: false,
            at: d.position.map_or(view.position, |p| {
                [view.position[0] + p[0], view.position[1] + p[1]]
            }),
            status: "error",
            problem: Some(problem),
            shapes: Vec::new(),
            angle: None,
            measured: None,
            items: Vec::new(),
        };
        out.lay_out(1.0);
        out
    }
}

fn one(d: &DrawingDimension, view: &DimensionView<'_>, unit: collet_core::Unit) -> SheetDimension {
    let mut out = SheetDimension::unread(d, view.view, String::new());
    out.status = "shown";
    out.problem = None;
    match measure(&d.kind, &d.anchors, &d.text, view, unit) {
        Ok((value, written, shapes, angle)) => {
            out.value = Some(value);
            out.lines = written.lines;
            out.stack = written.stack;
            out.boxed = written.boxed;
            out.shapes = shapes.into_iter().map(|s| view.shape_on_sheet(s)).collect();
            out.angle = angle;
            out.measured = measured_box(&d.anchors, view);
            if let (Some(p), Some(was), Some(now)) = (d.position, d.measured, out.measured) {
                let origin = view.view.position;
                out.at = std::array::from_fn(|k| {
                    let (low, high) = (origin[k] + was[0][k], origin[k] + was[1][k]);
                    follow(origin[k] + p[k], (low, high), (now.0[k], now.1[k]))
                });
            }
        }
        Err((status, problem)) => {
            out.status = status;
            out.problem = Some(problem);
        }
    }
    out.finish(d, unit, view.frame.scale);
    out
}

/// Where `at`, placed beside what spanned `was`, is now that it spans `now`, along one
/// direction of the sheet: as far past the same end, or as far from the middle if between.
fn follow(at: f64, was: (f64, f64), now: (f64, f64)) -> f64 {
    if at > was.1 {
        now.1 + (at - was.1)
    } else if at < was.0 {
        now.0 + (at - was.0)
    } else {
        at + (now.0 + now.1 - was.0 - was.1) / 2.0
    }
}

/// The box round points on the sheet, each taken with its circle's radius.
pub fn extent(points: impl IntoIterator<Item = (P2, f64)>) -> Option<Bounds> {
    let mut all = points.into_iter();
    let round = |(p, r): (P2, f64)| ([p[0] - r, p[1] - r], [p[0] + r, p[1] + r]);
    let first = round(all.next()?);
    Some(all.map(round).fold(first, |(low, high), (a, b)| {
        (
            [low[0].min(a[0]), low[1].min(a[1])],
            [high[0].max(b[0]), high[1].max(b[1])],
        )
    }))
}

/// The box round what `anchors` hold in `view`.
fn measured_box(anchors: &[ViewAnchor], view: &DimensionView<'_>) -> Option<Bounds> {
    let mut points = Vec::new();
    for held in anchors {
        let anchor: Anchor = held.anchor.parse().ok()?;
        let at = view.body(held, &anchor)?;
        let body = &view.projected.model.bodies[at];
        let lines = view.projected.lines(at)?;
        let Found::Shown { shape, .. } = lines.find(&anchor, &|f| body.presence(f)) else {
            return None;
        };
        match view.shape_on_sheet(shape) {
            Shape::Point(p) => points.push((p, 0.0)),
            Shape::Line { from, to, .. } => points.extend([(from, 0.0), (to, 0.0)]),
            Shape::Circle { center, radius } => points.push((center, radius)),
            Shape::Curve => {}
        }
    }
    extent(points)
}

impl SheetDimension {
    fn written(&self) -> Written {
        Written {
            lines: self.lines.clone(),
            stack: self.stack.clone(),
            boxed: self.boxed,
        }
    }

    /// What depends on where the text is: the angle of the corner it is in (which may be the
    /// obtuse one) and the lines and texts.
    fn finish(&mut self, d: &DrawingDimension, unit: collet_core::Unit, scale: f64) {
        if let ("angle", [a, b], Some(acute)) =
            (d.kind.as_str(), self.shapes.as_slice(), self.value)
            && let Some((.., degrees)) = corner(*a, *b, self.at)
            && (degrees - acute).abs() > 1e-9
            && let Ok(written) = write(degrees, Figure::Angle, unit, &d.text)
        {
            self.value = Some(degrees);
            self.lines = written.lines;
            self.stack = written.stack;
        }
        self.lay_out(scale);
    }
}

type Measured = (f64, Written, Vec<Shape>, Option<f64>);

fn measure(
    kind: &str,
    held_by: &[ViewAnchor],
    text: &DimensionText,
    view: &DimensionView<'_>,
    unit: collet_core::Unit,
) -> Result<Measured, (&'static str, String)> {
    let why = |found: &Found| {
        let (status, text) = status_of(found);
        (status, text.to_owned())
    };
    let anchors: Vec<Anchor> = held_by
        .iter()
        .map(|a| a.anchor.parse())
        .collect::<Result<_, _>>()
        .map_err(|e: collet_drawing::AnchorError| ("error", e.to_string()))?;
    let dimension = Dimension::from_kind(kind, &anchors).ok_or_else(|| {
        (
            "error",
            "this dimension was made by a newer version of Collet".to_owned(),
        )
    })?;
    let mut bodies = Vec::new();
    for (anchor, held) in held_by.iter().zip(&anchors) {
        let Some(at) = view.body(anchor, held) else {
            // The body is gone: say suspended if its feature is only switched off.
            let suspended = view
                .projected
                .model
                .bodies
                .iter()
                .any(|b| b.presence(&anchor.body.feature) == Presence::Suspended);
            return Err(why(if suspended {
                &Found::Suspended
            } else {
                &Found::Lost
            }));
        };
        bodies.push((&view.projected.model.bodies[at], at));
    }
    let presence: Vec<Box<Built<'_>>> = bodies
        .iter()
        .map(|(body, _)| {
            let body: &ModelBody = body;
            Box::new(move |f: &FeatureId| body.presence(f)) as Box<Built<'_>>
        })
        .collect();
    let of: Vec<Of<'_, '_>> = bodies
        .iter()
        .zip(&presence)
        .filter_map(|((_, at), presence)| {
            Some(Of {
                lines: view.projected.lines(*at)?,
                presence: presence.as_ref(),
            })
        })
        .collect();
    let reading = read(&dimension, &of).map_err(|e| match e {
        Unreadable::Anchor(found) => why(&found.1),
        Unreadable::Approximate => (
            "approximate",
            "the length of an outline is only approximate in a faceted view".to_owned(),
        ),
        Unreadable::Shapes => (
            "not_measurable",
            "what it holds no longer makes sense for this dimension".to_owned(),
        ),
    })?;
    let written = if kind == "hole_callout" {
        let note = hole_of(&held_by[0], &anchors[0], view).ok_or_else(|| {
            (
                "not_measurable",
                "what it holds is not a circle of a hole feature".to_owned(),
            )
        })?;
        hole_note(&note, unit, text)
    } else {
        let figure = match kind {
            "diameter" => Figure::Diameter,
            "radius" => Figure::Radius,
            "angle" => Figure::Angle,
            "chamfer" => Figure::Chamfer((reading.angle.unwrap_or(0.0) * 1000.0).round() as i64),
            _ => Figure::Length,
        };
        write(reading.value, figure, unit, text).map_err(|e| ("error", e))?
    };
    Ok((reading.value, written, reading.shapes, reading.angle))
}

/// The hole feature and sketch point a face was made by, through patterns and mirrors.
pub(super) fn origin<'a>(
    name: &'a TopoName,
    is_hole: &dyn Fn(&FeatureId) -> bool,
) -> Option<(&'a FeatureId, String)> {
    if is_hole(&name.feature) {
        // A hole's faces come from entities named after their point and one letter.
        return name.sources.iter().find_map(|s| match s {
            Source::SketchEntity(id) => {
                let id = id.to_string();
                let point = &id[..id.len().checked_sub(1)?];
                Some((&name.feature, point.to_owned()))
            }
            _ => None,
        });
    }
    name.sources.iter().find_map(|s| match s {
        Source::Face(inner) => origin(inner, is_hole),
        _ => None,
    })
}

/// Which features of part `part` are holes.
pub(super) fn holes_in<'a>(
    project: &'a Project,
    part: &'a DocId,
) -> impl Fn(&FeatureId) -> bool + 'a {
    move |id| {
        let document = project.part(part);
        let feature = document.and_then(|d| d.features.iter().find(|f| &f.id == id));
        feature.is_some_and(|f| f.feature_type.as_str() == HOLE)
    }
}

/// What the hole feature of part `part` made at a sketch point.
pub(super) fn facts_in<'a>(
    project: &'a Project,
    part: &'a DocId,
) -> impl Fn(&FeatureId, &str) -> Option<HoleFacts> + 'a {
    let values = project
        .part(part)
        .map(|d| parameter_values(project, Some(d)));
    move |id, point| {
        let values = values.as_ref()?;
        let feature = project.part(part)?.features.iter().find(|f| &f.id == id)?;
        let number = |text: &str, dim: Dim, unit: Option<collet_core::Unit>| {
            let q = Expr::parse(text).ok()?.eval_in(values, dim, unit, None);
            q.ok().map(|q| q.value)
        };
        let length = |text: &str| number(text, Dim::LENGTH, Some(project.units.length));
        let angle =
            |text: &str| number(text, Dim::ANGLE, Some(project.units.angle)).map(f64::to_degrees);
        hole_facts(&feature.definition, point, &length, &angle)
    }
}

/// The note of `count` holes that are `this`.
pub(super) fn note_of(this: HoleFacts, count: usize) -> HoleNote {
    HoleNote {
        count,
        diameter: this.diameter,
        depth: this.depth,
        end: this.end.map(str::to_owned),
        bore: this.bore,
        sink: this.sink,
        far_sink: this.far_sink,
        thread: this
            .thread
            .map(|(size, pitch, depth)| ThreadNote { size, pitch, depth }),
        pem: this.pem,
    }
}

/// The callout of the hole whose circle `anchor` holds.
fn hole_of(stored: &ViewAnchor, anchor: &Anchor, view: &DimensionView<'_>) -> Option<HoleNote> {
    let (Anchor::Edge(edge) | Anchor::Centre(edge)) = anchor else {
        return None;
    };
    let (_, project, part) = view
        .parts
        .parts
        .iter()
        .find(|(component, _, _)| *component == stored.component)?;
    let is_hole = holes_in(project, part);
    let facts = facts_in(project, part);
    // The faces on both sides of the edge; a hole's own face wins over the face it enters.
    let mut found: Vec<(&FeatureId, String)> = edge
        .faces()
        .iter()
        .filter_map(|f| origin(f, &is_hole))
        .collect();
    found.sort();
    let (hole, point) = found.into_iter().next()?;
    let this = facts(hole, &point)?;

    // Every hole of this feature that is the same, counted by its axis.
    let mut axes: Vec<(V3, V3)> = Vec::new();
    for body in &view.projected.model.bodies {
        if body.component != stored.component {
            continue;
        }
        for id in body.body.names.face_ids() {
            let Some(name) = body.body.names.face_name(id) else {
                continue;
            };
            let Some((of, at)) = origin(name, &is_hole) else {
                continue;
            };
            if of != hole || facts(of, &at).as_ref() != Some(&this) {
                continue;
            }
            let Some(Surface::Cylinder {
                origin,
                axis,
                radius,
            }) = body.body.topology.face(id).map(|f| f.surface)
            else {
                continue;
            };
            if (2.0 * radius - this.diameter).abs() > 1e-6 {
                continue;
            }
            let Some(along) = unit(axis) else { continue };
            let foot = sub(origin, scale(along, dot(origin, along)));
            let same =
                |(f, a): &(V3, V3)| norm(cross(*a, along)) < 1e-6 && norm(sub(*f, foot)) < 1e-6;
            if !axes.iter().any(same) {
                axes.push((foot, along));
            }
        }
    }
    Some(note_of(this, axes.len().max(1)))
}

/// Something a dimension can be attached to in a view.
#[derive(Debug, Clone, Serialize)]
pub struct ViewTarget {
    /// What a dimension stores; pass it to `dimension.add`.
    pub anchor: ViewAnchor,
    /// `line`, `circle`, `point` or `curve`.
    pub shape: &'static str,
    /// Its ends, centre or point, on the sheet.
    pub points: Vec<P2>,
    /// The radius on the sheet of a circle.
    pub radius: Option<f64>,
}

/// Everything in `view` a dimension can hold.
pub fn view_targets(view: &DimensionView<'_>) -> Vec<ViewTarget> {
    let mut out = Vec::new();
    for (part, body) in view.projected.model.bodies.iter().enumerate() {
        let Some(lines) = view.projected.lines(part) else {
            continue;
        };
        let mut anchors = anchors_of(&lines);
        // The bend lines of a flat pattern are the axes of its bend faces.
        if let Some(flat) = &view.projected.flat {
            anchors.extend(
                flat.bends
                    .iter()
                    .filter_map(|bend| lines.names.face_name(bend.face).cloned().map(Anchor::Axis)),
            );
        }
        anchors.sort();
        anchors.dedup();
        for anchor in anchors {
            let Found::Shown { shape, .. } = lines.find(&anchor, &|f| body.presence(f)) else {
                continue;
            };
            let (shape, points, radius) = match view.shape_on_sheet(shape) {
                Shape::Point(p) => ("point", vec![p], None),
                Shape::Line { from, to, .. } => ("line", vec![from, to], None),
                Shape::Circle { center, radius } => ("circle", vec![center], Some(radius)),
                Shape::Curve => ("curve", Vec::new(), None),
            };
            out.push(ViewTarget {
                anchor: ViewAnchor {
                    component: body.component.clone(),
                    body: AnchorBody {
                        feature: body.body.key.feature.clone(),
                        slot: body.body.key.slot,
                        extra: Default::default(),
                    },
                    anchor: anchor.to_string(),
                    extra: Default::default(),
                },
                shape,
                points,
                radius,
            });
        }
    }
    out
}

/// The anchors of the lines of a body, and of what goes with them: the ends of straight
/// edges, the centres of round ones and the axes of round faces.
fn anchors_of(lines: &ViewLines<'_>) -> Vec<Anchor> {
    let mut out = Vec::new();
    let vertex_anchors = |edge: EdgeId| -> Vec<Anchor> {
        let ends = lines.topology.edge(edge).map(|e| e.vertices.clone());
        ends.unwrap_or_default()
            .into_iter()
            .filter_map(|v| lines.names.vertex_name(v).cloned().map(Anchor::Vertex))
            .collect()
    };
    for (i, curve) in lines.projection.curves.iter().enumerate() {
        let Some(anchor) = lines.anchor_of(i) else {
            continue;
        };
        match (&anchor, curve.source) {
            (Anchor::Edge(name), LineSource::Edge(e)) => {
                match lines.topology.edge(e).map(|e| e.curve) {
                    Some(Curve::Circle { .. }) => out.push(Anchor::Centre(name.clone())),
                    _ => out.extend(vertex_anchors(e)),
                }
            }
            (Anchor::Outline { face, .. }, _) => out.push(Anchor::Axis(face.clone())),
            _ => {}
        }
        out.push(anchor);
    }
    // Edges seen end on draw no line of their own but their ends are corners of the view.
    for e in lines.names.edge_ids() {
        if let Some(name) = lines.names.edge_name(e)
            && !resolve_edge(lines.names, name, &|_| Presence::Built)
                .entities()
                .is_empty()
        {
            out.extend(vertex_anchors(e));
        }
    }
    out
}

/// The lines and texts of dimensions that have been read.
pub fn items_of(read: Vec<SheetDimension>) -> Vec<Item> {
    read.into_iter().flat_map(|d| d.items).collect()
}

/// One view to make for its dimensions.
pub(super) struct ViewJob {
    view: Arc<View>,
    model: DrawingJob,
    direction: ViewSpec,
    info: SheetViewInfo,
    sheet: P2,
    parts: SheetPart,
}

impl ViewJob {
    /// The bodies the view is drawn from, without drawing it.
    pub(super) fn bodies(
        &self,
        modeler: &mut Modeler,
        cancel: Option<&AtomicBool>,
    ) -> Result<crate::drawing::DrawingModel, String> {
        self.model.build(modeler, cancel)
    }

    /// The features of the part a view of a part shows, as built.
    pub(super) fn features(&self) -> Vec<Arc<collet_doc::Feature>> {
        let part = self.parts.parts.first();
        part.and_then(|(_, project, part)| project.part(part))
            .map(|p| p.features.clone())
            .unwrap_or_default()
    }

    /// Builds and projects the view and hands it to `then`, placed on its sheet.
    pub(super) fn with_view<R>(
        &self,
        modeler: &mut Modeler,
        cancel: Option<&AtomicBool>,
        then: impl FnOnce(&DimensionView<'_>, &mut Modeler) -> R,
    ) -> Result<R, String> {
        let model = Arc::new(self.model.build(modeler, cancel)?);
        let projected = self.direction.draw(&self.model, &model, modeler, cancel)?;
        let view = DimensionView::new(&self.view, &projected, &self.info, &self.parts, self.sheet);
        Ok(then(&view, modeler))
    }
}

/// Everything needed to read the dimensions of a drawing, taken from the session.
pub struct DimensionJob {
    drawing: Arc<Drawing>,
    unit: collet_core::Unit,
    views: Vec<(Arc<View>, Result<ViewJob, String>)>,
    /// The sheet asked for, or all.
    sheet: Option<SheetId>,
}

impl DimensionJob {
    /// Makes each view and reads its dimensions. A view that cannot be made gives each of
    /// its dimensions the reason.
    pub fn run(&self, modeler: &mut Modeler, cancel: Option<&AtomicBool>) -> Vec<SheetDimension> {
        let mut out = Vec::new();
        for (view, job) in &self.views {
            let read = job.as_ref().map_err(Clone::clone).and_then(|job| {
                job.with_view(modeler, cancel, |v, _| {
                    read_dimensions(&self.drawing, std::slice::from_ref(v), self.unit)
                })
            });
            match read {
                Ok(read) => out.extend(read),
                Err(problem) => {
                    for d in self.drawing.dimensions.iter().filter(|d| d.view == view.id) {
                        out.push(SheetDimension::unread(d, view, problem.clone()));
                    }
                }
            }
        }
        out
    }
}

impl Session {
    /// The features behind a view of `source`.
    pub fn sheet_part(&mut self, source: &collet_doc::ViewSource) -> Result<SheetPart, String> {
        let own = self.source_of(self.bus.working());
        let local = source.file.is_none();
        let linked = match &source.file {
            Some(file) => self.loader_for(&own).open(&own.dir.join(file))?,
            None => own,
        };
        let mut parts = Vec::new();
        if linked.project.assembly(&source.document).is_some() {
            let state = self
                .assembly_state_in(&linked, &source.document)
                .map_err(|e| e.to_string())?;
            for instance in state.instances.iter().filter(|i| !i.hidden) {
                let mut snapshot = collet_commands::Snapshot::new((*instance.project).clone());
                if let Some(configuration) = &instance.configuration {
                    snapshot
                        .active
                        .insert(instance.part.clone(), configuration.clone());
                }
                parts.push((
                    instance.path.clone(),
                    Arc::new(snapshot.effective_project().into_owned()),
                    instance.part.clone(),
                ));
            }
        } else {
            let mut snapshot = if local {
                self.working_snapshot()
            } else {
                collet_commands::Snapshot::new((*linked.project).clone())
            };
            match &source.configuration {
                Some(configuration) => snapshot
                    .active
                    .insert(source.document.clone(), configuration.clone()),
                None => snapshot.active.remove(&source.document),
            };
            parts.push((
                Vec::new(),
                Arc::new(snapshot.effective_project().into_owned()),
                source.document.clone(),
            ));
        }
        Ok(SheetPart { parts })
    }

    pub(super) fn drawing_of(&self, id: &DocId) -> Result<Arc<Drawing>, String> {
        self.bus
            .working()
            .project
            .drawing(id)
            .cloned()
            .ok_or_else(|| format!("there is no drawing `{id}`"))
    }

    /// What making one view of a drawing needs, read from the session.
    pub(super) fn view_job(
        &mut self,
        drawing: &Drawing,
        view: &Arc<View>,
    ) -> Result<ViewJob, String> {
        let (model, direction, info) = self.sheet_view_job(drawing, view)?;
        Ok(ViewJob {
            view: Arc::clone(view),
            model,
            direction,
            info,
            sheet: drawing
                .sheet(&view.sheet)
                .map_or([0.0; 2], |s| [s.width, s.height]),
            parts: self.sheet_part(&view.source)?,
        })
    }

    /// Reads what [`DimensionJob::run`] needs to say what the dimensions of a drawing (or of
    /// one of its sheets) read. The job can run on another thread with its own [`Modeler`].
    pub fn dimension_job(
        &mut self,
        drawing: &DocId,
        sheet: Option<&SheetId>,
    ) -> Result<DimensionJob, String> {
        let found = self.drawing_of(drawing)?;
        let mut views = Vec::new();
        for view in &found.views {
            if sheet.is_some_and(|s| s != &view.sheet)
                || !(found.dimensions.iter().any(|d| d.view == view.id)
                    || found
                        .annotations
                        .iter()
                        .any(|a| a.view.as_ref() == Some(&view.id)))
            {
                continue;
            }
            let job = self.view_job(&found, view);
            views.push((Arc::clone(view), job));
        }
        Ok(DimensionJob {
            unit: self.bus.working().project.units.length,
            drawing: found,
            views,
            sheet: sheet.cloned(),
        })
    }

    /// What every dimension of a drawing says now. Builds and projects each view that has
    /// one, on the calling thread: a window reads them from its own views with
    /// [`read_dimensions`], or runs a [`Session::dimension_job`] elsewhere.
    pub fn dimensions(&mut self, drawing: &DocId) -> Result<Vec<SheetDimension>, String> {
        let job = self.dimension_job(drawing, None)?;
        Ok(job.run(self.modeler(), None))
    }

    /// What the dimensions of one sheet put on it, for export and print. Off the calling
    /// thread, use [`Session::dimension_job`].
    pub fn sheet_dimension_items(
        &mut self,
        drawing: &DocId,
        sheet: &SheetId,
    ) -> Result<Vec<Item>, String> {
        let job = self.dimension_job(drawing, Some(sheet))?;
        let mut items = items_of(job.run(self.modeler(), None));
        for annotation in job.annotations(self.modeler(), None) {
            items.extend(annotation.items);
        }
        Ok(items)
    }

    /// What can be dimensioned in a view.
    pub fn view_targets(
        &mut self,
        drawing: &DocId,
        view: &ViewId,
    ) -> Result<Vec<ViewTarget>, String> {
        let found = self.drawing_of(drawing)?;
        let view = found
            .view(view)
            .ok_or_else(|| format!("there is no view `{view}`"))?
            .clone();
        let job = self.view_job(&found, &view)?;
        job.with_view(self.modeler(), None, |v, _| view_targets(v))
    }

    /// The model's own dimensions that `view`, or without it any view, can show and the
    /// drawing does not have, each offered for one view.
    pub fn model_dimensions(
        &mut self,
        drawing: &DocId,
        view: Option<&ViewId>,
    ) -> Result<Vec<NewDimension>, String> {
        let job = self.model_job(drawing, view)?;
        job(self.modeler(), None)
    }

    /// [`Session::model_dimensions`] on a thread of its own, for the window: the dimensions
    /// as `dimension.add_many` takes them.
    pub fn start_model_dimensions(
        &mut self,
        drawing: &DocId,
        view: Option<&ViewId>,
    ) -> Result<Option<PendingCheck<Value>>, String> {
        let job = self.model_job(drawing, view)?;
        self.start_work(move |modeler, cancel| {
            let found = job(modeler, Some(cancel))?;
            serde_json::to_value(found).map_err(|e| e.to_string())
        })
        .map_err(|e| e.to_string())
    }

    fn model_job(&mut self, drawing: &DocId, view: Option<&ViewId>) -> Result<ModelJob, String> {
        let found = self.drawing_of(drawing)?;
        if let Some(id) = view
            && found.view(id).is_none()
        {
            return Err(format!("there is no view `{id}`"));
        }
        let asked = view.cloned();
        let has: Vec<(ViewId, String, Vec<ViewAnchor>)> = found
            .dimensions
            .iter()
            .map(|d| (d.view.clone(), d.kind.clone(), d.anchors.clone()))
            .collect();
        let unit = self.bus.working().project.units.length;
        // The views asked for, and those whose dimensions say what the drawing already has.
        let mut views = Vec::new();
        for view in &found.views {
            let wanted = asked.as_ref().is_none_or(|a| a == &view.id);
            if wanted || has.iter().any(|h| h.0 == view.id) {
                views.push((view.id.clone(), wanted, self.view_job(&found, view)));
            }
        }
        Ok(Box::new(move |modeler, cancel| {
            let mut read = Vec::new();
            for (id, wanted, job) in views {
                let offered = job.and_then(|job| {
                    job.with_view(modeler, cancel, |v, _| model::suggestions(v, unit))
                });
                match offered {
                    Ok(offered) => read.push((id, wanted, offered)),
                    // The view asked for has to be made; another one is passed over.
                    Err(why) if asked.as_ref() == Some(&id) => return Err(why),
                    Err(_) => {}
                }
            }
            let mut taken: std::collections::BTreeSet<model::ModelKey> = read
                .iter()
                .flat_map(|(id, _, offered)| {
                    let has = &has;
                    offered.iter().filter(move |(_, n)| {
                        has.iter()
                            .any(|h| &h.0 == id && h.1 == n.kind && h.2 == n.anchors)
                    })
                })
                .map(|(key, _)| key.clone())
                .collect();
            let mut out = Vec::new();
            for (id, wanted, offered) in read {
                if !wanted {
                    continue;
                }
                for (key, mut new) in offered {
                    if taken.insert(key) {
                        new.view = Some(id.clone());
                        out.push(new);
                    }
                }
            }
            Ok(out)
        }))
    }
}

/// The model's dimensions of a view, read and ready to build.
type ModelJob =
    Box<dyn FnOnce(&mut Modeler, Option<&AtomicBool>) -> Result<Vec<NewDimension>, String> + Send>;

fn refused(why: impl std::fmt::Display) -> BusError {
    BusError::Command(CommandError::Rejected(why.to_string()))
}

impl Session {
    pub(super) fn list_dimensions(&mut self, params: Value) -> Result<Value, BusError> {
        let asked: DimensionsOf = serde_json::from_value(params).map_err(refused)?;
        let mut found = self.dimensions(&asked.drawing).map_err(refused)?;
        if let Some(sheet) = &asked.sheet {
            let drawing = self.drawing_of(&asked.drawing).map_err(refused)?;
            found.retain(|d| drawing.view(&d.view).is_some_and(|v| &v.sheet == sheet));
        }
        serde_json::to_value(serde_json::json!({ "dimensions": found })).map_err(refused)
    }

    pub(super) fn list_model_dimensions(&mut self, params: Value) -> Result<Value, BusError> {
        let asked: ModelDimensionsOf = serde_json::from_value(params).map_err(refused)?;
        let found = self
            .model_dimensions(&asked.drawing, asked.view.as_ref())
            .map_err(refused)?;
        serde_json::to_value(serde_json::json!({ "dimensions": found })).map_err(refused)
    }

    pub(super) fn list_view_targets(&mut self, params: Value) -> Result<Value, BusError> {
        let asked: AnchorsOf = serde_json::from_value(params).map_err(refused)?;
        let found = self
            .view_targets(&asked.drawing, &asked.view)
            .map_err(refused)?;
        serde_json::to_value(serde_json::json!({ "anchors": found })).map_err(refused)
    }
}

impl Session {
    /// A position given to a dimension is kept beside what it measures, so those commands
    /// are told the box round that, unless the caller (the window) said it. What cannot be
    /// read is left out: the command says what is wrong with it.
    pub(crate) fn measured_params(&mut self, command: &str, mut params: Value) -> Value {
        if !matches!(
            command,
            "dimension.add" | "dimension.add_many" | "dimension.set"
        ) {
            return params;
        }
        let Some(drawing) = params["drawing"].as_str().and_then(|d| d.parse().ok()) else {
            return params;
        };
        let Ok(found) = self.drawing_of(&drawing) else {
            return params;
        };
        let shared = params["view"].clone();
        let each = match params.get_mut("dimensions").and_then(Value::as_array_mut) {
            Some(many) => many.iter_mut().collect(),
            None => vec![&mut params],
        };
        let mut targets: Vec<(ViewId, Vec<ViewTarget>)> = Vec::new();
        for one in each {
            if !one["position"].is_array() || !one["measured"].is_null() {
                continue;
            }
            // `set` names a dimension, and may change what it holds.
            let held = one["dimension"]
                .as_str()
                .and_then(|id| found.dimensions.iter().find(|d| d.id.to_string() == id));
            let view = one["view"]
                .as_str()
                .or_else(|| shared.as_str())
                .and_then(|v| v.parse().ok())
                .or_else(|| held.map(|d| d.view.clone()));
            let anchors: Option<Vec<ViewAnchor>> = serde_json::from_value(one["anchors"].clone())
                .ok()
                .or_else(|| held.map(|d| d.anchors.clone()));
            let (Some(view), Some(anchors)) = (view, anchors) else {
                continue;
            };
            let at = match targets.iter().position(|t| t.0 == view) {
                Some(at) => at,
                None => {
                    let Ok(read) = self.view_targets(&drawing, &view) else {
                        continue;
                    };
                    targets.push((view.clone(), read));
                    targets.len() - 1
                }
            };
            let Some(origin) = found.view(&view).map(|v| v.position) else {
                continue;
            };
            let of = anchors.iter().map(|a| {
                targets[at].1.iter().find(|t| {
                    t.anchor.anchor == a.anchor
                        && t.anchor.component == a.component
                        && t.anchor.body.feature == a.body.feature
                        && t.anchor.body.slot == a.body.slot
                })
            });
            let Some(of) = of.collect::<Option<Vec<_>>>() else {
                continue;
            };
            let points = of.iter().flat_map(|t| {
                let radius = t.radius.unwrap_or(0.0);
                t.points.iter().map(move |p| (*p, radius))
            });
            if let Some((low, high)) = extent(points) {
                let from = |p: P2| [p[0] - origin[0], p[1] - origin[1]];
                one["measured"] = serde_json::json!([from(low), from(high)]);
            }
        }
        params
    }
}
