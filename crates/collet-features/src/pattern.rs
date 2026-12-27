//! `builtin/pattern`: repeat an earlier extrude, revolve, sweep, loft, coil, hole or rib
//! (R10-1, 11-2). Each copy is that feature built again where the copy lies, so an "up to
//! next" end stops at the copy's own wall.
//!
//! ```json
//! {"seed": "f_x1", "kind": "linear", "count": "4", "direction": "x", "spacing": "10 mm",
//!  "count2": "3", "direction2": "y", "spacing2": "8 mm", "skip": [2, [1, 1]]}
//! ```
//!
//! ```json
//! {"seed": "f_x1", "kind": "circular", "count": "6", "axis": "z", "angle": "360 deg"}
//! ```
//!
//! `seed` is an earlier feature that adds or cuts material. `count` is the number of
//! instances including the seed itself (at least 2).
//!
//! With `"repeat": "bodies"`, `bodies` (a face of each body) takes the place of `seed`, as
//! SolidWorks' "Bodies to pattern": each copy is a new body of its own, whether or not it
//! touches another. Its faces are named as copy `(i, j)` of the faces they repeat.
//!
//! A linear pattern steps `spacing` along `direction` (`x`, `y`, `z`, or the same with a
//! minus; `flip` turns it round). `count2`, `spacing2`, `direction2` and `flip2` add a second
//! direction, which makes a grid. With `equal` `yes`, each spacing is the whole distance from
//! the first instance to the last instead of the step.
//!
//! A circular pattern turns about the axis `axis` (`x`, `y` or `z` through the origin): a
//! full turn spreads the instances evenly round the circle, a smaller `angle` puts the last
//! instance at that angle from the seed. With `per_instance` `yes`, `angle` is instead the
//! turn from one instance to the next.
//!
//! `reference` (optional, a list of one) replaces `direction` and `axis`: a straight edge or
//! a reference axis (`{"plane": id}`) gives the direction of a linear pattern and the axis of
//! a circular one, anywhere in space; a circular edge gives its own axis; a flat face gives a
//! linear pattern its normal. `reference2` does the same for the second direction.
//!
//! `skip` lists copies left out, by their place in the grid: `i` for the first row, `[i, j]`
//! for any. The seed is `[0, 0]` and cannot be skipped. A reference to a skipped copy waits.
//! Instance `(i, j)` of a face is named from the seed's face and those numbers (ADR-0028,
//! ADR-0032), never by where it lies, so a fillet on instance 3 survives a change of count.

use collet_core::FeatureId;
use collet_doc::{EntityKind, Feature, Object, Selection};
use collet_rebuild::{
    Axis, Entity, FeatureError, FeatureKind, ModelingApi, Param, ParamKind, Transform,
};

use crate::bodies;
use crate::fields::{choice, expression, only, ordered, string};
use crate::plane::{line, one, sub, unit as unit_of};
use serde_json::Value;

/// The pattern feature.
#[derive(Debug, Clone, Copy, Default)]
pub struct Pattern;

const KEYS: [&str; 18] = [
    "repeat",
    "seed",
    "bodies",
    "reference",
    "kind",
    "count",
    "direction",
    "spacing",
    "axis",
    "angle",
    "flip",
    "equal",
    "count2",
    "reference2",
    "direction2",
    "flip2",
    "spacing2",
    "per_instance",
];
/// The one key that is not in [`KEYS`] by position: it goes last.
const SKIP: &str = "skip";
const KINDS: [&str; 2] = ["linear", "circular"];
const DIRECTIONS: [&str; 6] = ["x", "y", "z", "-x", "-y", "-z"];
const AXES: [&str; 3] = ["x", "y", "z"];
const REPEAT: [&str; 2] = ["feature", "bodies"];
const NO_YES: [&str; 2] = ["no", "yes"];

/// More instances than this is a typing error.
const MAX_COUNT: f64 = 500.0;

/// The picked direction or axis: a reference axis (`{"plane": id}`), or an edge or flat
/// face.
enum Reference {
    Axis(FeatureId),
    Pick(Selection),
}

