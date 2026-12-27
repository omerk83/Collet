//! `builtin/end_cap`: a plate that closes the end of a tube (SolidWorks' End Cap).
//!
//! ```json
//! {"faces": [{"face": "f_m/side/e_a1xstart"}], "thickness": "3 mm"}
//! ```
//!
//! - `faces` are end faces, each one flat face bounded by lines and arcs.
//! - The plate has the face's outer outline and stands outward from it by `thickness`, as a
//!   body of its own.
//!
//! Its faces are named `cap-start`, `cap-end` and `side/e_c<n>x<k>`, `n` counting the
//! `faces` from 0 and `k` the edges of the outline by their direction from its centre.

use collet_core::EntityId;
use collet_doc::{EntityKind, Feature, Object, Selection};
use collet_rebuild::{
    Extent, FaceRim, FeatureError, FeatureKind, ModelShape, ModelingApi, P2, Param, ParamKind,
    Plane,
};
use collet_sketch::{Loop, Path, Region, Segment};

use super::member::{broken, dot, drawing, sub};
use super::{face_list, require_end, resolve_face};
use crate::fields::{expression, only, ordered};

const KEYS: [&str; 2] = ["faces", "thickness"];
const SAME: f64 = 1e-6;

/// The end cap feature.
#[derive(Debug, Clone, Copy, Default)]
pub struct EndCap;

fn read(definition: &Object) -> Result<(Vec<Selection>, String), String> {
    only(definition, &KEYS, "")?;
    Ok((
        face_list(definition, "faces")?,
        expression(definition, "thickness")?,
    ))
}

/// A flat face's outline as a loop in `plane`, counter-clockwise, starting at the edge
/// whose middle lies first round the centre.
fn outline(rim: &FaceRim, plane: &Plane) -> Result<Vec<Path>, FeatureError> {
    let flat = |p: [f64; 3]| -> P2 {
        let d = sub(p, plane.origin);
        [dot(d, plane.x), dot(d, plane.y())]
    };
    let unsupported =
        || FeatureError::invalid("faces: an end cap needs a square end bounded by lines and arcs");
    let mut pieces = Vec::with_capacity(rim.edges.len());
    for edge in &rim.edges {
        pieces.push(match *edge {
            ModelShape::Line { from, to } => Path::Line {
                from: flat(from),
                to: flat(to),
            },
            ModelShape::Arc {
                center,
                axis,
                from,
                to,
            } => Path::Arc {
                center: flat(center),
                from: flat(from),
                to: flat(to),
                ccw: dot(axis, plane.normal) > 0.0,
            },
            ModelShape::Circle { center, radius, .. } => Path::Circle {
                center: flat(center),
                radius,
            },
            ModelShape::Point(_) | ModelShape::Other => return Err(unsupported()),
        });
    }
    if let [circle @ Path::Circle { .. }] = &pieces[..] {
        return Ok(vec![circle.clone()]);
    }
    let ends = |path: &Path| match *path {
        Path::Line { from, to } | Path::Arc { from, to, .. } => Some((from, to)),
        _ => None,
    };
    let near = |a: P2, b: P2| (a[0] - b[0]).hypot(a[1] - b[1]) < SAME;
    let turned = |path: Path| match path {
        Path::Line { from, to } => Path::Line { from: to, to: from },
        Path::Arc {
            center,
            from,
            to,
            ccw,
        } => Path::Arc {
            center,
            from: to,
            to: from,
            ccw: !ccw,
        },
        other => other,
    };
    let mut chain = vec![pieces.pop().ok_or_else(unsupported)?];
    while !pieces.is_empty() {
        let at = chain.last().and_then(ends).ok_or_else(unsupported)?.1;
        let next = pieces
            .iter()
            .position(|p| ends(p).is_some_and(|(a, b)| near(a, at) || near(b, at)))
            .ok_or_else(unsupported)?;
        let piece = pieces.remove(next);
        let forward = ends(&piece).is_some_and(|(a, _)| near(a, at));
        chain.push(if forward { piece } else { turned(piece) });
    }
    // Twice the area of the polygon through the ends, plus what each arc bulges beyond it.
    let area: f64 = chain
        .iter()
        .filter_map(|p| {
            let (a, b) = ends(p)?;
            let chord = a[0] * b[1] - b[0] * a[1];
            let bulge = match *p {
                Path::Arc { center, ccw, .. } => {
                    let angle = |q: P2| (q[1] - center[1]).atan2(q[0] - center[0]);
                    let turn = std::f64::consts::TAU;
                    let sweep = if ccw {
                        (angle(b) - angle(a)).rem_euclid(turn)
                    } else {
                        -(angle(a) - angle(b)).rem_euclid(turn)
                    };
                    let r = (a[0] - center[0]).hypot(a[1] - center[1]);
                    r * r * (sweep - sweep.sin())
                }
                _ => 0.0,
            };
            Some(chord + bulge)
        })
        .sum();
    if area < 0.0 {
        chain = chain.into_iter().rev().map(turned).collect();
    }
    // Where the loop starts decides the sides' names, so geometry decides it.
    let count = chain.len() as f64;
    let centre = chain.iter().filter_map(ends).fold([0.0, 0.0], |c, (a, _)| {
        [c[0] + a[0] / count, c[1] + a[1] / count]
    });
    let bearing = |p: &Path| {
        ends(p).map_or(0.0, |(a, b)| {
            let m = [
                (a[0] + b[0]) / 2.0 - centre[0],
                (a[1] + b[1]) / 2.0 - centre[1],
            ];
            m[1].atan2(m[0]) + 1e-9
        })
    };
    let first = (0..chain.len())
        .min_by(|a, b| bearing(&chain[*a]).total_cmp(&bearing(&chain[*b])))
        .unwrap_or(0);
    chain.rotate_left(first);
    Ok(chain)
}

