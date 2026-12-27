//! `builtin/structural_member`: a profile run along the straight lines of a sketch
//! (SolidWorks' Structural Member).
//!
//! ```json
//! {"path": {"sketch": "f_a"}, "size": "SHS 40x40x3", "corner": "miter"}
//! ```
//!
//! - `path` is a sketch; each of its straight lines becomes one body, in the order drawn.
//!   `lines` (a list of entity ids) takes only some of them. See ADR-0071.
//! - `size` is a designation of the profile library, centred on the line. Its height stands
//!   square to the sketch and its width lies in it; `rotation` turns it about the line.
//! - `corner`, where exactly two lines end at one point: `miter` (both cut on the bisector),
//!   `butt1` (the line drawn first runs through, the other stops against it), `butt2` (the
//!   other way round) or `none` (both cut square at the point).
//!
//! Faces are named after the line: `side/e_<line>x<n>` for the sides, `side/e_<line>xstart`
//! and `...xend` for the two ends.

use collet_core::EntityId;
use collet_doc::{Feature, Object};
use collet_rebuild::{
    BodyRef, BoolOp, Extent, FeatureError, FeatureKind, Freedom, ModelingApi, P3, Param, ParamKind,
    Plane, Segment3, Sketch,
};
use collet_sketch::{Loop, Path, Region, Segment};
use serde_json::Value;

use super::profiles::{SIZES, Section, named_loop, section, support};
use crate::fields::{choice, only, ordered};
use crate::sheet::or_default;
use crate::sweep::sketch_at;

const KEYS: [&str; 5] = ["path", "lines", "size", "corner", "rotation"];
const CORNERS: [&str; 4] = ["miter", "butt1", "butt2", "none"];
const DEFAULT_SIZE: &str = "SHS 40x40x3";
/// Two ends within this are one point, mm.
const SAME: f64 = 1e-6;
/// The sharpest corner that is cut, between the two members.
const SHARPEST: f64 = 5.0;

/// The structural member feature's type.
pub const MEMBER_TYPE: &str = "builtin/structural_member";

/// The designation a member feature's definition asks for.
pub fn member_size(definition: &Object) -> &str {
    let size = definition.get("size").and_then(Value::as_str);
    size.unwrap_or(DEFAULT_SIZE)
}

/// The structural member feature.
#[derive(Debug, Clone, Copy, Default)]
pub struct StructuralMember;

struct Definition {
    lines: Option<Vec<EntityId>>,
    size: String,
    corner: String,
    rotation: String,
}

fn read(definition: &Object) -> Result<Definition, String> {
    only(definition, &KEYS, "")?;
    sketch_at(definition, "path")?;
    let lines = match definition.get("lines") {
        None | Some(Value::Null) => None,
        Some(Value::Array(list)) if !list.is_empty() => Some(
            list.iter()
                .map(|item| {
                    let text = item.as_str().ok_or("lines: expected entity ids")?;
                    EntityId::parse(text).map_err(|e| format!("lines: {e}"))
                })
                .collect::<Result<Vec<_>, String>>()?,
        ),
        Some(_) => return Err("lines: expected a list of the sketch's line ids".to_owned()),
    };
    let size = choice(definition, "size", SIZES, DEFAULT_SIZE)?.to_owned();
    Ok(Definition {
        lines,
        size,
        corner: choice(definition, "corner", &CORNERS, CORNERS[0])?.to_owned(),
        rotation: or_default(definition, "rotation", "0 deg")?,
    })
}

pub(super) fn add(a: P3, b: P3) -> P3 {
    std::array::from_fn(|k| a[k] + b[k])
}

pub(super) fn sub(a: P3, b: P3) -> P3 {
    std::array::from_fn(|k| a[k] - b[k])
}

pub(super) fn scale(a: P3, s: f64) -> P3 {
    a.map(|v| v * s)
}