/// One direction of a linear pattern.
struct Way {
    reference: Option<Reference>,
    direction: String,
    flip: bool,
    spacing: Option<String>,
}

struct Definition {
    /// The feature to repeat; `None` when whole bodies are.
    seed: Option<String>,
    bodies: Vec<Selection>,
    circular: bool,
    count: String,
    count2: Option<String>,
    first: Way,
    second: Way,
    equal: bool,
    axis: String,
    angle: Option<String>,
    per_instance: bool,
    skip: Vec<[u32; 2]>,
}

fn skip_of(definition: &Object) -> Result<Vec<[u32; 2]>, String> {
    let wrong = || "skip: expected a list of instance numbers `i` or `[i, j]`".to_owned();
    let number = |v: &Value| v.as_u64().and_then(|n| u32::try_from(n).ok());
    let list = match definition.get(SKIP) {
        None => return Ok(Vec::new()),
        Some(Value::Array(list)) => list,
        Some(_) => return Err(wrong()),
    };
    let mut out = Vec::with_capacity(list.len());
    for entry in list {
        let copy = match entry {
            Value::Array(pair) => match pair.as_slice() {
                [i, j] => [number(i).ok_or_else(wrong)?, number(j).ok_or_else(wrong)?],
                _ => return Err(wrong()),
            },
            i => [number(i).ok_or_else(wrong)?, 0],
        };
        if copy == [0, 0] {
            return Err("skip: the seed (instance 0) cannot be skipped".to_owned());
        }
        out.push(copy);
    }
    Ok(out)
}

fn way(definition: &Object, suffix: &str, direction: &str) -> Result<Way, String> {
    let key = |name: &str| format!("{name}{suffix}");
    let reference = match definition.get(&key("reference")) {
        None => None,
        Some(Value::Array(list)) if list.is_empty() => None,
        Some(Value::Array(list)) => match list.as_slice() {
            [item] => Some(reference_of(item)?),
            _ => {
                return Err(format!(
                    "{}: expected one edge, face or axis",
                    key("reference")
                ));
            }
        },
        Some(item @ Value::Object(_)) => Some(reference_of(item)?),
        Some(_) => {
            return Err(format!(
                "{}: expected an edge, a face or a reference axis",
                key("reference")
            ));
        }
    };
    let spacing = key("spacing");
    Ok(Way {
        reference,
        direction: choice(definition, &key("direction"), &DIRECTIONS, direction)?.to_owned(),
        flip: choice(definition, &key("flip"), &NO_YES, "no")? == "yes",
        spacing: definition
            .get(&spacing)
            .map(|_| expression(definition, &spacing))
            .transpose()?,
    })
}

fn read(definition: &Object) -> Result<Definition, String> {
    let known: Vec<&str> = KEYS.iter().copied().chain([SKIP]).collect();
    only(definition, &known, "")?;
    let repeat = choice(definition, "repeat", &REPEAT, "feature")?;
    let (seed, bodies) = if repeat == "bodies" {
        (None, bodies::picks(definition, "bodies")?)
    } else {
        let seed = string(definition, "seed")?.to_owned();
        if seed.is_empty() {
            return Err("seed: choose the feature to repeat".to_owned());
        }
        (Some(seed), Vec::new())
    };
    let circular = choice(definition, "kind", &KINDS, "linear")? == "circular";
    let optional = |key: &str| {
        definition
            .get(key)
            .map(|_| expression(definition, key))
            .transpose()
    };
    let first = way(definition, "", "x")?;
    if !circular && first.spacing.is_none() {
        return Err("spacing: missing".to_owned());
    }
    Ok(Definition {
        seed,
        bodies,
        circular,
        count: expression(definition, "count")?,
        count2: optional("count2")?,
        first,
        second: way(definition, "2", "y")?,
        equal: choice(definition, "equal", &NO_YES, "no")? == "yes",
        axis: choice(definition, "axis", &AXES, "z")?.to_owned(),
        angle: optional("angle")?,
        per_instance: choice(definition, "per_instance", &NO_YES, "no")? == "yes",
        skip: skip_of(definition)?,
    })
}

