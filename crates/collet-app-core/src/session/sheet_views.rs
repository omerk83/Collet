//! The views of a drawing sheet, turned into what the worker makes: each view's model (here or
//! in a linked file), its direction and its line options.

use collet_commands::Snapshot;
use collet_core::{DocId, SheetId, Unit, ViewId};
use collet_doc::{Drawing, Outline, Scale, View, ViewKind, ViewProjection, ViewSource};
use collet_drawing::{
    Angle, Arrow, Drawn, Gap, Item, Options, Pattern, Region, Tangent, ViewFrame, bend_entries,
    bend_label, broken_point, lining, section_side,
};
use collet_kernel_api::FlatCurve;

use super::Session;
use super::assembly::{ProblemKind, pruned_part};
use crate::drawer::Group;
use crate::drawing::{DrawingJob, ProjectedView};
use crate::view_spec::{ViewSpec, orientation, placement};

/// What a window needs to place one view, before and after its lines arrive.
#[derive(Debug, Clone, PartialEq)]
pub struct SheetViewInfo {
    /// The view.
    pub id: ViewId,
    /// Where the centre of its outline goes on the sheet.
    pub position: [f64; 2],
    /// Its own scale or the sheet's.
    pub scale: Scale,
    /// Which lines it draws.
    pub options: Options,
    /// Components of the assembly it shows that could not be found, and so are not in it.
    pub missing: Vec<String>,
    /// The parts of the view that are drawn: a detail view's circle, a crop.
    pub regions: Vec<Region>,
    /// Spans left out of it.
    pub gaps: Vec<Gap>,
    /// The detail circles drawn on it for the views taken from it, with their letters.
    pub callouts: Vec<(Region, String)>,
    /// What is written under it, such as `DETAIL A  SCALE 2 : 1`, `SECTION B-B` or `SCALE 1 : 2`.
    pub caption: Option<String>,
    /// The cutting lines drawn on it for the section views taken from it.
    pub cuts: Vec<CutLine>,
    /// Of a flat pattern view with no bend table: its bend notes are written, lengths in
    /// this unit.
    pub bend_notes: Option<Unit>,
}

/// A cutting line on the view it is drawn on.
#[derive(Debug, Clone, PartialEq)]
pub struct CutLine {
    /// Its corners.
    pub line: Vec<[f64; 2]>,
    /// The way the arrow at its first end points: the way the section is looked at.
    pub sight: [f64; 2],
    /// The way the arrow at its last end points, which an aligned section turns.
    pub end_sight: [f64; 2],
    /// Its letter.
    pub label: String,
}

impl CutLine {
    /// Its two ends, each with the way its arrow points.
    pub fn ends(&self) -> impl Iterator<Item = ([f64; 2], [f64; 2])> {
        let first = self.line.first().map(|p| (*p, self.sight));
        let last = self.line.last().map(|p| (*p, self.end_sight));
        first.into_iter().chain(last)
    }
}

/// Section lining, and the arrows of a cutting line, in paper millimetres.
const HATCH_SPACING: f64 = 3.0;
const ARROW: f64 = 8.0;

/// The paper distance between the two sides of a break, millimetres.
const BREAK_GAP: f64 = 8.0;

impl SheetViewInfo {
    /// The lines of this view once its projection has arrived, in the view's coordinates
    /// (millimetres of the model).
    pub fn draw(&self, view: &ProjectedView) -> Drawn {
        let mut drawn = view.draw(self.options);
        let spacing = self.on_model(HATCH_SPACING);
        for face in &view.cut_faces {
            // Neighbouring parts are lined different ways.
            let turn = if face.part % 2 == 0 { 0.0 } else { 90.0 };
            let pattern = Pattern::of(face.material.as_deref());
            drawn
                .hatch
                .extend(lining(&face.sides, pattern, turn, spacing));
        }
        let mut drawn = self.shape(drawn);
        if self.regions.is_empty() && self.gaps.is_empty() {
            drawn.frame = view.uncut.map(|outline| centred(outline, &drawn));
        }
        drawn
    }

