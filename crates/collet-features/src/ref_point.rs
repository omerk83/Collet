//! `builtin/point`: a reference point (R10-2), as SolidWorks' Point feature.
//!
//! ```json
//! {"kind": "vertex", "points": [{"vertex": {"of": [...]}}]}
//! {"kind": "arc_centre", "edge": [{"edge": {"between": [...]}}]}
//! {"kind": "face_centre", "faces": [{"face": "f_x/cap-end"}]}
//! {"kind": "on_edge", "edge": [{"edge": ...}], "distance": "5 mm"}
//! ```
//!
//! Published as a plane at the point (XY of the part), so the view and later features can
//! read `feature_plane`.

use collet_doc::{EntityKind, Feature, Object, Query, Selection};
use collet_rebuild::{
    FeatureError, FeatureKind, ModelShape, ModelingApi, P3, Param, ParamKind, Plane,
};

use crate::fields::{choice, expression, only, ordered};
use crate::plane::{add, line, one, point, scale, selections, sub, unit};

/// The reference point feature.
#[derive(Debug, Clone, Copy, Default)]
pub struct RefPoint;

const KEYS: [&str; 5] = ["kind", "points", "edge", "faces", "distance"];
const KINDS: [&str; 4] = ["vertex", "arc_centre", "face_centre", "on_edge"];

struct Definition {
    kind: String,
    points: Vec<Selection>,
    edge: Vec<Selection>,
    faces: Vec<Selection>,
    distance: Option<String>,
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
    let kind = choice(definition, "kind", &KINDS, KINDS[0])?.to_owned();
    let d = Definition {
        kind,
        points: selections(definition, "points")?,
        edge: selections(definition, "edge")?,
        faces: selections(definition, "faces")?,
        distance: optional_expression(definition, "distance")?,
    };
    match d.kind.as_str() {
        "vertex" if d.points.len() != 1 => {
            return Err("points: pick one vertex".to_owned());
        }
        "arc_centre" if d.edge.len() != 1 => {
            return Err("edge: pick one round edge".to_owned());
        }
        "face_centre" if d.faces.len() != 1 => {
            return Err("faces: pick one face".to_owned());
        }
        "on_edge" if d.edge.len() != 1 || d.distance.is_none() => {
            return Err("on_edge: pick an edge and a distance from its start".to_owned());
        }
        _ => {}
    }
    Ok(d)
}

fn at_point(p: P3) -> Plane {
    Plane {
        origin: p,
        x: [1.0, 0.0, 0.0],
        normal: [0.0, 0.0, 1.0],
    }
}

fn arc_centre(edge: &Selection, api: &mut dyn ModelingApi) -> Result<P3, FeatureError> {
    let item = one(edge, "edge", api)?;
    match api.shape_of(item)? {
        ModelShape::Circle { center, .. } | ModelShape::Arc { center, .. } => Ok(center),
        _ => Err(FeatureError::invalid("edge: expected a round edge")),
    }
}

fn face_centre(face: &Selection, api: &mut dyn ModelingApi) -> Result<P3, FeatureError> {
    let item = one(face, "faces", api)?;
    if !matches!(item.1, collet_rebuild::Entity::Face(_)) {
        return Err(FeatureError::invalid("faces: expected a face"));
    }
    if let Ok(plane) = api.plane_of(item) {
        // A planar face: the origin of plane_of is the part origin projected onto the
        // plane, not the face's middle. Average the ends of its edges instead.
        let _ = plane;
    }
    let edges = Selection::Query(Query::EdgesOf(Box::new(face.clone())));
    let selected = api.select(&edges)?;
    let mut sum = [0.0, 0.0, 0.0];
    let mut n = 0.0;
    for item in selected.items {
        match api.shape_of(item)? {
            ModelShape::Line { from, to } => {
                sum = add(sum, add(from, to));
                n += 2.0;
            }
            ModelShape::Circle { center, .. } | ModelShape::Arc { center, .. } => {
                sum = add(sum, center);
                n += 1.0;
            }
            ModelShape::Point(p) => {
                sum = add(sum, p);
                n += 1.0;
            }
            ModelShape::Other => {}
        }
    }
    if n < 1.0 {
        return Err(FeatureError::invalid("faces: no points on this face"));
    }
    Ok(scale(sum, 1.0 / n))
}

impl FeatureKind for RefPoint {
    fn type_name(&self) -> &str {
        "builtin/point"
    }

    fn label(&self) -> &str {
        "Point"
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
                "A vertex, the centre of a round edge, the middle of a face, or a point on an edge.",
                ParamKind::Choice {
                    options: words(&KINDS),
                    default: KINDS[0].to_owned(),
                },
            ),
            Param::new(
                "points",
                "Vertex",
                "The vertex to coincide with.",
                select(EntityKind::Vertex),
            )
            .optional(),
            Param::new(
                "edge",
                "Edge",
                "A round edge (its centre) or, for on-edge, the edge the point sits on.",
                select(EntityKind::Edge),
            )
            .optional(),
            Param::new(
                "faces",
                "Face",
                "The face whose middle is the point.",
                select(EntityKind::Face),
            )
            .optional(),
            Param::new(
                "distance",
                "Distance",
                "On edge: how far from the start of the edge (the canonical start).",
                ParamKind::Length {
                    default: "5 mm".to_owned(),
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
        let p = match d.kind.as_str() {
            "vertex" => point(&d.points[0], api)?,
            "arc_centre" => arc_centre(&d.edge[0], api)?,
            "face_centre" => face_centre(&d.faces[0], api)?,
            _ => {
                let (from, to) = line(&d.edge[0], "edge", api)?;
                let dir = sub(to, from);
                let length = unit(dir).map(|u| crate::plane::dot(dir, u)).unwrap_or(0.0);
                let along = api.length(d.distance.as_deref().unwrap_or("0"))?;
                if along < -1e-9 || along > length + 1e-9 {
                    return Err(FeatureError::invalid(
                        "distance: must lie on the edge (0 to its length)",
                    ));
                }
                add(from, scale(unit(dir).unwrap_or([0.0; 3]), along))
            }
        };
        api.publish_plane(at_point(p));
        Ok(())
    }
}
