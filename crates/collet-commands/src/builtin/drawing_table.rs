//! Commands on the tables and balloons of a drawing (ADR-0064).
//!
//! They record where a table is and what it lists, and what a balloon's leader touches. What
//! they say is read from the model by the application (`table.list`), never stored.

use std::sync::Arc;

use collet_core::{BalloonId, DocId, SheetId, TableId, ViewId};
use collet_doc::{
    Balloon, Drawing, DrawingTable, LIST_TYPES, Object, TABLE_KINDS, ViewAnchor, ViewKind,
    ViewProjection,
};
use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize};

use super::drawing::edit_drawing;
use super::rejected;
use crate::registry::{Command, CommandError, Ctx};
use crate::snapshot::Snapshot;

/// The command that says what every table and balloon reads. The application runs it,
/// because it builds the model and projects the views.
pub const TABLE_LIST: &str = "table.list";
/// The command that lists balloons for the items of a view that have none; also run by the
/// application.
pub const BALLOON_SUGGEST: &str = "balloon.suggest";

/// The most balloons one `balloon.add_all` adds.
const MOST: usize = 500;

/// Parameters of [`TABLE_LIST`].
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TablesOf {
    /// The drawing.
    #[schemars(with = "String")]
    pub drawing: DocId,
    /// Only those on this sheet.
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    pub sheet: Option<SheetId>,
}

/// Parameters of [`BALLOON_SUGGEST`].
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SuggestFor {
    /// The drawing.
    #[schemars(with = "String")]
    pub drawing: DocId,
    /// The assembly view.
    #[schemars(with = "String")]
    pub view: ViewId,
}

pub(super) fn commands() -> Vec<Command> {
    vec![
        Command::effect::<TablesOf, serde_json::Map<String, serde_json::Value>>(
            TABLE_LIST,
            "Read tables and balloons",
            "Returns what every table of a drawing lists now (`columns`, `rows`) and the item \
             number of every balloon, with `status`: shown, or why it has none. Does not \
             change the document.",
        ),
        Command::effect::<SuggestFor, serde_json::Map<String, serde_json::Value>>(
            BALLOON_SUGGEST,
            "Suggest balloons",
            "Returns one balloon for each item of the parts list that the assembly view shows \
             and has no balloon, as `balloons` for `balloon.add_all`. Does not change the \
             document.",
        ),
        Command::mutation(
            "table.add",
            "Add drawing table",
            "Adds a table to a sheet. `kind` bom lists the assembly shown by `view` (`list`: \
             top_level, parts_only or indented); hole lists the holes seen in `view` with \
             their positions from `origin` (an anchor from `dimension.anchors`; left out, \
             the lower left of the view); bend lists the bends of the flat pattern view `view`, \
             which then shows their tags instead of its notes; cut_list lists the structural \
             members of the part `view` shows with their lengths and end angles, and balloons \
             on that view number its items. `position` is the table's top left corner, mm on \
             the sheet.",
            add,
        ),
        Command::mutation(
            "table.set",
            "Table properties",
            "Changes a table's `position`, `list` or `origin` (null: the lower left of the \
             view).",
            set,
        ),
        Command::mutation(
            "table.delete",
            "Delete drawing table",
            "Removes a table from its sheet.",
            delete,
        ),
        Command::mutation(
            "balloon.add",
            "Add balloon",
            "Adds a balloon to an assembly view, or to a part view that has a cut list: its leader touches `anchor` (as \
             `dimension.anchors` lists it) and its circle is at `position`, mm on the sheet \
             from the view's position. It shows that component's item number.",
            add_balloon,
        ),
        Command::mutation(
            "balloon.add_all",
            "Auto balloon",
            "Adds several balloons to a view at once, as `balloon.suggest` lists them.",
            add_all,
        ),
        Command::mutation(
            "balloon.set",
            "Balloon properties",
            "Moves a balloon (`position`) or attaches it to something else (`anchor`).",
            set_balloon,
        ),
        Command::mutation(
            "balloon.delete",
            "Delete balloon",
            "Removes a balloon from its view.",
            delete_balloon,
        ),
    ]
}

