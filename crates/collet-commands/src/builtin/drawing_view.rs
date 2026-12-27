//! Commands on the views of a drawing (ADR-0060, ADR-0061).
//!
//! A projected view stays in line with the view it comes from: one to the left or right keeps
//! its parent's height, one above or below its parent's place across, and moving a parent takes
//! them along (an auxiliary view goes the whole way with its parent). A view derived
//! from another shows what that one shows.

use std::sync::Arc;

use collet_core::{ComponentId, ConfigId, DocId, SheetId, ViewId};
use collet_doc::{
    Break, BrokenOut, DIRECTIONS, Drawing, ORIENTATIONS, Object, Outline, Scale, View, ViewAnchor,
    ViewDisplay, ViewKind, ViewProjection, ViewSource,
};
use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize};

use super::drawing::{ModelRef, edit_drawing, model_of};
use super::{non_empty, rejected};
use crate::registry::{Command, CommandError, Ctx};
use crate::snapshot::Snapshot;

/// The command that adds a view.
pub const ADD: &str = "view.add";
/// The command that adds the front, top and right views.
pub const ADD_STANDARD: &str = "view.add_standard";

pub(super) fn commands() -> Vec<Command> {
    vec![
        Command::mutation(
            ADD,
            "Add drawing view",
            "Adds a view to a sheet. `kind` is {\"kind\":\"named\",\"orientation\":...} (front, \
             back, top, bottom, left, right, isometric), {\"kind\":\"projected\",\"from\":view,\
             \"direction\":...} (left, right, up, down, up_left...) or {\"kind\":\"auxiliary\",\
             \"from\":view,\"edge\":...,\"flip\":false} or {\"kind\":\"detail\",\
             \"from\":view,\"centre\":[x,y],\"radius\":r} (a circle of that view, drawn at twice its \
             scale unless `scale` says otherwise; points are model millimetres in that view, \
             from where the model origin lands), or {\"kind\":\"section\",\
             \"from\":view,\"line\":[[x,y],[x,y]],\"flip\":false} (cut along that line of \
             the view; three points make a half section if the line turns at a right angle, and an aligned one if it \
             turns by less; `uncut` lists component id chains to leave \
             whole, such as shafts; standard fasteners and ribs cut lengthwise need no listing), or \
             {\"kind\":\"flat_pattern\",\"flip\":false,\"notes\":true} (a sheet metal part laid \
             flat, with a note on each bend line unless `notes` is false or a `bend` table lists \
             them; `flip` sees it from the other side; `k_factor`, 0 to 1, if the part is not to be \
             unfolded by its base flange's). Named and flat pattern views take `model` \
             (as in `drawing.create`; default the drawing's); the others show what their parent \
             shows. `position` is where the centre of the view sits, in millimetres on the \
             sheet. `scale` ([1,2] is 1:2) is the sheet's if left out.",
            add,
        ),
        Command::mutation(
            ADD_STANDARD,
            "Add standard views",
            "Adds the front view at `position` and the top and right views in line with it, \
             placed for the drawing's projection angle, `spacing` ([across, up] millimetres) \
             apart.",
            add_standard,
        ),
        Command::mutation(
            "view.set",
            "Drawing view properties",
            "Changes a view's `position` (views projected from it move along; a projected \
             view only moves along its own line), `scale` (null follows the sheet), \
             `display` (`hidden`: removed or shown; `tangent`: visible, phantom or removed; \
             `centre_marks`, `centre_lines`), `name`, `configuration` (null is Default), \
             what it looks from (`orientation`, `direction`, `flip`), a detail view's \
             `centre` and `radius`, a flat pattern view's `flip`, `notes` and `k_factor` (null is the base flange's), `crop` (null shows all; {\"shape\":\"circle\",\"centre\":\
             [x,y],\"radius\":r} or {\"shape\":\"polygon\",\"points\":[...]}) or `breaks` \
             (spans left out: {\"runs\":\"vertical\" (a span of x) or \"horizontal\",\
             \"from\":a,\"to\":b}), a section view's `line` and `flip`, or `broken_out` \
             (pockets: {\"outline\":[...],\"depth\":d}, `depth` from the front of the model).",
            set,
        ),
        Command::mutation(
            "view.delete",
            "Delete drawing view",
            "Removes a view and the views derived from it.",
            delete,
        ),
    ]
}

