//! Reading the tables and balloons of a drawing (ADR-0064): what a parts list and a hole
//! table list now, which item each balloon numbers, and the lines and texts of all of them.
//!
//! [`Session::table_job`] takes what is needed from the session; [`TableJob::run`] then works
//! on any thread with its own [`Modeler`].

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use collet_commands::builtin::assembly_report::{BomRow, BomType};
use collet_commands::builtin::drawing_table::{SuggestFor, TablesOf};
use collet_commands::{BusError, CommandError};
use collet_core::{BalloonId, DocId, SheetId, TableId, Unit, ViewId};
use collet_doc::{
    AnchorBody, Balloon, DimensionText, Drawing, DrawingTable, View, ViewAnchor, ViewKind,
    ViewProjection, ViewSource,
};
use collet_drawing::{
    Anchor, Found, Item, Label, Shape, Tip, balloon_items, bend_entries, bend_label, grid_items,
    hole_note, length,
};
use collet_features::HoleFacts;
use collet_kernel_api::geom::{P2, V3, cross, dot, norm, scale, sub, unit};
use collet_kernel_api::{FlatPattern, LineSource, Surface};
use serde::Serialize;
use serde_json::{Value, json};

use super::Session;
use super::checks::PendingCheck;
use super::checks::bom;
use super::dimensions::{DimensionView, ViewJob, border, facts_in, holes_in, note_of, origin};
use crate::drawing::ModelBody;
use crate::modeling::Modeler;

/// Capital height of a hole's tag on its view, and how far it stands off the circle.
const TAG: f64 = 3.0;
/// How far a suggested balloon stands outside its view.
const STAND_OFF: f64 = 12.0;

/// The balloons auto balloon would add: what each holds and where it goes from its view.
pub type Suggestions = Vec<(ViewAnchor, P2)>;

/// One table with what it lists now.
#[derive(Debug, Clone, Serialize)]
pub struct SheetTable {
    /// The table.
    pub id: TableId,
    /// Its sheet.
    pub sheet: SheetId,
    /// `bom` or `hole`.
    pub kind: String,
    /// The headings.
    pub columns: Vec<&'static str>,
    /// The cells, row by row.
    pub rows: Vec<Vec<String>>,
    /// Its top left corner on the sheet.
    pub at: P2,
    /// Its width and height.
    pub size: P2,
    /// `shown` or `error`.
    pub status: &'static str,
    /// Why it lists nothing, or what it leaves out.
    pub problem: Option<String>,
    /// Its lines and texts, with the tags of a hole table on the view.
    #[serde(skip)]
    pub items: Vec<Item>,
}

/// One balloon with the number it shows now.
#[derive(Debug, Clone, Serialize)]
pub struct SheetBalloon {
    /// The balloon.
    pub id: BalloonId,
    /// Its view.
    pub view: ViewId,
    /// The item it numbers; `None` unless `status` is `shown`.
    pub item: Option<String>,
    /// The centre of its circle on the sheet.
    pub at: P2,
    /// `shown`, or why it shows `?`: `lost`, `no_item` or `error`.
    pub status: &'static str,
    /// The reason in words.
    pub problem: Option<String>,
    /// Its circle, leader and number.
    #[serde(skip)]
    pub items: Vec<Item>,
}

/// Every table and balloon asked for.
#[derive(Debug, Clone, Default, Serialize)]
pub struct SheetTables {
    /// The tables, in the order they were added.
    pub tables: Vec<SheetTable>,
    /// The balloons, in the order they were added.
    pub balloons: Vec<SheetBalloon>,
}

/// A parts list to make: of the assembly a view shows, listed one way.
struct ListJob {
    source: ViewSource,
    kind: BomType,
    job: Result<bom::Job, String>,
}

/// A parts list made.
struct List {
    source: ViewSource,
    kind: BomType,
    made: Result<(Vec<BomRow>, Vec<String>, bom::Items), String>,
}

/// A hole seen end on in a view.
struct Hole {
    /// Where it is, in the view's coordinates (millimetres of the model).
    at: P2,
    facts: HoleFacts,
}

/// What one view gave.
#[derive(Default)]
struct Read {
    balloons: Vec<SheetBalloon>,
    /// For each hole or bend table of the view: the table, its rows and its tags.
    holes: Vec<(TableId, Vec<Vec<String>>, Vec<Item>)>,
    failed: Option<String>,
}

/// Everything needed to read the tables and balloons of a drawing, taken from the session.
pub struct TableJob {
    drawing: Arc<Drawing>,
    unit: Unit,
    tables: Vec<Arc<DrawingTable>>,
    balloons: Vec<Arc<Balloon>>,
    lists: Vec<ListJob>,
    /// The views with balloons or a hole table.
    views: Vec<(Arc<View>, Result<ViewJob, String>)>,
    /// The part views with a cut list, to be built uncut.
    cuts: Vec<(ViewId, Result<ViewJob, String>)>,
}

