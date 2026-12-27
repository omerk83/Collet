//! `builtin/axis`: a reference axis (R10-2), as SolidWorks' Axis feature.
//!
//! ```json
//! {"kind": "planes", "plane": [{"datum": "XZ"}, {"datum": "YZ"}]}
//! {"kind": "points", "points": [{"vertex": {"of": [...]}}, {"vertex": ...}]}
//! {"kind": "cylinder", "faces": [{"face": "f_x/side/e_c1"}]}
//! {"kind": "edge", "edge": [{"edge": {"between": ["a", "b"]}}]}
//! ```
//!
//! Published as a plane whose origin lies on the axis and whose X is the axis direction
//! (canonical, as ADR-0029), so later features read it with `feature_plane`.

use collet_doc::{EntityKind, Feature, Object, Query, Selection};
use collet_rebuild::{
    FeatureError, FeatureKind, ModelShape, ModelingApi, P3, Param, ParamKind, Plane, V3,
};

use crate::fields::{choice, only, ordered};
use crate::plane::{
    Base, add, base, base_plane, canonical, cross, dot, line, one, plane_from, point, scale,
    selections, square_to, sub, unit,
};

/// The reference axis feature.
#[derive(Debug, Clone, Copy, Default)]
pub struct Axis;

const KEYS: [&str; 5] = ["kind", "plane", "points", "faces", "edge"];
const KINDS: [&str; 4] = ["planes", "points", "cylinder", "edge"];

struct Definition {
    kind: String,
    planes: Vec<Base>,
    points: Vec<Selection>,
    faces: Vec<Selection>,
    edge: Vec<Selection>,
}

fn read(definition: &Object) -> Result<Definition, String> {
    only(definition, &KEYS, "")?;
    let kind = choice(definition, "kind", &KINDS, KINDS[0])?.to_owned();
    let planes = match definition.get("plane") {
        None => Vec::new(),
        Some(serde_json::Value::Array(list)) => list
            .iter()
            .enumerate()
            .map(|(i, item)| base(item, &format!("plane[{i}]: ")))
            .collect::<Result<Vec<_>, _>>()?,
        Some(_) => return Err("plane: expected a list".to_owned()),
    };
    let d = Definition {
        kind,
        planes,
        points: selections(definition, "points")?,
        faces: selections(definition, "faces")?,
        edge: selections(definition, "edge")?,
    };
    match d.kind.as_str() {
        "planes" if d.planes.len() != 2 => {
            return Err("plane: pick two planes whose intersection is the axis".to_owned());
        }
        "points" if d.points.len() != 2 => {
            return Err("points: pick two vertices".to_owned());
        }
        "cylinder" if d.faces.len() != 1 => {
            return Err("faces: pick one cylindrical or conical face".to_owned());
        }
        "edge" if d.edge.len() != 1 => {
            return Err("edge: pick one straight or round edge".to_owned());
        }
        _ => {}
    }
    Ok(d)
}

fn axis_plane(origin: P3, dir: V3) -> Result<Plane, FeatureError> {
    let dir = unit(dir).ok_or_else(|| FeatureError::invalid("the axis has no length"))?;
    let dir = if canonical(dir) {
        dir
    } else {
        scale(dir, -1.0)
    };
    plane_from(origin, dir, square_to(dir), "a degenerate axis")
}

fn intersect_planes(a: &Plane, b: &Plane) -> Result<(P3, V3), FeatureError> {
    let dir = cross(a.normal, b.normal);
    let mag2 = dot(dir, dir);
    if mag2 < 1e-18 {
        return Err(FeatureError::invalid(
            "planes: the two planes are parallel; they do not meet in a line",
        ));
    }
    let da = dot(a.normal, a.origin);
    let db = dot(b.normal, b.origin);
    let p = add(
        scale(cross(b.normal, dir), da),
        scale(cross(dir, a.normal), db),
    );
    Ok((scale(p, 1.0 / mag2), dir))
}

fn cylinder_axis(face: &Selection, api: &mut dyn ModelingApi) -> Result<(P3, V3), FeatureError> {
    let item = one(face, "faces", api)?;
    if !matches!(item.1, collet_rebuild::Entity::Face(_)) {
        return Err(FeatureError::invalid("faces: expected a face"));
    }
    let edges = Selection::Query(Query::EdgesOf(Box::new(face.clone())));
    let selected = api.select(&edges)?;
    for item in selected.items {
        match api.shape_of(item)? {
            ModelShape::Circle { center, axis, .. } | ModelShape::Arc { center, axis, .. } => {
                return Ok((center, axis));
            }
            _ => {}
        }
    }
    Err(FeatureError::invalid(
        "faces: no round edge on this face; pick a cylinder or cone",
    ))
}

impl FeatureKind for Axis {
    fn type_name(&self) -> &str {
        "builtin/axis"
    }

    fn label(&self) -> &str {
        "Axis"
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
                "Two planes, two points, a cylinder face, or an edge.",
                ParamKind::Choice {
                    options: words(&KINDS),
                    default: KINDS[0].to_owned(),
                },
            ),
            Param::new(
                "plane",
                "Planes",
                "Two planes whose intersection is the axis.",
                select(EntityKind::Face),
            )
            .optional(),
            Param::new(
                "points",
                "Points",
                "Two vertices the axis passes through.",
                select(EntityKind::Vertex),
            )
            .optional(),
            Param::new(
                "faces",
                "Face",
                "A cylindrical or conical face; the axis is that of a round edge on it.",
                select(EntityKind::Face),
            )
            .optional(),
            Param::new(
                "edge",
                "Edge",
                "A straight edge, or a round edge (its centre line).",
                select(EntityKind::Edge),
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
        let (origin, dir) = match d.kind.as_str() {
            "planes" => {
                let a = base_plane(&d.planes[0], api)?;
                let b = base_plane(&d.planes[1], api)?;
                intersect_planes(&a, &b)?
            }
            "points" => {
                let a = point(&d.points[0], api)?;
                let b = point(&d.points[1], api)?;
                (a, sub(b, a))
            }
            "cylinder" => cylinder_axis(&d.faces[0], api)?,
            _ => {
                let (from, to) = line(&d.edge[0], "edge", api)?;
                (from, sub(to, from))
            }
        };
        api.publish_plane(axis_plane(origin, dir)?);
        Ok(())
    }
}
