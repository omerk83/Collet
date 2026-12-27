//! Commands on the dimensions of a drawing (ADR-0062).
//!
//! They record what a dimension is attached to and how it is written. Its value is read from
//! the model by the application (`dimension.list`), never stored.

use std::sync::Arc;

use collet_core::{DimensionId, DocId, SheetId, ViewId};
use collet_doc::{
    DIMENSION_KINDS, DimensionText, Drawing, DrawingDimension, FIT_SHOWS, Object, TOLERANCE_KINDS,
    Tolerance, ViewAnchor, anchor_count,
};
use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize};

use super::drawing::edit_drawing;
use super::rejected;
use crate::registry::{Command, CommandError, Ctx};
use crate::snapshot::Snapshot;

/// The command that says what every dimension reads. The application runs it, because it
/// builds the model and projects the views.
pub const DIMENSION_LIST: &str = "dimension.list";
/// The command that lists what can be dimensioned in a view; also run by the application.
pub const DIMENSION_ANCHORS: &str = "dimension.anchors";

/// The command that lists the model's own dimensions for a view.
pub const DIMENSION_MODEL: &str = "dimension.model";

/// One dimension to add to a view.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NewDimension {
    /// What it measures.
    pub kind: String,
    /// What it is attached to.
    pub anchors: Vec<ViewAnchor>,
    /// Where its text is, from the view's position; left out, a clear place is found.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<[f64; 2]>,
    /// How it is written.
    #[serde(default, skip_serializing_if = "plain")]
    pub text: DimensionText,
    /// The view it goes on; left out, the view of `dimension.add_many`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<String>")]
    pub view: Option<ViewId>,
    /// The box round what is measured, from the view's position; Collet fills it in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub measured: Option<[[f64; 2]; 2]>,
}

fn plain(text: &DimensionText) -> bool {
    text == &DimensionText::default()
}

/// Parameters of [`DIMENSION_LIST`].
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DimensionsOf {
    /// The drawing.
    #[schemars(with = "String")]
    pub drawing: DocId,
    /// Only those on this sheet.
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    pub sheet: Option<SheetId>,
}

/// Parameters of [`DIMENSION_ANCHORS`].
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AnchorsOf {
    /// The drawing.
    #[schemars(with = "String")]
    pub drawing: DocId,
    /// The view.
    #[schemars(with = "String")]
    pub view: ViewId,
}

/// Parameters of [`DIMENSION_MODEL`].
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ModelDimensionsOf {
    /// The drawing.
    #[schemars(with = "String")]
    pub drawing: DocId,
    /// The view; left out, every view of the drawing.
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    pub view: Option<ViewId>,
}