fn reference_of(item: &Value) -> Result<Reference, String> {
    if let Some(id) = item.get("plane").and_then(Value::as_str) {
        let id =
            FeatureId::parse(id).map_err(|_| format!("reference: `{id}` is not a feature id"))?;
        return Ok(Reference::Axis(id));
    }
    Selection::from_json(item)
        .map(Reference::Pick)
        .map_err(|e| format!("reference: {e}"))
}

/// A point on the picked line and its direction. A flat face counts only where
/// `faces` says so: its normal is a direction, but it names no axis.
fn resolve(
    reference: &Reference,
    key: &str,
    faces: bool,
    api: &mut dyn ModelingApi,
) -> Result<([f64; 3], [f64; 3]), FeatureError> {
    match reference {
        Reference::Axis(id) => {
            let plane = api.feature_plane(id)?;
            Ok((plane.origin, plane.x))
        }
        Reference::Pick(selection) => {
            let item = one(selection, key, api)?;
            if matches!(item.1, Entity::Face(_)) {
                if !faces {
                    return Err(FeatureError::invalid(format!(
                        "{key}: pick an edge or an axis to turn about"
                    )));
                }
                let plane = api.plane_of(item)?;
                return Ok((plane.origin, plane.normal));
            }
            let (from, to) = line(selection, key, api)?;
            let dir = unit_of(sub(to, from)).ok_or_else(|| {
                FeatureError::invalid(format!("{key}: pick a straight or circular edge"))
            })?;
            Ok((from, dir))
        }
    }
}

/// The step from one instance to the next along `way`, for `count` instances.
fn step(
    way: &Way,
    suffix: &str,
    count: u32,
    equal: bool,
    api: &mut dyn ModelingApi,
) -> Result<[f64; 3], FeatureError> {
    let Some(spacing) = &way.spacing else {
        return Err(FeatureError::invalid(format!("spacing{suffix}: missing")));
    };
    let mut spacing = api.length(spacing)?;
    if spacing == 0.0 {
        return Err(FeatureError::invalid(format!(
            "spacing{suffix}: must not be zero"
        )));
    }
    if equal {
        spacing /= f64::from(count - 1);
    }
    if way.flip {
        spacing = -spacing;
    }
    let dir = match &way.reference {
        Some(reference) => resolve(reference, &format!("reference{suffix}"), true, api)?.1,
        None => unit(&way.direction),
    };
    Ok(dir.map(|d| d * spacing))
}

/// A whole number of instances from `min` to [`MAX_COUNT`].
fn whole(expr: &str, key: &str, min: f64, api: &mut dyn ModelingApi) -> Result<u32, FeatureError> {
    let count = api.number(expr)?;
    if count.fract() != 0.0 || !(min..=MAX_COUNT).contains(&count) {
        return Err(FeatureError::invalid(format!(
            "{key}: `{expr}` must be a whole number from {min} to {MAX_COUNT}"
        )));
    }
    Ok(count as u32)
}

fn unit(name: &str) -> [f64; 3] {
    let sign = if name.starts_with('-') { -1.0 } else { 1.0 };
    let mut v = [0.0; 3];
    v[match name.trim_start_matches('-') {
        "x" => 0,
        "y" => 1,
        _ => 2,
    }] = sign;
    v
}

impl FeatureKind for Pattern {
    fn type_name(&self) -> &str {
        "builtin/pattern"
    }

    fn label(&self) -> &str {
        "Pattern"
    }

