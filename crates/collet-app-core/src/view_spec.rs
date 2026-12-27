//! How a view's direction follows from what it is derived from. A view folded out of another
//! is worked out from that one; an auxiliary view also needs the model, for its edge.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use collet_core::{ComponentId, FeatureId, ViewId};
use collet_drawing::{
    Anchor, Angle, Orientation, Placement, Thread, auxiliary, named, projected, up,
};
use collet_kernel_api::geom::{cross, dot, norm};
use collet_kernel_api::{Curve, View};
use collet_naming::resolve_edge;

use crate::drawing::{DrawingJob, DrawingModel, ProjectedView};
use crate::modeling::Modeler;
use crate::section::{
    Leg, cut_faces, drop_junction, lengthwise, lies_along, placed, pocket, seams, section,
    trace_pieces, turned, world,
};

/// What a view looks from.
#[derive(Debug, Clone)]
pub enum ViewSpec {
    /// A direction already known.
    Fixed(View),
    /// A sheet metal part laid flat.
    FlatPattern {
        /// Seen from the other side.
        flip: bool,
        /// The K-factor, if not the part's own.
        k_factor: Option<f64>,
    },
    /// Folded out of `parent`.
    Projected {
        /// The view it comes from.
        parent: Box<ViewSpec>,
        /// Where it is placed.
        placement: Placement,
        /// The drawing's projection angle.
        angle: Angle,
    },
    /// `parent` cut along a line drawn on it, seen square to the line.
    Section {
        /// The view the line is drawn on.
        parent: Box<ViewSpec>,
        /// The cutting line, in that view's coordinates.
        line: Vec<[f64; 2]>,
        /// Looking from the other side.
        flip: bool,
        /// Components the cut leaves whole, besides fasteners.
        uncut: Vec<Vec<ComponentId>>,
        /// The drawing's projection angle.
        angle: Angle,
        /// The section view, which names what the cut leaves.
        view: ViewId,
    },
    /// A view of an assembly with its components moved apart.
    Exploded(Box<ViewSpec>),
    /// `base` with pockets cut into it.
    BrokenOut {
        /// The view as it is without them.
        base: Box<ViewSpec>,
        /// The pockets.
        pockets: Vec<collet_doc::BrokenOut>,
        /// The view, which names what they leave.
        view: ViewId,
    },
    /// Square to an edge that `parent` shows.
    Auxiliary {
        /// The view it comes from.
        parent: Box<ViewSpec>,
        /// The edge, as the drawing stores it.
        edge: Box<collet_doc::ViewAnchor>,
        /// Looking from the other side.
        flip: bool,
        /// The drawing's projection angle.
        angle: Angle,
    },
}

/// The orientation a drawing file calls `name`.
pub(crate) fn orientation(name: &str) -> Option<ViewSpec> {
    let orientation = match name {
        "front" => Orientation::Front,
        "back" => Orientation::Back,
        "top" => Orientation::Top,
        "bottom" => Orientation::Bottom,
        "left" => Orientation::Left,
        "right" => Orientation::Right,
        "isometric" => Orientation::Isometric,
        _ => return None,
    };
    Some(ViewSpec::Fixed(named(orientation)))
}

/// The side a drawing file calls `name`.
pub(crate) fn placement(name: &str) -> Option<Placement> {
    Some(match name {
        "left" => Placement::Left,
        "right" => Placement::Right,
        "up" => Placement::Up,
        "down" => Placement::Down,
        "up_left" => Placement::UpLeft,
        "up_right" => Placement::UpRight,
        "down_left" => Placement::DownLeft,
        "down_right" => Placement::DownRight,
        _ => return None,
    })
}