/// The lines a view draws; what is left out stays.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Display {
    /// `removed` or `shown`.
    #[serde(default)]
    hidden: Option<String>,
    /// `visible`, `phantom` or `removed`.
    #[serde(default)]
    tangent: Option<String>,
    /// Crosses on circles.
    #[serde(default)]
    centre_marks: Option<bool>,
    /// Axes of round faces.
    #[serde(default)]
    centre_lines: Option<bool>,
}

fn one_of(value: &str, allowed: &[&str], what: &str) -> Result<String, CommandError> {
    if allowed.contains(&value) {
        Ok(value.to_owned())
    } else {
        Err(rejected(format!(
            "`{value}` is not {what}; use {}",
            allowed.join(", ")
        )))
    }
}

impl Display {
    fn lay_over(self, display: &mut ViewDisplay) -> Result<(), CommandError> {
        if let Some(hidden) = self.hidden {
            display.hidden = one_of(&hidden, &["removed", "shown"], "a hidden line style")?;
        }
        if let Some(tangent) = self.tangent {
            let styles = ["visible", "phantom", "removed"];
            display.tangent = one_of(&tangent, &styles, "a tangent edge style")?;
        }
        display.centre_marks = self.centre_marks.unwrap_or(display.centre_marks);
        display.centre_lines = self.centre_lines.unwrap_or(display.centre_lines);
        Ok(())
    }
}

fn checked_position(position: [f64; 2]) -> Result<[f64; 2], CommandError> {
    if position
        .iter()
        .all(|v| v.is_finite() && v.abs() <= 100_000.0)
    {
        Ok(position)
    } else {
        Err(rejected("the view would not be on any sheet"))
    }
}

fn checked_scale(scale: Scale) -> Result<Scale, CommandError> {
    scale.check().map_err(rejected)?;
    Ok(scale)
}

fn view<'a>(drawing: &'a Drawing, id: &ViewId) -> Result<&'a Arc<View>, CommandError> {
    drawing.view(id).ok_or_else(|| CommandError::NotFound {
        what: "view",
        id: id.to_string(),
    })
}

/// The view `kind` comes from, if it comes from one.
fn parent(kind: &ViewKind) -> Option<&ViewId> {
    match kind {
        ViewKind::Known(
            ViewProjection::Projected { from, .. }
            | ViewProjection::Auxiliary { from, .. }
            | ViewProjection::Section { from, .. }
            | ViewProjection::Detail { from, .. },
        ) => Some(from),
        _ => None,
    }
}

/// Which coordinate a view of this `kind` shares with its parent: 0 its place across, 1 its
/// height.
fn held(kind: &ViewKind) -> Option<usize> {
    match kind {
        ViewKind::Known(ViewProjection::Projected { direction, .. }) => match direction.as_str() {
            "left" | "right" => Some(1),
            "up" | "down" => Some(0),
            _ => None,
        },
        // Square to a level or upright cutting line it sits in line with its parent.
        ViewKind::Known(ViewProjection::Section { line, .. }) => match line[..] {
            [a, b, ..] if (a[1] - b[1]).abs() < 1e-9 => Some(0),
            [a, b, ..] if (a[0] - b[0]).abs() < 1e-9 => Some(1),
            _ => None,
        },
        _ => None,
    }
}

/// `position`, held in line with the parent of a view of this `kind`.
fn aligned(drawing: &Drawing, kind: &ViewKind, mut position: [f64; 2]) -> [f64; 2] {
    if let Some(axis) = held(kind)
        && let Some(parent) = parent(kind).and_then(|from| drawing.view(from))
    {
        position[axis] = parent.position[axis];
    }
    position
}

/// The place on the side a projected view of this `kind` belongs, as far from its parent as
/// `position` is.
fn across(drawing: &Drawing, kind: &ViewKind, position: [f64; 2]) -> [f64; 2] {
    let ViewKind::Known(ViewProjection::Projected {
        from, direction, ..
    }) = kind
    else {
        return position;
    };
    let Some(parent) = drawing.view(from) else {
        return position;
    };
    let [x, y] = parent.position;
    let (dx, dy) = (position[0] - x, position[1] - y);
    let far = dx.hypot(dy);
    let corner = far * std::f64::consts::FRAC_1_SQRT_2;
    let (sx, sy) = match direction.as_str() {
        "left" => (-far, 0.0),
        "right" => (far, 0.0),
        "up" => (0.0, far),
        "down" => (0.0, -far),
        "up_left" => (-corner, corner),
        "up_right" => (corner, corner),
        "down_left" => (-corner, -corner),
        "down_right" => (corner, -corner),
        _ => return position,
    };
    [x + sx, y + sy]
}