    fn params(&self) -> Vec<Param> {
        let words = |list: &[&str]| list.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>();
        vec![
            Param::new(
                "repeat",
                "Repeat",
                "A feature, or whole bodies; copies of bodies are new bodies of their own.",
                ParamKind::Choice {
                    options: words(&REPEAT),
                    default: "feature".to_owned(),
                },
            )
            .optional(),
            Param::new(
                "seed",
                "Feature to repeat",
                "The id of an earlier extrude, revolve, sweep, loft, coil, hole or rib.",
                ParamKind::Feature,
            )
            .when("repeat", &["feature"]),
            bodies::param("bodies", "Bodies", "A face of each body to repeat.")
                .when("repeat", &["bodies"]),
            Param::new(
                "kind",
                "Pattern",
                "Along a line or round an axis.",
                ParamKind::Choice {
                    options: words(&KINDS),
                    default: "linear".to_owned(),
                },
            )
            .optional(),
            Param::new(
                "reference",
                "Pick on model",
                "Pick a straight edge (linear: the direction; circular: the axis), a \
                 circular edge (its axis), a reference axis, or for a linear pattern a flat \
                 face (its normal). Replaces the X/Y/Z choices.",
                ParamKind::Select {
                    entity: EntityKind::Edge,
                    faces_too: false,
                },
            )
            .optional(),
            Param::new(
                "count",
                "Instances",
                "How many in all, the seed included (at least 2).",
                ParamKind::Number {
                    default: "3".to_owned(),
                },
            ),
            Param::new(
                "direction",
                "Direction",
                "Linear: the direction of the steps.",
                ParamKind::Choice {
                    options: words(&DIRECTIONS),
                    default: "x".to_owned(),
                },
            )
            .optional(),
            Param::new(
                "spacing",
                "Spacing",
                "Linear: the distance from one instance to the next.",
                ParamKind::Length {
                    default: "10 mm".to_owned(),
                },
            )
            .optional(),
            Param::new(
                "flip",
                "Reverse",
                "Linear: step the other way.",
                ParamKind::Choice {
                    options: words(&NO_YES),
                    default: "no".to_owned(),
                },
            )
            .optional(),
            Param::new(
                "equal",
                "Equal spacing",
                "Linear: the spacing is the whole distance from the first instance to the last.",
                ParamKind::Choice {
                    options: words(&NO_YES),
                    default: "no".to_owned(),
                },
            )
            .optional(),
            Param::new(
                "count2",
                "Instances 2",
                "Linear: how many in the second direction, the first row included; 1 for none.",
                ParamKind::Number {
                    default: "1".to_owned(),
                },
            )
            .optional(),
            Param::new(
                "reference2",
                "Pick direction 2",
                "Linear: an edge, axis or flat face for the second direction.",
                ParamKind::Select {
                    entity: EntityKind::Edge,
                    faces_too: false,
                },
            )
            .optional(),
            Param::new(
                "direction2",
                "Direction 2",
                "Linear: the second direction.",
                ParamKind::Choice {
                    options: words(&DIRECTIONS),
                    default: "y".to_owned(),
                },
            )
            .optional(),
            Param::new(
                "flip2",
                "Reverse 2",
                "Linear: step the other way in the second direction.",
                ParamKind::Choice {
                    options: words(&NO_YES),
                    default: "no".to_owned(),
                },
            )
            .optional(),
            Param::new(
                "spacing2",
                "Spacing 2",
                "Linear: the step in the second direction.",
                ParamKind::Length {
                    default: "10 mm".to_owned(),
                },
            )
            .optional(),
            Param::new(
                "axis",
                "Axis",
                "Circular: the axis through the origin to turn about.",
                ParamKind::Choice {
                    options: words(&AXES),
                    default: "z".to_owned(),
                },
            )
            .optional(),
            Param::new(
                "angle",
                "Angle",
                "Circular: the turn the pattern spreads over (a full turn by default).",
                ParamKind::Angle {
                    default: "360 deg".to_owned(),
                },
            )
            .optional(),
            Param::new(
                "per_instance",
                "Angle between",
                "Circular: the angle is from one instance to the next.",
                ParamKind::Choice {
                    options: words(&NO_YES),
                    default: "no".to_owned(),
                },
            )
            .optional(),
            Param::new(
                SKIP,
                "Instances to skip",
                "Copies left out. Click their dots in the view.",
                ParamKind::Instances,
            )
            .optional(),
        ]
    }