/// The cut list of a view's part.
type Cuts = Result<cut_list::CutList, String>;

fn cuts_of(job: &ViewJob, modeler: &mut Modeler, cancel: &AtomicBool, unit: Unit) -> Cuts {
    let model = job.bodies(modeler, Some(cancel))?;
    let bodies = model.bodies.iter().map(|b| b.body.as_ref());
    cut_list::cut_list(bodies, &job.features(), unit)
        .ok_or_else(|| "the part has no structural member".to_owned())
}

/// What numbers the balloons of a view.
enum Numbers<'a> {
    /// A parts list: by component.
    List(&'a List),
    /// A cut list: by body.
    Cuts(&'a Cuts),
}

impl Numbers<'_> {
    fn item(&self, anchor: &ViewAnchor) -> Result<Option<&str>, &str> {
        match self {
            Numbers::List(list) => match &list.made {
                Ok((_, _, items)) => Ok(item_of(items, &anchor.component)),
                Err(why) => Err(why),
            },
            Numbers::Cuts(cuts) => match cuts {
                Ok(list) => Ok(list
                    .items
                    .iter()
                    .find(|(body, _)| {
                        body.feature == anchor.body.feature && body.slot == anchor.body.slot
                    })
                    .map(|(_, item)| item.as_str())),
                Err(why) => Err(why),
            },
        }
    }
}

/// A view as it would be built to read its part: nothing cut away.
fn uncut(view: &View) -> View {
    let mut whole = view.clone();
    whole.view = ViewKind::Known(ViewProjection::Named {
        orientation: "front".to_owned(),
        extra: Default::default(),
    });
    whole.crop = None;
    whole.breaks.clear();
    whole.broken_out.clear();
    whole.exploded = false;
    whole
}

fn list_type(list: &str) -> BomType {
    match list {
        "parts_only" => BomType::PartsOnly,
        "indented" => BomType::Indented,
        _ => BomType::TopLevel,
    }
}

/// What numbers the items auto balloon points at.
enum SuggestFrom {
    List(Box<bom::Job>),
    Cuts(Box<ViewJob>, Unit),
}

/// What auto balloon needs, read and ready to build.
struct SuggestJob {
    from: SuggestFrom,
    job: ViewJob,
    /// What has a balloon on the view.
    already: Vec<ViewAnchor>,
    /// The sheet's tables, whose size is only known once read.
    tables: TableJob,
    /// The sheet's border, and the centres of the balloons already on it.
    border: Option<(P2, P2)>,
    balloons: Vec<P2>,
}

impl SuggestJob {
    fn run(
        self,
        modeler: &mut Modeler,
        cancel: &AtomicBool,
    ) -> Result<Vec<(ViewAnchor, P2)>, String> {
        let already = self.already;
        let border = self.border;
        let mut taken: Vec<(P2, P2)> = self
            .balloons
            .iter()
            .map(|at| round_view::balloon_box(*at))
            .collect();
        for table in self.tables.run(modeler, cancel)?.tables {
            let [x, y] = table.at;
            let [w, h] = table.size;
            taken.push(([x, y - h], [x + w, y]));
        }
        let taken_boxes = taken;
        match self.from {
            SuggestFrom::List(list) => {
                let (_, items) = list.listed(modeler, cancel)?;
                let numbered: Vec<&str> = already
                    .iter()
                    .filter_map(|a| item_of(&items, &a.component))
                    .collect();
                self.job.with_view(modeler, Some(cancel), |v, _| {
                    let item = |b: &ModelBody| item_of(&items, &b.component).map(str::to_owned);
                    suggestions(v, &item, &numbered, border, taken_boxes.clone())
                })
            }
            SuggestFrom::Cuts(whole, unit) => {
                let list = cuts_of(&whole, modeler, cancel, unit)?;
                let numbers = Ok(list);
                let numbers = Numbers::Cuts(&numbers);
                let numbered: Vec<&str> = already
                    .iter()
                    .filter_map(|a| numbers.item(a).ok().flatten())
                    .collect();
                self.job.with_view(modeler, Some(cancel), |v, _| {
                    let item = |b: &ModelBody| {
                        let anchor = ViewAnchor {
                            component: b.component.clone(),
                            body: body_of(b),
                            anchor: String::new(),
                            extra: Default::default(),
                        };
                        numbers.item(&anchor).ok().flatten().map(str::to_owned)
                    };
                    suggestions(v, &item, &numbered, border, taken_boxes.clone())
                })
            }
        }
    }
}

fn body_of(body: &ModelBody) -> AnchorBody {
    AnchorBody {
        feature: body.body.key.feature.clone(),
        slot: body.body.key.slot,
        extra: Default::default(),
    }
}

