//! `builtin/trim_member`: cuts or lengthens the ends of members to a face (SolidWorks'
//! Trim/Extend).
//!
//! ```json
//! {"ends": [{"face": "f_m/side/e_a2xstart"}], "to": [{"face": "f_m/side/e_a1x3"}]}
//! ```
//!
//! - `ends` are the end faces of the members to change, each one face.
//! - `to` is one flat face: the end is moved along its member until it meets that face's
//!   plane, whether that lengthens or shortens the member. The part of the member on the
//!   side of its centre stays.
//!
//! The new end face of a member keeps the line's name, `side/e_<line>xstart` or `xend`, now
//! under this feature; another face used as an end is named `side/e_t<n>x`, `n` counting the
//! `ends` from 0.

use collet_core::EntityId;
use collet_doc::{EntityKind, Feature, Object, Selection};
use collet_rebuild::{
    BoolOp, Extent, FeatureError, FeatureKind, ModelingApi, Param, ParamKind, Plane,
};
use collet_sketch::{Loop, Path, Region, Segment};

use super::member::{add, broken, cross, dot, drawing, scale, sub, unit};
use super::{face_list, one_face, require_end, resolve_face};
use crate::fields::{only, ordered};

const KEYS: [&str; 2] = ["ends", "to"];
/// The least cosine between an end's normal and the face's: flatter than this and the face
/// runs along the member.
const ACROSS: f64 = 0.1;

/// The trim/extend feature.
#[derive(Debug, Clone, Copy, Default)]
pub struct TrimExtend;

fn read(definition: &Object) -> Result<(Vec<Selection>, Selection), String> {
    only(definition, &KEYS, "")?;
    Ok((face_list(definition, "ends")?, one_face(definition, "to")?))
}

impl FeatureKind for TrimExtend {
    fn type_name(&self) -> &str {
        "builtin/trim_member"
    }

    fn label(&self) -> &str {
        "Trim/Extend"
    }

    fn params(&self) -> Vec<Param> {
        let faces = ParamKind::Select {
            entity: EntityKind::Face,
            faces_too: false,
        };
        vec![
            Param::new(
                "ends",
                "Ends",
                "The end faces of the members to shorten or lengthen.",
                faces.clone(),
            ),
            Param::new(
                "to",
                "Up to face",
                "A flat face: each end is moved along its member until it meets it.",
                faces,
            ),
        ]
    }

    fn check(&self, definition: Object) -> Result<Object, String> {
        read(&definition)?;
        Ok(ordered(definition, &KEYS))
    }

    fn build(&self, feature: &Feature, api: &mut dyn ModelingApi) -> Result<(), FeatureError> {
        let (ends, to) = read(&feature.definition).map_err(FeatureError::invalid)?;
        let boundary = resolve_face(api, &to, "to")?;
        let target = api.plane_of(boundary)?;
        let mut taken: Vec<EntityId> = Vec::new();
        for (n, selection) in ends.iter().enumerate() {
            let end = resolve_face(api, selection, "ends")?;
            require_end(api, end, "ends")?;
            let body = end.0;
            // A member's end face keeps its line's name (`e_<line>xstart`), so what reads
            // members by their faces still finds the end.
            let kept = api.face_rim(end)?.drawn.filter(|e| {
                (e.as_str().ends_with("xstart") || e.as_str().ends_with("xend"))
                    && !taken.contains(e)
            });
            let cut = match kept {
                Some(entity) => entity,
                None => EntityId::parse(&format!("e_t{n}x")).map_err(|_| broken())?,
            };
            taken.push(cut.clone());
            let normal = api.plane_of(end)?.normal;
            if dot(normal, target.normal).abs() < ACROSS {
                return Err(FeatureError::invalid(
                    "to: the face runs along a member, so its end never meets it",
                ));
            }
            let place = api
                .bodies()
                .iter()
                .position(|b| *b == body)
                .ok_or_else(broken)?;
            let centre = api.centre(body).ok_or_else(broken)?;
            let side = dot(sub(centre, target.origin), target.normal);
            if side.abs() < 1e-6 {
                return Err(FeatureError::invalid(
                    "to: the face passes through the middle of a member",
                ));
            }
            // From the member's side of the plane to the other.
            let away = scale(target.normal, -side.signum());
            let (low, high) = api.part_bounds().ok_or_else(broken)?;
            let span = dot(sub(high, low), sub(high, low)).sqrt();
            // Long enough to reach the plane however slanted, then cut back to it.
            let reach = (side.abs() + span) / dot(normal, target.normal).abs();
            api.offset_faces(&[end], reach)?;
            let grown = *api.bodies().get(place).ok_or_else(broken)?;

            let size = 4.0 * (reach + span) + 10.0;
            let foot = add(centre, scale(target.normal, -side));
            let across = unit(cross(away, [0.0, 0.0, 1.0]))
                .or_else(|| unit(cross(away, [1.0, 0.0, 0.0])))
                .ok_or_else(broken)?;
            // A block beyond the plane; its side on `x = 0` becomes the new end face.
            let plane = Plane::new(foot, away, across).ok_or_else(broken)?;
            let points = [[0.0, -size], [size, -size], [size, size], [0.0, size]];
            let segments = (0..4)
                .map(|k| {
                    Ok(Segment {
                        entity: if k == 3 {
                            cut.clone()
                        } else {
                            EntityId::parse(&format!("e_t{n}x{k}")).map_err(|_| broken())?
                        },
                        path: Path::Line {
                            from: points[k],
                            to: points[(k + 1) % 4],
                        },
                    })
                })
                .collect::<Result<Vec<_>, FeatureError>>()?;
            let block = Region {
                outer: Loop { segments },
                holes: Vec::new(),
                depth: 0,
            };
            let through = Extent {
                from: -size,
                to: size,
            };
            let tool = api.extrude(&drawing(feature, plane), &[block], through)?;
            let left = api.boolean(BoolOp::Subtract, grown, &tool)?;
            if left.len() != 1 {
                return Err(FeatureError::invalid(
                    "to: trimming at this face does not leave one piece of the member",
                ));
            }
        }
        Ok(())
    }
}
