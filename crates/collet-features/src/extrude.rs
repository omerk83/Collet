//! `builtin/extrude`: sweeps the closed regions of a sketch along its normal.
//!
//! ```json
//! {
//!   "profile": {"sketch": "f_7kq2m9xa", "regions": [["e_a1", "e_a2", "e_a3", "e_a4"]]},
//!   "depth": "10 mm",
//!   "direction": "forward",
//!   "operation": "new"
//! }
//! ```
//!
//! - `profile.regions` is optional. Without it the regions at even depth are swept (the
//!   even-odd rule: an outline inside an outline is a hole; `collet_sketch::Region::depth`).
//!   A region is named by the entities of its outer loop, in any order, so the choice
//!   follows the sketch when its dimensions change.
//! - `direction`: `forward` (along the sketch normal, the default), `reverse`, `symmetric`.
//! - `end` (SolidWorks' end condition): `blind` (the default: `depth`), `through_all` (past
//!   every body of the part; `depth` is not used), `mid_plane` (`depth` split evenly on both
//!   sides; the same as `direction: symmetric`, which older files use and which still works).
//! - `end: up_to_surface` stops at the plane of `to` (a list of one entry: a datum
//!   `{"datum": "XY"}`, a plane feature `{"plane": id}` or a planar face selection), which must be parallel to the
//!   sketch and lie ahead; `offset_from_surface` stops `offset` short of it (a negative
//!   offset goes past it). The end face stays `cap-end`, so it keeps its name when the
//!   target moves.
//! - `end: up_to_next` stops at the first thing ahead: the profile is swept through the part
//!   and cut back where it meets the part's body, so a slanted or curved face ends it too
//!   (the end face is named after that face). For `new` and `join` only, from a sketch that
//!   lies in free space; an error if nothing is ahead or the sketch lies inside the body.
//! - `end2` and `depth2`: a second direction, against the first: `blind` with its own
//!   `depth2`, or `through_all`. Left out (or `none`), there is none. Not with `mid_plane`.
//! - `draft` (an angle, more than 0 and less than 90 degrees) tilts the sides of the sweep
//!   about the sketch plane, so the section narrows the further the sweep runs; `draft_outward:
//!   "yes"` widens it instead. One direction only (not mid plane, symmetric or `end2`), and not
//!   with `up_to_next`. It applies to a cut too: the cut tool is drafted before it is subtracted.
//! - `operation`: `new` adds bodies; `join` adds to the part's body; `cut` removes from,
//!   and `intersect` keeps the common part with, every body of the part.
//! - `thin`: `none` (the default, a solid region), `one_side`, `mid` or `two_sides`. A thin
//!   extrude sweeps the wall between two offsets of the profile. `thickness` is the wall
//!   (for `two_sides`, the left-hand side; `thickness2` is the other). `thin_flip` `yes`
//!   puts a `one_side` wall on the other side of the curve. Left is inward on a
//!   counter-clockwise region, and to the left of travel on an open chain.
//! - `profile.chains` lists open chains (each a list of entity ids in the order they are
//!   drawn). Only a thin extrude accepts them. A non-thin extrude still refuses an open
//!   profile. A closed profile stays `profile.regions`, or every even-depth region when
//!   that is left out.

use std::collections::BTreeSet;
use std::sync::Arc;

use collet_core::{EntityId, FeatureId};
use collet_doc::{EntityKind, Feature, Object};
use collet_rebuild::{
    BOUNDS_SLACK, BodyRef, BoolOp, Extent, FeatureError, FeatureKind, ModelingApi, Param,
    ParamKind, Plane, Sketch,
};
use collet_sketch::{Region, regions};
use serde_json::Value;

use crate::fields::{choice, expression, object, only, ordered, string};
use crate::plane::{Base, base, base_plane};

/// The extrude feature.
#[derive(Debug, Clone, Copy, Default)]
pub struct Extrude;