    /// The notes on the bend lines of a flat pattern view whose lines are `drawn`, with its
    /// middle at `position` on the sheet.
    pub fn notes(&self, view: &ProjectedView, drawn: &Drawn, position: [f64; 2]) -> Vec<Item> {
        let (Some(flat), Some(unit)) = (&view.flat, self.bend_notes) else {
            return Vec::new();
        };
        let frame = ViewFrame::new(drawn, position, self.scale);
        bend_entries(flat, unit)
            .into_iter()
            .map(|bend| {
                let [from, to] = bend.line.map(|p| frame.to_sheet(p));
                bend_label(from, to, bend.note())
            })
            .collect()
    }

    /// Where a point of the view lands once its breaks are closed up.
    pub fn placed(&self, p: [f64; 2]) -> [f64; 2] {
        broken_point(p, &self.gaps, self.break_width())
    }

    /// Where a point of the drawn lines, breaks closed up, is on the whole view.
    pub fn unplaced(&self, p: [f64; 2]) -> [f64; 2] {
        let width = self.break_width();
        let mut out = p;
        let mut gaps = self.gaps.clone();
        gaps.sort_by(|a, b| a.from.total_cmp(&b.from));
        for gap in gaps {
            if out[gap.axis] >= gap.from + width {
                out[gap.axis] += gap.to - gap.from - width;
            } else if out[gap.axis] > gap.from {
                out[gap.axis] = gap.from;
            }
        }
        out
    }

    /// The length on the model that is `paper` millimetres on the sheet.
    fn on_model(&self, paper: f64) -> f64 {
        paper * f64::from(self.scale.1) / f64::from(self.scale.0)
    }

    fn shape(&self, mut drawn: Drawn) -> Drawn {
        // A detail circle is part of the parent's lines; what a view leaves out takes it too.
        for (region, _) in &self.callouts {
            drawn.thin.extend(region.outline());
        }
        for cut in &self.cuts {
            let (lines, heads) = cut_line(cut, self.on_model(ARROW));
            drawn.cutting.extend(lines);
            drawn.arrows.extend(heads);
        }
        for region in &self.regions {
            drawn = drawn.clipped(region);
        }
        // A detail view shows the circle it was cut by.
        for region in &self.regions {
            if matches!(region, Region::Circle { .. }) {
                drawn.thin.extend(region.outline());
            }
        }
        if !self.gaps.is_empty() {
            drawn = drawn.broken(&self.gaps, self.break_width());
        }
        drawn
    }
}

/// The cutting line with a stem `length` long into each end, and the two arrowheads.
fn cut_line(cut: &CutLine, length: f64) -> (Vec<FlatCurve>, Vec<Arrow>) {
    let line = |from, to| FlatCurve::Line { from, to };
    let mut lines: Vec<FlatCurve> = cut.line.windows(2).map(|w| line(w[0], w[1])).collect();
    let mut heads = Vec::new();
    for ([x, y], [sx, sy]) in cut.ends() {
        // The arrow comes to the end of the line from behind.
        lines.push(line([x - sx * length, y - sy * length], [x, y]));
        heads.push(Arrow {
            tip: [x, y],
            way: [sx, sy],
        });
    }
    (lines, heads)
}

/// The cutting line of a section view, and the view it is drawn on.
fn section_of(view: &View, angle: Angle) -> Option<(&ViewId, CutLine)> {
    let ViewKind::Known(ViewProjection::Section {
        from,
        line,
        flip,
        label,
        ..
    }) = &view.view
    else {
        return None;
    };
    let [a, b, ..] = line[..] else {
        return None;
    };
    let side = section_side(a, b, *flip, angle)?;
    let sight = [-side[0], -side[1]];
    let cut = CutLine {
        line: line.clone(),
        sight,
        end_sight: end_sight(line, sight),
        label: label.clone(),
    };
    Some((from, cut))
}