pub(super) fn commands() -> Vec<Command> {
    vec![
        Command::effect::<DimensionsOf, serde_json::Map<String, serde_json::Value>>(
            DIMENSION_LIST,
            "Read dimensions",
            "Returns what every dimension of a drawing says now (`value` in mm or degrees, \
             `lines` of text), where it is on the sheet, and `status`: shown, or why it has \
             none (lost, not_in_view, ambiguous, suspended...). Does not change the document.",
        ),
        Command::effect::<AnchorsOf, serde_json::Map<String, serde_json::Value>>(
            DIMENSION_ANCHORS,
            "List what can be dimensioned",
            "Returns every line, circle and point of a view that a dimension can hold, each \
             with its `anchor` for `dimension.add` and where it is on the sheet. Does not \
             change the document.",
        ),
        Command::effect::<ModelDimensionsOf, serde_json::Map<String, serde_json::Value>>(
            DIMENSION_MODEL,
            "List model dimensions",
            "Returns the dimensions the model itself has that `view`, or without it any view, \
             can show and the drawing does not have yet: hole callouts, diameters and radii \
             of round faces, extrude depths and the driving distance dimensions of extruded \
             sketches. Each is offered for one view only, named in its `view`. Pass what is \
             wanted to `dimension.add_many`. Does not change the document.",
        ),
        Command::mutation(
            "dimension.add_many",
            "Add drawing dimensions",
            "Adds several dimensions to a view in one step, each as `dimension.add` takes \
             it (`kind`, `anchors`, and optionally `position` and `text`).",
            add_many,
        ),
        Command::mutation(
            "dimension.add",
            "Add drawing dimension",
            "Adds a dimension to a view. `kind`: length, diameter, radius or hole_callout \
             take one anchor; distance, horizontal, vertical, angle, chamfer (slanted line, \
             then the line its angle is read from), ordinate_x and ordinate_y (zero first) \
             take two. `anchors` are as `dimension.anchors` lists them for the view. \
             `position` is where the text goes, millimetres on the sheet from the view's \
             position; leave it out and a clear place is found.",
            add,
        ),
        Command::mutation(
            "dimension.set",
            "Dimension properties",
            "Changes a dimension's `position` (null places it automatically), `kind`, `anchors` (to attach a lost dimension \
             again), `precision` (decimal places; null follows the units), `prefix`, \
             `suffix`, `reference` (parentheses) or `tolerance` (null removes it). A \
             tolerance is {\"kind\":...} with symmetric (`upper`), deviation or limits \
             (`upper`, `lower`, millimetres from the size), fit (`class` such as H7 or \
             H7/g6, `show` class, limits or both), basic, min or max.",
            set,
        ),
        Command::mutation(
            "dimension.delete",
            "Delete drawing dimension",
            "Removes a dimension.",
            delete,
        ),
    ]
}

/// The words an anchor's text may start with (ADR-0058).
const ANCHORS: [&str; 5] = ["edge", "outline", "axis", "vertex", "centre"];

fn check_anchors(kind: &str, anchors: &[ViewAnchor]) -> Result<(), CommandError> {
    let Some(count) = anchor_count(kind) else {
        let kinds: Vec<&str> = DIMENSION_KINDS.iter().map(|k| k.0).collect();
        return Err(rejected(format!(
            "`{kind}` is not a kind of dimension; use {}",
            kinds.join(", ")
        )));
    };
    if anchors.len() != count {
        return Err(rejected(format!(
            "a {kind} dimension takes {count} anchor(s), not {}",
            anchors.len()
        )));
    }
    for anchor in anchors {
        let word = anchor.anchor.split_once(' ').map(|a| a.0);
        if !word.is_some_and(|w| ANCHORS.contains(&w)) {
            return Err(rejected(format!("`{}` is not an anchor", anchor.anchor)));
        }
    }
    if count == 2 && anchors[0] == anchors[1] {
        return Err(rejected("a dimension needs two different things"));
    }
    Ok(())
}

fn checked_box(measured: [[f64; 2]; 2]) -> Result<[[f64; 2]; 2], CommandError> {
    let [low, high] = measured;
    Ok([checked_position(low)?, checked_position(high)?])
}

fn checked_position(position: [f64; 2]) -> Result<[f64; 2], CommandError> {
    if position
        .iter()
        .all(|v| v.is_finite() && v.abs() <= 100_000.0)
    {
        Ok(position)
    } else {
        Err(rejected("the dimension would not be on any sheet"))
    }
}

