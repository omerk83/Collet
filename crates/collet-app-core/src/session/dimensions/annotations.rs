//! Reading the notes, symbols and revision tables of a drawing onto its sheets (ADR-0065).
//! [`read_annotations`] takes views that are already made, as [`super::read_dimensions`]
//! does, so that a window can hand it its worker's.

use std::sync::atomic::AtomicBool;

use collet_commands::BusError;
use collet_commands::builtin::drawing_annotation::AnnotationsOf;
use collet_core::{AnnotationId, DocId, SheetId, ViewId};
use collet_doc::{Drawing, DrawingAnnotation};
use collet_drawing::{
    Align, Anchor, Found, FrameRow, Item, Mark, Shape, Taken, WeldSign, clear_place, mark_items,
};
use collet_kernel_api::geom::P2;
use collet_naming::Presence;
use serde::Serialize;
use serde_json::Value;

use super::{
    DimensionJob, DimensionView, Session, border, items_of, read_dimensions, refused, status_of,
};
use crate::Modeler;

/// How far from the paper's edge a revision table without a position sits.
const MARGIN: f64 = 10.0;

/// One annotation as it shows on its sheet.
#[derive(Debug, Clone, Serialize)]
pub struct SheetAnnotation {
    /// Its id.
    pub id: AnnotationId,
    /// The sheet.
    pub sheet: SheetId,
    /// Its view, if it has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub view: Option<ViewId>,
    /// What it is.
    pub kind: String,
    /// Where it is, on the sheet.
    pub at: P2,
    /// `shown`, or why its leader has nothing to point at.
    pub status: &'static str,
    /// The reason in words.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    /// Its lines and texts.
    #[serde(skip)]
    pub items: Vec<Item>,
    /// The corners, low and high, of the box around it without its leader.
    #[serde(skip)]
    pub area: (P2, P2),
}

/// What the anchor of `a` is now, on the sheet.
fn pointed_at(
    a: &DrawingAnnotation,
    view: &DimensionView<'_>,
) -> Result<Option<Shape>, (&'static str, String)> {
    let Some(stored) = &a.anchor else {
        return Ok(None);
    };
    let held: Anchor = stored
        .anchor
        .parse()
        .map_err(|e: collet_drawing::AnchorError| ("error", e.to_string()))?;
    let why = |found: &Found| {
        let (status, text) = status_of(found);
        (status, text.to_owned())
    };
    let Some(at) = view.body(stored, &held) else {
        return Err(why(&Found::Lost));
    };
    let body = &view.projected.model.bodies[at];
    let Some(lines) = view.projected.lines(at) else {
        return Err(why(&Found::NotInView));
    };
    match lines.find(&held, &|f| body.presence(f)) {
        Found::Shown { shape, .. } => Ok(Some(view.shape_on_sheet(shape))),
        other => {
            let suspended = body.presence(&stored.body.feature) == Presence::Suspended;
            Err(why(if suspended { &Found::Suspended } else { &other }))
        }
    }
}

/// The point of what is pointed at that a place is looked for from.
fn from_point(view: &DimensionView<'_>, shape: Shape) -> P2 {
    match shape {
        Shape::Point(p) | Shape::Circle { center: p, .. } => p,
        Shape::Line { from, to, .. } => [(from[0] + to[0]) / 2.0, (from[1] + to[1]) / 2.0],
        Shape::Curve => view.bounds().1,
    }
}