/// True if a cut list lists `view`.
fn cut_listed(drawing: &Drawing, view: &ViewId) -> bool {
    drawing
        .tables
        .iter()
        .any(|t| t.kind == "cut_list" && &t.view == view)
}

/// Which list numbers the balloons of `view`: that of a parts list of the same assembly, on
/// the same sheet if there is one.
fn numbering(drawing: &Drawing, view: &View) -> BomType {
    let of_same = |t: &&Arc<DrawingTable>| {
        t.kind == "bom"
            && drawing
                .view(&t.view)
                .is_some_and(|v| v.source == view.source)
    };
    let found = drawing
        .tables
        .iter()
        .filter(of_same)
        .find(|t| t.sheet == view.sheet)
        .or_else(|| drawing.tables.iter().find(of_same));
    found.map_or(BomType::TopLevel, |t| list_type(&t.list))
}

/// The item of a component: its own line, or that of the sub-assembly line it is inside.
fn item_of<'a>(items: &'a bom::Items, component: &[collet_core::ComponentId]) -> Option<&'a str> {
    (1..=component.len())
        .rev()
        .find_map(|n| items.get(&component[..n]))
        .map(String::as_str)
}

/// The letters of the nth kind of hole: A, B, ... Z, AA.
fn letters(n: usize) -> String {
    let letter = |i: usize| char::from(b'A' + (i % 26) as u8);
    if n < 26 {
        letter(n).to_string()
    } else {
        format!("{}{}", letter(n / 26 - 1), letter(n))
    }
}

/// Where the leader of a balloon ends on what it holds, in the view's coordinates, and
/// whether that is a face rather than an edge. `None` if the view no longer has it.
fn held(anchor: &ViewAnchor, view: &DimensionView<'_>, toward: P2) -> Option<(P2, bool)> {
    let parsed: Anchor = anchor.anchor.parse().ok()?;
    let at = view.body(anchor, &parsed)?;
    let body = &view.projected.model.bodies[at];
    let lines = view.projected.lines(at)?;
    let Found::Shown { shape, curves, .. } = lines.find(&parsed, &|f| body.presence(f)) else {
        return None;
    };
    let face = matches!(parsed, Anchor::Outline { .. } | Anchor::Axis(_));
    let point = match shape {
        Shape::Point(p) => p,
        Shape::Line { from, to, .. } => [(from[0] + to[0]) / 2.0, (from[1] + to[1]) / 2.0],
        Shape::Circle { center, radius } => {
            // The point of the circle nearest the balloon.
            let (dx, dy) = (toward[0] - center[0], toward[1] - center[1]);
            let length = dx.hypot(dy).max(1e-12);
            [
                center[0] + dx / length * radius,
                center[1] + dy / length * radius,
            ]
        }
        Shape::Curve => {
            let middle = view
                .projected
                .projection
                .curves
                .get(*curves.first()?)?
                .middle;
            let up = cross(view.projected.view.toward, view.projected.view.right);
            [dot(middle, view.projected.view.right), dot(middle, up)]
        }
    };
    Some((point, face))
}

fn balloon(balloon: &Balloon, view: &DimensionView<'_>, numbers: &Numbers<'_>) -> SheetBalloon {
    let at = [
        view.view.position[0] + balloon.position[0],
        view.view.position[1] + balloon.position[1],
    ];
    // The balloon's place in the view's coordinates, to find the near side of a circle.
    let origin = view.on_sheet([0.0, 0.0]);
    let toward = [
        (at[0] - origin[0]) / view.frame.scale,
        (at[1] - origin[1]) / view.frame.scale,
    ];
    let tip = held(&balloon.anchor, view, toward);
    let (item, status, problem) = match (numbers.item(&balloon.anchor), &tip) {
        (Err(why), _) => (None, "error", Some(why.to_owned())),
        (_, None) => (
            None,
            "lost",
            Some("the view no longer shows what it points at".to_owned()),
        ),
        (Ok(Some(item)), Some(_)) => (Some(item.to_owned()), "shown", None),
        (Ok(None), Some(_)) => (
            None,
            "no_item",
            Some("what it points at is not in the list".to_owned()),
        ),
    };
    let tip = tip.map(|(p, face)| {
        let p = view.on_sheet(p);
        if face { Tip::Face(p) } else { Tip::Edge(p) }
    });
    SheetBalloon {
        id: balloon.id.clone(),
        view: balloon.view.clone(),
        items: balloon_items(item.as_deref().unwrap_or("?"), at, tip),
        item,
        at,
        status,
        problem,
    }
}