impl ViewSpec {
    /// The direction of the view of `model`.
    pub fn resolve(&self, model: &DrawingModel) -> Result<View, String> {
        match self {
            ViewSpec::Fixed(view) => Ok(*view),
            ViewSpec::FlatPattern { .. } => Ok(named(Orientation::Top)),
            ViewSpec::Exploded(base) => base.resolve(model),
            ViewSpec::BrokenOut { base, .. } => base.resolve(model),
            ViewSpec::Section {
                parent,
                line,
                flip,
                angle,
                ..
            } => {
                let parent = parent.resolve(model)?;
                let [a, b, ..] = line[..] else {
                    return Err("a section needs a cutting line".to_owned());
                };
                auxiliary(&parent, a, b, *flip, *angle)
                    .ok_or_else(|| "the cutting line has no length".to_owned())
            }
            ViewSpec::Projected {
                parent,
                placement,
                angle,
            } => Ok(projected(&parent.resolve(model)?, *placement, *angle)),
            ViewSpec::Auxiliary {
                parent: parent_spec,
                edge,
                flip,
                angle,
            } => {
                let parent = parent_spec.resolve(model)?;
                let gone = || "the edge the view folds about is not in the model".to_owned();
                let body = model
                    .bodies
                    .iter()
                    .find(|b| {
                        b.component == edge.component
                            && b.body.key.feature == edge.body.feature
                            && b.body.key.slot == edge.body.slot
                    })
                    .ok_or_else(gone)?;
                let Ok(Anchor::Edge(name)) = edge.anchor.parse() else {
                    return Err("an auxiliary view folds about an edge".to_owned());
                };
                let found = resolve_edge(&body.body.names, &name, &|f| body.presence(f)).entities();
                // Every piece of a split edge must lie the same way, so that it does not
                // matter which the kernel lists first.
                let mut lines =
                    found
                        .iter()
                        .map(|e| match body.body.topology.edge(*e).map(|e| e.curve) {
                            Some(Curve::Line { dir }) => Some(dir),
                            _ => None,
                        });
                let dir = lines.next().flatten().ok_or_else(gone)?;
                if !lines.all(|d| d.is_some_and(|d| norm(cross(d, dir)) < 1e-6)) {
                    return Err(gone());
                }
                let mut dir = body.placement.map_or(dir, |m| m.direction(dir));
                // An edge on the turned leg of an aligned section is seen turned.
                if let ViewSpec::Section {
                    parent: under,
                    line,
                    ..
                } = &**parent_spec
                    && let Some(edge) = found.first().and_then(|e| body.body.topology.edge(*e))
                {
                    let at = edge.midpoint;
                    let at = body.placement.map_or(at, |m| m.point(at));
                    dir = turned(&under.resolve(model)?, line, at, dir);
                }
                let on_sheet = [dot(dir, parent.right), dot(dir, up(&parent))];
                // A mate's solved pose is not exact: less than this is end on.
                (on_sheet[0].hypot(on_sheet[1]) > 1e-6)
                    .then(|| auxiliary(&parent, [0.0, 0.0], on_sheet, *flip, *angle))
                    .flatten()
                    .ok_or_else(|| "the edge the view folds about is seen end on".to_owned())
            }
        }
    }

