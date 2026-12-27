//! `builtin/plane`: a reference plane (ADR-0029), as SolidWorks' Plane feature.
//!
//! ```json
//! {"kind": "offset", "plane": [{"datum": "XY"}], "distance": "10 mm"}
//! {"kind": "angle", "plane": [{"face": "f_p03hz1vd/cap-end"}],
//!  "edge": [{"edge": {"between": ["f_p03hz1vd/cap-end", "f_p03hz1vd/side/e_a1"]}}],
//!  "angle": "30 deg"}
//! {"kind": "points", "points": [{"vertex": {"of": [...]}}, {"vertex": ...}, {"vertex": ...}]}
//! {"kind": "parallel", "plane": [{"plane": "f_k2m9xq4a"}], "points": [{"vertex": ...}]}
//! {"kind": "normal", "edge": [{"edge": ...}], "points": [{"vertex": ...}]}
//! {"kind": "mid", "plane": [{"face": "f_a/cap-start"}, {"face": "f_a/cap-end"}]}
//! ```
//!
//! An entry of `plane` is a datum (`{"datum": "XY"}`), another plane or a sketch
//! (`{"plane": <feature id>}`), or a selection of a planar face. `flip` turns the normal
//! over (and for `offset`, measures the other way). The plane is published for later
//! features: a sketch sits on it with `"plane": {"plane": <this feature's id>}`.
//!
//! The plane's origin and X direction come from its references only, never from the model's
//! extent, so a sketch on it does not move when unrelated geometry changes. An edge's
//! direction is taken the positive way (its largest component positive), never from the
//! order the kernel lists its ends in: `angle` turns right-handed about that direction, and
//! `normal` points along it. `flip` gives the other side.

use collet_core::FeatureId;
use collet_doc::{EntityKind, Feature, Object, Selection};
use collet_rebuild::{
    Entity, FeatureError, FeatureKind, ModelShape, ModelingApi, P3, Param, ParamKind, Plane, V3,
};
use serde_json::Value;

use crate::fields::{choice, expression, only, ordered};

/// The reference plane feature.
#[derive(Debug, Clone, Copy, Default)]
pub struct RefPlane;

const KEYS: [&str; 7] = [
    "kind", "plane", "edge", "points", "distance", "angle", "flip",
];
const KINDS: [&str; 6] = ["offset", "angle", "points", "parallel", "normal", "mid"];
const FLIPS: [&str; 2] = ["no", "yes"];

/// One entry of `plane`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Base {
    Datum(String),
    Feature(FeatureId),
    Face(Selection),
}

struct Definition {
    kind: String,
    planes: Vec<Base>,
    edge: Vec<Selection>,
    points: Vec<Selection>,
    distance: Option<String>,
    angle: Option<String>,
    flip: bool,
}

pub(crate) fn selections(definition: &Object, key: &str) -> Result<Vec<Selection>, String> {
    match definition.get(key) {
        None => Ok(Vec::new()),
        Some(Value::Array(list)) => list
            .iter()
            .enumerate()
            .map(|(i, item)| Selection::from_json(item).map_err(|e| format!("{key}[{i}]: {e}")))
            .collect(),
        Some(_) => Err(format!("{key}: expected a list of selections")),
    }
}

pub(crate) fn base(item: &Value, at: &str) -> Result<Base, String> {
    if let Value::Object(map) = item {
        if let Some(name) = map.get("datum") {
            only(map, &["datum"], at)?;
            return match name.as_str() {
                Some(n @ ("XY" | "XZ" | "YZ")) => Ok(Base::Datum(n.to_owned())),
                _ => Err(format!("{at}datum: expected XY, XZ or YZ")),
            };
        }
        if let Some(id) = map.get("plane") {
            only(map, &["plane"], at)?;
            let id = id
                .as_str()
                .ok_or_else(|| format!("{at}plane: expected a feature id"))?;
            return FeatureId::parse(id)
                .map(Base::Feature)
                .map_err(|e| format!("{at}plane: {e}"));
        }
    }
    Selection::from_json(item)
        .map(Base::Face)
        .map_err(|e| format!("{at}{e}"))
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
    let kind = choice(definition, "kind", &KINDS, "offset")?.to_owned();
    let planes = match definition.get("plane") {
        None => Vec::new(),
        Some(Value::Array(list)) => list
            .iter()
            .enumerate()
            .map(|(i, item)| base(item, &format!("plane[{i}]: ")))
            .collect::<Result<_, _>>()?,
        Some(_) => return Err("plane: expected a list".to_owned()),
    };
    let d = Definition {
        kind,
        planes,
        edge: selections(definition, "edge")?,
        points: selections(definition, "points")?,
        distance: optional_expression(definition, "distance")?,
        angle: optional_expression(definition, "angle")?,
        flip: choice(definition, "flip", &FLIPS, "no")? == "yes",
    };
    // What each kind needs, so a wrong definition is refused before it is built.
    let needs = |ok: bool, what: &str| {
        if ok {
            Ok(())
        } else {
            Err(format!("{} plane: needs {what}", d.kind))
        }
    };
    match d.kind.as_str() {
        "offset" => needs(
            d.planes.len() == 1 && d.distance.is_some(),
            "one `plane` and a `distance`",
        )?,
        "angle" => needs(
            d.planes.len() == 1 && d.edge.len() == 1 && d.angle.is_some(),
            "one `plane`, one `edge` and an `angle`",
        )?,
        "points" => needs(d.points.len() == 3, "three `points`")?,
        "parallel" => needs(
            d.planes.len() == 1 && d.points.len() == 1,
            "one `plane` and one point in `points`",
        )?,
        "normal" => needs(
            d.edge.len() == 1 && d.points.len() == 1,
            "one `edge` and one point in `points`",
        )?,
        _ => needs(d.planes.len() == 2, "two entries in `plane`")?,
    }
    Ok(d)
}