/// The words an anchor's text may start with (ADR-0058).
const ANCHORS: [&str; 5] = ["edge", "outline", "axis", "vertex", "centre"];

fn checked_anchor(anchor: ViewAnchor) -> Result<ViewAnchor, CommandError> {
    let word = anchor.anchor.split_once(' ').map(|a| a.0);
    if word.is_some_and(|w| ANCHORS.contains(&w)) {
        Ok(anchor)
    } else {
        Err(rejected(format!("`{}` is not an anchor", anchor.anchor)))
    }
}

fn checked_position(position: [f64; 2]) -> Result<[f64; 2], CommandError> {
    if position
        .iter()
        .all(|v| v.is_finite() && v.abs() <= 100_000.0)
    {
        Ok(position)
    } else {
        Err(rejected("it would not be on any sheet"))
    }
}

/// `view` of `drawing`, which must show an assembly if it can be told from here.
fn assembly_view(
    snapshot: &Snapshot,
    drawing: &Drawing,
    view: &ViewId,
    what: &str,
) -> Result<(), CommandError> {
    let found = drawing.view(view).ok_or_else(|| CommandError::NotFound {
        what: "view",
        id: view.to_string(),
    })?;
    let source = &found.source;
    if source.file.is_none() && snapshot.project.assembly(&source.document).is_none() {
        return Err(rejected(format!("{what} needs a view of an assembly")));
    }
    Ok(())
}

/// `view` of `drawing`, which must show a part with structural members if it can be told.
fn part_view(snapshot: &Snapshot, drawing: &Drawing, view: &ViewId) -> Result<(), CommandError> {
    let found = drawing.view(view).ok_or_else(|| CommandError::NotFound {
        what: "view",
        id: view.to_string(),
    })?;
    let source = &found.source;
    if source.file.is_none() && snapshot.project.assembly(&source.document).is_some() {
        return Err(rejected("a cut list needs a view of a part"));
    }
    Ok(())
}

fn checked_list(kind: &str, list: String) -> Result<String, CommandError> {
    if list.is_empty() {
        return Ok(list);
    }
    if kind != "bom" {
        return Err(rejected("only a parts list has a `list`"));
    }
    if !LIST_TYPES.contains(&list.as_str()) {
        return Err(rejected(format!("`list` is {}", LIST_TYPES.join(", "))));
    }
    // The first is the default and is not written.
    Ok(if list == LIST_TYPES[0] {
        String::new()
    } else {
        list
    })
}

fn table_at(drawing: &Drawing, id: &TableId) -> Result<usize, CommandError> {
    drawing
        .tables
        .iter()
        .position(|t| &t.id == id)
        .ok_or_else(|| CommandError::NotFound {
            what: "table",
            id: id.to_string(),
        })
}