/// Takes the views projected from `moved` along, after it has moved by `by`.
fn follow(drawing: &mut Drawing, moved: &ViewId, by: [f64; 2]) {
    let mut queue = vec![(moved.clone(), by)];
    let mut done = vec![moved.clone()];
    while let Some((from, by)) = queue.pop() {
        for slot in &mut drawing.views {
            if parent(&slot.view) != Some(&from) || done.contains(&slot.id) {
                continue;
            }
            let step = match (held(&slot.view), &slot.view) {
                // Held to its parent's height or place across: it goes along that way only.
                (Some(axis), _) => {
                    let mut step = [0.0; 2];
                    step[axis] = by[axis];
                    step
                }
                // It folds out at a slant: going along keeps it where it was to its parent.
                (
                    None,
                    ViewKind::Known(
                        ViewProjection::Auxiliary { .. } | ViewProjection::Section { .. },
                    ),
                ) => by,
                _ => continue,
            };
            let child = Arc::make_mut(slot);
            child.position = [child.position[0] + step[0], child.position[1] + step[1]];
            done.push(child.id.clone());
            queue.push((child.id.clone(), step));
        }
    }
}

/// `id` and every view derived from it.
fn family(drawing: &Drawing, id: &ViewId) -> Vec<ViewId> {
    let mut found = vec![id.clone()];
    let mut next = 0;
    while next < found.len() {
        let from = found[next].clone();
        for view in &drawing.views {
            if parent(&view.view) == Some(&from) && !found.contains(&view.id) {
                found.push(view.id.clone());
            }
        }
        next += 1;
    }
    found
}

fn checked_k(k: f64) -> Result<f64, CommandError> {
    if (0.0..=1.0).contains(&k) {
        Ok(k)
    } else {
        Err(rejected("a K-factor is from 0 to 1"))
    }
}

fn checked_point(p: [f64; 2]) -> Result<[f64; 2], CommandError> {
    if p.iter().all(|v| v.is_finite() && v.abs() <= 1e7) {
        Ok(p)
    } else {
        Err(rejected("that point is not on any model"))
    }
}

fn checked_radius(radius: f64) -> Result<f64, CommandError> {
    if radius > 1e-6 && radius <= 1e7 {
        Ok(radius)
    } else {
        Err(rejected("the radius must be a length more than zero"))
    }
}

fn checked_outline(outline: &Outline) -> Result<(), CommandError> {
    match outline {
        Outline::Circle { centre, radius, .. } => {
            checked_point(*centre)?;
            checked_radius(*radius)?;
        }
        Outline::Polygon { points, .. } => {
            for p in points {
                checked_point(*p)?;
            }
            // Twice the area, by the shoelace rule.
            let area: f64 = (0..points.len())
                .map(|i| {
                    let (a, b) = (points[i], points[(i + 1) % points.len()]);
                    a[0] * b[1] - b[0] * a[1]
                })
                .sum();
            if points.len() < 3 || area.abs() <= 1e-9 {
                return Err(rejected(
                    "an outline needs three or more corners round an area",
                ));
            }
        }
    }
    Ok(())
}

fn checked_breaks(breaks: &[Break]) -> Result<(), CommandError> {
    for (i, b) in breaks.iter().enumerate() {
        one_of(
            &b.runs,
            &["vertical", "horizontal"],
            "a way for a break to run",
        )?;
        checked_point([b.from, b.to])?;
        if b.to - b.from <= 1e-6 {
            return Err(rejected(
                "a break goes `from` a smaller value `to` a larger",
            ));
        }
        if breaks[..i]
            .iter()
            .any(|a| a.runs == b.runs && a.from < b.to && b.from < a.to)
        {
            return Err(rejected("two breaks overlap"));
        }
    }
    Ok(())
}

/// The first letter no view is labelled with; `I`, `O` and `Q` are not used (ASME Y14.3).
fn free_label(drawing: &Drawing) -> String {
    let used: Vec<&str> = drawing
        .views
        .iter()
        .filter_map(|v| match &v.view {
            ViewKind::Known(
                ViewProjection::Detail { label, .. } | ViewProjection::Section { label, .. },
            ) => Some(label.as_str()),
            _ => None,
        })
        .collect();
    let letters = || ('A'..='Z').filter(|c| !"IOQ".contains(*c));
    letters()
        .map(String::from)
        .chain(letters().flat_map(|a| letters().map(move |b| format!("{a}{b}"))))
        .find(|l| !used.contains(&l.as_str()))
        .unwrap_or_default()
}