const KEYS: [&str; 15] = [
    "draft",
    "draft_outward",
    "profile",
    "end",
    "depth",
    "to",
    "offset",
    "direction",
    "end2",
    "depth2",
    "thin",
    "thickness",
    "thickness2",
    "thin_flip",
    "operation",
];
const THIN: [&str; 4] = ["none", "one_side", "mid", "two_sides"];
const FLIP: [&str; 2] = ["no", "yes"];
const DIRECTIONS: [&str; 3] = ["forward", "reverse", "symmetric"];
const ENDS: [&str; 6] = [
    "blind",
    "through_all",
    "mid_plane",
    "up_to_surface",
    "offset_from_surface",
    "up_to_next",
];
const ENDS2: [&str; 3] = ["none", "blind", "through_all"];
pub(crate) const OPERATIONS: [&str; 4] = ["new", "join", "cut", "intersect"];

/// End points of sketch curves closer than this are the same point, in millimetres.
const SKETCH_TOLERANCE: f64 = 1e-7;

/// The `profile` of a sweep: a sketch and, optionally, which of its regions.
pub(crate) struct ProfileChoice {
    sketch: FeatureId,
    /// The chosen regions, each as the set of entities on its outer loop.
    chosen: Option<Vec<BTreeSet<EntityId>>>,
    /// Open chains, each the entity ids in the order they are drawn. Only a thin extrude
    /// uses them.
    chains: Option<Vec<Vec<EntityId>>>,
}

struct Definition {
    profile: ProfileChoice,
    end: String,
    depth: Option<String>,
    to: Option<Base>,
    offset: Option<String>,
    direction: String,
    end2: String,
    depth2: Option<String>,
    thin: String,
    thickness: Option<String>,
    thickness2: Option<String>,
    thin_flip: String,
    operation: String,
    draft: Option<String>,
    draft_outward: bool,
}

fn optional_expression(definition: &Object, key: &str) -> Result<Option<String>, String> {
    if definition.contains_key(key) {
        expression(definition, key).map(Some)
    } else {
        Ok(None)
    }
}

fn read(definition: &Object) -> Result<Definition, String> {
    only(definition, &KEYS, "")?;
    let mut d = Definition {
        profile: read_profile(definition)?,
        end: choice(definition, "end", &ENDS, "blind")?.to_owned(),
        depth: optional_expression(definition, "depth")?,
        to: read_to(definition)?,
        offset: optional_expression(definition, "offset")?,
        direction: choice(definition, "direction", &DIRECTIONS, "forward")?.to_owned(),
        end2: choice(definition, "end2", &ENDS2, "none")?.to_owned(),
        depth2: optional_expression(definition, "depth2")?,
        thin: choice(definition, "thin", &THIN, "none")?.to_owned(),
        thickness: optional_expression(definition, "thickness")?,
        thickness2: optional_expression(definition, "thickness2")?,
        thin_flip: choice(definition, "thin_flip", &FLIP, "no")?.to_owned(),
        operation: choice(definition, "operation", &OPERATIONS, "new")?.to_owned(),
        draft: optional_expression(definition, "draft")?,
        draft_outward: choice(definition, "draft_outward", &["no", "yes"], "no")? == "yes",
    };
    check_thin(&d)?;
    // `direction: symmetric` is how files from before end conditions say mid plane.
    if d.direction == "symmetric" {
        if d.end == "through_all" {
            return Err("end: through_all cannot be symmetric; use two directions".to_owned());
        }
        d.end = "mid_plane".to_owned();
    }
    let up_to = matches!(d.end.as_str(), "up_to_surface" | "offset_from_surface");
    if up_to && d.to.is_none() {
        return Err(format!(
            "to: missing (end: {} needs the surface to stop at)",
            d.end
        ));
    }
    if !up_to && d.to.is_some() {
        return Err("to: only used by up_to_surface and offset_from_surface".to_owned());
    }
    // A stray `offset` (the panel fills in its default) is not used, as `depth2` is not.
    if d.end == "offset_from_surface" && d.offset.is_none() {
        return Err(
            "offset: missing (offset_from_surface stops this far from the surface)".to_owned(),
        );
    }
    if d.end != "offset_from_surface" {
        d.offset = None;
    }
    if up_to && d.direction == "symmetric" {
        return Err(format!("end: {} cannot be symmetric", d.end));
    }
    if d.end == "up_to_next" && !matches!(d.operation.as_str(), "new" | "join") {
        return Err(
            "end: up_to_next adds material (operation new or join); to cut, use through_all or \
             up_to_surface"
                .to_owned(),
        );
    }
    if d.end == "up_to_next" && d.direction == "symmetric" {
        return Err("end: up_to_next cannot be symmetric".to_owned());
    }
    if !matches!(d.end.as_str(), "through_all" | "up_to_next") && !up_to && d.depth.is_none() {
        return Err("depth: missing".to_owned());
    }
    if d.draft.is_some() {
        if d.end == "mid_plane" || d.direction == "symmetric" || d.end2 != "none" {
            return Err(
                "draft: a draft tilts the sides about the sketch plane, so it needs one direction \
                 (not mid plane, symmetric or a second direction)"
                    .to_owned(),
            );
        }
        if d.end == "up_to_next" {
            return Err("draft: not available with end up_to_next".to_owned());
        }
    }
    if d.end == "mid_plane" && d.end2 != "none" {
        return Err("end2: a mid plane extrude has no second direction".to_owned());
    }
    if d.end2 == "blind" && d.depth2.is_none() {
        return Err("depth2: missing (the second direction is blind)".to_owned());
    }
    Ok(d)
}

