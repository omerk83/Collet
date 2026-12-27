//! `builtin/gusset`: a triangular plate in the corner between two faces (SolidWorks' Gusset).
//!
//! ```json
//! {"first": [{"face": "f_m/side/e_a1x1"}], "second": [{"face": "f_m/side/e_a2x1"}],
//!  "distance": "40 mm", "distance2": "40 mm", "thickness": "5 mm"}
//! ```
//!
//! - `first` and `second` are one flat face each, not parallel.
//! - The plate has a leg of `distance` along the first face and `distance2` along the
//!   second, measured from the line where the faces' planes cross.
//! - `position` is where it stands along that line, within the stretch the two faces share:
//!   `middle` (default), `start` or `end`.

use collet_core::EntityId;
use collet_doc::{EntityKind, Feature, Object, Selection};
use collet_rebuild::{
    Extent, FaceRim, FeatureError, FeatureKind, ModelShape, ModelingApi, P2, P3, Param, ParamKind,
    Plane,
};
use collet_sketch::{Loop, Path, Region, Segment};

use super::member::{add, broken, cross, dot, drawing, scale, sub, unit};
use super::{one_face, resolve_face};
use crate::fields::{choice, expression, only, ordered};

const KEYS: [&str; 6] = [
    "first",
    "second",
    "distance",
    "distance2",
    "thickness",
    "position",
];
const POSITIONS: [&str; 3] = ["middle", "start", "end"];

/// The gusset feature.
#[derive(Debug, Clone, Copy, Default)]
pub struct Gusset;

struct Definition {
    faces: [Selection; 2],
    legs: [String; 2],
    thickness: String,
    position: String,
}

fn read(definition: &Object) -> Result<Definition, String> {
    only(definition, &KEYS, "")?;
    Ok(Definition {
        faces: [
            one_face(definition, "first")?,
            one_face(definition, "second")?,
        ],
        legs: [
            expression(definition, "distance")?,
            expression(definition, "distance2")?,
        ],
        thickness: expression(definition, "thickness")?,
        position: choice(definition, "position", &POSITIONS, POSITIONS[0])?.to_owned(),
    })
}

/// Where the face reaches along `u`.
fn stretch(rim: &FaceRim, u: P3) -> (f64, f64) {
    rim.edges
        .iter()
        .flat_map(|edge| match *edge {
            ModelShape::Line { from, to } | ModelShape::Arc { from, to, .. } => vec![from, to],
            ModelShape::Point(p) => vec![p],
            ModelShape::Circle { center, .. } => vec![center],
            ModelShape::Other => Vec::new(),
        })
        .map(|p| dot(p, u))
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), s| {
            (low.min(s), high.max(s))
        })
}

impl FeatureKind for Gusset {
    fn type_name(&self) -> &str {
        "builtin/gusset"
    }

    fn label(&self) -> &str {
        "Gusset"
    }

    fn params(&self) -> Vec<Param> {
        let face = |key: &str, label: &str| {
            Param::new(
                key,
                label,
                "A flat face of the corner the plate sits in.",
                ParamKind::Select {
                    entity: EntityKind::Face,
                    faces_too: false,
                },
            )
        };
        let length = |key: &str, label: &str, help: &str, default: &str| {
            Param::new(
                key,
                label,
                help,
                ParamKind::Length {
                    default: default.to_owned(),
                },
            )
        };
        vec![
            face("first", "First face"),
            face("second", "Second face"),
            length(
                "distance",
                "Distance 1",
                "The leg along the first face.",
                "40 mm",
            ),
            length(
                "distance2",
                "Distance 2",
                "The leg along the second face.",
                "40 mm",
            ),
            length("thickness", "Thickness", "How thick the plate is.", "5 mm"),
            Param::new(
                "position",
                "Position",
                "Where the plate stands along the corner.",
                ParamKind::Choice {
                    options: POSITIONS.iter().map(|w| (*w).to_owned()).collect(),
                    default: POSITIONS[0].to_owned(),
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
        let mut legs = [0.0; 2];
        for (leg, text) in legs.iter_mut().zip(&d.legs) {
            *leg = api.length(text)?;
        }
        let thickness = api.length(&d.thickness)?;
        if legs.iter().chain([&thickness]).any(|v| *v <= 0.0) {
            return Err(FeatureError::invalid(
                "the distances and the thickness must be more than zero",
            ));
        }
        let first = resolve_face(api, &d.faces[0], "first")?;
        let second = resolve_face(api, &d.faces[1], "second")?;
        let planes = [api.plane_of(first)?, api.plane_of(second)?];
        let rims = [api.face_rim(first)?, api.face_rim(second)?];
        let [n1, n2] = [planes[0].normal, planes[1].normal];
        let parallel = || FeatureError::invalid("second: the two faces are parallel");
        let mut u = unit(cross(n1, n2)).ok_or_else(parallel)?;
        // One way along the corner whatever order the faces were picked in.
        if [u[2], u[1], u[0]]
            .into_iter()
            .find(|c| c.abs() > 1e-9)
            .is_some_and(|c| c < 0.0)
        {
            u = scale(u, -1.0);
        }
        let (a, b) = (stretch(&rims[0], u), stretch(&rims[1], u));
        let (low, high) = (a.0.max(b.0), a.1.min(b.1));
        if high - low < thickness - 1e-9 {
            return Err(FeatureError::invalid(
                "the faces do not share a stretch of corner as wide as the plate",
            ));
        }
        let (at, from) = match d.position.as_str() {
            "start" => (low, 0.0),
            "end" => (high, -thickness),
            _ => ((low + high) / 2.0, -thickness / 2.0),
        };
        // The point of the two planes' common line at `at` along it.
        let cos = dot(n1, n2);
        let [h1, h2] = [0, 1].map(|i| dot(planes[i].origin, planes[i].normal));
        let det = 1.0 - cos * cos;
        let base = add(
            scale(n1, (h1 - h2 * cos) / det),
            scale(n2, (h2 - h1 * cos) / det),
        );
        let corner = add(base, scale(u, at - dot(base, u)));
        // Along each face, away from the other one.
        let a1 = unit(sub(n2, scale(n1, cos))).ok_or_else(parallel)?;
        let a2 = unit(sub(n1, scale(n2, cos))).ok_or_else(parallel)?;
        let plane = Plane::new(corner, a1, u).ok_or_else(broken)?;
        let flat = |p: P3| -> P2 { [dot(p, plane.x), dot(p, plane.y())] };
        let mut points = [
            [0.0, 0.0],
            flat(scale(a1, legs[0])),
            flat(scale(a2, legs[1])),
        ];
        if points[1][0] * points[2][1] - points[1][1] * points[2][0] < 0.0 {
            points.swap(1, 2);
        }
        let segments = (0..3)
            .map(|k| {
                Ok(Segment {
                    entity: EntityId::parse(&format!("e_gx{k}")).map_err(|_| broken())?,
                    path: Path::Line {
                        from: points[k],
                        to: points[(k + 1) % 3],
                    },
                })
            })
            .collect::<Result<Vec<_>, FeatureError>>()?;
        let region = Region {
            outer: Loop { segments },
            holes: Vec::new(),
            depth: 0,
        };
        let extent = Extent {
            from,
            to: from + thickness,
        };
        for body in api.extrude(&drawing(feature, plane), &[region], extent)? {
            api.add_body(body)?;
        }
        Ok(())
    }
}