/// Twice `scale`, in lowest terms.
fn twice(scale: Scale) -> Scale {
    let (mut a, mut b) = (u64::from(scale.0) * 2, u64::from(scale.1));
    let whole = (a, b);
    while b != 0 {
        (a, b) = (b, a % b);
    }
    let lowest = |n: u64| u32::try_from(n / a.max(1)).unwrap_or(u32::MAX);
    let doubled = Scale(lowest(whole.0), lowest(whole.1));
    if doubled.check().is_ok() {
        doubled
    } else {
        scale
    }
}

fn checked_line(line: &[[f64; 2]]) -> Result<(), CommandError> {
    for p in line {
        checked_point(*p)?;
    }
    let leg = |a: [f64; 2], b: [f64; 2]| [b[0] - a[0], b[1] - a[1]];
    let long = |v: [f64; 2]| v[0].hypot(v[1]) > 1e-6;
    match line {
        [a, b] if long(leg(*a, *b)) => Ok(()),
        [a, b, c] if long(leg(*a, *b)) && long(leg(*b, *c)) => {
            let (first, second) = (leg(*a, *b), leg(*b, *c));
            let along = first[0] * second[0] + first[1] * second[1];
            let across = first[0] * second[1] - first[1] * second[0];
            let size = first[0].hypot(first[1]) * second[0].hypot(second[1]);
            if along < -1e-6 * size {
                Err(rejected("a cutting line turns by a right angle at most"))
            } else if across.abs() <= 1e-6 * size {
                Err(rejected("the two legs of a cutting line make an angle"))
            } else {
                Ok(())
            }
        }
        _ => Err(rejected(
            "a cutting line is two points, or three for a half or aligned section, none twice",
        )),
    }
}

fn checked_pockets(pockets: &[BrokenOut]) -> Result<(), CommandError> {
    for pocket in pockets {
        checked_outline(&Outline::Polygon {
            points: pocket.outline.clone(),
            extra: Object::new(),
        })?;
        if !(pocket.depth > 1e-6 && pocket.depth <= 1e7) {
            return Err(rejected("a pocket needs a depth more than zero"));
        }
    }
    Ok(())
}

fn checked_edge(edge: &ViewAnchor) -> Result<(), CommandError> {
    if edge.anchor.starts_with("edge ") {
        Ok(())
    } else {
        Err(rejected("an auxiliary view folds about a straight edge"))
    }
}

/// How a view is derived, as the commands take it.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Kind {
    Named {
        orientation: String,
    },
    Projected {
        #[schemars(with = "String")]
        from: ViewId,
        direction: String,
    },
    Auxiliary {
        #[schemars(with = "String")]
        from: ViewId,
        edge: Box<ViewAnchor>,
        #[serde(default)]
        flip: bool,
    },
    Section {
        #[schemars(with = "String")]
        from: ViewId,
        line: Vec<[f64; 2]>,
        #[serde(default)]
        flip: bool,
        /// Default: the next free letter.
        #[serde(default)]
        label: Option<String>,
        /// Components left whole, besides standard fasteners.
        #[serde(default)]
        #[schemars(with = "Vec<Vec<String>>")]
        uncut: Vec<Vec<ComponentId>>,
    },
    Detail {
        #[schemars(with = "String")]
        from: ViewId,
        centre: [f64; 2],
        radius: f64,
        /// Default: the next free letter.
        #[serde(default)]
        label: Option<String>,
    },
    FlatPattern {
        #[serde(default)]
        flip: bool,
        /// Default true.
        #[serde(default)]
        notes: Option<bool>,
        /// Default: the base flange's.
        #[serde(default)]
        k_factor: Option<f64>,
    },
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Add {
    /// The drawing.
    #[schemars(with = "String")]
    drawing: DocId,
    /// The sheet the view goes on.
    #[schemars(with = "String")]
    sheet: SheetId,
    /// How it is derived.
    kind: Kind,
    /// What a named view shows.
    #[serde(default)]
    model: Option<ModelRef>,
    /// The centre of the view on the sheet.
    position: [f64; 2],
    /// Its own scale.
    #[serde(default)]
    scale: Option<Scale>,
    /// Its label.
    #[serde(default)]
    name: Option<String>,
    /// Which lines it draws.
    #[serde(default)]
    display: Display,
    /// Of a named view of an assembly: draw it with its components moved apart. Views taken
    /// from it show the same.
    #[serde(default)]
    exploded: Option<bool>,
}