fn checked_tolerance(tolerance: Tolerance) -> Result<Tolerance, CommandError> {
    let kind = tolerance.kind.as_str();
    if !TOLERANCE_KINDS.contains(&kind) {
        return Err(rejected(format!(
            "`{kind}` is not a tolerance; use {}",
            TOLERANCE_KINDS.join(", ")
        )));
    }
    if !(tolerance.upper.is_finite() && tolerance.lower.is_finite()) {
        return Err(rejected("a tolerance is a number"));
    }
    match kind {
        "symmetric" if tolerance.upper <= 0.0 => {
            return Err(rejected("a symmetric tolerance needs `upper`, above zero"));
        }
        "deviation" | "limits" if tolerance.upper < tolerance.lower => {
            return Err(rejected("`upper` is below `lower`"));
        }
        "fit" => {
            // The classes `collet-drawing` has the limits of.
            let fine = |class: &str| {
                let letters = class.trim_end_matches(|c: char| c.is_ascii_digit());
                let grade = class[letters.len()..].parse::<u8>();
                let one_case = letters.chars().all(|c| c.is_ascii_uppercase())
                    || letters.chars().all(|c| c.is_ascii_lowercase());
                let known = ["d", "e", "f", "g", "h", "js", "k", "m", "n", "p", "r", "s"];
                one_case
                    && known.contains(&letters.to_ascii_lowercase().as_str())
                    && grade.is_ok_and(|g| (5..=11).contains(&g))
            };
            let parts: Vec<&str> = tolerance.class.split('/').collect();
            if parts.len() > 2 || !parts.iter().all(|p| fine(p)) {
                return Err(rejected(
                    "a fit needs a `class` such as H7, g6 or H7/g6: letters D, E, F, G, H, JS, \
                     K, M, N, P, R or S, grades 5 to 11",
                ));
            }
            let show = tolerance.show.as_str();
            if !(show.is_empty() || FIT_SHOWS.contains(&show)) {
                return Err(rejected(format!("`show` is {}", FIT_SHOWS.join(", "))));
            }
            if parts.len() == 2 && matches!(show, "limits" | "both") {
                return Err(rejected(
                    "limits are of one class; a hole and shaft pair shows its classes",
                ));
            }
        }
        _ => {}
    }
    Ok(tolerance)
}

fn checked_text(mut text: DimensionText) -> Result<DimensionText, CommandError> {
    if text.precision.is_some_and(|p| p > 8) {
        return Err(rejected("`precision` is 0 to 8 decimal places"));
    }
    if text.prefix.chars().count() > 100 || text.suffix.chars().count() > 100 {
        return Err(rejected("a prefix or suffix is at most 100 characters"));
    }
    text.tolerance = text.tolerance.map(checked_tolerance).transpose()?;
    Ok(text)
}