/// `outline` grown evenly about its middle until it takes in what is drawn, which an
/// aligned section can reach past: the middle is what keeps a view in line with its parent.
fn centred(outline: ([f64; 2], [f64; 2]), drawn: &Drawn) -> ([f64; 2], [f64; 2]) {
    let (low, high) = outline;
    let middle = [(low[0] + high[0]) / 2.0, (low[1] + high[1]) / 2.0];
    let mut half = [(high[0] - low[0]) / 2.0, (high[1] - low[1]) / 2.0];
    if let Some((from, to)) = drawn.bounds() {
        for i in 0..2 {
            half[i] = half[i].max(middle[i] - from[i]).max(to[i] - middle[i]);
        }
    }
    (
        [middle[0] - half[0], middle[1] - half[1]],
        [middle[0] + half[0], middle[1] + half[1]],
    )
}

/// The sight at the far end of a cutting line: turned with the second leg of an aligned
/// section, and the same as at the near end for a full or half one.
fn end_sight(line: &[[f64; 2]], sight: [f64; 2]) -> [f64; 2] {
    let [a, b, c] = line[..] else {
        return sight;
    };
    let (first, second) = ([b[0] - a[0], b[1] - a[1]], [c[0] - b[0], c[1] - b[1]]);
    let along = first[0] * second[0] + first[1] * second[1];
    let size = first[0].hypot(first[1]) * second[0].hypot(second[1]);
    if along <= 1e-6 * size {
        return sight;
    }
    let (sin, cos) = (first[0] * second[1] - first[1] * second[0])
        .atan2(along)
        .sin_cos();
    [
        cos * sight[0] - sin * sight[1],
        sin * sight[0] + cos * sight[1],
    ]
}

/// The spans to leave out; one that is reversed or overlaps an earlier one is passed over.
fn gaps(breaks: &[collet_doc::Break]) -> Vec<Gap> {
    let mut out: Vec<Gap> = Vec::new();
    for b in breaks {
        let gap = Gap {
            axis: usize::from(b.runs == "horizontal"),
            from: b.from,
            to: b.to,
        };
        let overlaps = out
            .iter()
            .any(|a| a.axis == gap.axis && a.from < gap.to && gap.from < a.to);
        if gap.to > gap.from && !overlaps {
            out.push(gap);
        }
    }
    out
}

fn region(outline: &Outline) -> Region {
    match outline {
        Outline::Circle { centre, radius, .. } => Region::Circle {
            centre: *centre,
            radius: *radius,
        },
        Outline::Polygon { points, .. } => Region::Polygon(points.clone()),
    }
}

/// The circle a detail view shows, and its letter.
fn detail_of(view: &View) -> Option<(&ViewId, Region, &str)> {
    let ViewKind::Known(ViewProjection::Detail {
        from,
        centre,
        radius,
        label,
        ..
    }) = &view.view
    else {
        return None;
    };
    let circle = Region::Circle {
        centre: *centre,
        radius: *radius,
    };
    Some((from, circle, label))
}