/// Thin-feature keys. Absent keys stay absent, so an old file is unchanged.
///
/// The property manager writes the default of every length, as it does for `offset`. A
/// thickness is used only by the thin mode that asks for it, and ignored otherwise.
fn check_thin(d: &Definition) -> Result<(), String> {
    if d.thin != "none" && d.thickness.is_none() {
        return Err("thickness: missing".to_owned());
    }
    if d.thin == "two_sides" && d.thickness2.is_none() {
        return Err("thickness2: missing (thin is two_sides)".to_owned());
    }
    if d.thin == "none" && d.profile.chains.is_some() {
        return Err(
            "profile.chains: an open chain is only for a thin extrude; a solid extrude needs a closed region"
                .to_owned(),
        );
    }
    if d.profile.chains.is_some() && d.profile.chosen.is_some() {
        return Err("profile: choose regions or chains, not both".to_owned());
    }
    Ok(())
}

/// How far the sweep goes each way from the sketch plane, along its normal.
fn extent(
    d: &Definition,
    sketch: &Sketch,
    api: &mut dyn ModelingApi,
) -> Result<Extent, FeatureError> {
    let length = |api: &mut dyn ModelingApi, key: &str, text: &Option<String>| {
        let text = text.as_deref().unwrap_or_default();
        let value = api.length(text)?;
        if value <= 0.0 {
            return Err(FeatureError::invalid(format!(
                "{key}: `{text}` is {value} mm; it must be more than zero"
            )));
        }
        Ok(value)
    };
    if d.end == "mid_plane" {
        let depth = length(api, "depth", &d.depth)?;
        return Ok(Extent {
            from: -depth / 2.0,
            to: depth / 2.0,
        });
    }
    // Distances along the first direction (`ahead`) and the second (`behind`), each from
    // the sketch plane; `sign` turns them into the sketch normal's frame.
    let sign = if d.direction == "reverse" { -1.0 } else { 1.0 };
    if d.end == "up_to_next" && api.part_bounds().is_none() {
        return Err(FeatureError::invalid(
            "end: up to next needs a body in front of the sketch",
        ));
    }
    let ahead = if matches!(d.end.as_str(), "through_all" | "up_to_next") {
        through(api, sketch, sign, "end")?
    } else if let Some(to) = &d.to {
        up_to(api, sketch, sign, to, d.offset.as_deref())?
    } else {
        length(api, "depth", &d.depth)?
    };
    let behind = match d.end2.as_str() {
        "blind" => length(api, "depth2", &d.depth2)?,
        "through_all" => through(api, sketch, -sign, "end2")?,
        _ => 0.0,
    };
    let (a, b) = (sign * ahead, -sign * behind);
    Ok(Extent {
        from: a.min(b),
        to: a.max(b),
    })
}