/// The holes of `view` whose axes it looks along and whose edges it shows.
fn holes_of(view: &DimensionView<'_>) -> Vec<Hole> {
    let toward = view.projected.view.toward;
    let mut out: Vec<(V3, Hole)> = Vec::new();
    for (index, body) in view.projected.model.bodies.iter().enumerate() {
        let Some((_, project, part)) = view
            .parts
            .parts
            .iter()
            .find(|(component, _, _)| *component == body.component)
        else {
            continue;
        };
        let is_hole = holes_in(project, part);
        let facts = facts_in(project, part);
        let Some(lines) = view.projected.lines(index) else {
            continue;
        };
        // Faces of a hole with an edge the view shows.
        let shown: Vec<_> = view
            .projected
            .projection
            .curves
            .iter()
            .filter(|c| c.part == index && c.visible)
            .filter_map(|c| match c.source {
                LineSource::Edge(e) => body.body.topology.edge(e),
                LineSource::Outline(_) => None,
            })
            .flat_map(|e| e.faces.iter().copied())
            .collect();
        // Each hole of the body: its axis, its facts and whether it is seen.
        let mut found: Vec<(V3, P2, Option<HoleFacts>, bool)> = Vec::new();
        for id in body.body.names.face_ids() {
            let Some(name) = body.body.names.face_name(id) else {
                continue;
            };
            let Some((feature, point)) = origin(name, &is_hole) else {
                continue;
            };
            let (origin_at, axis, radius) = match body.body.topology.face(id).map(|f| f.surface) {
                Some(Surface::Cylinder {
                    origin,
                    axis,
                    radius,
                }) => (origin, axis, Some(radius)),
                Some(Surface::Cone { apex, axis, .. }) => (apex, axis, None),
                _ => continue,
            };
            let placed_axis = body.placement.map_or(axis, |m| m.direction(axis));
            let Some(along) = unit(placed_axis) else {
                continue;
            };
            if dot(along, toward).abs() < 1.0 - 1e-9 {
                continue;
            }
            let at = lines.at(origin_at);
            let Some(local) = unit(axis) else { continue };
            let foot = sub(origin_at, scale(local, dot(origin_at, local)));
            let this = facts(feature, &point);
            let main = this
                .as_ref()
                .is_some_and(|h| radius.is_some_and(|r| (2.0 * r - h.diameter).abs() < 1e-6));
            let seen = shown.contains(&id);
            let same = found.iter_mut().find(|(f, ..)| norm(sub(*f, foot)) < 1e-6);
            match same {
                Some(hole) => {
                    hole.3 |= seen;
                    if main {
                        hole.2 = this;
                    }
                }
                None => found.push((foot, at, this.filter(|_| main), seen)),
            }
        }
        for (_, at, this, seen) in found {
            let Some(facts) = this.filter(|_| seen) else {
                continue;
            };
            let place = [at[0], at[1], 0.0];
            // Two bodies, or two coaxial holes seen as one.
            if !out.iter().any(|(p, _)| norm(sub(*p, place)) < 1e-6) {
                out.push((place, Hole { at, facts }));
            }
        }
    }
    out.into_iter().map(|(_, h)| h).collect()
}

mod cut_list;
mod plain_holes;
mod round_view;

/// The rows of a hole table and the tags on its view.
fn hole_table(
    table: &DrawingTable,
    view: &DimensionView<'_>,
    modeler: &mut Modeler,
    unit_of: Unit,
) -> Result<(Vec<Vec<String>>, Vec<Item>), String> {
    let zero = match &table.origin {
        // The centre of a circle, not the point of it that a leader would touch.
        Some(anchor) => centre_of(anchor, view)
            .or_else(|| held(anchor, view, [0.0, 0.0]).map(|(p, _)| p))
            .ok_or_else(|| "the view no longer shows the origin of the table".to_owned())?,
        None => view
            .projected
            .draw(Default::default())
            .bounds()
            .map_or([0.0, 0.0], |(low, _)| low),
    };
    let note = |h: &HoleFacts| {
        hole_note(&note_of(h.clone(), 1), unit_of, &DimensionText::default())
            .lines
            .join(" ")
    };
    let mut holes = holes_of(view);
    for plain in plain_holes::of(view, modeler) {
        // A hole feature says more about a hole than its faces do.
        let near = |h: &Hole| (h.at[0] - plain.at[0]).hypot(h.at[1] - plain.at[1]) < 1e-6;
        if !holes.iter().any(near) {
            holes.push(plain);
        }
    }
    // The kinds of hole, smallest first.
    let mut kinds: Vec<(f64, String)> = holes
        .iter()
        .map(|h| (h.facts.diameter, note(&h.facts)))
        .collect();
    kinds.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    kinds.dedup_by(|a, b| a.1 == b.1);
    let mut rows = Vec::new();
    let mut tags = Vec::new();
    for (n, (_, kind)) in kinds.iter().enumerate() {
        let mut of_kind: Vec<&Hole> = holes.iter().filter(|h| &note(&h.facts) == kind).collect();
        // Left to right, then bottom to top, to a thousandth of a millimetre.
        of_kind.sort_by_key(|h| {
            let fixed = |v: f64| (v * 1000.0).round() as i64;
            (fixed(h.at[0]), fixed(h.at[1]))
        });
        for (i, hole) in of_kind.into_iter().enumerate() {
            let tag = format!("{}{}", letters(n), i + 1);
            let value = |v: f64| {
                // Not "-0.00".
                length(if v.abs() < 5e-7 { 0.0 } else { v }, unit_of, None)
            };
            rows.push(vec![
                tag.clone(),
                value(hole.at[0] - zero[0]),
                value(hole.at[1] - zero[1]),
                kind.clone(),
            ]);
            let centre = view.on_sheet(hole.at);
            let off =
                hole.facts.diameter / 2.0 * view.frame.scale * std::f64::consts::FRAC_1_SQRT_2
                    + 0.8;
            tags.push(Item::Text(Label::new(
                [centre[0] + off, centre[1] + off],
                TAG,
                tag,
            )));
        }
    }
    Ok((rows, tags))
}