/// What it takes to place and clip `view`, which follows `sheet_scale` without its own.
fn view_info(drawing: &Drawing, view: &View, sheet_scale: Scale, unit: Unit) -> SheetViewInfo {
    let detail = detail_of(view);
    // A file edited by hand may hold what the commands refuse.
    let scale = Some(view.scale.unwrap_or(sheet_scale))
        .filter(|s| s.check().is_ok())
        .unwrap_or(Scale::FULL);
    let flat = match &view.view {
        ViewKind::Known(ViewProjection::FlatPattern { notes, .. }) => Some(*notes),
        _ => None,
    };
    let listed = drawing
        .tables
        .iter()
        .any(|t| t.kind == "bend" && t.view == view.id);
    SheetViewInfo {
        bend_notes: (flat == Some(true) && !listed).then_some(unit),
        id: view.id.clone(),
        position: view.position,
        scale,
        options: view_options(&view.display),
        missing: Vec::new(),
        regions: detail
            .iter()
            .map(|(_, circle, _)| circle.clone())
            .chain(view.crop.as_ref().map(region))
            .collect(),
        gaps: gaps(&view.breaks),
        callouts: drawing
            .views_on(&view.sheet)
            .filter_map(|child| detail_of(child))
            .filter(|(from, ..)| **from == view.id)
            .map(|(_, circle, label)| (circle, label.to_owned()))
            .collect(),
        cuts: drawing
            .views_on(&view.sheet)
            .filter_map(|child| section_of(child, angle_of(drawing, &child.sheet)))
            .filter(|(from, _)| **from == view.id)
            .map(|(_, cut)| cut)
            .collect(),
        caption: match detail {
            Some((.., label)) => Some(format!("DETAIL {label}  {}", scaled(scale))),
            None => {
                let section = match &view.view {
                    ViewKind::Known(ViewProjection::Section { label, .. }) => {
                        Some(format!("SECTION {label}-{label}"))
                    }
                    _ => None,
                };
                // ASME: a view at a scale other than the sheet's states it.
                let own = (scale != sheet_scale).then(|| scaled(scale));
                let section = section.or_else(|| flat.map(|_| "FLAT PATTERN".to_owned()));
                match (section, own) {
                    (Some(section), Some(own)) => Some(format!("{section}  {own}")),
                    (section, own) => section.or(own),
                }
            }
        },
    }
}

fn scaled(scale: Scale) -> String {
    format!("SCALE {} : {}", scale.0, scale.1)
}

impl SheetViewInfo {
    /// Where the lines of this view go on the sheet, and the width a break leaves, both
    /// given its projection.
    pub fn frame(&self, view: &ProjectedView) -> (ViewFrame, f64) {
        let drawn = self.draw(view);
        let frame = ViewFrame::new(&drawn, self.position, self.scale);
        (frame, self.break_width())
    }

    /// The width between the sides of a break, millimetres of the model.
    fn break_width(&self) -> f64 {
        BREAK_GAP * f64::from(self.scale.1) / f64::from(self.scale.0)
    }
}

/// What a view's display settings ask the drawer for.
pub fn view_options(display: &collet_doc::ViewDisplay) -> Options {
    Options {
        hidden: display.hidden == "shown",
        tangent: match display.tangent.as_str() {
            "phantom" => Tangent::Phantom,
            "removed" => Tangent::Removed,
            _ => Tangent::Visible,
        },
        centre_marks: display.centre_marks,
        centre_lines: display.centre_lines,
    }
}

/// The projection angle the views of `sheet` are folded out by.
fn angle_of(drawing: &Drawing, sheet: &SheetId) -> Angle {
    if drawing.projection_on(sheet) == "first_angle" {
        Angle::First
    } else {
        Angle::Third
    }
}

/// The direction of `view`, and the pockets cut into it.
fn spec_of(drawing: &Drawing, view: &View, depth: usize) -> Result<ViewSpec, String> {
    let base = spec(drawing, &view.id, depth)?;
    // A detail takes its parent's whole drawing, which is already apart.
    let detail = matches!(view.view, ViewKind::Known(ViewProjection::Detail { .. }));
    if view.exploded && !detail {
        if matches!(base, ViewSpec::Section { .. }) || !view.broken_out.is_empty() {
            return Err("an exploded view is not sectioned".to_owned());
        }
        return Ok(ViewSpec::Exploded(Box::new(base)));
    }
    if view.broken_out.is_empty() {
        return Ok(base);
    }
    if matches!(base, ViewSpec::Section { .. }) {
        return Err("a section view cannot be broken out as well".to_owned());
    }
    Ok(ViewSpec::BrokenOut {
        base: Box::new(base),
        pockets: view.broken_out.clone(),
        view: view.id.clone(),
    })
}