/// The `to` key: a list of one plane entry, as `builtin/plane` reads its `plane` key.
pub(crate) fn read_to(definition: &Object) -> Result<Option<Base>, String> {
    match definition.get("to") {
        None => Ok(None),
        Some(Value::Array(list)) if list.len() == 1 => base(&list[0], "to[0]: ").map(Some),
        Some(_) => Err("to: expected a list of one plane, datum or planar face".to_owned()),
    }
}

/// How far from the sketch plane, along `sign` times its normal, the plane of `to` lies,
/// less `offset`. Only planes parallel to the sketch, ahead of it, are supported.
pub(crate) fn up_to(
    api: &mut dyn ModelingApi,
    sketch: &Sketch,
    sign: f64,
    to: &Base,
    offset: Option<&str>,
) -> Result<f64, FeatureError> {
    let target = base_plane(to, api)?;
    let n = sketch.plane.normal;
    let m = target.normal;
    let crossed = [
        n[1] * m[2] - n[2] * m[1],
        n[2] * m[0] - n[0] * m[2],
        n[0] * m[1] - n[1] * m[0],
    ];
    if crossed.iter().map(|c| c * c).sum::<f64>().sqrt() > 1e-9 {
        return Err(FeatureError::invalid(
            "to: the surface is not parallel to the sketch; only parallel planes are supported so far",
        ));
    }
    let along: f64 = (0..3)
        .map(|k| (target.origin[k] - sketch.plane.origin[k]) * n[k])
        .sum();
    let short = match offset {
        Some(text) => api.length(text)?,
        None => 0.0,
    };
    let ahead = sign * along - short;
    if ahead <= 1e-9 {
        return Err(FeatureError::invalid(if sign * along <= 1e-9 {
            "to: the surface is behind the sketch; reverse the direction"
        } else {
            "offset: the offset reaches back to the sketch or past it"
        }));
    }
    Ok(ahead)
}

/// How far from the sketch plane, along `sign` times its normal, the part's bodies reach,
/// with a margin: "through all" in that direction. An error if nothing lies that way.
pub(crate) fn through(
    api: &mut dyn ModelingApi,
    sketch: &Sketch,
    sign: f64,
    key: &str,
) -> Result<f64, FeatureError> {
    let Some((low, high)) = api.part_bounds() else {
        return Err(FeatureError::invalid(format!(
            "{key}: through all needs a body to go through"
        )));
    };
    let plane = &sketch.plane;
    let mut far = f64::NEG_INFINITY;
    for i in 0..8 {
        let corner = [
            if i & 1 == 0 { low[0] } else { high[0] },
            if i & 2 == 0 { low[1] } else { high[1] },
            if i & 4 == 0 { low[2] } else { high[2] },
        ];
        let along: f64 = (0..3)
            .map(|k| (corner[k] - plane.origin[k]) * plane.normal[k])
            .sum();
        far = far.max(sign * along);
    }
    // Nothing beyond the plane but rounding: the bodies all lie the other way.
    if far <= 1e-6 {
        return Err(FeatureError::invalid(format!(
            "{key}: through all goes away from every body; reverse the direction"
        )));
    }
    // Past the far side, with room for what the box may miss of a curved face.
    Ok(far + BOUNDS_SLACK + 1.0)
}

/// Reads the `profile` key of a sweep's definition.
impl ProfileChoice {
    /// The sketch the profile is taken from.
    pub(crate) fn sketch_id(&self) -> &FeatureId {
        &self.sketch
    }

