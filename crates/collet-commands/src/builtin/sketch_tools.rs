//! Sketch tools as commands: trim, extend, offset, mirror, fillet, slot, polygon.
//!
//! Each command reads the sketch, solves it with the part's parameters (so that the tool
//! works where the user sees the entities), runs the tool from `collet_sketch::tools` and
//! writes back only the items the tool added or changed; everything else keeps its stored
//! JSON as it was. New ids come from the context's id source. The rules for which entity
//! keeps which id are in `collet_sketch::tools`.

use collet_core::{Dim, DocId, EntityId, EvalError, Expr, FeatureId, Unit};
use collet_doc::{Object, equations, parameter_values};
use collet_sketch::tools::{self, Amount, Edited, Sketch};
use collet_sketch::{
    Rule, Which, constraints_from_json, constraints_to_json, entities_from_json, entities_to_json,
    solve,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::sketch::{check_removed_dimensions, edit_sketch};
use super::{part, rejected};
use crate::registry::{Command, CommandError};
use crate::snapshot::Snapshot;

const LISTS: [&str; 3] = ["entities", "constraints", "dimensions"];

pub(super) fn commands() -> Vec<Command> {
    vec![
        Command::mutation(
            "sketch.trim",
            "Trim",
            "Trims away the piece of a sketch entity that lies under `at`, between the \
             nearest places where other entities cross it (SolidWorks' power trim). The \
             entity keeps its id if one piece remains; if the piece was in the middle, the \
             part nearer the entity's start keeps the id and the part nearer its end gets a \
             new one (listed in `added`). A circle crossed twice or more becomes an arc with \
             the same id. An entity that nothing crosses is removed. An ellipse or spline is \
             trimmed the same way: it keeps its points and gains a `trim` range, so what is left \
             is the same curve. The new ends are joined \
             to the entities that cut them; relations on a cut-off end, and a line's length \
             dimension, are removed (listed in `removed` and explained in `notes`).",
            trim,
        ),
        Command::mutation(
            "sketch.extend",
            "Extend",
            "Extends the `start` or `end` of a line, arc, or trimmed ellipse or spline to the \
             nearest sketch entity it meets beyond that end, and joins it there. The entity keeps its id. Relations \
             on the moved end and a line's length dimension are removed.",
            extend,
        ),
        Command::mutation(
            "sketch.offset",
            "Offset entities",
            "Copies a chain of lines and arcs joined end to end (or a single circle) at a \
             distance. A single ellipse or spline is also accepted: its offset is a spline \
             that follows the original (`offset_of`) at the distance of its dimension, and \
             `notes` says how close it is to the true offset (about 0.001 mm or better). Outward for a closed chain, to the left of the first entity (looking \
             from its start to its end) for an open one; `reverse` takes the other side. \
             Corners are closed by extending or trimming the copies to where they meet. The \
             copies are new entities, kept at the distance by relations and dimensions that \
             carry the `distance` expression (a parameter name keeps driving it); `notes` \
             says where the solver cannot hold the offset.",
            offset,
        ),
        Command::mutation(
            "sketch.mirror",
            "Mirror entities",
            "Copies sketch entities mirrored in a line of the same sketch (often a \
             construction line). The copies are new entities held by `symmetric` relations \
             about the line, so they follow the originals.",
            mirror,
        ),
        Command::mutation(
            "sketch.fillet",
            "Sketch fillet",
            "Rounds the corner where two lines of a sketch meet end to end with a tangent arc \
             of `radius` (an expression). The lines keep their ids and are shortened; the arc \
             is new, with a radius dimension. Dimensions and relations on the corner move to \
             a construction point left at the corner.",
            fillet,
        ),
        Command::mutation(
            "sketch.slot",
            "Straight slot",
            "Adds a straight slot whose end arcs are centred on `from` and `to`, `width` \
             across (an expression). Adds a construction centre line, two sides and two end \
             arcs, in that order in `added`, with the relations that keep it a slot and a \
             diameter dimension for the width.",
            slot,
        ),
        Command::mutation(
            "sketch.polygon",
            "Polygon",
            "Adds a regular polygon of `sides` sides (3 to 64) about `center` with one corner \
             at `corner`: a construction circle through the corners first, then the sides \
             counter-clockwise from `corner`, held equal and on the circle. With `circle` \
             `inscribed`, a second construction circle touching the sides is added last.",
            polygon,
        ),
        Command::mutation(
            "sketch.center_slot",
            "Centerpoint straight slot",
            "Adds a straight slot by its middle `center` and one end centre `to`, `width` \
             across, as `sketch.slot`, with a construction point at the middle.",
            center_slot,
        ),
        Command::mutation(
            "sketch.arc_slot",
            "Centerpoint arc slot",
            "Adds a curved slot about `center`, from the end centre `from` towards `to` \
             (only its angle counts), counter-clockwise unless `clockwise`, `width` across.",
            arc_slot,
        ),
    ]
}

/// What a tool did to the sketch.
#[derive(Debug, Serialize, JsonSchema)]
struct ToolResult {
    /// Ids of the new entities, relations and dimensions, in the order made.
    added: Vec<String>,
    /// Ids of entities whose geometry changed and of relations that now refer elsewhere.
    changed: Vec<String>,
    /// Ids of everything removed.
    removed: Vec<String>,
    /// What the user should know: relations dropped, relations the solver cannot express.
    notes: Vec<String>,
}

fn read(definition: &Object) -> Result<Sketch, CommandError> {
    let get = |key: &str| {
        definition
            .get(key)
            .cloned()
            .unwrap_or_else(|| Value::Array(Vec::new()))
    };
    let bad = |e: collet_sketch::SketchError| rejected(format!("the sketch: {e}"));
    Ok(Sketch {
        entities: entities_from_json(&get("entities")).map_err(bad)?,
        constraints: constraints_from_json(&get("constraints"), "constraints").map_err(bad)?,
        dimensions: constraints_from_json(&get("dimensions"), "dimensions").map_err(bad)?,
    })
}

/// Values of expressions as the rebuild reads them: a plain number is in the project's
/// unit.
struct Values {
    parameters: collet_doc::ParameterValues,
    dimensions: collet_doc::Equations,
    /// Where the sketch is in the part: what it may use depends on it.
    index: usize,
    length: Unit,
    angle: Unit,
}

impl Values {
    fn of(
        snapshot: &Snapshot,
        part_id: &DocId,
        sketch: &FeatureId,
    ) -> Result<Values, CommandError> {
        let part = part(snapshot, part_id)?;
        let project = &snapshot.project;
        let parameters = parameter_values(project, Some(part));
        Ok(Values {
            dimensions: equations(project, part, &parameters),
            index: part.position(sketch).unwrap_or(part.features.len()),
            parameters,
            length: project.units.length,
            angle: project.units.angle,
        })
    }

    fn read(&self, expr: &str, angle: bool) -> Result<f64, String> {
        let scope = self.dimensions.scope(&self.parameters, self.index);
        let (wanted, length, angle_unit) = if angle {
            (Dim::ANGLE, None, Some(self.angle))
        } else {
            (Dim::LENGTH, Some(self.length), None)
        };
        let parsed = Expr::parse(expr).map_err(|e| e.to_string())?;
        match parsed.eval_in(&scope, wanted, length, angle_unit) {
            Ok(q) => Ok(q.value),
            Err(EvalError::Expected { expected, found }) => {
                Err(format!("expected a {expected}, found a {found}"))
            }
            Err(e) => Err(collet_core::expr::eval_message(&e, &scope)),
        }
    }

    fn amount(&self, expr: &str, what: &str) -> Result<Amount, CommandError> {
        let value = self
            .read(expr, false)
            .map_err(|m| rejected(format!("{what} `{expr}`: {m}")))?;
        Ok(Amount {
            value,
            text: expr.trim().to_owned(),
        })
    }
}

/// The sketch at its solved positions, if it solves; otherwise as stored, with a note.
fn solved(sketch: Sketch, values: &Values) -> (Sketch, Option<String>) {
    let all: Vec<_> = sketch
        .constraints
        .iter()
        .chain(&sketch.dimensions)
        .cloned()
        .collect();
    if all.is_empty() {
        return (sketch, None);
    }
    let solution = solve(&sketch.entities, &all, &mut |c| {
        values.read(
            c.value.as_deref().unwrap_or_default(),
            c.rule == Rule::Angle,
        )
    });
    match solution {
        Ok(s) if s.converged => (
            Sketch {
                entities: s.entities,
                ..sketch
            },
            None,
        ),
        _ => (
            sketch,
            Some("the sketch does not solve, so the tool used the stored positions".to_owned()),
        ),
    }
}

/// Writes the tool's lists back: items it neither added nor changed keep their stored JSON.
fn write(definition: &mut Object, edited: &Edited) {
    let lists = [
        entities_to_json(&edited.sketch.entities),
        constraints_to_json(&edited.sketch.constraints),
        constraints_to_json(&edited.sketch.dimensions),
    ];
    for (key, new) in LISTS.iter().zip(lists) {
        let old = definition
            .get(*key)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let items: Vec<Value> = new
            .as_array()
            .into_iter()
            .flatten()
            .map(|item| {
                let id = item.get("id").and_then(Value::as_str).unwrap_or_default();
                let touched = edited.added.iter().chain(&edited.changed).any(|x| x == id);
                old.iter()
                    .find(|o| !touched && o.get("id").and_then(Value::as_str) == Some(id))
                    .cloned()
                    .unwrap_or_else(|| item.clone())
            })
            .collect();
        if items.is_empty() && !definition.contains_key(*key) {
            continue;
        }
        definition.insert((*key).to_owned(), Value::Array(items));
    }
}

/// Runs `tool` on sketch `id` of `part_id`.
fn run_tool(
    snapshot: &Snapshot,
    part_id: &DocId,
    id: &FeatureId,
    ctx: &mut crate::registry::Ctx<'_>,
    tool: impl FnOnce(&Sketch, &Values, &mut dyn collet_core::IdSource) -> Result<Edited, CommandError>,
) -> Result<(Snapshot, ToolResult), CommandError> {
    let values = Values::of(snapshot, part_id, id)?;
    let (next, result) = edit_sketch(snapshot, part_id, id, ctx, |definition, ctx| {
        let (sketch, note) = solved(read(definition)?, &values);
        let mut edited = tool(&sketch, &values, ctx.ids)?;
        write(definition, &edited);
        edited.notes.extend(note);
        Ok(ToolResult {
            added: edited.added,
            changed: edited.changed,
            removed: edited.removed,
            notes: edited.notes,
        })
    })?;
    check_removed_dimensions(snapshot, part_id, id, &result.removed)?;
    Ok((next, result))
}

fn tool_error(e: tools::ToolError) -> CommandError {
    rejected(e.0)
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Trim {
    /// The part.
    #[schemars(with = "String")]
    part: DocId,
    /// The sketch feature.
    #[schemars(with = "String")]
    sketch: FeatureId,
    /// The entity to trim.
    #[schemars(with = "String")]
    entity: EntityId,
    /// A point on the piece to remove, in sketch coordinates (millimetres).
    at: [f64; 2],
}

fn trim(
    snapshot: &Snapshot,
    p: Trim,
    ctx: &mut crate::registry::Ctx<'_>,
) -> Result<(Snapshot, ToolResult), CommandError> {
    run_tool(snapshot, &p.part, &p.sketch, ctx, |s, _, ids| {
        tools::trim(s, &p.entity, p.at, ids).map_err(tool_error)
    })
}

/// Which end of an entity.
#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum End {
    /// Where it starts.
    Start,
    /// Where it ends.
    End,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Extend {
    /// The part.
    #[schemars(with = "String")]
    part: DocId,
    /// The sketch feature.
    #[schemars(with = "String")]
    sketch: FeatureId,
    /// The line, arc, or trimmed ellipse or spline to extend.
    #[schemars(with = "String")]
    entity: EntityId,
    /// Which end to move: `start` or `end`.
    end: End,
}

fn extend(
    snapshot: &Snapshot,
    p: Extend,
    ctx: &mut crate::registry::Ctx<'_>,
) -> Result<(Snapshot, ToolResult), CommandError> {
    let end = match p.end {
        End::Start => Which::Start,
        End::End => Which::End,
    };
    run_tool(snapshot, &p.part, &p.sketch, ctx, |s, _, ids| {
        tools::extend(s, &p.entity, end, ids).map_err(tool_error)
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Offset {
    /// The part.
    #[schemars(with = "String")]
    part: DocId,
    /// The sketch feature.
    #[schemars(with = "String")]
    sketch: FeatureId,
    /// Lines and arcs joined end to end, or one circle, ellipse or spline.
    #[schemars(with = "Vec<String>")]
    entities: Vec<EntityId>,
    /// The distance, an expression such as `2 mm` or `wall`. More than zero.
    distance: String,
    /// Offset to the other side: inward for a closed chain, right for an open one.
    #[serde(default)]
    reverse: bool,
}

fn offset(
    snapshot: &Snapshot,
    p: Offset,
    ctx: &mut crate::registry::Ctx<'_>,
) -> Result<(Snapshot, ToolResult), CommandError> {
    run_tool(snapshot, &p.part, &p.sketch, ctx, |s, values, ids| {
        let distance = values.amount(&p.distance, "distance")?;
        tools::offset(s, &p.entities, &distance, p.reverse, ids).map_err(tool_error)
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Mirror {
    /// The part.
    #[schemars(with = "String")]
    part: DocId,
    /// The sketch feature.
    #[schemars(with = "String")]
    sketch: FeatureId,
    /// The entities to copy.
    #[schemars(with = "Vec<String>")]
    entities: Vec<EntityId>,
    /// The line to mirror in.
    #[schemars(with = "String")]
    about: EntityId,
}

fn mirror(
    snapshot: &Snapshot,
    p: Mirror,
    ctx: &mut crate::registry::Ctx<'_>,
) -> Result<(Snapshot, ToolResult), CommandError> {
    run_tool(snapshot, &p.part, &p.sketch, ctx, |s, _, ids| {
        tools::mirror(s, &p.entities, &p.about, ids).map_err(tool_error)
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Fillet {
    /// The part.
    #[schemars(with = "String")]
    part: DocId,
    /// The sketch feature.
    #[schemars(with = "String")]
    sketch: FeatureId,
    /// The two lines that meet at the corner.
    #[schemars(with = "[String; 2]")]
    entities: [EntityId; 2],
    /// The radius, an expression such as `3 mm` or `corner_r`.
    radius: String,
}

fn fillet(
    snapshot: &Snapshot,
    p: Fillet,
    ctx: &mut crate::registry::Ctx<'_>,
) -> Result<(Snapshot, ToolResult), CommandError> {
    run_tool(snapshot, &p.part, &p.sketch, ctx, |s, values, ids| {
        let radius = values.amount(&p.radius, "radius")?;
        let [a, b] = &p.entities;
        tools::fillet(s, a, b, &radius, ids).map_err(tool_error)
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Slot {
    /// The part.
    #[schemars(with = "String")]
    part: DocId,
    /// The sketch feature.
    #[schemars(with = "String")]
    sketch: FeatureId,
    /// The centre of one end arc, in sketch coordinates (millimetres).
    from: [f64; 2],
    /// The centre of the other end arc.
    to: [f64; 2],
    /// The width, an expression such as `6 mm` or `slot_w`.
    width: String,
}

fn slot(
    snapshot: &Snapshot,
    p: Slot,
    ctx: &mut crate::registry::Ctx<'_>,
) -> Result<(Snapshot, ToolResult), CommandError> {
    run_tool(snapshot, &p.part, &p.sketch, ctx, |s, values, ids| {
        let width = values.amount(&p.width, "width")?;
        tools::slot(s, p.from, p.to, &width, ids).map_err(tool_error)
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Polygon {
    /// The part.
    #[schemars(with = "String")]
    part: DocId,
    /// The sketch feature.
    #[schemars(with = "String")]
    sketch: FeatureId,
    /// The centre, in sketch coordinates (millimetres).
    center: [f64; 2],
    /// One corner.
    corner: [f64; 2],
    /// How many sides: 3 to 64.
    sides: usize,
    /// `circumscribed` (the default): a construction circle through the corners.
    /// `inscribed`: one touching the sides too.
    #[serde(default)]
    circle: Option<String>,
}

fn polygon(
    snapshot: &Snapshot,
    p: Polygon,
    ctx: &mut crate::registry::Ctx<'_>,
) -> Result<(Snapshot, ToolResult), CommandError> {
    let inside = match p.circle.as_deref() {
        None | Some("circumscribed") => false,
        Some("inscribed") => true,
        Some(other) => {
            return Err(rejected(format!(
                "`{other}` is not a circle: use `circumscribed` or `inscribed`"
            )));
        }
    };
    run_tool(snapshot, &p.part, &p.sketch, ctx, |s, _, ids| {
        tools::polygon(s, p.center, p.corner, p.sides, inside, ids).map_err(tool_error)
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CenterSlot {
    /// The part.
    #[schemars(with = "String")]
    part: DocId,
    /// The sketch feature.
    #[schemars(with = "String")]
    sketch: FeatureId,
    /// The middle of the slot, in sketch coordinates (millimetres).
    center: [f64; 2],
    /// The centre of one end arc.
    to: [f64; 2],
    /// The width, an expression such as `6 mm` or `slot_w`.
    width: String,
}

fn center_slot(
    snapshot: &Snapshot,
    p: CenterSlot,
    ctx: &mut crate::registry::Ctx<'_>,
) -> Result<(Snapshot, ToolResult), CommandError> {
    run_tool(snapshot, &p.part, &p.sketch, ctx, |s, values, ids| {
        let width = values.amount(&p.width, "width")?;
        tools::center_slot(s, p.center, p.to, &width, ids).map_err(tool_error)
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ArcSlot {
    /// The part.
    #[schemars(with = "String")]
    part: DocId,
    /// The sketch feature.
    #[schemars(with = "String")]
    sketch: FeatureId,
    /// The centre of the arc, in sketch coordinates (millimetres).
    center: [f64; 2],
    /// The centre of the first end arc; its distance from `center` is the radius.
    from: [f64; 2],
    /// A point towards the second end.
    to: [f64; 2],
    /// Go clockwise from `from` to `to`.
    #[serde(default)]
    clockwise: bool,
    /// The width, an expression such as `6 mm` or `slot_w`.
    width: String,
}

fn arc_slot(
    snapshot: &Snapshot,
    p: ArcSlot,
    ctx: &mut crate::registry::Ctx<'_>,
) -> Result<(Snapshot, ToolResult), CommandError> {
    run_tool(snapshot, &p.part, &p.sketch, ctx, |s, values, ids| {
        let width = values.amount(&p.width, "width")?;
        tools::arc_slot(s, p.center, p.from, p.to, p.clockwise, &width, ids).map_err(tool_error)
    })
}