/// The direction of `view`, from the chain of views it is derived from.
fn spec(drawing: &Drawing, view: &ViewId, depth: usize) -> Result<ViewSpec, String> {
    let newer = || "this view was made by a newer version of Collet".to_owned();
    // A file edited by hand could make views derive from each other.
    if depth > drawing.views.len() {
        return Err("the views this one derives from go in a circle".to_owned());
    }
    let found = drawing
        .view(view)
        .ok_or("the view it derives from is gone")?;
    let angle = angle_of(drawing, &found.sheet);
    let ViewKind::Known(kind) = &found.view else {
        return Err(newer());
    };
    match kind {
        ViewProjection::Named { orientation: o, .. } => orientation(o).ok_or_else(newer),
        ViewProjection::FlatPattern { flip, k_factor, .. } => Ok(ViewSpec::FlatPattern {
            flip: *flip,
            k_factor: *k_factor,
        }),
        ViewProjection::Projected {
            from, direction, ..
        } => Ok(ViewSpec::Projected {
            parent: Box::new(spec(drawing, from, depth + 1)?),
            placement: placement(direction).ok_or_else(newer)?,
            angle,
        }),
        ViewProjection::Auxiliary {
            from, edge, flip, ..
        } => Ok(ViewSpec::Auxiliary {
            parent: Box::new(spec(drawing, from, depth + 1)?),
            edge: edge.clone(),
            flip: *flip,
            angle,
        }),
        // A detail view shows what its parent does, pockets and all; its circle is a matter
        // of drawing.
        ViewProjection::Detail { from, .. } => {
            let parent = drawing
                .view(from)
                .ok_or("the view it derives from is gone")?;
            spec_of(drawing, parent, depth + 1)
        }
        ViewProjection::Section {
            from,
            line,
            flip,
            uncut,
            ..
        } => Ok(ViewSpec::Section {
            uncut: uncut.clone(),
            parent: Box::new(spec(drawing, from, depth + 1)?),
            line: line.clone(),
            flip: *flip,
            angle,
            view: view.clone(),
        }),
    }
}

impl Session {
    /// What making one view of a sheet needs, without the kernel except for an assembly's
    /// mates.
    pub(super) fn sheet_view_job(
        &mut self,
        drawing: &Drawing,
        view: &collet_doc::View,
    ) -> Result<(DrawingJob, ViewSpec, SheetViewInfo), String> {
        let sheet = drawing
            .sheet(&view.sheet)
            .ok_or_else(|| format!("there is no sheet `{}`", view.sheet))?;
        let (job, _) = self.linked_job(&view.source)?;
        let direction = spec_of(drawing, view, 0)?;
        let unit = self.bus.working().project.units.length;
        Ok((job, direction, view_info(drawing, view, sheet.scale, unit)))
    }

    /// What a view of `source`, as a drawing links it, is built from.
    fn linked_job(&mut self, source: &ViewSource) -> Result<(DrawingJob, Vec<String>), String> {
        let own = self.source_of(self.bus.working());
        let kinds = self.feature_set();
        let document: &DocId = &source.document;
        let linked = match &source.file {
            Some(file) => self.loader_for(&own).open(&own.dir.join(file))?,
            None => own,
        };
        let local = source.file.is_none();
        if linked.project.assembly(document).is_some() {
            let state = self
                .assembly_state_in(&linked, document)
                .map_err(|e| e.to_string())?;
            let missing = state
                .problems
                .iter()
                .filter(|p| p.kind == ProblemKind::Missing)
                .map(|p| p.message.clone())
                .collect();
            // Mates of this project's assembly are solved again; a linked file's poses were
            // solved when it was saved.
            let solved = local
                .then(|| self.assembly_mechanism(document))
                .flatten()
                .map(|m| m.motion().copies)
                .unwrap_or_default();
            let mut job = DrawingJob::assembly(&state, &solved, kinds);
            if let Some(assembly) = linked.project.assembly(document) {
                job = job.exploding(assembly);
            }
            return Ok((job, missing));
        }
        let part = linked
            .project
            .part(document)
            .ok_or_else(|| format!("there is no part or assembly `{document}` to show"))?;
        if let Some(configuration) = &source.configuration
            && part.configuration(configuration).is_none()
        {
            return Err(format!(
                "part `{}` has no configuration `{configuration}`",
                part.name
            ));
        }
        let mut snapshot = if local {
            self.working_snapshot()
        } else {
            Snapshot::new(pruned_part(&linked.project, document))
        };
        // No configuration in a drawing means Default, whatever the part has active.
        match &source.configuration {
            Some(configuration) => snapshot
                .active
                .insert(document.clone(), configuration.clone()),
            None => snapshot.active.remove(document),
        };
        Ok((
            DrawingJob::part(snapshot, document.clone(), kinds),
            Vec::new(),
        ))
    }