    /// The open chains chosen, if any were.
    pub(crate) fn chains(&self) -> Option<&[Vec<EntityId>]> {
        self.chains.as_deref()
    }

    /// True if no regions were picked out.
    pub(crate) fn all_regions(&self) -> bool {
        self.chosen.is_none()
    }
}

pub(crate) fn read_profile(definition: &Object) -> Result<ProfileChoice, String> {
    let profile = object(definition, "profile")?;
    only(profile, &["sketch", "regions", "chains"], "profile: ")?;
    let sketch = FeatureId::parse(string(profile, "sketch").map_err(|e| format!("profile.{e}"))?)
        .map_err(|e| format!("profile.sketch: {e}"))?;
    let chosen = match profile.get("regions") {
        None => None,
        Some(Value::Array(list)) if !list.is_empty() => Some(
            list.iter()
                .enumerate()
                .map(|(i, region)| {
                    let ids = region
                        .as_array()
                        .filter(|ids| !ids.is_empty())
                        .ok_or_else(|| {
                            format!("profile.regions[{i}]: expected a list of entity ids")
                        })?;
                    ids.iter()
                        .map(|id| {
                            id.as_str()
                                .and_then(|text| EntityId::parse(text).ok())
                                .ok_or_else(|| {
                                    format!(
                                        "profile.regions[{i}]: expected entity ids such as `e_a1`"
                                    )
                                })
                        })
                        .collect()
                })
                .collect::<Result<_, String>>()?,
        ),
        Some(_) => return Err("profile.regions: expected a list of regions".to_owned()),
    };
    let chains = crate::thin::read_chains(profile)?;
    Ok(ProfileChoice {
        sketch,
        chosen,
        chains,
    })
}

/// The regions a thin or solid extrude sweeps.
fn regions_of(
    definition: &Definition,
    api: &mut dyn ModelingApi,
) -> Result<(Arc<Sketch>, Vec<Region>), FeatureError> {
    if definition.thin == "none" {
        return profile(&definition.profile, api);
    }
    let sides = crate::thin::sides(
        api,
        &definition.thin,
        &definition.thickness,
        &definition.thickness2,
        &definition.thin_flip,
    )?;
    if let Some(chains) = &definition.profile.chains {
        let sketch = api.sketch(&definition.profile.sketch)?;
        let found = crate::thin::open_walls(&sketch, chains, &sides)?;
        return Ok((sketch, found));
    }
    let (sketch, found) = profile(&definition.profile, api)?;
    if found.is_empty() {
        return Err(FeatureError::invalid(
            "profile: a thin extrude needs a closed region, or profile.chains for an open profile",
        ));
    }
    Ok((sketch, crate::thin::closed_walls(&found, &sides)?))
}

/// The sketch of a profile and the regions it sweeps.
pub(crate) fn profile(
    choice: &ProfileChoice,
    api: &mut dyn ModelingApi,
) -> Result<(Arc<Sketch>, Vec<Region>), FeatureError> {
    if choice.chains.is_some() {
        return Err(FeatureError::invalid(
            "profile.chains: an open chain is only for a thin extrude",
        ));
    }
    let sketch = api.sketch(&choice.sketch)?;
    let mut found = regions(&sketch.entities, SKETCH_TOLERANCE)
        .map_err(|e| FeatureError::invalid(format!("profile: {e}")))?;
    if let Some(chosen) = &choice.chosen {
        let all: Vec<BTreeSet<EntityId>> = found.iter().map(outer_ids).collect();
        if let Some(missing) = chosen.iter().find(|c| !all.contains(c)) {
            let ids: Vec<String> = missing.iter().map(ToString::to_string).collect();
            return Err(FeatureError::lost(format!(
                "profile.regions: the sketch has no closed region bounded by {}",
                ids.join(", ")
            )));
        }
        found.retain(|region| chosen.contains(&outer_ids(region)));
    } else {
        // Without a choice, the even-odd rule: an outline inside an outline is a hole, an
        // outline inside that an area again (and where outlines cross, every face that is
        // not inside another face's hole).
        found.retain(|region| region.depth % 2 == 0);
    }
    Ok((sketch, found))
}