impl FeatureKind for RefPlane {
    fn type_name(&self) -> &str {
        "builtin/plane"
    }

    fn label(&self) -> &str {
        "Plane"
    }

    fn params(&self) -> Vec<Param> {
        let words = |list: &[&str]| list.iter().map(|w| (*w).to_owned()).collect();
        let select = |entity| ParamKind::Select {
            entity,
            faces_too: false,
        };
        vec![
            Param::new(
                "kind",
                "Type",
                "Offset from a plane, at an angle about an edge, through three points, parallel \
                 through a point, normal to an edge at a point, or midway between two planes.",
                ParamKind::Choice {
                    options: words(&KINDS),
                    default: KINDS[0].to_owned(),
                },
            ),
            Param::new(
                "plane",
                "Reference plane",
                "A plane or planar face (two for a mid plane).",
                select(EntityKind::Face),
            )
            .optional(),
            Param::new(
                "edge",
                "Edge",
                "The edge to turn about, or the edge the plane is normal to.",
                select(EntityKind::Edge),
            )
            .optional(),
            Param::new(
                "points",
                "Points",
                "Three points, or the point the plane passes through.",
                select(EntityKind::Vertex),
            )
            .optional(),
            Param::new(
                "distance",
                "Distance",
                "How far from the reference plane.",
                ParamKind::Length {
                    default: "10 mm".to_owned(),
                },
            )
            .optional(),
            Param::new(
                "angle",
                "Angle",
                "How far to turn about the edge.",
                ParamKind::Angle {
                    default: "45 deg".to_owned(),
                },
            )
            .optional(),
            Param::new(
                "flip",
                "Flip",
                "Turn the plane's normal over.",
                ParamKind::Choice {
                    options: words(&FLIPS),
                    default: FLIPS[0].to_owned(),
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
        let d = read(&feature.definition).map_err(FeatureError::invalid)?;
        let plane = match d.kind.as_str() {
            "offset" => {
                let base = base_plane(&d.planes[0], api)?;
                let distance = api.length(d.distance.as_deref().unwrap_or("0"))?;
                let along = if d.flip { -distance } else { distance };
                shifted(&base, along)
            }
            "angle" => {
                let base = base_plane(&d.planes[0], api)?;
                let (from, to) = line(&d.edge[0], "edge", api)?;
                let angle = api.angle(d.angle.as_deref().unwrap_or("0"))?;
                turned(&base, from, to, angle)?
            }
            "points" => {
                let p: Vec<P3> = d
                    .points
                    .iter()
                    .map(|s| point(s, api))
                    .collect::<Result<_, _>>()?;
                let x = sub(p[1], p[0]);
                let normal = cross(x, sub(p[2], p[0]));
                plane_from(p[0], x, normal, "the three points lie on one line")?
            }
            "parallel" => {
                let base = base_plane(&d.planes[0], api)?;
                let through = point(&d.points[0], api)?;
                let along = dot(sub(through, base.origin), base.normal);
                shifted(&base, along)
            }
            "normal" => {
                let (from, to) = line(&d.edge[0], "edge", api)?;
                let through = point(&d.points[0], api)?;
                let normal = sub(to, from);
                plane_from(through, square_to(normal), normal, "the edge has no length")?
            }
            _ => {
                let a = base_plane(&d.planes[0], api)?;
                let b = base_plane(&d.planes[1], api)?;
                if norm(cross(a.normal, b.normal)) > 1e-9 {
                    return Err(FeatureError::invalid(
                        "mid plane: the two planes are not parallel",
                    ));
                }
                let gap = dot(sub(b.origin, a.origin), a.normal);
                shifted(&a, gap / 2.0)
            }
        };
        let plane = if d.flip && d.kind != "offset" {
            Plane::new(plane.origin, plane.x, scale(plane.normal, -1.0))
                .ok_or_else(|| FeatureError::kernel("a degenerate plane"))?
        } else {
            plane
        };
        api.publish_plane(plane);
        Ok(())
    }
}

/// The plane a `plane` entry stands for.
pub(crate) fn base_plane(base: &Base, api: &mut dyn ModelingApi) -> Result<Plane, FeatureError> {
    match base {
        Base::Datum(name) => crate::sketch::datum(name)
            .ok_or_else(|| FeatureError::invalid("plane: expected XY, XZ or YZ")),
        Base::Feature(id) => api.feature_plane(id),
        Base::Face(selection) => {
            let face = one(selection, "plane", api)?;
            if !matches!(face.1, Entity::Face(_)) {
                return Err(FeatureError::invalid("plane: expected a planar face"));
            }
            api.plane_of(face)
        }
    }
}

/// The one entity a selection names.
pub(crate) fn one(
    selection: &Selection,
    key: &str,
    api: &mut dyn ModelingApi,
) -> Result<(collet_rebuild::BodyRef, Entity), FeatureError> {
    let selected = api.select(selection)?;
    match selected.items.as_slice() {
        [item] => Ok(*item),
        [] => Err(FeatureError::lost(format!("{key}: the reference is lost"))),
        _ => Err(FeatureError::invalid(format!(
            "{key}: the reference names more than one entity"
        ))),
    }
}

pub(crate) fn point(selection: &Selection, api: &mut dyn ModelingApi) -> Result<P3, FeatureError> {
    let item = one(selection, "points", api)?;
    match api.shape_of(item)? {
        ModelShape::Point(p) => Ok(p),
        _ => Err(FeatureError::invalid("points: expected a vertex")),
    }
}

/// The ends of a straight edge, or of a circle's axis for a round one, ordered so that the
/// direction from the first to the second is [`canonical`]: which end the kernel lists first
/// must not turn the plane the other way.
pub(crate) fn line(
    selection: &Selection,
    key: &str,
    api: &mut dyn ModelingApi,
) -> Result<(P3, P3), FeatureError> {
    let (from, to) = raw_line(selection, key, api)?;
    if canonical(sub(to, from)) {
        Ok((from, to))
    } else {
        Ok((to, from))
    }
}

/// True if `v` points the positive way: its largest component (X before Y before Z when
/// equal within 1e-9) is positive.
pub(crate) fn canonical(v: V3) -> bool {
    let mut best = 0;
    for i in 1..3 {
        if v[i].abs() > v[best].abs() + 1e-9 {
            best = i;
        }
    }
    v[best] > 0.0
}

fn raw_line(
    selection: &Selection,
    key: &str,
    api: &mut dyn ModelingApi,
) -> Result<(P3, P3), FeatureError> {
    let item = one(selection, key, api)?;
    match api.shape_of(item)? {
        ModelShape::Line { from, to } => Ok((from, to)),
        ModelShape::Arc { center, axis, .. } | ModelShape::Circle { center, axis, .. } => {
            Ok((center, add(center, axis)))
        }
        _ => Err(FeatureError::invalid(format!(
            "{key}: expected a straight or round edge"
        ))),
    }
}

fn shifted(base: &Plane, along: f64) -> Plane {
    Plane {
        origin: add(base.origin, scale(base.normal, along)),
        ..*base
    }
}

/// `base` turned by `angle` (right-handed) about the line through `from` and `to`, which
/// should lie in it.
fn turned(base: &Plane, from: P3, to: P3, angle: f64) -> Result<Plane, FeatureError> {
    let axis =
        unit(sub(to, from)).ok_or_else(|| FeatureError::invalid("edge: it has no length"))?;
    if dot(axis, base.normal).abs() > 1e-6 {
        return Err(FeatureError::invalid(
            "angle plane: the edge must lie in the reference plane's direction",
        ));
    }
    let rotate = |v: V3| {
        // Rodrigues: v cos + (k × v) sin + k (k·v)(1 − cos).
        let (s, c) = angle.sin_cos();
        add(
            add(scale(v, c), scale(cross(axis, v), s)),
            scale(axis, dot(axis, v) * (1.0 - c)),
        )
    };
    // The origin is the reference origin's foot on the edge's line, so it follows the edge.
    let foot = add(from, scale(axis, dot(sub(base.origin, from), axis)));
    plane_from(foot, axis, rotate(base.normal), "a degenerate plane")
}

/// A direction square to `normal`, from the part's axes only: X unless the normal is near
/// X, then Y.
pub(crate) fn square_to(normal: V3) -> V3 {
    let n = unit(normal).unwrap_or([0.0, 0.0, 1.0]);
    let axis = if n[0].abs() < 0.9 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    sub(axis, scale(n, dot(axis, n)))
}

pub(crate) fn plane_from(origin: P3, x: V3, normal: V3, why: &str) -> Result<Plane, FeatureError> {
    Plane::new(origin, x, normal).ok_or_else(|| FeatureError::invalid(why))
}

pub(crate) fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub(crate) fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub(crate) fn scale(a: V3, s: f64) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}

pub(crate) fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(crate) fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn norm(a: V3) -> f64 {
    dot(a, a).sqrt()
}

pub(crate) fn unit(a: V3) -> Option<V3> {
    let n = norm(a);
    (n > 1e-12).then(|| scale(a, 1.0 / n))
}