#[derive(Debug, Serialize, JsonSchema)]
struct Added {
    /// The new view.
    #[schemars(with = "String")]
    id: ViewId,
}

/// What `kind` shows and how it is kept, checked against the drawing.
fn resolve(
    drawing: &Drawing,
    sheet: &SheetId,
    kind: Kind,
    model: Option<ViewSource>,
) -> Result<(ViewSource, ViewProjection), CommandError> {
    let detail = matches!(kind, Kind::Detail { .. });
    let from_parent = |from: &ViewId| -> Result<ViewSource, CommandError> {
        if model.is_some() {
            return Err(rejected("a derived view shows what its parent shows"));
        }
        let parent = view(drawing, from)?;
        if parent.sheet != *sheet {
            return Err(rejected("a view is derived from one on the same sheet"));
        }
        if !matches!(parent.view, ViewKind::Known(_)) {
            return Err(rejected("this version cannot derive from that view"));
        }
        let flat = matches!(
            parent.view,
            ViewKind::Known(ViewProjection::FlatPattern { .. })
        );
        if flat && !detail {
            return Err(rejected("only a detail view is taken from a flat pattern"));
        }
        Ok(parent.source.clone())
    };
    let extra = Object::new();
    let shown = || {
        model
            .clone()
            .or_else(|| drawing.model.clone())
            .ok_or_else(|| rejected("say which `model` the view shows; the drawing has none"))
    };
    Ok(match kind {
        Kind::Named { orientation } => {
            let source = shown()?;
            let orientation = one_of(&orientation, &ORIENTATIONS, "an orientation")?;
            (source, ViewProjection::Named { orientation, extra })
        }
        Kind::FlatPattern {
            flip,
            notes,
            k_factor,
        } => {
            let kind = ViewProjection::FlatPattern {
                flip,
                notes: notes.unwrap_or(true),
                k_factor: k_factor.map(checked_k).transpose()?,
                extra,
            };
            (shown()?, kind)
        }
        Kind::Projected { from, direction } => {
            let source = from_parent(&from)?;
            let direction = one_of(&direction, &DIRECTIONS, "a direction")?;
            let kind = ViewProjection::Projected {
                from,
                direction,
                extra,
            };
            (source, kind)
        }
        Kind::Auxiliary { from, edge, flip } => {
            let source = from_parent(&from)?;
            checked_edge(&edge)?;
            let kind = ViewProjection::Auxiliary {
                from,
                edge,
                flip,
                extra,
            };
            (source, kind)
        }
        Kind::Section {
            from,
            line,
            flip,
            label,
            uncut,
        } => {
            let source = from_parent(&from)?;
            checked_line(&line)?;
            let label = match label {
                Some(label) => non_empty(&label, "a view letter")?,
                None => free_label(drawing),
            };
            let kind = ViewProjection::Section {
                from,
                line,
                flip,
                label,
                uncut,
                extra,
            };
            (source, kind)
        }
        Kind::Detail {
            from,
            centre,
            radius,
            label,
        } => {
            let source = from_parent(&from)?;
            let label = match label {
                Some(label) => non_empty(&label, "a view letter")?,
                None => free_label(drawing),
            };
            let kind = ViewProjection::Detail {
                from,
                centre: checked_point(centre)?,
                radius: checked_radius(radius)?,
                label,
                extra,
            };
            (source, kind)
        }
    })
}

const DERIVED: &str = "a derived view shows what its parent shows; change the parent";
const NOT_SECTIONED: &str = "an exploded view is not sectioned or broken out";