/// What `a` draws at `at`, with its leader to `on`.
fn drawn(a: &DrawingAnnotation, at: P2, on: Option<Shape>) -> Vec<Item> {
    let letter = a.text.first().map_or("", String::as_str);
    let rows: Vec<FrameRow<'_>> = a
        .frames
        .iter()
        .map(|f| FrameRow {
            symbol: &f.symbol,
            tolerance: &f.tolerance,
            diameter: f.diameter,
            modifier: &f.modifier,
            datums: &f.datums,
        })
        .collect();
    let revisions: Vec<[String; 4]> = a
        .revisions
        .iter()
        .map(|r| {
            [
                r.rev.clone(),
                r.description.clone(),
                r.date.clone(),
                r.approved.clone(),
            ]
        })
        .collect();
    let mark = match a.kind.as_str() {
        "datum" => Mark::Datum(letter),
        "frame" => Mark::Frame(&rows),
        "finish" => {
            let finish = a.finish.as_ref();
            Mark::Finish {
                removal: finish.map_or("", |f| &f.removal),
                roughness: finish.map_or("", |f| &f.roughness),
            }
        }
        "weld" => {
            let Some(w) = &a.weld else {
                return Vec::new();
            };
            Mark::Weld(WeldSign {
                kind: &w.kind,
                side: &w.side,
                size: &w.size,
                length: &w.length,
                all_around: w.all_around,
                field: w.field,
                tail: &a.text,
            })
        }
        "revisions" => Mark::Revisions(&revisions),
        _ => Mark::Note(&a.text),
    };
    mark_items(&mark, at, on)
}

/// The box around what `a` is, without the leader that may cross half the sheet.
fn area(a: &DrawingAnnotation, at: P2, on: Option<Shape>) -> (P2, P2) {
    // A weld's symbol is on the side away from what it points at.
    let leftward = a.kind == "weld"
        && matches!(drawn(a, at, on).first(), Some(Item::Line { to, .. }) if to[0] < at[0]);
    let near = leftward.then(|| Shape::Point([at[0] + 0.01, at[1]]));
    let mut corners = Vec::new();
    for item in drawn(a, at, near) {
        match item {
            Item::Line { from, to, .. } => corners.extend([from, to]),
            Item::Arc { center, radius, .. } => corners.extend([
                [center[0] - radius, center[1] - radius],
                [center[0] + radius, center[1] + radius],
            ]),
            Item::Polyline { points, .. } | Item::Fill { points } => corners.extend(points),
            Item::Text(label) => {
                let wide = label.advance();
                let left = label.at[0]
                    - match label.align {
                        Align::Left => 0.0,
                        Align::Centre => wide / 2.0,
                        Align::Right => wide,
                    };
                corners.push([left, label.at[1]]);
                corners.push([left + wide, label.at[1] + label.height]);
            }
            // An annotation draws no pictures.
            Item::Picture { .. } => {}
        }
    }
    if corners.is_empty() {
        corners = vec![[at[0] - 4.0, at[1] - 4.0], [at[0] + 4.0, at[1] + 4.0]];
    }
    corners
        .iter()
        .fold((corners[0], corners[0]), |(low, high), p| {
            (
                [low[0].min(p[0]), low[1].min(p[1])],
                [high[0].max(p[0]), high[1].max(p[1])],
            )
        })
}