    /// The view, ready to draw: of `model`, or, where it is cut, of `job`'s model built again
    /// with the cuts made.
    pub(crate) fn draw(
        &self,
        job: &DrawingJob,
        model: &Arc<DrawingModel>,
        modeler: &mut Modeler,
        cancel: Option<&AtomicBool>,
    ) -> Result<ProjectedView, String> {
        let direction = self.resolve(model)?;
        match self {
            ViewSpec::FlatPattern { flip, k_factor } => {
                job.flat(model, modeler, *flip, *k_factor, direction)
            }
            ViewSpec::Exploded(base) => {
                let mut drawn = base.draw(job, &Arc::new(model.exploded()), modeler, cancel)?;
                drawn.trails = trails(model, modeler, &direction)?;
                Ok(drawn)
            }
            ViewSpec::Section {
                parent,
                line,
                view,
                uncut,
                ..
            } => {
                let parent = parent.resolve(model)?;
                let legs = section(model, modeler, &parent, direction.toward, line)?;
                let outline = model
                    .project(modeler, direction)?
                    .draw(Default::default())
                    .bounds();
                let pieces = Pieces {
                    job,
                    model,
                    view,
                    uncut,
                    legs: &legs,
                };
                let (cut, made) = pieces.build(modeler, cancel, false)?;
                let cut = Arc::new(cut);
                let mut projected = cut.project(modeler, direction)?;
                projected.uncut = outline;
                let faces = cut_faces(&cut, modeler, &direction, &made)?;
                // What is lined is the section of the part without the ribs cut lengthwise.
                projected.cut_faces = if pieces.has_ribs() {
                    let (bare, made) = pieces.build(modeler, cancel, true)?;
                    let lined = cut_faces(&Arc::new(bare), modeler, &direction, &made)?;
                    projected.seams = seams(&lined, &faces);
                    lined
                } else {
                    faces
                };
                if let (Some(turned), [_, corner, _]) = (legs.get(1), &line[..])
                    && turned.turn.is_some()
                {
                    let along = legs[0].cut.along();
                    let corner = world(&parent, *corner);
                    drop_junction(&mut projected.projection, &cut, &made, corner, along);
                }
                Ok(projected)
            }
            ViewSpec::BrokenOut { pockets, view, .. } => {
                let cuts = pockets
                    .iter()
                    .map(|p| pocket(model, modeler, &direction, &p.outline, p.depth))
                    .collect::<Result<Vec<_>, _>>()?;
                let (cut_job, made) = job.cut(view, &cuts, &[], &[], 0)?;
                let mut cut = cut_job.build(modeler, cancel)?;
                trace_pieces(&mut cut, model, &made);
                let cut = Arc::new(cut);
                let mut projected = cut.project(modeler, direction)?;
                projected.cut_faces = cut_faces(&cut, modeler, &direction, &made)?;
                Ok(projected)
            }
            ViewSpec::Auxiliary { parent, .. } => {
                let parent = parent.resolve(model)?;
                let mid = centre(&model.project(modeler, parent)?);
                let mut own = model.project(modeler, direction)?;
                own.uncut = in_line(&own, &parent, mid);
                Ok(own)
            }
            _ => model.project(modeler, direction),
        }
    }
}

/// What the pieces of a section are built from.
struct Pieces<'a> {
    job: &'a DrawingJob,
    /// The model uncut.
    model: &'a DrawingModel,
    view: &'a ViewId,
    uncut: &'a [Vec<ComponentId>],
    legs: &'a [Leg],
}

impl Pieces<'_> {
    fn ribs(&self, leg: &Leg) -> Vec<(Vec<ComponentId>, FeatureId)> {
        lengthwise(self.model, &leg.cut, leg.toward, &self.job.ribs())
    }

    fn has_ribs(&self) -> bool {
        self.legs.iter().any(|leg| !self.ribs(leg).is_empty())
    }

    /// Every leg cut, turned into line and put together; `bare` leaves out the ribs that are
    /// cut lengthwise. With the features that made the cuts.
    fn build(
        &self,
        modeler: &mut Modeler,
        cancel: Option<&AtomicBool>,
        bare: bool,
    ) -> Result<(DrawingModel, Vec<FeatureId>), String> {
        let fasteners = self.job.fasteners();
        let mut whole_model = DrawingModel {
            bodies: Vec::new(),
            threads: Vec::new(),
        };
        let mut all = Vec::new();
        for (number, leg) in self.legs.iter().enumerate() {
            // Fasteners, and what was asked for, stay whole where the cut meets them.
            let mut whole = Vec::new();
            for body in &self.model.bodies {
                let path = &body.component;
                let listed = self
                    .uncut
                    .iter()
                    .any(|u| !u.is_empty() && path.starts_with(u))
                    || (fasteners.contains(path) && lies_along(body, leg.toward));
                if listed && leg.cut.passes_through(modeler, body, leg.toward)? {
                    whole.push(path.clone());
                }
            }
            let ribs = if bare { self.ribs(leg) } else { Vec::new() };
            let cuts = std::slice::from_ref(&leg.cut);
            let (job, made) = self.job.cut(self.view, cuts, &whole, &ribs, number)?;
            let mut cut = job.build(modeler, cancel)?;
            trace_pieces(&mut cut, self.model, &made);
            if let Some(turn) = &leg.turn {
                for body in &mut cut.bodies {
                    body.placement = Some(placed(turn, body.placement));
                }
            }
            let first = whole_model.bodies.len();
            whole_model.bodies.append(&mut cut.bodies);
            whole_model
                .threads
                .extend(cut.threads.into_iter().map(|t| Thread {
                    part: first + t.part,
                    ..t
                }));
            all.extend(made);
        }
        Ok((whole_model, all))
    }
}