/// Puts one checked view on the drawing.
fn put(
    drawing: &mut Drawing,
    params: Add,
    model: Option<ViewSource>,
    ctx: &mut Ctx<'_>,
) -> Result<ViewId, CommandError> {
    if drawing.sheet(&params.sheet).is_none() {
        return Err(CommandError::NotFound {
            what: "sheet",
            id: params.sheet.to_string(),
        });
    }
    let (source, kind) = resolve(drawing, &params.sheet, params.kind, model)?;
    let kind = ViewKind::Known(kind);
    let mut display = ViewDisplay::default();
    params.display.lay_over(&mut display)?;
    let taken = |name: &str| drawing.views.iter().any(|v| v.name == name);
    let name = match params.name {
        Some(name) => non_empty(&name, "a view name")?,
        None => {
            let mut n = drawing.views.len() + 1;
            while taken(&format!("Drawing View{n}")) {
                n += 1;
            }
            format!("Drawing View{n}")
        }
    };
    // A view taken from another shows it as that one does, moved apart or together.
    let exploded = match parent(&kind) {
        Some(from) => {
            if params.exploded.is_some() {
                return Err(rejected(DERIVED));
            }
            drawing.view(from).is_some_and(|v| v.exploded)
        }
        None => params.exploded.unwrap_or(false),
    };
    if exploded && matches!(kind, ViewKind::Known(ViewProjection::Section { .. })) {
        return Err(rejected(NOT_SECTIONED));
    }
    let id = ViewId::mint_from(ctx.ids).map_err(|e| rejected(e.to_string()))?;
    let position = aligned(drawing, &kind, checked_position(params.position)?);
    let mut scale = params.scale.map(checked_scale).transpose()?;
    if scale.is_none()
        && let ViewKind::Known(ViewProjection::Detail { from, .. }) = &kind
    {
        let of_sheet = drawing
            .sheet(&params.sheet)
            .map_or(Scale::FULL, |s| s.scale);
        scale = Some(twice(
            drawing.view(from).and_then(|v| v.scale).unwrap_or(of_sheet),
        ));
    }
    drawing.views.push(Arc::new(View {
        id: id.clone(),
        name,
        sheet: params.sheet,
        source,
        position,
        scale,
        view: kind,
        display,
        crop: None,
        breaks: Vec::new(),
        broken_out: Vec::new(),
        exploded,
        extra: Object::new(),
    }));
    Ok(id)
}