/// The rows of a bend table and the letters on the bend lines of its view.
fn bend_table(
    view: &DimensionView<'_>,
    flat: &FlatPattern,
    unit: Unit,
) -> (Vec<Vec<String>>, Vec<Item>) {
    bend_entries(flat, unit)
        .into_iter()
        .map(|bend| {
            let [from, to] = bend.line.map(|p| view.on_sheet(p));
            let row = vec![
                bend.tag.clone(),
                bend.direction().to_owned(),
                bend.angle,
                bend.radius,
            ];
            (row, bend_label(from, to, bend.tag))
        })
        .unzip()
}

/// The centre of the circle or the point an anchor holds, in the view's coordinates.
fn centre_of(anchor: &ViewAnchor, view: &DimensionView<'_>) -> Option<P2> {
    let parsed: Anchor = anchor.anchor.parse().ok()?;
    let at = view.body(anchor, &parsed)?;
    let body = &view.projected.model.bodies[at];
    match view
        .projected
        .lines(at)?
        .find(&parsed, &|f| body.presence(f))
    {
        Found::Shown {
            shape: Shape::Circle { center, .. },
            ..
        } => Some(center),
        _ => None,
    }
}

impl TableJob {
    /// True if there is nothing to read.
    pub fn is_empty(&self) -> bool {
        self.tables.is_empty() && self.balloons.is_empty()
    }