/// Puts the bodies a sweep made into the part as `operation` says (`new`, `join`, `cut`,
/// `intersect`); `targets` are the part's bodies from before the sweep.
pub(crate) fn combine(
    api: &mut dyn ModelingApi,
    operation: &str,
    targets: Vec<BodyRef>,
    swept: Vec<BodyRef>,
) -> Result<(), FeatureError> {
    let op = match operation {
        "join" => Some(BoolOp::Union),
        "cut" => Some(BoolOp::Subtract),
        "intersect" => Some(BoolOp::Intersect),
        _ => None,
    };
    match op {
        // The first feature of a part can only add.
        None => swept.into_iter().try_for_each(|body| api.add_body(body)),
        Some(BoolOp::Union) if targets.is_empty() => {
            swept.into_iter().try_for_each(|body| api.add_body(body))
        }
        Some(_) if targets.is_empty() => Err(FeatureError::invalid(format!(
            "operation: there is no body to {operation}"
        ))),
        Some(BoolOp::Union) => match targets[..] {
            [target] => api.boolean(BoolOp::Union, target, &swept).map(|_| ()),
            _ => Err(FeatureError::invalid(
                "operation: the part has several bodies; joining needs to know which one \
                 (not supported yet)",
            )),
        },
        Some(BoolOp::Subtract) => collet_rebuild::cut(api, targets, &swept),
        Some(op) => {
            for target in targets {
                api.boolean(op, target, &swept)?;
            }
            Ok(())
        }
    }
}

fn outer_ids(region: &Region) -> BTreeSet<EntityId> {
    region
        .outer
        .segments
        .iter()
        .map(|s| s.entity.clone())
        .collect()
}

impl FeatureKind for Extrude {
    fn type_name(&self) -> &str {
        "builtin/extrude"
    }

    fn label(&self) -> &str {
        "Extrude"
    }