fn add(
    snapshot: &Snapshot,
    mut params: Add,
    ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Added), CommandError> {
    let model = params
        .model
        .take()
        .map(|m| model_of(snapshot, m))
        .transpose()?;
    let drawing = params.drawing.clone();
    edit_drawing(snapshot, &drawing, |d| {
        Ok(Added {
            id: put(d, params, model, ctx)?,
        })
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct AddStandard {
    /// The drawing.
    #[schemars(with = "String")]
    drawing: DocId,
    /// The sheet.
    #[schemars(with = "String")]
    sheet: SheetId,
    /// What the views show; default the drawing's model.
    #[serde(default)]
    model: Option<ModelRef>,
    /// The centre of the front view.
    position: [f64; 2],
    /// How far across and up the other views sit; default three tenths of the sheet.
    #[serde(default)]
    spacing: Option<[f64; 2]>,
}

#[derive(Debug, Serialize, JsonSchema)]
struct Standard {
    /// The front view.
    #[schemars(with = "String")]
    front: ViewId,
    /// The top view.
    #[schemars(with = "String")]
    top: ViewId,
    /// The right view.
    #[schemars(with = "String")]
    right: ViewId,
}

fn add_standard(
    snapshot: &Snapshot,
    params: AddStandard,
    ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Standard), CommandError> {
    let model = params.model.map(|m| model_of(snapshot, m)).transpose()?;
    edit_drawing(snapshot, &params.drawing, |d| {
        let [across, above] = match params.spacing {
            Some(spacing) => checked_position(spacing)?,
            None => d
                .sheet(&params.sheet)
                .map_or([0.0; 2], |s| [s.width * 0.3, s.height * 0.3]),
        };
        // First angle puts the top view below and the right view to the left.
        let first = d.projection_on(&params.sheet) == "first_angle";
        let (up, aside, sense) = if first {
            ("down", "left", -1.0)
        } else {
            ("up", "right", 1.0)
        };
        let [x, y] = params.position;
        let mut one = |d: &mut Drawing, kind: Kind, position: [f64; 2], model| {
            let view = Add {
                drawing: params.drawing.clone(),
                sheet: params.sheet.clone(),
                kind,
                model: None,
                position,
                scale: None,
                name: None,
                display: Display::default(),
                exploded: None,
            };
            put(d, view, model, ctx)
        };
        let orientation = "front".to_owned();
        let front = one(d, Kind::Named { orientation }, [x, y], model)?;
        let beside = |direction: &str| Kind::Projected {
            from: front.clone(),
            direction: direction.to_owned(),
        };
        let top = one(d, beside(up), [x, y + sense * above], None)?;
        let right = one(d, beside(aside), [x + sense * across, y], None)?;
        Ok(Standard { front, top, right })
    })
}

/// Tells a key given as null from one left out.
fn given<'de, T: Deserialize<'de>, D: Deserializer<'de>>(
    from: D,
) -> Result<Option<Option<T>>, D::Error> {
    Option::deserialize(from).map(Some)
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Set {
    /// The drawing.
    #[schemars(with = "String")]
    drawing: DocId,
    /// The view.
    #[schemars(with = "String")]
    view: ViewId,
    /// The centre of the view on the sheet.
    #[serde(default)]
    position: Option<[f64; 2]>,
    /// Its own scale; null follows the sheet.
    #[serde(default, deserialize_with = "given")]
    scale: Option<Option<Scale>>,
    /// Which lines it draws.
    #[serde(default)]
    display: Display,
    /// Its label.
    #[serde(default)]
    name: Option<String>,
    /// The configuration shown; null is Default.
    #[serde(default, deserialize_with = "given")]
    #[schemars(with = "Option<String>")]
    configuration: Option<Option<ConfigId>>,
    /// Of a named view.
    #[serde(default)]
    orientation: Option<String>,
    /// Of a projected view.
    #[serde(default)]
    direction: Option<String>,
    /// Of an auxiliary, section or flat pattern view.
    #[serde(default)]
    flip: Option<bool>,
    /// Of a flat pattern view: the notes on its bend lines.
    #[serde(default)]
    notes: Option<bool>,
    /// Of a flat pattern view; null is the base flange's.
    #[serde(default, deserialize_with = "given")]
    k_factor: Option<Option<f64>>,
    /// A section view's cutting line.
    #[serde(default)]
    line: Option<Vec<[f64; 2]>>,
    /// The components a section view leaves whole, besides standard fasteners.
    #[serde(default)]
    #[schemars(with = "Option<Vec<Vec<String>>>")]
    uncut: Option<Vec<Vec<ComponentId>>>,
    /// Of a named view of an assembly: draw it with its components moved apart, as
    /// `assembly.explode` set. Views taken from it follow.
    #[serde(default)]
    exploded: Option<bool>,
    /// Pockets cut into the view; an empty list closes them.
    #[serde(default)]
    broken_out: Option<Vec<BrokenOut>>,
    /// Of a detail view's circle.
    #[serde(default)]
    centre: Option<[f64; 2]>,
    /// Of a detail view's circle.
    #[serde(default)]
    radius: Option<f64>,
    /// Only what is inside this is drawn; null shows all.
    #[serde(default, deserialize_with = "given")]
    crop: Option<Option<Outline>>,
    /// Spans left out; an empty list shows all.
    #[serde(default)]
    breaks: Option<Vec<Break>>,
}

#[derive(Debug, Serialize, JsonSchema)]
struct Done {}

fn set(
    snapshot: &Snapshot,
    params: Set,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    edit_drawing(snapshot, &params.drawing, |d| {
        let found = view(d, &params.view)?;
        let before = found.position;
        let mut changed = (**found).clone();
        let wrong = |what: &str| rejected(format!("this view has no {what}"));
        if let Some(orientation) = &params.orientation {
            let ViewKind::Known(ViewProjection::Named {
                orientation: now, ..
            }) = &mut changed.view
            else {
                return Err(wrong("orientation"));
            };
            *now = one_of(orientation, &ORIENTATIONS, "an orientation")?;
        }
        if let Some(direction) = &params.direction {
            let ViewKind::Known(ViewProjection::Projected { direction: now, .. }) =
                &mut changed.view
            else {
                return Err(wrong("direction"));
            };
            *now = one_of(direction, &DIRECTIONS, "a direction")?;
        }
        if let Some(k) = params.k_factor {
            let ViewKind::Known(ViewProjection::FlatPattern { k_factor: now, .. }) =
                &mut changed.view
            else {
                return Err(wrong("K-factor"));
            };
            *now = k.map(checked_k).transpose()?;
        }
        if let Some(notes) = params.notes {
            let ViewKind::Known(ViewProjection::FlatPattern { notes: now, .. }) = &mut changed.view
            else {
                return Err(wrong("bend notes"));
            };
            *now = notes;
        }
        if let Some(flip) = params.flip {
            let ViewKind::Known(
                ViewProjection::Auxiliary { flip: now, .. }
                | ViewProjection::Section { flip: now, .. }
                | ViewProjection::FlatPattern { flip: now, .. },
            ) = &mut changed.view
            else {
                return Err(wrong("side to flip"));
            };
            *now = flip;
        }
        if let Some(line) = &params.line {
            let ViewKind::Known(ViewProjection::Section { line: now, .. }) = &mut changed.view
            else {
                return Err(wrong("cutting line"));
            };
            checked_line(line)?;
            now.clone_from(line);
        }
        if let Some(uncut) = &params.uncut {
            let ViewKind::Known(ViewProjection::Section { uncut: now, .. }) = &mut changed.view
            else {
                return Err(wrong("components to leave whole"));
            };
            now.clone_from(uncut);
        }
        if let Some(exploded) = params.exploded {
            changed.exploded = exploded;
        }
        if let Some(pockets) = &params.broken_out {
            if matches!(
                changed.view,
                ViewKind::Known(ViewProjection::Section { .. })
            ) {
                return Err(rejected("a section view cannot be broken out as well"));
            }
            checked_pockets(pockets)?;
            changed.broken_out.clone_from(pockets);
        }
        if params.centre.is_some() || params.radius.is_some() {
            let ViewKind::Known(ViewProjection::Detail { centre, radius, .. }) = &mut changed.view
            else {
                return Err(wrong("detail circle"));
            };
            if let Some(to) = params.centre {
                *centre = checked_point(to)?;
            }
            if let Some(to) = params.radius {
                *radius = checked_radius(to)?;
            }
        }
        if let Some(crop) = &params.crop {
            if let Some(outline) = crop {
                checked_outline(outline)?;
            }
            changed.crop.clone_from(crop);
        }
        if let Some(breaks) = &params.breaks {
            checked_breaks(breaks)?;
            changed.breaks.clone_from(breaks);
        }
        if let Some(name) = &params.name {
            changed.name = non_empty(name, "a view name")?;
        }
        if let Some(scale) = params.scale {
            changed.scale = scale.map(checked_scale).transpose()?;
        }
        params.display.lay_over(&mut changed.display)?;
        if let Some(Some(configuration)) = &params.configuration
            && changed.source.file.is_none()
            && snapshot
                .project
                .part(&changed.source.document)
                .is_none_or(|p| p.configuration(configuration).is_none())
        {
            return Err(rejected(format!(
                "what the view shows has no configuration `{configuration}`"
            )));
        }
        // A line turned the other way takes the view round, as far off as it was.
        if params.line.is_some()
            && let Some(axis) = held(&changed.view)
            && let Some(from) = parent(&changed.view).and_then(|from| d.view(from))
        {
            let off = [before[0] - from.position[0], before[1] - from.position[1]];
            let far = off[0].hypot(off[1]);
            let other = 1 - axis;
            changed.position = from.position;
            changed.position[other] += if off[other] < 0.0 { -far } else { far };
        }
        if params.position.is_some() || params.direction.is_some() {
            let wanted = match params.position {
                Some(position) => checked_position(position)?,
                // A view turned to another side goes there, as far from its parent as before.
                None => across(d, &changed.view, before),
            };
            changed.position = aligned(d, &changed.view, wanted);
        }
        let by = [
            changed.position[0] - before[0],
            changed.position[1] - before[1],
        ];
        let derived = family(d, &params.view);
        if (params.configuration.is_some() || params.exploded.is_some())
            && parent(&changed.view).is_some()
        {
            return Err(rejected(DERIVED));
        }
        let sectioned = |v: &View| {
            matches!(v.view, ViewKind::Known(ViewProjection::Section { .. }))
                || !v.broken_out.is_empty()
        };
        if changed.exploded
            && (sectioned(&changed)
                || d.views
                    .iter()
                    .any(|v| derived.contains(&v.id) && sectioned(v)))
        {
            return Err(rejected(NOT_SECTIONED));
        }
        for slot in &mut d.views {
            if slot.id == params.view {
                *Arc::make_mut(slot) = changed.clone();
            }
            if let Some(exploded) = params.exploded
                && derived.contains(&slot.id)
            {
                Arc::make_mut(slot).exploded = exploded;
            }
            if let Some(configuration) = &params.configuration
                && derived.contains(&slot.id)
            {
                Arc::make_mut(slot)
                    .source
                    .configuration
                    .clone_from(configuration);
            }
        }
        follow(d, &params.view, by);
        Ok(Done {})
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Of {
    /// The drawing.
    #[schemars(with = "String")]
    drawing: DocId,
    /// The view.
    #[schemars(with = "String")]
    view: ViewId,
}

fn delete(
    snapshot: &Snapshot,
    params: Of,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    edit_drawing(snapshot, &params.drawing, |d| {
        view(d, &params.view)?;
        let gone = family(d, &params.view);
        d.views.retain(|v| !gone.contains(&v.id));
        d.prune();
        for sheet in &mut d.sheets {
            if sheet
                .properties_view
                .as_ref()
                .is_some_and(|v| gone.contains(v))
            {
                Arc::make_mut(sheet).properties_view = None;
            }
        }
        Ok(Done {})
    })
}