    /// Makes the lists and the views and reads every table and balloon.
    pub fn run(self, modeler: &mut Modeler, cancel: &AtomicBool) -> Result<SheetTables, String> {
        let TableJob {
            drawing,
            unit: unit_of,
            tables,
            balloons,
            lists,
            views,
            cuts,
        } = self;
        let cuts: Vec<(ViewId, Cuts)> = cuts
            .into_iter()
            .map(|(view, job)| {
                let made = job.and_then(|job| cuts_of(&job, modeler, cancel, unit_of));
                (view, made)
            })
            .collect();
        let cut_of = |view: &ViewId| cuts.iter().find(|c| &c.0 == view).map(|c| &c.1);
        let lists: Vec<List> = lists
            .into_iter()
            .map(|l| {
                let made = l.job.and_then(|job| {
                    let (result, items) = job.listed(modeler, cancel)?;
                    Ok((result.rows, result.skipped, items))
                });
                List {
                    source: l.source,
                    kind: l.kind,
                    made,
                }
            })
            .collect();
        let list = |source: &ViewSource, kind: BomType| {
            lists.iter().find(|l| &l.source == source && l.kind == kind)
        };
        let mut read = Read::default();
        for (view, job) in &views {
            if cancel.load(Ordering::Relaxed) {
                return Err("the reading was stopped".to_owned());
            }
            let numbered = match cut_of(&view.id) {
                Some(cuts) => Some(Numbers::Cuts(cuts)),
                None => list(&view.source, numbering(&drawing, view)).map(Numbers::List),
            };
            let on_view = balloons.iter().filter(|b| b.view == view.id);
            let hole_tables = tables
                .iter()
                .filter(|t| t.kind == "hole" && t.view == view.id);
            let made = job.as_ref().map_err(Clone::clone).and_then(|job| {
                job.with_view(modeler, Some(cancel), |v, modeler| {
                    for b in on_view.clone() {
                        if let Some(numbered) = &numbered {
                            read.balloons.push(balloon(b, v, numbered));
                        }
                    }
                    if let Some(flat) = &v.projected.flat {
                        for t in tables
                            .iter()
                            .filter(|t| t.kind == "bend" && t.view == view.id)
                        {
                            let (rows, tags) = bend_table(v, flat, unit_of);
                            read.holes.push((t.id.clone(), rows, tags));
                        }
                    }
                    for t in hole_tables.clone() {
                        match hole_table(t, v, modeler, unit_of) {
                            Ok((rows, tags)) => read.holes.push((t.id.clone(), rows, tags)),
                            Err(why) => read.failed = Some(why),
                        }
                    }
                })
            });
            if let Err(why) = made {
                for b in on_view {
                    let at = [
                        view.position[0] + b.position[0],
                        view.position[1] + b.position[1],
                    ];
                    read.balloons.push(SheetBalloon {
                        id: b.id.clone(),
                        view: b.view.clone(),
                        item: None,
                        at,
                        status: "error",
                        problem: Some(why.clone()),
                        items: balloon_items("?", at, None),
                    });
                }
                read.failed = Some(why);
            }
        }
        // As they were added, whatever the order of their views.
        read.balloons
            .sort_by_key(|b| balloons.iter().position(|a| a.id == b.id));
        let tables = tables
            .iter()
            .map(|t| {
                let source = drawing.view(&t.view).map(|v| &v.source);
                let mut out = SheetTable {
                    id: t.id.clone(),
                    sheet: t.sheet.clone(),
                    kind: t.kind.clone(),
                    columns: Vec::new(),
                    rows: Vec::new(),
                    at: t.position,
                    size: [0.0, 0.0],
                    status: "shown",
                    problem: None,
                    items: Vec::new(),
                };
                let mut tags = Vec::new();
                match t.kind.as_str() {
                    "bom" => {
                        out.columns = vec!["ITEM NO.", "PART NUMBER", "DESCRIPTION", "QTY."];
                        match source.and_then(|s| list(s, list_type(&t.list))) {
                            Some(List {
                                made: Ok((rows, skipped, _)),
                                ..
                            }) => {
                                out.rows = rows
                                    .iter()
                                    .map(|r| {
                                        vec![
                                            r.item.clone(),
                                            r.part_number.clone(),
                                            r.description.clone(),
                                            r.quantity.to_string(),
                                        ]
                                    })
                                    .collect();
                                out.problem = (!skipped.is_empty()).then(|| skipped.join("; "));
                            }
                            Some(List { made: Err(why), .. }) => {
                                out.status = "error";
                                out.problem = Some(why.clone());
                            }
                            None => {
                                out.status = "error";
                                out.problem = Some("its view shows no assembly".to_owned());
                            }
                        }
                    }
                    "cut_list" => {
                        out.columns = cut_list::COLUMNS.to_vec();
                        match cut_of(&t.view) {
                            Some(Ok(list)) => {
                                out.rows = list.rows.clone();
                                out.problem = list.problem.clone();
                            }
                            Some(Err(why)) => {
                                out.status = "error";
                                out.problem = Some(why.clone());
                            }
                            None => {
                                out.status = "error";
                                out.problem = Some("its view cannot be drawn".to_owned());
                            }
                        }
                    }
                    "hole" => {
                        out.columns = vec!["TAG", "X LOC", "Y LOC", "SIZE"];
                        match read.holes.iter().find(|(id, ..)| id == &t.id) {
                            Some((_, rows, found)) => {
                                out.rows = rows.clone();
                                tags = found.clone();
                                if out.rows.is_empty() {
                                    out.problem = Some("the view looks along no hole".to_owned());
                                }
                            }
                            None => {
                                out.status = "error";
                                out.problem = read
                                    .failed
                                    .clone()
                                    .or_else(|| Some("its view cannot be drawn".to_owned()));
                            }
                        }
                    }
                    "bend" => {
                        out.columns = vec!["TAG", "DIRECTION", "ANGLE", "INNER RADIUS"];
                        match read.holes.iter().find(|(id, ..)| id == &t.id) {
                            Some((_, rows, found)) => {
                                out.rows = rows.clone();
                                tags = found.clone();
                                if out.rows.is_empty() {
                                    out.problem = Some("the flat pattern has no bend".to_owned());
                                }
                            }
                            None => {
                                out.status = "error";
                                out.problem = read
                                    .failed
                                    .clone()
                                    .or_else(|| Some("its view cannot be drawn".to_owned()));
                            }
                        }
                    }
                    _ => {
                        out.status = "error";
                        out.problem =
                            Some("this table was made by a newer version of Collet".to_owned());
                        return out;
                    }
                }
                // A table with nothing in it says why, on the sheet and on paper.
                let none = vec![vec![
                    String::new(),
                    String::new(),
                    String::new(),
                    "NO HOLES SEEN IN THIS VIEW".to_owned(),
                ]];
                let drawn = if t.kind == "hole" && out.status == "shown" && out.rows.is_empty() {
                    &none
                } else {
                    &out.rows
                };
                let (items, size) = grid_items(t.position, &out.columns, drawn);
                out.items = items;
                out.items.extend(tags);
                out.size = size;
                out
            })
            .collect();
        Ok(SheetTables {
            tables,
            balloons: read.balloons,
        })
    }