impl FeatureKind for EndCap {
    fn type_name(&self) -> &str {
        "builtin/end_cap"
    }

    fn label(&self) -> &str {
        "End cap"
    }

    fn params(&self) -> Vec<Param> {
        vec![
            Param::new(
                "faces",
                "End faces",
                "The square ends of tubes to close.",
                ParamKind::Select {
                    entity: EntityKind::Face,
                    faces_too: false,
                },
            ),
            Param::new(
                "thickness",
                "Thickness",
                "How thick the plate is; it stands outward from the end.",
                ParamKind::Length {
                    default: "3 mm".to_owned(),
                },
            ),
        ]
    }

    fn check(&self, definition: Object) -> Result<Object, String> {
        read(&definition)?;
        Ok(ordered(definition, &KEYS))
    }

    fn build(&self, feature: &Feature, api: &mut dyn ModelingApi) -> Result<(), FeatureError> {
        let (faces, thickness) = read(&feature.definition).map_err(FeatureError::invalid)?;
        let thickness = api.length(&thickness)?;
        if thickness <= 0.0 {
            return Err(FeatureError::invalid("thickness: must be more than zero"));
        }
        for (n, selection) in faces.iter().enumerate() {
            let face = resolve_face(api, selection, "faces")?;
            require_end(api, face, "faces")?;
            let plane = api.plane_of(face)?;
            let rim = api.face_rim(face)?;
            let segments = outline(&rim, &plane)?
                .into_iter()
                .enumerate()
                .map(|(k, path)| {
                    let entity = EntityId::parse(&format!("e_c{n}x{k}")).map_err(|_| broken())?;
                    Ok(Segment { entity, path })
                })
                .collect::<Result<Vec<_>, FeatureError>>()?;
            let region = Region {
                outer: Loop { segments },
                holes: Vec::new(),
                depth: 0,
            };
            // The plane's origin may not lie on the face's plane exactly where the face is,
            // but it lies on that plane, so the extrude starts at the face.
            let extent = Extent {
                from: 0.0,
                to: thickness,
            };
            for body in api.extrude(&drawing(feature, plane), &[region], extent)? {
                api.add_body(body)?;
            }
        }
        Ok(())
    }
}
