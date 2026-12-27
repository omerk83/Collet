//! Commands on mates (ADR-0047, ADR-0049).
//!
//! These record what joins what. Placing the components is the solver's work, done before the
//! command runs: its poses come in the parameters, so one command is one undo step.

use std::collections::BTreeMap;
use std::sync::Arc;

use collet_core::{ComponentId, DocId, Expr, FeatureId, MateId, units::Dim};
use collet_doc::{
    ALIGNMENTS, Assembly, DATUMS, Element, MATE_KINDS, Mate, Object, Pose, Selection,
    parameter_values,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::assembly::{Done, apply_inner, apply_poses};
use super::{assembly, edit_assembly, non_empty, rejected};
use crate::registry::{Command, CommandError, Ctx};
use crate::snapshot::Snapshot;

pub(super) fn commands() -> Vec<Command> {
    vec![
        Command::mutation(
            "mate.add",
            "Add mate",
            "Joins a face, edge, vertex, datum or reference feature of one component to one of \
             another. `kind` is coincident, parallel, perpendicular, tangent, concentric, \
             distance, angle, lock, width, symmetric, hinge, slot, gear, rack_pinion, screw, \
             cam or path. Distance and angle need \
             `value` such as `10 mm`, or `min` and `max` for a limit mate. `more` holds further \
             elements: width takes the other wall of the groove (on `a`'s component) and the \
             other face of the tab (on `b`'s; left out for a round tab); symmetric the plane of \
             symmetry; hinge a flat face of `a`'s and of `b`'s component that touch, then \
             optionally the two faces whose angle `min` and `max` limit; slot the other rounded \
             end of the slot (`a` is the pin, `b` one end). A slot's `value` fixes the pin at \
             that percent of the slot. A gear turns `b` (a round face or edge) `value` times \
             for each turn of `a`, the opposite way (`anti_aligned`: the same way). A \
             rack_pinion rolls the straight edge `b` on the pinion `a` of pitch diameter \
             `value`. A screw keeps `a` and `b` on one axis and advances `b` by `value` per \
             turn, right-handed (`anti_aligned`: left). A path keeps the point `a` on the edge \
             `b` and the further edges in `more`; a cam keeps the point, ball or roller `a` \
             on the closed outline of `b` and `more`. Edges are straight or circular. \
             `component` is the chain of component ids from the assembly down to the part; an \
             empty chain with `datum` is the assembly's own plane or origin.",
            add,
        ),
        Command::mutation(
            "mate.edit",
            "Edit mate",
            "Changes a mate's elements, kind, alignment, value or name.",
            edit,
        ),
        Command::mutation(
            "mate.delete",
            "Delete mate",
            "Removes mates from an assembly.",
            delete,
        ),
        Command::mutation(
            "mate.suppress",
            "Suppress mate",
            "Stops mates from holding, or brings them back.",
            suppress,
        ),
    ]
}

/// The most edges a cam or path outline may have (the solver's limit).
const MAX_EDGES: usize = 16;

/// Checks one side of a mate against the assembly.
fn check_element(assembly: &Assembly, side: &str, element: &Element) -> Result<(), CommandError> {
    let bad = |message: String| Err(rejected(format!("`{side}`: {message}")));
    if !element.extra.is_empty() {
        return bad("unknown key".to_owned());
    }
    let chosen = [
        element.face.is_some(),
        element.edge.is_some(),
        element.vertex.is_some(),
        element.datum.is_some(),
        element.feature.is_some(),
    ];
    if chosen.iter().filter(|c| **c).count() != 1 {
        return bad("give exactly one of face, edge, vertex, datum and feature".to_owned());
    }
    match element.component.first() {
        Some(id) if assembly.component(id).is_none() => {
            return bad(format!("there is no component `{id}`"));
        }
        None if element.datum.is_none() => {
            return bad("name the component the geometry is on".to_owned());
        }
        _ => {}
    }
    if let Some(datum) = &element.datum
        && !DATUMS.contains(&datum.as_str())
    {
        return bad(format!("`{datum}` is not one of {}", DATUMS.join(", ")));
    }
    if let Some(feature) = &element.feature
        && FeatureId::parse(feature).is_err()
    {
        return bad(format!("`{feature}` is not a feature id"));
    }
    let name = [
        ("face", &element.face),
        ("edge", &element.edge),
        ("vertex", &element.vertex),
    ]
    .into_iter()
    .find_map(|(key, value)| value.as_ref().map(|v| (key, v)));
    match name {
        Some((key, value)) => {
            let mut object = Map::new();
            object.insert(key.to_owned(), value.clone());
            if let Some(body) = &element.body {
                object.insert("body".to_owned(), body.clone());
            }
            if let Err(e) = Selection::from_json(&Value::Object(object)) {
                return bad(e.to_string());
            }
        }
        None if element.body.is_some() => {
            return bad("`body` goes with a face, edge or vertex".to_owned());
        }
        None => {}
    }
    Ok(())
}

/// Checks that the values come to numbers of the right unit, inside what the kind can use.
fn check_numbers(snapshot: &Snapshot, mate: &Mate) -> Result<(), CommandError> {
    let values = parameter_values(&snapshot.project, None);
    let kind = mate.kind.as_str();
    let wanted = match kind {
        "angle" | "hinge" => Dim::ANGLE,
        "slot" | "gear" => Dim::NONE,
        _ => Dim::LENGTH,
    };
    let mut numbers = Vec::new();
    for text in [&mate.value, &mate.min, &mate.max].into_iter().flatten() {
        let bad = |e: String| rejected(format!("`{text}`: {e}"));
        let quantity = Expr::parse(text)
            .map_err(|e| bad(e.to_string()))?
            .eval(&values)
            .map_err(|e| bad(e.to_string()))?;
        if quantity.dim != Dim::NONE && quantity.dim != wanted {
            return Err(rejected(format!("`{text}` has the wrong unit")));
        }
        if kind == "slot" && !(0.0..=100.0).contains(&quantity.value) {
            return Err(rejected(format!(
                "`{text}`: a place along a slot is 0 to 100 percent"
            )));
        }
        if matches!(kind, "gear" | "rack_pinion" | "screw") && quantity.value <= 0.0 {
            return Err(rejected(format!("`{text}` must be more than zero")));
        }
        numbers.push(quantity.value);
    }
    // Not quoted: a range on the far side of a face is stored negated and turned round.
    if mate.min.is_some()
        && let [.., low, high] = numbers.as_slice()
        && low > high
    {
        return Err(rejected("the minimum is more than the maximum"));
    }
    Ok(())
}

/// Checks a whole mate.
fn check_mate(assembly: &Assembly, mate: &Mate) -> Result<(), CommandError> {
    if !MATE_KINDS.contains(&mate.kind.as_str()) {
        return Err(rejected(format!(
            "`{}` is not a mate kind; use one of {}",
            mate.kind,
            MATE_KINDS.join(", ")
        )));
    }
    if !ALIGNMENTS.contains(&mate.alignment.as_str()) {
        return Err(rejected(format!(
            "`alignment` must be {}",
            ALIGNMENTS.join(" or ")
        )));
    }
    check_values(mate)?;
    if let Some(offset) = &mate.offset {
        offset.check().map_err(rejected)?;
    }
    check_element(assembly, "a", &mate.a)?;
    check_element(assembly, "b", &mate.b)?;
    for (i, element) in mate.more.iter().enumerate() {
        check_element(assembly, &format!("more[{i}]"), element)?;
    }
    check_more(mate)?;
    if mate.a.component == mate.b.component {
        return Err(rejected(
            "the two sides of a mate must be on different components",
        ));
    }
    Ok(())
}

/// Checks `value`, `min` and `max` against the kind.
fn check_values(mate: &Mate) -> Result<(), CommandError> {
    let kind = mate.kind.as_str();
    for value in [&mate.value, &mate.min, &mate.max].into_iter().flatten() {
        Expr::parse(value).map_err(|e| rejected(format!("`{value}`: {e}")))?;
    }
    if mate.min.is_some() != mate.max.is_some() {
        return Err(rejected("give `min` and `max` together"));
    }
    let limited = mate.min.is_some();
    if limited && !matches!(kind, "distance" | "angle" | "hinge") {
        return Err(rejected(format!("a {kind} mate has no limits")));
    }
    match kind {
        "distance" | "angle" if mate.value.is_some() == limited => Err(rejected(format!(
            "a {kind} mate needs a `value`, or `min` and `max`"
        ))),
        "gear" | "rack_pinion" | "screw" if mate.value.is_none() => {
            Err(rejected(format!("a {kind} mate needs a `value`")))
        }
        "distance" | "angle" | "slot" | "gear" | "rack_pinion" | "screw" => Ok(()),
        _ if mate.value.is_some() => Err(rejected(format!("a {kind} mate takes no value"))),
        _ => Ok(()),
    }
}

/// Checks that the further elements are as many as the kind takes, on the right components.
fn check_more(mate: &Mate) -> Result<(), CommandError> {
    if matches!(mate.kind.as_str(), "cam" | "path") {
        if mate.more.len() >= MAX_EDGES {
            return Err(rejected(format!(
                "a {} follows {MAX_EDGES} edges at most",
                mate.kind
            )));
        }
        if let Some(i) = mate
            .more
            .iter()
            .position(|e| e.component != mate.b.component)
        {
            return Err(rejected(format!("`more[{i}]` is on the wrong component")));
        }
        return Ok(());
    }
    // Which side each further element must share a component with.
    let (counts, sides): (&[usize], &[Option<&Element>]) = match mate.kind.as_str() {
        "width" => (&[1, 2], &[Some(&mate.a), Some(&mate.b)]),
        "symmetric" => (&[1], &[None]),
        "hinge" => (
            &[2, 4],
            &[Some(&mate.a), Some(&mate.b), Some(&mate.a), Some(&mate.b)],
        ),
        "slot" => (&[1], &[Some(&mate.b)]),
        _ => (&[0], &[]),
    };
    if !counts.contains(&mate.more.len()) {
        let allowed: Vec<String> = counts.iter().map(usize::to_string).collect();
        return Err(rejected(format!(
            "a {} mate takes {} elements in `more`",
            mate.kind,
            allowed.join(" or ")
        )));
    }
    if mate.kind == "hinge" && mate.min.is_some() != (mate.more.len() == 4) {
        return Err(rejected(
            "a hinge's limits need `min`, `max` and the two limit faces together",
        ));
    }
    for (i, (element, side)) in mate.more.iter().zip(sides).enumerate() {
        if side.is_some_and(|side| side.component != element.component) {
            return Err(rejected(format!("`more[{i}]` is on the wrong component")));
        }
    }
    Ok(())
}

/// The pose of the body an element is on, as far as the assembly's own file knows.
fn pose_of(assembly: &Assembly, element: &Element) -> Pose {
    element
        .component
        .first()
        .and_then(|id| assembly.component(id))
        .map_or_else(Pose::default, |c| c.pose)
}

fn mate_name(assembly: &Assembly, kind: &str) -> String {
    let mut base = String::from(kind);
    if let Some(first) = base.get_mut(0..1) {
        first.make_ascii_uppercase();
    }
    let highest = assembly
        .mates
        .iter()
        .filter_map(|m| m.name.strip_prefix(&base)?.parse::<u32>().ok())
        .max()
        .unwrap_or(0);
    format!("{base}{}", highest.saturating_add(1))
}

/// Keeps only `value` and `offset` that the kind uses.
fn settle(assembly: &Assembly, mate: &mut Mate) {
    if mate.kind != "lock" {
        mate.offset = None;
    } else if mate.offset.is_none() {
        mate.offset = Some(pose_of(assembly, &mate.a).relative(&pose_of(assembly, &mate.b)));
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Add {
    /// The assembly.
    #[schemars(with = "String")]
    assembly: DocId,
    /// The kind of mate.
    kind: String,
    /// The first element.
    a: Element,
    /// The second element.
    b: Element,
    /// Further elements, for width, symmetric, hinge and slot.
    #[serde(default)]
    more: Vec<Element>,
    /// `aligned` (default) or `anti_aligned`.
    #[serde(default)]
    alignment: Option<String>,
    /// The distance or angle, or the place of a pin in its slot.
    #[serde(default)]
    value: Option<String>,
    /// The smallest value of a limit mate.
    #[serde(default)]
    min: Option<String>,
    /// The largest value of a limit mate.
    #[serde(default)]
    max: Option<String>,
    /// The name; `Concentric1` and so on if left out.
    #[serde(default)]
    name: Option<String>,
    /// The poses the solver found.
    #[serde(default)]
    #[schemars(with = "Option<BTreeMap<String, Pose>>")]
    poses: Option<BTreeMap<ComponentId, Pose>>,
    /// For a lock mate, the pose of `b` in the frame of `a`; the components' poses if left
    /// out.
    #[serde(default)]
    offset: Option<Pose>,
    /// Poses inside flexible sub-assemblies, as the solver found them.
    #[serde(default)]
    #[schemars(with = "BTreeMap<String, BTreeMap<String, Pose>>")]
    inner: BTreeMap<ComponentId, BTreeMap<String, Pose>>,
}

#[derive(Debug, Serialize, JsonSchema)]
struct Added {
    /// The new mate's id.
    #[schemars(with = "String")]
    id: MateId,
    /// Its name.
    name: String,
}

fn add(
    snapshot: &Snapshot,
    params: Add,
    ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Added), CommandError> {
    let owner = assembly(snapshot, &params.assembly)?;
    let id = MateId::mint_from(ctx.ids).map_err(|e| rejected(e.to_string()))?;
    if owner.mate(&id).is_some() {
        return Err(rejected(format!("id `{id}` is already used")));
    }
    let name = match &params.name {
        Some(name) => non_empty(name, "a mate name")?,
        None => mate_name(owner, &params.kind),
    };
    let mut mate = Mate {
        id: id.clone(),
        name: name.clone(),
        kind: params.kind,
        a: params.a,
        b: params.b,
        more: params.more,
        alignment: params.alignment.unwrap_or_else(|| ALIGNMENTS[0].to_owned()),
        value: params.value,
        min: params.min,
        max: params.max,
        offset: params.offset,
        suppressed: false,
        extra: Object::new(),
    };
    check_mate(owner, &mate)?;
    check_numbers(snapshot, &mate)?;
    settle(owner, &mut mate);
    edit_assembly(snapshot, &params.assembly, |a| {
        a.mates.push(Arc::new(mate));
        if let Some(poses) = &params.poses {
            apply_poses(a, poses)?;
        }
        apply_inner(a, &params.inner)?;
        Ok(Added { id, name })
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Edit {
    /// The assembly.
    #[schemars(with = "String")]
    assembly: DocId,
    /// The mate.
    #[schemars(with = "String")]
    mate: MateId,
    /// A new kind.
    #[serde(default)]
    kind: Option<String>,
    /// A new first element.
    #[serde(default)]
    a: Option<Element>,
    /// A new second element.
    #[serde(default)]
    b: Option<Element>,
    /// New further elements.
    #[serde(default)]
    more: Option<Vec<Element>>,
    /// `aligned` or `anti_aligned`.
    #[serde(default)]
    alignment: Option<String>,
    /// A new distance or angle; takes the place of limits.
    #[serde(default)]
    value: Option<String>,
    /// New limits, given together; they take the place of a value.
    #[serde(default)]
    min: Option<String>,
    /// The largest value.
    #[serde(default)]
    max: Option<String>,
    /// A new name.
    #[serde(default)]
    name: Option<String>,
    /// The poses the solver found.
    #[serde(default)]
    #[schemars(with = "Option<BTreeMap<String, Pose>>")]
    poses: Option<BTreeMap<ComponentId, Pose>>,
    /// Poses inside flexible sub-assemblies, as the solver found them.
    #[serde(default)]
    #[schemars(with = "BTreeMap<String, BTreeMap<String, Pose>>")]
    inner: BTreeMap<ComponentId, BTreeMap<String, Pose>>,
}

fn edit(
    snapshot: &Snapshot,
    params: Edit,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    let owner = assembly(snapshot, &params.assembly)?;
    let old = owner
        .mate(&params.mate)
        .ok_or_else(|| no_mate(&params.mate))?;
    let mut mate = (**old).clone();
    if let Some(kind) = params.kind
        && kind != mate.kind
    {
        mate.kind = kind;
        if !matches!(mate.kind.as_str(), "distance" | "angle") {
            mate.value = None;
        }
        (mate.min, mate.max) = (None, None);
        mate.more = Vec::new();
        mate.offset = None;
    }
    if let Some(a) = params.a {
        mate.a = a;
        mate.offset = None;
    }
    if let Some(b) = params.b {
        mate.b = b;
        mate.offset = None;
    }
    if let Some(more) = params.more {
        mate.more = more;
    }
    if let Some(alignment) = params.alignment {
        mate.alignment = alignment;
    }
    if let Some(value) = params.value {
        mate.value = Some(value);
        if mate.kind != "slot" {
            (mate.min, mate.max) = (None, None);
        }
    }
    if params.min.is_some() || params.max.is_some() {
        mate.min = params.min.or(mate.min);
        mate.max = params.max.or(mate.max);
        if matches!(mate.kind.as_str(), "distance" | "angle") {
            mate.value = None;
        }
    }
    if let Some(name) = params.name {
        mate.name = non_empty(&name, "a mate name")?;
    }
    check_mate(owner, &mate)?;
    check_numbers(snapshot, &mate)?;
    settle(owner, &mut mate);
    edit_assembly(snapshot, &params.assembly, |a| {
        for slot in &mut a.mates {
            if slot.id == params.mate {
                *slot = Arc::new(mate.clone());
            }
        }
        if let Some(poses) = &params.poses {
            apply_poses(a, poses)?;
        }
        apply_inner(a, &params.inner)?;
        Ok(Done {})
    })
}

fn no_mate(id: &MateId) -> CommandError {
    CommandError::NotFound {
        what: "mate",
        id: id.to_string(),
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Delete {
    /// The assembly.
    #[schemars(with = "String")]
    assembly: DocId,
    /// The mates.
    #[schemars(with = "Vec<String>")]
    mates: Vec<MateId>,
}

fn delete(
    snapshot: &Snapshot,
    params: Delete,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    if params.mates.is_empty() {
        return Err(rejected("name at least one mate"));
    }
    edit_assembly(snapshot, &params.assembly, |a| {
        if let Some(missing) = params.mates.iter().find(|id| a.mate(id).is_none()) {
            return Err(no_mate(missing));
        }
        a.mates.retain(|m| !params.mates.contains(&m.id));
        Ok(Done {})
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Suppress {
    /// The assembly.
    #[schemars(with = "String")]
    assembly: DocId,
    /// The mates.
    #[schemars(with = "Vec<String>")]
    mates: Vec<MateId>,
    /// True to suppress, false to bring back.
    suppressed: bool,
    /// The poses the solver found.
    #[serde(default)]
    #[schemars(with = "Option<BTreeMap<String, Pose>>")]
    poses: Option<BTreeMap<ComponentId, Pose>>,
    /// Poses inside flexible sub-assemblies, as the solver found them.
    #[serde(default)]
    #[schemars(with = "BTreeMap<String, BTreeMap<String, Pose>>")]
    inner: BTreeMap<ComponentId, BTreeMap<String, Pose>>,
}

fn suppress(
    snapshot: &Snapshot,
    params: Suppress,
    _ctx: &mut Ctx<'_>,
) -> Result<(Snapshot, Done), CommandError> {
    if params.mates.is_empty() {
        return Err(rejected("name at least one mate"));
    }
    edit_assembly(snapshot, &params.assembly, |a| {
        if let Some(missing) = params.mates.iter().find(|id| a.mate(id).is_none()) {
            return Err(no_mate(missing));
        }
        for slot in &mut a.mates {
            if params.mates.contains(&slot.id) {
                Arc::make_mut(slot).suppressed = params.suppressed;
            }
        }
        if let Some(poses) = &params.poses {
            apply_poses(a, poses)?;
        }
        apply_inner(a, &params.inner)?;
        Ok(Done {})
    })
}