/// The annotations of `sheet` that are on `view`, or, without a view, those on the sheet
/// itself. `paper` is its width and height, `beside` what the view's dimensions draw: those
/// with a leader and no position are put clear of it, of the view's lines and of each
/// other. One whose leader has nothing to point at is drawn without it and says why.
pub fn read_annotations(
    drawing: &Drawing,
    sheet: &SheetId,
    view: Option<&DimensionView<'_>>,
    paper: P2,
    beside: &[Item],
) -> Vec<SheetAnnotation> {
    let of = view.map(|v| &v.view.id);
    let mut taken = Taken::default();
    if let Some(view) = view {
        taken.add(&view.lines);
    }
    taken.add(beside);
    if let Some(frame) = border(drawing, sheet) {
        taken.keep_within(frame);
    }
    let mine: Vec<&DrawingAnnotation> = drawing
        .annotations
        .iter()
        .filter(|a| &a.sheet == sheet && a.view.as_ref() == of)
        .map(|a| &**a)
        .collect();
    // Those placed by hand are in the way of the rest, wherever they are in the list.
    let origin = view.map_or([0.0, 0.0], |v| v.view.position);
    let at_hand = |p: P2| [origin[0] + p[0], origin[1] + p[1]];
    for a in &mine {
        if let Some(p) = a.position {
            let on = view.and_then(|v| pointed_at(a, v).ok().flatten());
            taken.add(&drawn(a, at_hand(p), on));
        }
    }
    mine.into_iter()
        .map(|a| {
            let (on, status, problem) = match view.map(|v| pointed_at(a, v)) {
                Some(Ok(on)) => (on, "shown", None),
                Some(Err((status, problem))) => (None, status, Some(problem)),
                None => (None, "shown", None),
            };
            let at = match (a.position, view, on) {
                (Some(p), ..) => at_hand(p),
                (None, Some(view), Some(on)) => clear_place(
                    from_point(view, on),
                    view.bounds(),
                    &taken,
                    view.sheet,
                    |at| drawn(a, at, Some(on)),
                ),
                (None, Some(view), None) => view.view.position,
                (None, None, _) => [paper[0] - MARGIN, paper[1] - MARGIN],
            };
            let items = drawn(a, at, on);
            if a.position.is_none() {
                taken.add(&items);
            }
            SheetAnnotation {
                id: a.id.clone(),
                sheet: a.sheet.clone(),
                view: a.view.clone(),
                kind: a.kind.clone(),
                at,
                status,
                problem,
                items,
                area: area(a, at, on),
            }
        })
        .collect()
}

impl DimensionJob {
    /// Makes each view and reads its annotations, then those of the sheets themselves. A
    /// view that cannot be made gives each of its annotations the reason.
    pub fn annotations(
        &self,
        modeler: &mut Modeler,
        cancel: Option<&AtomicBool>,
    ) -> Vec<SheetAnnotation> {
        let mut out = Vec::new();
        for (view, job) in &self.views {
            if !self
                .drawing
                .annotations
                .iter()
                .any(|a| a.view.as_ref() == Some(&view.id))
            {
                continue;
            }
            let read = job.as_ref().map_err(Clone::clone).and_then(|job| {
                job.with_view(modeler, cancel, |v, _| {
                    read_annotations(&self.drawing, &view.sheet, Some(v), v.sheet, &{
                        let views = std::slice::from_ref(v);
                        items_of(read_dimensions(&self.drawing, views, self.unit))
                    })
                })
            });
            match read {
                Ok(read) => out.extend(read),
                Err(problem) => out.extend(
                    self.drawing
                        .annotations
                        .iter()
                        .filter(|a| a.view.as_ref() == Some(&view.id))
                        .map(|a| SheetAnnotation {
                            id: a.id.clone(),
                            sheet: a.sheet.clone(),
                            view: a.view.clone(),
                            kind: a.kind.clone(),
                            at: view.position,
                            status: "error",
                            problem: Some(problem.clone()),
                            items: Vec::new(),
                            area: (view.position, view.position),
                        }),
                ),
            }
        }
        for sheet in &self.drawing.sheets {
            if self.sheet.as_ref().is_none_or(|s| s == &sheet.id) {
                let paper = [sheet.width, sheet.height];
                out.extend(read_annotations(&self.drawing, &sheet.id, None, paper, &[]));
            }
        }
        out
    }
}

impl Session {
    pub(crate) fn list_annotations(&mut self, params: Value) -> Result<Value, BusError> {
        let asked: AnnotationsOf = serde_json::from_value(params).map_err(refused)?;
        let found = self
            .annotations(&asked.drawing, asked.sheet.as_ref())
            .map_err(refused)?;
        serde_json::to_value(serde_json::json!({ "annotations": found })).map_err(refused)
    }

    /// What every annotation of a drawing, or of one sheet of it, shows now.
    pub fn annotations(
        &mut self,
        drawing: &DocId,
        sheet: Option<&SheetId>,
    ) -> Result<Vec<SheetAnnotation>, String> {
        let job = self.dimension_job(drawing, sheet)?;
        Ok(job.annotations(self.modeler(), None))
    }
}
