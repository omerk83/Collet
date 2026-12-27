//! `builtin/csys`: a coordinate system (R10-2), as SolidWorks' Coordinate System.
//!
//! ```json
//! {"kind": "plane", "plane": [{"datum": "XY"}]}
//! {"kind": "origin", "points": [{"vertex": ...}], "edge": [{"edge": ...}]}
//! ```
//!
//! `plane`: the published plane is that of the reference (XY of the csys). `origin`: the
//! origin is the vertex, X along the edge (canonical), Y square to X in the part's XY as far
//! as possible.

use collet_doc::{EntityKind, Feature, Object, Selection};
use collet_rebuild::{FeatureError, FeatureKind, ModelingApi, Param, ParamKind};

use crate::fields::{choice, only, ordered};
use crate::plane::{Base, base, base_plane, line, plane_from, point, selections, square_to, sub};

/// The coordinate system feature.
#[derive(Debug, Clone, Copy, Default)]
pub struct Csys;

const KEYS: [&str; 4] = ["kind", "plane", "points", "edge"];
const KINDS: [&str; 2] = ["plane", "origin"];

struct Definition {
    kind: String,
    planes: Vec<Base>,
    points: Vec<Selection>,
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
        edge: selections(definition, "edge")?,
    };
    match d.kind.as_str() {
        "plane" if d.planes.len() != 1 => {
            return Err("plane: pick one plane, datum or planar face".to_owned());
        }
        "origin" if d.points.len() != 1 || d.edge.len() != 1 => {
            return Err("origin: pick a vertex and an edge for X".to_owned());
        }
        _ => {}
    }
    Ok(d)
}

impl FeatureKind for Csys {
    fn type_name(&self) -> &str {
        "builtin/csys"
    }

    fn label(&self) -> &str {
        "Coordinate System"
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
                "On a plane, or an origin vertex with X along an edge.",
                ParamKind::Choice {
                    options: words(&KINDS),
                    default: KINDS[0].to_owned(),
                },
            ),
            Param::new(
                "plane",
                "Plane",
                "The XY of the coordinate system.",
                select(EntityKind::Face),
            )
            .optional(),
            Param::new(
                "points",
                "Origin",
                "The origin vertex.",
                select(EntityKind::Vertex),
            )
            .optional(),
            Param::new(
                "edge",
                "X axis",
                "The edge that sets X.",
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
        let plane = match d.kind.as_str() {
            "plane" => base_plane(&d.planes[0], api)?,
            _ => {
                let origin = point(&d.points[0], api)?;
                let (from, to) = line(&d.edge[0], "edge", api)?;
                let x = sub(to, from);
                let y = square_to(x);
                plane_from(origin, x, crate::plane::cross(x, y), "a degenerate csys")?
            }
        };
        api.publish_plane(plane);
        Ok(())
    }
}