/// The middle of the lines of a view, in its own coordinates.
fn centre(view: &ProjectedView) -> Option<[f64; 2]> {
    let (low, high) = view.draw(Default::default()).bounds()?;
    Some([(low[0] + high[0]) / 2.0, (low[1] + high[1]) / 2.0])
}

/// The box an auxiliary view is placed by. A view's position is the middle of its box; this
/// one puts that middle where its parent's is along the edge folded about, so that two views
/// placed square to the edge from one another are in line (ADR-0058's sheet placement).
fn in_line(
    view: &ProjectedView,
    parent: &View,
    parent_mid: Option<[f64; 2]>,
) -> Option<([f64; 2], [f64; 2])> {
    let (low, high) = view.draw(Default::default()).bounds()?;
    let mid = parent_mid?;
    let toward = view.view.toward;
    let aside = [dot(toward, parent.right), dot(toward, up(parent))];
    let long = aside[0].hypot(aside[1]);
    if long < 1e-9 {
        return None;
    }
    // A fold keeps distances along the edge, so the two share this coordinate.
    let along = [-aside[1] / long, aside[0] / long];
    let own = [(low[0] + high[0]) / 2.0, (low[1] + high[1]) / 2.0];
    let off = (mid[0] - own[0]) * along[0] + (mid[1] - own[1]) * along[1];
    let by = [along[0] * off, along[1] * off];
    Some((
        [low[0] + by[0], low[1] + by[1]],
        [high[0] + by[0], high[1] + by[1]],
    ))
}

/// The explode lines of a view from `view` of `model` (unexploded): for each component that
/// moves, the way the middle of its box goes, a line a step.
fn trails(
    model: &DrawingModel,
    modeler: &mut Modeler,
    view: &View,
) -> Result<Vec<[[f64; 2]; 2]>, String> {
    // By top component: the box round its bodies where it sits, and its moves.
    let mut moved = BTreeMap::new();
    for body in &model.bodies {
        let Some(top) = body.component.first() else {
            continue;
        };
        if body.explode.is_empty() {
            continue;
        }
        let (low, high) = modeler
            .kernel_mut()
            .bounds(body.body.kernel)
            .map_err(|e| e.to_string())?;
        let (from, to, _) =
            moved
                .entry(top)
                .or_insert(([f64::INFINITY; 3], [f64::NEG_INFINITY; 3], &body.explode));
        for n in 0..8 {
            let corner = std::array::from_fn(|i| if n >> i & 1 == 0 { low[i] } else { high[i] });
            let p = body.placement.map_or(corner, |m| m.point(corner));
            *from = [0, 1, 2].map(|i| from[i].min(p[i]));
            *to = [0, 1, 2].map(|i| to[i].max(p[i]));
        }
    }
    let flat = |p: [f64; 3]| [dot(p, view.right), dot(p, up(view))];
    let mut out = Vec::new();
    for (low, high, steps) in moved.into_values() {
        let mut at = [0, 1, 2].map(|i| (low[i] + high[i]) / 2.0);
        for step in steps {
            let next = [0, 1, 2].map(|i| at[i] + step[i]);
            let (from, to) = (flat(at), flat(next));
            // A move straight at the viewer draws nothing.
            if (to[0] - from[0]).hypot(to[1] - from[1]) > 1e-6 {
                out.push([from, to]);
            }
            at = next;
        }
    }
    Ok(out)
}