pub(super) fn dot(a: P3, b: P3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(super) fn cross(a: P3, b: P3) -> P3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub(super) fn unit(a: P3) -> Option<P3> {
    let len = dot(a, a).sqrt();
    (len > 1e-9).then(|| scale(a, 1.0 / len))
}

/// One member before it is built.
struct Member {
    segment: Segment3,
    /// Along the line, from its start to its end.
    along: P3,
    length: f64,
    /// The profile's `x` and `y` in space.
    x: P3,
    y: P3,
}

impl Member {
    fn new(segment: Segment3, rotation: f64) -> Option<Member> {
        let run = sub(segment.to, segment.from);
        let along = unit(run)?;
        let x0 = unit(cross(segment.up, along))
            .or_else(|| unit(cross([0.0, 0.0, 1.0], along)))
            .or_else(|| unit(cross([1.0, 0.0, 0.0], along)))?;
        let y0 = cross(along, x0);
        let (sin, cos) = rotation.sin_cos();
        Some(Member {
            length: dot(run, along),
            x: add(scale(x0, cos), scale(y0, sin)),
            y: add(scale(y0, cos), scale(x0, -sin)),
            segment,
            along,
        })
    }

    /// The point at end 0 (the start) or 1.
    fn end(&self, end: usize) -> P3 {
        [self.segment.from, self.segment.to][end]
    }

    /// From end `end` into the member.
    fn inward(&self, end: usize) -> P3 {
        scale(self.along, [1.0, -1.0][end])
    }

    /// How far the cross-section reaches from the line towards `v`.
    fn reach(&self, section: &Section, v: P3) -> f64 {
        support(&section.outer, [dot(v, self.x), dot(v, self.y)])
    }
}

/// How one end is cut: the member keeps what lies beyond `offset` along `keep`, measured
/// from the end of its line.
#[derive(Clone, Copy)]
struct Cut {
    keep: P3,
    offset: f64,
}

/// The cut of every member's two ends.
fn corners(
    members: &[Member],
    section: &Section,
    corner: &str,
    api: &mut dyn ModelingApi,
) -> Result<Vec<[Cut; 2]>, FeatureError> {
    let mut cuts: Vec<[Cut; 2]> = members
        .iter()
        .map(|m| {
            [0, 1].map(|end| Cut {
                keep: m.inward(end),
                offset: 0.0,
            })
        })
        .collect();
    let ends: Vec<(usize, usize)> = (0..members.len()).flat_map(|i| [(i, 0), (i, 1)]).collect();
    let mut done = vec![false; ends.len()];
    let mut crowded = false;
    for first in 0..ends.len() {
        if done[first] {
            continue;
        }
        let node = members[ends[first].0].end(ends[first].1);
        let here: Vec<usize> = (first..ends.len())
            .filter(|&k| {
                let d = sub(members[ends[k].0].end(ends[k].1), node);
                dot(d, d).sqrt() < SAME
            })
            .collect();
        for &k in &here {
            done[k] = true;
        }
        if here.len() > 2 {
            crowded = true;
            continue;
        }
        let [a, b] = here[..] else { continue };
        if corner == "none" {
            continue;
        }
        let ((i, ei), (j, ej)) = (ends[a], ends[b]);
        let (di, dj) = (members[i].inward(ei), members[j].inward(ej));
        let cos = dot(di, dj);
        if cos < -1.0 + 1e-9 {
            // One line carries on from the other: both end square.
            continue;
        }
        if cos > SHARPEST.to_radians().cos() {
            return Err(FeatureError::invalid(format!(
                "path: `{}` and `{}` meet at less than {SHARPEST} degrees",
                members[i].segment.entity, members[j].segment.entity
            )));
        }
        let degenerate = || FeatureError::invalid("path: two lines lie on each other");
        if corner == "miter" {
            let n = unit(sub(di, dj)).ok_or_else(degenerate)?;
            cuts[i][ei] = Cut {
                keep: n,
                offset: 0.0,
            };
            cuts[j][ej] = Cut {
                keep: scale(n, -1.0),
                offset: 0.0,
            };
        } else {
            // `i` was drawn first.
            let ((t, et, dt), (o, eo, d_o)) = if corner == "butt1" {
                ((i, ei, di), (j, ej, dj))
            } else {
                ((j, ej, dj), (i, ei, di))
            };
            // Square to the other member's line, towards the through member's side.
            let n = unit(sub(dt, scale(d_o, cos))).ok_or_else(degenerate)?;
            let m = unit(sub(d_o, scale(dt, cos))).ok_or_else(degenerate)?;
            cuts[t][et] = Cut {
                keep: n,
                offset: -members[o].reach(section, scale(n, -1.0)),
            };
            cuts[o][eo] = Cut {
                keep: m,
                offset: members[t].reach(section, m),
            };
        }
    }
    if crowded {
        api.warn(
            "path: more than two lines end at one point; those members are cut square and \
             overlap"
                .to_owned(),
        );
    }
    Ok(cuts)
}

/// A stem for the names of one line's faces, short enough to take a suffix.
fn stem(entity: &EntityId) -> String {
    let suffix = entity.as_str().trim_start_matches("e_");
    if suffix.len() <= 24 {
        return suffix.to_owned();
    }
    // FNV-1a: stable across builds, unlike the standard hasher.
    let hash = suffix.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("{}{hash:016x}", &suffix[..8])
}

pub(super) fn drawing(feature: &Feature, plane: Plane) -> Sketch {
    Sketch {
        feature: feature.id.clone(),
        plane,
        entities: Vec::new(),
        freedom: Freedom::default(),
        space: None,
    }
}

pub(super) fn broken() -> FeatureError {
    FeatureError::kernel("the profile could not be placed")
}

/// The member of one line, cut at both ends, as a body of the part.
fn build_member(
    feature: &Feature,
    member: &Member,
    section: &Section,
    cuts: [Cut; 2],
    api: &mut dyn ModelingApi,
) -> Result<(), FeatureError> {
    let name = stem(&member.segment.entity);
    // How far a cross-section reaches from the line at most.
    let radius = [[1.0, 0.0], [0.0, 1.0], [-1.0, 0.0], [0.0, -1.0]]
        .map(|v| support(&section.outer, v))
        .into_iter()
        .fold(0.0, f64::max)
        * std::f64::consts::SQRT_2;
    let past = [0, 1].map(|end| {
        let cut = cuts[end];
        (radius + cut.offset.abs()) / dot(cut.keep, member.inward(end)) + 1.0
    });

    let mut count = 0;
    let outer = named_loop(&section.outer, &name, &mut count).ok_or_else(broken)?;
    let holes = section
        .holes
        .iter()
        .map(|hole| named_loop(hole, &name, &mut count))
        .collect::<Option<Vec<Loop>>>()
        .ok_or_else(broken)?;
    let region = Region {
        outer,
        holes,
        depth: 0,
    };
    let origin = sub(member.end(0), scale(member.along, past[0]));
    let plane = Plane::new(origin, member.x, member.along).ok_or_else(broken)?;
    let extent = Extent {
        from: 0.0,
        to: member.length + past[0] + past[1],
    };
    let made = api.extrude(&drawing(feature, plane), &[region], extent)?;
    let [mut body]: [BodyRef; 1] = made[..].try_into().map_err(|_| broken())?;
    api.add_body(body)?;

    for (end, suffix) in [(0, "start"), (1, "end")] {
        let cut = cuts[end];
        let size = 4.0 * (radius + cut.offset.abs()) / dot(cut.keep, member.inward(end)) + 10.0;
        let at = add(member.end(end), scale(cut.keep, cut.offset));
        let across = unit(cross(cut.keep, member.segment.up))
            .or_else(|| unit(cross(cut.keep, [0.0, 0.0, 1.0])))
            .or_else(|| unit(cross(cut.keep, [1.0, 0.0, 0.0])))
            .ok_or_else(broken)?;
        // A block behind the cut face, which is its side on the line `x = 0`.
        let plane = Plane::new(at, cut.keep, across).ok_or_else(broken)?;
        let points = [[-size, -size], [0.0, -size], [0.0, size], [-size, size]];
        let segments = (0..4)
            .map(|k| {
                let side = if k == 1 {
                    format!("e_{name}x{suffix}")
                } else {
                    format!("e_{name}x{suffix}{k}")
                };
                Ok(Segment {
                    entity: EntityId::parse(&side).map_err(|_| broken())?,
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
        let left = api.boolean(BoolOp::Subtract, body, &tool)?;
        let [one] = left[..] else {
            return Err(FeatureError::invalid(format!(
                "path: `{}` is too short for its profile and corners",
                member.segment.entity
            )));
        };
        body = one;
    }
    Ok(())
}

impl FeatureKind for StructuralMember {
    fn type_name(&self) -> &str {
        MEMBER_TYPE
    }

    fn label(&self) -> &str {
        "Structural member"
    }

    fn params(&self) -> Vec<Param> {
        let pick = |key: &str, label: &str, help: &str, list: &[&str], default: &str| {
            Param::new(
                key,
                label,
                help,
                ParamKind::Choice {
                    options: list.iter().map(|w| (*w).to_owned()).collect(),
                    default: default.to_owned(),
                },
            )
            .optional()
        };
        vec![
            Param::new(
                "path",
                "Path sketch",
                "A sketch whose straight lines the members follow, one body each.",
                ParamKind::Profile,
            ),
            pick(
                "size",
                "Size",
                "The profile: square and rectangular tube, round tube, angle, channel, flat.",
                SIZES,
                DEFAULT_SIZE,
            ),
            pick(
                "corner",
                "Corner treatment",
                "Miter, or one member running through (the first or the second line drawn).",
                &CORNERS,
                CORNERS[0],
            ),
            Param::new(
                "rotation",
                "Rotation",
                "How far the profile turns about its line.",
                ParamKind::Angle {
                    default: "0 deg".to_owned(),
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
        let d = &feature.definition;
        let definition = read(d).map_err(FeatureError::invalid)?;
        let path = sketch_at(d, "path").map_err(FeatureError::invalid)?;
        let mut segments = api.sketch(&path)?.segments();
        if let Some(chosen) = &definition.lines {
            if let Some(missing) = chosen
                .iter()
                .find(|id| !segments.iter().any(|s| &s.entity == *id))
            {
                return Err(FeatureError::lost(format!(
                    "lines: the sketch has no straight line `{missing}`"
                )));
            }
            segments.retain(|s| chosen.contains(&s.entity));
        }
        if segments.is_empty() {
            return Err(FeatureError::invalid(
                "path: the sketch has no straight lines",
            ));
        }
        let section = section(&definition.size).ok_or_else(broken)?;
        let rotation = api.angle(&definition.rotation)?;
        let members = segments
            .into_iter()
            .map(|s| Member::new(s, rotation).ok_or_else(broken))
            .collect::<Result<Vec<_>, _>>()?;
        let cuts = corners(&members, &section, &definition.corner, api)?;
        for (member, cuts) in members.iter().zip(cuts) {
            build_member(feature, member, &section, cuts, api)?;
        }
        Ok(())
    }
}