    fn check(&self, definition: Object) -> Result<Object, String> {
        read(&definition)?;
        let known: Vec<&str> = KEYS.iter().copied().chain([SKIP]).collect();
        Ok(ordered(definition, &known))
    }

    fn skipped(&self, definition: &Object) -> Vec<[u32; 2]> {
        skip_of(definition).unwrap_or_default()
    }

    fn build(&self, feature: &Feature, api: &mut dyn ModelingApi) -> Result<(), FeatureError> {
        let d = read(&feature.definition).map_err(FeatureError::invalid)?;
        let count = whole(&d.count, "count", 2.0, api)?;
        // A circular pattern has one direction; what is left of a second one is ignored.
        let count2 = match &d.count2 {
            Some(expr) if !d.circular => whole(expr, "count2", 1.0, api)?,
            _ => 1,
        };
        if u64::from(count) * u64::from(count2) > MAX_COUNT as u64 {
            return Err(FeatureError::invalid(format!(
                "count2: more than {MAX_COUNT} instances in all"
            )));
        }
        let seed = d
            .seed
            .as_deref()
            .map(|seed| {
                FeatureId::parse(seed).map_err(|_| {
                    FeatureError::invalid(format!("seed: `{seed}` is not a feature id"))
                })
            })
            .transpose()?;
        // Instance (0, 0) is the seed itself, already in the part.
        let grid = (0..count2)
            .flat_map(|j| (0..count).map(move |i| [i, j]))
            .filter(|copy| *copy != [0, 0] && !d.skip.contains(copy));
        let motions: Vec<([u32; 2], Transform)> = if d.circular {
            let total = match &d.angle {
                Some(expr) => api.angle(expr)?,
                None => std::f64::consts::TAU,
            };
            let turn = if d.per_instance {
                if total.abs() * f64::from(count - 1) >= std::f64::consts::TAU - 1e-9 {
                    return Err(FeatureError::invalid(
                        "angle: the instances would go more than once round",
                    ));
                }
                total
            } else if total >= std::f64::consts::TAU - 1e-9 {
                total / f64::from(count)
            } else {
                total / f64::from(count - 1)
            };
            let axis = match &d.first.reference {
                Some(reference) => {
                    let (origin, dir) = resolve(reference, "reference", false, api)?;
                    Axis { origin, dir }
                }
                None => Axis {
                    origin: [0.0; 3],
                    dir: unit(&d.axis),
                },
            };
            grid.map(|copy| {
                Transform::rotation(&axis, turn * f64::from(copy[0]))
                    .map(|motion| (copy, motion))
                    .ok_or_else(|| FeatureError::invalid("the axis has no length"))
            })
            .collect::<Result<_, _>>()?
        } else {
            let a = step(&d.first, "", count, d.equal, api)?;
            let b = if count2 > 1 {
                step(&d.second, "2", count2, d.equal, api)?
            } else {
                [0.0; 3]
            };
            grid.map(|copy| {
                let by = |k: usize| f64::from(copy[0]) * a[k] + f64::from(copy[1]) * b[k];
                (copy, Transform::translation([by(0), by(1), by(2)]))
            })
            .collect()
        };
        if motions.is_empty() {
            return Err(FeatureError::invalid("skip: every copy is skipped"));
        }
        let Some(seed) = seed else {
            let picked = bodies::resolve(api, "bodies", &d.bodies)?;
            for (copy, motion) in &motions {
                for body in &picked {
                    api.copy_body(*body, motion, *copy)?;
                }
            }
            return Ok(());
        };
        // As SolidWorks: a copy of a cut that lands off the part is left out, unless
        // every copy does.
        let mut idle = None;
        let mut worked = false;
        for (copy, motion) in &motions {
            match api.replay(&seed, motion, *copy) {
                Ok(()) => worked = true,
                Err(error) if error.message == collet_rebuild::CUTS_NOTHING => idle = Some(error),
                Err(error) => return Err(error),
            }
        }
        match idle {
            Some(error) if !worked => Err(error),
            _ => Ok(()),
        }
    }
}