fn index(drawing: &Drawing, id: &DimensionId) -> Result<usize, CommandError> {
    drawing
        .dimensions
        .iter()
        .position(|d| &d.id == id)
        .ok_or_else(|| CommandError::NotFound {
            what: "dimension",
            id: id.to_string(),
        })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Add {
    /// The drawing.
    #[schemars(with = "String")]
    drawing: DocId,
    /// The view it is on.
    #[schemars(with = "String")]
    view: ViewId,
    /// What it measures.
    kind: String,
    /// What it is attached to.
    anchors: Vec<ViewAnchor>,
    /// Where its text is, from the view's position; left out, a clear place is found.
    #[serde(default)]
    position: Option<[f64; 2]>,
    /// How it is written.
    #[serde(default)]
    text: DimensionText,
    /// The box round what is measured, from the view's position; Collet fills it in.
    #[serde(default)]
    measured: Option<[[f64; 2]; 2]>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct AddMany {
    /// The drawing.
    #[schemars(with = "String")]
    drawing: DocId,
    /// The view of those that name none.
    #[serde(default)]
    #[schemars(with = "Option<String>")]
    view: Option<ViewId>,
    /// The dimensions.
    dimensions: Vec<NewDimension>,
}

#[derive(Debug, Serialize, JsonSchema)]
struct AddedMany {
    /// The new dimensions, in the order given.
    #[schemars(with = "Vec<String>")]
    ids: Vec<DimensionId>,
}

fn add_many(
    snapshot: &Snapshot,
    params: AddMany,
    ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, AddedMany), CommandError> {
    if params.dimensions.is_empty() {
        return Err(rejected("there is nothing to add"));
    }
    let (drawing, view) = (params.drawing, params.view);
    let mut next = snapshot.clone();
    let mut ids = Vec::new();
    for new in params.dimensions {
        let one = Add {
            drawing: drawing.clone(),
            view: new
                .view
                .or_else(|| view.clone())
                .ok_or_else(|| rejected("give a `view`"))?,
            kind: new.kind,
            anchors: new.anchors,
            position: new.position,
            measured: new.measured,
            text: new.text,
        };
        let (changed, added) = add(&next, one, ctx)?;
        next = changed;
        ids.push(added.id);
    }
    Ok((next, AddedMany { ids }))
}

#[derive(Debug, Serialize, JsonSchema)]
struct Added {
    /// The new dimension.
    #[schemars(with = "String")]
    id: DimensionId,
}

fn add(
    snapshot: &Snapshot,
    params: Add,
    ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Added), CommandError> {
    check_anchors(&params.kind, &params.anchors)?;
    let position = params.position.map(checked_position).transpose()?;
    let text = checked_text(params.text)?;
    let measured = match position {
        Some(_) => params.measured.map(checked_box).transpose()?,
        None => None,
    };
    edit_drawing(snapshot, &params.drawing, |d| {
        if d.view(&params.view).is_none() {
            return Err(CommandError::NotFound {
                what: "view",
                id: params.view.to_string(),
            });
        }
        let id = DimensionId::mint_from(ctx.ids).map_err(|e| rejected(e.to_string()))?;
        d.dimensions.push(Arc::new(DrawingDimension {
            id: id.clone(),
            view: params.view,
            kind: params.kind,
            anchors: params.anchors,
            position,
            measured,
            text,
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
    /// The dimension.
    #[schemars(with = "String")]
    dimension: DimensionId,
    /// Where its text is, from the view's position; null places it automatically.
    #[serde(default, deserialize_with = "given")]
    position: Option<Option<[f64; 2]>>,
    /// What it measures.
    #[serde(default)]
    kind: Option<String>,
    /// What it is attached to.
    #[serde(default)]
    anchors: Option<Vec<ViewAnchor>>,
    /// Decimal places; null follows the units.
    #[serde(default, deserialize_with = "given")]
    precision: Option<Option<u8>>,
    /// Before the value.
    #[serde(default)]
    prefix: Option<String>,
    /// After the value.
    #[serde(default)]
    suffix: Option<String>,
    /// In parentheses.
    #[serde(default)]
    reference: Option<bool>,
    /// Null removes it.
    #[serde(default, deserialize_with = "given")]
    tolerance: Option<Option<Tolerance>>,
    /// The box round what is measured, from the view's position; Collet fills it in.
    #[serde(default)]
    measured: Option<[[f64; 2]; 2]>,
}

#[derive(Debug, Serialize, JsonSchema)]
struct Done {}

fn set(
    snapshot: &Snapshot,
    params: Set,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    edit_drawing(snapshot, &params.drawing, |d| {
        let at = index(d, &params.dimension)?;
        let mut changed = (*d.dimensions[at]).clone();
        if params.kind.is_some() || params.anchors.is_some() {
            if let Some(kind) = params.kind {
                changed.kind = kind;
            }
            if let Some(anchors) = params.anchors {
                changed.anchors = anchors;
            }
            check_anchors(&changed.kind, &changed.anchors)?;
            // What was measured is something else now.
            changed.measured = None;
        }
        if let Some(position) = params.position {
            changed.position = position.map(checked_position).transpose()?;
            changed.measured = match changed.position {
                Some(_) => params.measured.map(checked_box).transpose()?,
                None => None,
            };
        }
        let text = &mut changed.text;
        text.precision = params.precision.unwrap_or(text.precision);
        if let Some(prefix) = params.prefix {
            text.prefix = prefix;
        }
        if let Some(suffix) = params.suffix {
            text.suffix = suffix;
        }
        text.reference = params.reference.unwrap_or(text.reference);
        if let Some(tolerance) = params.tolerance {
            text.tolerance = tolerance;
        }
        changed.text = checked_text(changed.text.clone())?;
        d.dimensions[at] = Arc::new(changed);
        Ok(Done {})
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Of {
    /// The drawing.
    #[schemars(with = "String")]
    drawing: DocId,
    /// The dimension.
    #[schemars(with = "String")]
    dimension: DimensionId,
}

fn delete(
    snapshot: &Snapshot,
    params: Of,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    edit_drawing(snapshot, &params.drawing, |d| {
        let at = index(d, &params.dimension)?;
        d.dimensions.remove(at);
        Ok(Done {})
    })
}