fn balloon_at(drawing: &Drawing, id: &BalloonId) -> Result<usize, CommandError> {
    drawing
        .balloons
        .iter()
        .position(|b| &b.id == id)
        .ok_or_else(|| CommandError::NotFound {
            what: "balloon",
            id: id.to_string(),
        })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Add {
    /// The drawing.
    #[schemars(with = "String")]
    drawing: DocId,
    /// The sheet.
    #[schemars(with = "String")]
    sheet: SheetId,
    /// `bom`, `hole`, `bend` or `cut_list`.
    kind: String,
    /// The view it lists.
    #[schemars(with = "String")]
    view: ViewId,
    /// Its top left corner on the sheet.
    position: [f64; 2],
    /// `top_level`, `parts_only` or `indented` (bom).
    #[serde(default)]
    list: String,
    /// What a hole table measures from.
    #[serde(default)]
    origin: Option<ViewAnchor>,
}

#[derive(Debug, Serialize, JsonSchema)]
struct Added {
    /// The new table.
    #[schemars(with = "String")]
    id: TableId,
}

fn add(
    snapshot: &Snapshot,
    params: Add,
    ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Added), CommandError> {
    let asked = params.kind.clone();
    let kind = asked.as_str();
    if !TABLE_KINDS.contains(&kind) {
        return Err(rejected(format!("`kind` is {}", TABLE_KINDS.join(" or "))));
    }
    let position = checked_position(params.position)?;
    let list = checked_list(kind, params.list)?;
    if params.origin.is_some() && kind != "hole" {
        return Err(rejected("only a hole table has an `origin`"));
    }
    let origin = params.origin.map(checked_anchor).transpose()?;
    edit_drawing(snapshot, &params.drawing, |d| {
        if d.sheet(&params.sheet).is_none() {
            return Err(CommandError::NotFound {
                what: "sheet",
                id: params.sheet.to_string(),
            });
        }
        if kind == "bom" {
            assembly_view(snapshot, d, &params.view, "a parts list")?;
        } else if kind == "cut_list" {
            part_view(snapshot, d, &params.view)?;
        } else {
            let Some(view) = d.view(&params.view) else {
                return Err(CommandError::NotFound {
                    what: "view",
                    id: params.view.to_string(),
                });
            };
            let flat = matches!(
                view.view,
                ViewKind::Known(ViewProjection::FlatPattern { .. })
            );
            if kind == "bend" && !flat {
                return Err(rejected("a bend table lists a flat pattern view"));
            }
        }
        let id = TableId::mint_from(ctx.ids).map_err(|e| rejected(e.to_string()))?;
        d.tables.push(Arc::new(DrawingTable {
            id: id.clone(),
            sheet: params.sheet,
            kind: params.kind,
            view: params.view,
            position,
            list,
            origin,
            extra: Object::new(),
        }));
        Ok(Added { id })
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
    /// The table.
    #[schemars(with = "String")]
    table: TableId,
    /// Its top left corner on the sheet.
    #[serde(default)]
    position: Option<[f64; 2]>,
    /// `top_level`, `parts_only` or `indented` (bom).
    #[serde(default)]
    list: Option<String>,
    /// What a hole table measures from; null is the lower left of the view.
    #[serde(default, deserialize_with = "given")]
    origin: Option<Option<ViewAnchor>>,
}

#[derive(Debug, Serialize, JsonSchema)]
struct Done {}

fn set(
    snapshot: &Snapshot,
    params: Set,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    edit_drawing(snapshot, &params.drawing, |d| {
        let at = table_at(d, &params.table)?;
        let mut changed = (*d.tables[at]).clone();
        if let Some(position) = params.position {
            changed.position = checked_position(position)?;
        }
        if let Some(list) = params.list {
            changed.list = checked_list(&changed.kind, list)?;
        }
        if let Some(origin) = params.origin {
            if origin.is_some() && changed.kind != "hole" {
                return Err(rejected("only a hole table has an `origin`"));
            }
            changed.origin = origin.map(checked_anchor).transpose()?;
        }
        d.tables[at] = Arc::new(changed);
        Ok(Done {})
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct OfTable {
    /// The drawing.
    #[schemars(with = "String")]
    drawing: DocId,
    /// The table.
    #[schemars(with = "String")]
    table: TableId,
}

fn delete(
    snapshot: &Snapshot,
    params: OfTable,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    edit_drawing(snapshot, &params.drawing, |d| {
        let at = table_at(d, &params.table)?;
        d.tables.remove(at);
        Ok(Done {})
    })
}

/// One balloon to add.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NewBalloon {
    /// What its leader touches.
    anchor: ViewAnchor,
    /// Where its circle is, from the view's position.
    position: [f64; 2],
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct AddBalloon {
    /// The drawing.
    #[schemars(with = "String")]
    drawing: DocId,
    /// The view.
    #[schemars(with = "String")]
    view: ViewId,
    /// What its leader touches.
    anchor: ViewAnchor,
    /// Where its circle is, from the view's position.
    position: [f64; 2],
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct AddAll {
    /// The drawing.
    #[schemars(with = "String")]
    drawing: DocId,
    /// The view.
    #[schemars(with = "String")]
    view: ViewId,
    /// The balloons.
    balloons: Vec<NewBalloon>,
}

#[derive(Debug, Serialize, JsonSchema)]
struct AddedBalloons {
    /// The new balloons.
    #[schemars(with = "Vec<String>")]
    ids: Vec<BalloonId>,
}

#[derive(Debug, Serialize, JsonSchema)]
struct AddedBalloon {
    /// The new balloon.
    #[schemars(with = "String")]
    id: BalloonId,
}

fn push_balloons(
    snapshot: &Snapshot,
    drawing: &DocId,
    view: &ViewId,
    new: Vec<NewBalloon>,
    ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Vec<BalloonId>), CommandError> {
    if new.is_empty() || new.len() > MOST {
        return Err(rejected(format!("give 1 to {MOST} balloons")));
    }
    let checked = new
        .into_iter()
        .map(|b| Ok((checked_anchor(b.anchor)?, checked_position(b.position)?)))
        .collect::<Result<Vec<_>, CommandError>>()?;
    edit_drawing(snapshot, drawing, |d| {
        // A part view's balloons number its cut list.
        if !d
            .tables
            .iter()
            .any(|t| t.kind == "cut_list" && &t.view == view)
        {
            assembly_view(snapshot, d, view, "a balloon")?;
        }
        checked
            .into_iter()
            .map(|(anchor, position)| {
                let id = BalloonId::mint_from(ctx.ids).map_err(|e| rejected(e.to_string()))?;
                d.balloons.push(Arc::new(Balloon {
                    id: id.clone(),
                    view: view.clone(),
                    anchor,
                    position,
                    extra: Object::new(),
                }));
                Ok(id)
            })
            .collect()
    })
}

fn add_balloon(
    snapshot: &Snapshot,
    params: AddBalloon,
    ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, AddedBalloon), CommandError> {
    let new = NewBalloon {
        anchor: params.anchor,
        position: params.position,
    };
    let (next, mut ids) = push_balloons(snapshot, &params.drawing, &params.view, vec![new], ctx)?;
    let id = ids.pop().ok_or_else(|| rejected("no balloon was added"))?;
    Ok((next, AddedBalloon { id }))
}

fn add_all(
    snapshot: &Snapshot,
    params: AddAll,
    ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, AddedBalloons), CommandError> {
    let (next, ids) = push_balloons(
        snapshot,
        &params.drawing,
        &params.view,
        params.balloons,
        ctx,
    )?;
    Ok((next, AddedBalloons { ids }))
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetBalloon {
    /// The drawing.
    #[schemars(with = "String")]
    drawing: DocId,
    /// The balloon.
    #[schemars(with = "String")]
    balloon: BalloonId,
    /// What its leader touches.
    #[serde(default)]
    anchor: Option<ViewAnchor>,
    /// Where its circle is, from the view's position.
    #[serde(default)]
    position: Option<[f64; 2]>,
}

fn set_balloon(
    snapshot: &Snapshot,
    params: SetBalloon,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    edit_drawing(snapshot, &params.drawing, |d| {
        let at = balloon_at(d, &params.balloon)?;
        let mut changed = (*d.balloons[at]).clone();
        if let Some(anchor) = params.anchor {
            changed.anchor = checked_anchor(anchor)?;
        }
        if let Some(position) = params.position {
            changed.position = checked_position(position)?;
        }
        d.balloons[at] = Arc::new(changed);
        Ok(Done {})
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct OfBalloon {
    /// The drawing.
    #[schemars(with = "String")]
    drawing: DocId,
    /// The balloon.
    #[schemars(with = "String")]
    balloon: BalloonId,
}

fn delete_balloon(
    snapshot: &Snapshot,
    params: OfBalloon,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    edit_drawing(snapshot, &params.drawing, |d| {
        let at = balloon_at(d, &params.balloon)?;
        d.balloons.remove(at);
        Ok(Done {})
    })
}