    /// What the tables and balloons put on their sheet, for export and print; what they
    /// cannot say goes to `warnings`.
    pub fn items(
        self,
        modeler: &mut Modeler,
        cancel: &AtomicBool,
        warnings: &mut Vec<String>,
    ) -> Result<Vec<Item>, String> {
        if self.is_empty() {
            return Ok(Vec::new());
        }
        let read = self.run(modeler, cancel)?;
        let tables = read.tables.into_iter().map(|t| {
            if let Some(problem) = &t.problem {
                warnings.push(format!("a {} table: {problem}", t.kind));
            }
            t.items
        });
        let mut out: Vec<Item> = tables.flatten().collect();
        for balloon in read.balloons {
            if let Some(problem) = &balloon.problem {
                warnings.push(format!("a balloon shows `?`: {problem}"));
            }
            out.extend(balloon.items);
        }
        Ok(out)
    }
}

impl Session {
    /// The parts list of what `source` shows.
    fn list_job(&mut self, source: &ViewSource, kind: BomType) -> Result<bom::Job, String> {
        let own = self.source_of(self.bus.working());
        let linked = match &source.file {
            Some(file) => self.loader_for(&own).open(&own.dir.join(file))?,
            None => own,
        };
        self.bom_job_in(&linked, &source.document, kind)
            .map_err(|e| e.to_string())
    }

    /// Reads what [`TableJob::run`] needs to say what the tables and balloons of a drawing
    /// (or of one of its sheets) read.
    pub fn table_job(
        &mut self,
        drawing: &DocId,
        sheet: Option<&SheetId>,
    ) -> Result<TableJob, String> {
        let found = self.drawing_of(drawing)?;
        let tables: Vec<_> = found
            .tables
            .iter()
            .filter(|t| sheet.is_none_or(|s| s == &t.sheet))
            .cloned()
            .collect();
        let balloons: Vec<_> = found
            .balloons
            .iter()
            .filter(|b| {
                found
                    .view(&b.view)
                    .is_some_and(|v| sheet.is_none_or(|s| s == &v.sheet))
            })
            .cloned()
            .collect();
        let mut lists: Vec<ListJob> = Vec::new();
        let mut views = Vec::new();
        let mut cuts = Vec::new();
        let mut wanted: Vec<(ViewSource, BomType)> = tables
            .iter()
            .filter(|t| t.kind == "bom")
            .filter_map(|t| Some((found.view(&t.view)?.source.clone(), list_type(&t.list))))
            .collect();
        for view in &found.views {
            let has_balloons = balloons.iter().any(|b| b.view == view.id);
            let cut = cut_listed(&found, &view.id);
            if cut && (has_balloons || tables.iter().any(|t| t.view == view.id)) {
                let job = self.view_job(&found, &Arc::new(uncut(view)));
                cuts.push((view.id.clone(), job));
            }
            if has_balloons && !cut {
                wanted.push((view.source.clone(), numbering(&found, view)));
            }
            let read_here =
                |t: &Arc<DrawingTable>| (t.kind == "hole" || t.kind == "bend") && t.view == view.id;
            if has_balloons || tables.iter().any(read_here) {
                let job = self.view_job(&found, view);
                views.push((Arc::clone(view), job));
            }
        }
        for (source, kind) in wanted {
            if lists.iter().any(|l| l.source == source && l.kind == kind) {
                continue;
            }
            let job = self.list_job(&source, kind);
            lists.push(ListJob { source, kind, job });
        }
        Ok(TableJob {
            unit: self.bus.working().project.units.length,
            drawing: found,
            tables,
            balloons,
            lists,
            views,
            cuts,
        })
    }

    /// A balloon for each item of the parts list that `view` shows and has none: its leader on
    /// the longest visible edge of one of the item's components, its circle outside the view.
    pub fn suggest_balloons(
        &mut self,
        drawing: &DocId,
        view: &ViewId,
    ) -> Result<Vec<(ViewAnchor, P2)>, String> {
        let job = self.suggest_job(drawing, view)?;
        job.run(self.modeler(), &AtomicBool::new(false))
    }

    /// [`Session::suggest_balloons`] on a thread of its own, for the window.
    pub fn start_suggest_balloons(
        &mut self,
        drawing: &DocId,
        view: &ViewId,
    ) -> Result<Option<PendingCheck<Suggestions>>, String> {
        let job = self.suggest_job(drawing, view)?;
        self.start_work(move |modeler, cancel| job.run(modeler, cancel))
            .map_err(|e| e.to_string())
    }

    /// [`Session::table_job`] run on a thread of its own, for the window.
    pub fn start_table_job(
        &mut self,
        job: TableJob,
    ) -> Result<Option<PendingCheck<SheetTables>>, String> {
        self.start_work(move |modeler, cancel| job.run(modeler, cancel))
            .map_err(|e| e.to_string())
    }