    fn params(&self) -> Vec<Param> {
        let words = |list: &[&str]| list.iter().map(|w| (*w).to_owned()).collect();
        vec![
            Param::new(
                "profile",
                "Sketch",
                "The sketch whose closed regions are extruded.",
                ParamKind::Profile,
            ),
            Param::new(
                "end",
                "End condition",
                "Blind (to the depth), through all (past every body), mid plane (the depth split \
                 evenly on both sides of the sketch), up to surface, offset from surface, or up \
                 to next (the first thing ahead, flat or not).",
                ParamKind::Choice {
                    options: words(&ENDS),
                    default: ENDS[0].to_owned(),
                },
            )
            .optional(),
            Param::new(
                "depth",
                "Depth",
                "How far, as a length or an expression. Not used by through all or up to \
                 surface.",
                ParamKind::Length {
                    default: "10 mm".to_owned(),
                },
            ),
            Param::new(
                "to",
                "Face/Plane",
                "Up to surface and offset from surface: the planar face or plane to stop at, \
                 parallel to the sketch.",
                ParamKind::Select {
                    entity: EntityKind::Face,
                    faces_too: false,
                },
            )
            .optional(),
            Param::new(
                "offset",
                "Offset distance",
                "Offset from surface: how far short of the surface the extrude stops (negative: \
                 past it).",
                ParamKind::Length {
                    default: "1 mm".to_owned(),
                },
            )
            .optional(),
            Param::new(
                "direction",
                "Direction",
                "Along the sketch plane's normal, against it, or half each way.",
                ParamKind::Choice {
                    options: words(&DIRECTIONS),
                    default: DIRECTIONS[0].to_owned(),
                },
            )
            .optional(),
            Param::new(
                "end2",
                "Direction 2",
                "A second direction, the other way from the sketch: none, blind (to depth 2) or \
                 through all.",
                ParamKind::Choice {
                    options: words(&ENDS2),
                    default: ENDS2[0].to_owned(),
                },
            )
            .optional(),
            Param::new(
                "depth2",
                "Depth 2",
                "How far the second direction goes, when it is blind.",
                ParamKind::Length {
                    default: "10 mm".to_owned(),
                },
            )
            .optional(),
            Param::new(
                "thin",
                "Thin feature",
                "None, or a wall of the given thickness: one side of the sketch curve, centred \
                 on it, or a different thickness each side.",
                ParamKind::Choice {
                    options: words(&THIN),
                    default: THIN[0].to_owned(),
                },
            )
            .optional(),
            Param::new(
                "thickness",
                "Thickness",
                "The wall thickness. For two sides, the thickness to the left of the curve \
                 (inward on a counter-clockwise region).",
                ParamKind::Length {
                    default: "2 mm".to_owned(),
                },
            )
            .optional(),
            Param::new(
                "thickness2",
                "Thickness 2",
                "Two sides: the thickness to the right of the curve.",
                ParamKind::Length {
                    default: "2 mm".to_owned(),
                },
            )
            .optional(),
            Param::new(
                "thin_flip",
                "Reverse thin",
                "One side: which side of the curve the wall is on. No is to the left (inward on \
                 a counter-clockwise region).",
                ParamKind::Choice {
                    options: words(&FLIP),
                    default: FLIP[0].to_owned(),
                },
            )
            .optional(),
            Param::new(
                "draft",
                "Draft angle",
                "Tilts the sides of the sweep about the sketch plane by this angle (more than 0 \
                 and less than 90 degrees). Empty (the default) leaves the sides straight.",
                ParamKind::Angle {
                    default: String::new(),
                },
            )
            .optional(),
            Param::new(
                "draft_outward",
                "Draft outward",
                "Yes: the sides widen away from the sketch; no: they narrow.",
                ParamKind::Choice {
                    options: vec!["no".to_owned(), "yes".to_owned()],
                    default: "no".to_owned(),
                },
            )
            .optional(),
            Param::new(
                "operation",
                "Operation",
                "A new body, or added to, cut from or intersected with the bodies there are.",
                ParamKind::Choice {
                    options: words(&OPERATIONS),
                    default: OPERATIONS[0].to_owned(),
                },
            )
            .optional(),
        ]
    }

    fn check(&self, definition: Object) -> Result<Object, String> {
        read(&definition)?;
        Ok(ordered(definition, &KEYS))
    }

    fn build(&self, feature: &Feature, api: &mut dyn ModelingApi) -> Result<(), FeatureError> {
        let definition = read(&feature.definition).map_err(FeatureError::invalid)?;
        let (sketch, found) = regions_of(&definition, api)?;

        let extent = extent(&definition, &sketch, api)?;

        let targets = api.bodies();
        let mut swept = if definition.end == "up_to_next" {
            api.extrude_up_to_next(&sketch, &found, extent)?
        } else {
            api.extrude(&sketch, &found, extent)?
        };
        if let Some(text) = &definition.draft {
            let angle = api.angle(text)?;
            if !(angle > 0.0 && angle < std::f64::consts::FRAC_PI_2) {
                return Err(FeatureError::invalid(format!(
                    "draft: `{text}` must be more than 0 deg and less than 90 deg"
                )));
            }
            // The sides narrow along the pull direction, which is the way the sweep runs.
            let n = sketch.plane.normal;
            let sign = if definition.direction == "reverse" {
                -1.0
            } else {
                1.0
            };
            let neutral = Plane::new(
                sketch.plane.origin,
                sketch.plane.x,
                [sign * n[0], sign * n[1], sign * n[2]],
            )
            .ok_or_else(|| FeatureError::kernel("draft: degenerate sketch plane"))?;
            let angle = if definition.draft_outward {
                -angle
            } else {
                angle
            };
            swept = api.draft_swept(&swept, neutral, angle)?;
        }
        combine(api, &definition.operation, targets, swept)
    }
}