    /// The views of `sheet`, grouped by the model they show.
    pub(super) fn sheet_groups(
        &mut self,
        drawing: &DocId,
        sheet: &SheetId,
    ) -> Result<(Vec<SheetViewInfo>, Vec<Group>), String> {
        let found = self
            .bus
            .working()
            .project
            .drawing(drawing)
            .cloned()
            .ok_or_else(|| format!("there is no drawing `{drawing}`"))?;
        let scale = found
            .sheet(sheet)
            .ok_or_else(|| format!("there is no sheet `{sheet}`"))?
            .scale;
        let unit = self.bus.working().project.units.length;
        let mut infos = Vec::new();
        let mut groups: Vec<(&ViewSource, Group, Vec<String>)> = Vec::new();
        for view in found.views_on(sheet) {
            let index = infos.len();
            infos.push(view_info(&found, view, scale, unit));
            let direction = spec_of(&found, view, 0);
            let at = match groups.iter().position(|(s, _, _)| *s == &view.source) {
                Some(at) => at,
                None => {
                    let (model, missing) = match self.linked_job(&view.source) {
                        Ok((job, missing)) => (Ok(job), missing),
                        Err(why) => (Err(why), Vec::new()),
                    };
                    let group = Group {
                        model,
                        views: Vec::new(),
                    };
                    groups.push((&view.source, group, missing));
                    groups.len() - 1
                }
            };
            infos[index].missing.clone_from(&groups[at].2);
            match direction {
                Ok(direction) => groups[at].1.views.push((index, direction)),
                // A view with no direction is answered with why, on its own.
                Err(why) => {
                    let front = collet_drawing::named(collet_drawing::Orientation::Front);
                    let alone = Group {
                        model: Err(why),
                        views: vec![(index, ViewSpec::Fixed(front))],
                    };
                    groups.push((&view.source, alone, Vec::new()));
                }
            }
        }
        Ok((infos, groups.into_iter().map(|(_, g, _)| g).collect()))
    }

    /// Starts making every view of a sheet off the calling thread, superseding what was asked
    /// for before. Returns the job's number and the views, in the order the indexes of
    /// [`Session::poll_drawing`] count them. `None` without a worker.
    pub fn submit_sheet(
        &mut self,
        drawing: &DocId,
        sheet: &SheetId,
    ) -> Result<Option<(u64, Vec<SheetViewInfo>)>, String> {
        // Mates of an assembly of this project are solved on this thread.
        let solving = self
            .bus
            .working()
            .project
            .drawing(drawing)
            .is_some_and(|d| {
                d.views_on(sheet).any(|v| {
                    v.source.file.is_none()
                        && self
                            .bus
                            .working()
                            .project
                            .assembly(&v.source.document)
                            .is_some()
                })
            });
        self.ready_drawer(solving)?;
        let (infos, groups) = self.sheet_groups(drawing, sheet)?;
        Ok(self.drawer.as_mut().map(|d| (d.submit(groups), infos)))
    }
}