    fn suggest_job(&mut self, drawing: &DocId, view: &ViewId) -> Result<SuggestJob, String> {
        let found = self.drawing_of(drawing)?;
        let view = found
            .view(view)
            .ok_or_else(|| format!("there is no view `{view}`"))?
            .clone();
        let from = if cut_listed(&found, &view.id) {
            let whole = self.view_job(&found, &Arc::new(uncut(&view)))?;
            SuggestFrom::Cuts(Box::new(whole), self.bus.working().project.units.length)
        } else {
            let kind = numbering(&found, &view);
            SuggestFrom::List(Box::new(self.list_job(&view.source, kind)?))
        };
        let job = self.view_job(&found, &view)?;
        let tables = self.table_job(drawing, Some(&view.sheet))?;
        let border = border(&found, &view.sheet);
        let balloons = found
            .balloons
            .iter()
            .filter_map(|b| {
                let on = found.view(&b.view).filter(|v| v.sheet == view.sheet)?;
                Some([
                    on.position[0] + b.position[0],
                    on.position[1] + b.position[1],
                ])
            })
            .collect();
        let already = found
            .balloons
            .iter()
            .filter(|b| b.view == view.id)
            .map(|b| b.anchor.clone())
            .collect();
        Ok(SuggestJob {
            from,
            job,
            already,
            tables,
            border,
            balloons,
        })
    }

    pub(super) fn list_tables(&mut self, params: Value) -> Result<Value, BusError> {
        let asked: TablesOf = serde_json::from_value(params).map_err(refused)?;
        let job = self
            .table_job(&asked.drawing, asked.sheet.as_ref())
            .map_err(refused)?;
        let read = job
            .run(self.modeler(), &AtomicBool::new(false))
            .map_err(refused)?;
        serde_json::to_value(read).map_err(refused)
    }

    pub(super) fn list_suggested_balloons(&mut self, params: Value) -> Result<Value, BusError> {
        let asked: SuggestFor = serde_json::from_value(params).map_err(refused)?;
        let found = self
            .suggest_balloons(&asked.drawing, &asked.view)
            .map_err(refused)?;
        let balloons: Vec<Value> = found
            .into_iter()
            .map(|(anchor, position)| json!({ "anchor": anchor, "position": position }))
            .collect();
        Ok(json!({ "balloons": balloons }))
    }
}

/// Balloons for the items of `items` that are not in `already`, spread round the view.
fn suggestions(
    view: &DimensionView<'_>,
    item_at: &dyn Fn(&ModelBody) -> Option<String>,
    already: &[&str],
    border: Option<(P2, P2)>,
    taken: Vec<(P2, P2)>,
) -> Vec<(ViewAnchor, P2)> {
    // The longest visible edge of each item.
    let mut best: Vec<(String, f64, ViewAnchor, P2)> = Vec::new();
    for (part, body) in view.projected.model.bodies.iter().enumerate() {
        let Some(item) = item_at(body) else {
            continue;
        };
        let item = item.as_str();
        if already.contains(&item) {
            continue;
        }
        let Some(lines) = view.projected.lines(part) else {
            continue;
        };
        for (i, curve) in view.projected.projection.curves.iter().enumerate() {
            if curve.part != part || !curve.visible {
                continue;
            }
            let Some(anchor) = lines.anchor_of(i) else {
                continue;
            };
            let LineSource::Edge(edge) = curve.source else {
                continue;
            };
            let length = body.body.topology.edge(edge).map_or(0.0, |e| e.length);
            let old = best.iter().position(|b| b.0 == item);
            if old.is_some_and(|at| best[at].1 >= length - 1e-9) {
                continue;
            }
            let anchor = ViewAnchor {
                component: body.component.clone(),
                body: body_of(body),
                anchor: anchor.to_string(),
                extra: Default::default(),
            };
            let Some((tip, _)) = held(&anchor, view, [0.0, 0.0]) else {
                continue;
            };
            let entry = (item.to_owned(), length, anchor, view.on_sheet(tip));
            match old {
                Some(at) => best[at] = entry,
                None => best.push(entry),
            }
        }
    }
    // Out from the middle of the view, past its outline, kept apart going round.
    let drawn = view.projected.draw(Default::default());
    let Some((low, high)) = drawn.bounds() else {
        return Vec::new();
    };
    let (low, high) = (view.on_sheet(low), view.on_sheet(high));
    let tips: Vec<(ViewAnchor, P2)> = best
        .into_iter()
        .map(|(_, _, anchor, tip)| (anchor, tip))
        .collect();
    let frame = border.unwrap_or(([0.0, 0.0], view.sheet));
    round_view::place(tips, (low, high), frame, taken)
        .into_iter()
        .map(|(anchor, at)| {
            let from = view.view.position;
            (anchor, [at[0] - from[0], at[1] - from[1]])
        })
        .collect()
}

fn refused(why: impl std::fmt::Display) -> BusError {
    BusError::Command(CommandError::Rejected(why.to_string()))
}
