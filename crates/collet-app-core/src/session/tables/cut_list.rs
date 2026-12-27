//! The cut list of a welded frame (SolidWorks' weldment cut list): what to saw, how long and
//! at what angles.
//!
//! It is read from the built bodies, not from the features' inputs, so that whatever cut a
//! member later (a trim, a corner) is in its length. A member's ends are the faces named
//! `side/e_<line>xstart` and `...xend`; its cross-section is placed from its side faces.

use collet_core::{FeatureId, Unit};
use collet_doc::{Feature, Source, TopoName};
use collet_drawing::{angle, length};
use collet_features::{MEMBER_TYPE, flat_sides, member_size, section_reach};
use collet_kernel_api::Surface;
use collet_kernel_api::geom::{P3, V3, cross, dot, scale, sub, unit};
use collet_rebuild::{Body, BodyKey};

/// The headings of a cut list.
pub(super) const COLUMNS: [&str; 6] = [
    "ITEM NO.",
    "QTY.",
    "DESCRIPTION",
    "LENGTH",
    "ANGLE1",
    "ANGLE2",
];

/// One member as sawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Sawn {
    /// The longest length, along the member, millimetres.
    pub length: f64,
    /// The angle of each end from a square cut, degrees, the smaller first.
    pub angles: [f64; 2],
}

/// A cut list made: its rows and the item number of every body listed.
#[derive(Debug, Default)]
pub(super) struct CutList {
    pub rows: Vec<Vec<String>>,
    pub items: Vec<(BodyKey, String)>,
    /// What could not be measured.
    pub problem: Option<String>,
}

/// The entity of a member's profile that a face came from, and the feature that named it.
fn profile_source(name: &TopoName) -> Option<(&FeatureId, &str)> {
    name.sources.iter().find_map(|s| match s {
        Source::SketchEntity(id) => Some((&name.feature, id.as_str())),
        Source::Face(inner) => profile_source(inner),
        _ => None,
    })
}

/// A face of a member: the line's stem, what follows it (`start`, `end` or a segment number)
/// and the surface. An end a later feature cut keeps its entity under that feature's name.
struct Side<'a> {
    feature: &'a FeatureId,
    stem: &'a str,
    suffix: &'a str,
    surface: Surface,
}

impl Side<'_> {
    fn is_end(&self) -> bool {
        self.suffix == "start" || self.suffix == "end"
    }
}

fn sides(body: &Body) -> Vec<Side<'_>> {
    body.names
        .face_ids()
        .filter_map(|id| {
            let (feature, entity) = profile_source(body.names.face_name(id)?)?;
            let (stem, suffix) = entity.strip_prefix("e_")?.rsplit_once('x')?;
            Some(Side {
                feature,
                stem,
                suffix,
                surface: body.topology.face(id)?.surface,
            })
        })
        .collect()
}

/// Where a member's section stands: a point of its line, the profile's `x` and `y`, and the
/// direction of the line.
struct Frame {
    centre: P3,
    x: V3,
    y: V3,
    along: V3,
}

fn combine(a: V3, s: f64, b: V3, t: f64) -> V3 {
    std::array::from_fn(|k| a[k] * s + b[k] * t)
}

/// A round tube from its outer cylinder.
fn round_frame(sides: &[Side<'_>]) -> Option<Frame> {
    let (centre, along, _) = sides
        .iter()
        .filter_map(|s| match s.surface {
            Surface::Cylinder {
                origin,
                axis,
                radius,
            } => Some((origin, axis, radius)),
            _ => None,
        })
        .max_by(|a, b| a.2.total_cmp(&b.2))?;
    let along = unit(along)?;
    let x = unit(cross([0.0, 0.0, 1.0], along)).or_else(|| unit(cross([1.0, 0.0, 0.0], along)))?;
    Some(Frame {
        centre,
        x,
        y: cross(along, x),
        along,
    })
}

/// Any other section from two of its flat sides that are not parallel.
fn flat_frame(sides: &[Side<'_>], designation: &str) -> Option<Frame> {
    let flats = flat_sides(designation);
    // (normal in space, point, normal in the profile, offset)
    let found: Vec<(V3, P3, [f64; 2], f64)> = sides
        .iter()
        .filter_map(|s| {
            let n: usize = s.suffix.parse().ok()?;
            let (_, m, d) = flats.iter().find(|f| f.0 == n)?;
            match s.surface {
                Surface::Plane { origin, normal } => Some((normal, origin, *m, *d)),
                _ => None,
            }
        })
        .collect();
    let (a, b) = found.iter().enumerate().find_map(|(i, a)| {
        let across = |b: &&(V3, P3, [f64; 2], f64)| (a.2[0] * b.2[1] - a.2[1] * b.2[0]).abs() > 0.5;
        found[i + 1..].iter().find(across).map(|b| (a, b))
    })?;
    let ((n1, p1, m1, d1), (n2, p2, m2, d2)) = (*a, *b);
    let det = m1[0] * m2[1] - m1[1] * m2[0];
    // n = m[0] x + m[1] y, twice.
    let x = unit(combine(n1, m2[1] / det, n2, -m1[1] / det))?;
    let y = unit(combine(n2, m1[0] / det, n1, -m2[0] / det))?;
    // The point u x + v y that both faces are `d` from.
    let (r1, r2) = (dot(n1, p1) - d1, dot(n2, p2) - d2);
    let u = (r1 * m2[1] - r2 * m1[1]) / det;
    let v = (m1[0] * r2 - m2[0] * r1) / det;
    Some(Frame {
        centre: combine(x, u, y, v),
        x,
        y,
        along: unit(cross(x, y))?,
    })
}

/// How long the member of `body` is and how its ends are cut. `None` if the body no longer
/// shows enough of its section.
fn measure(sides: &[Side<'_>], designation: &str) -> Option<Sawn> {
    let mut frame = if designation.starts_with("CHS ") {
        round_frame(sides)?
    } else {
        flat_frame(sides, designation)?
    };
    let planes = |suffix: &'static str| {
        sides
            .iter()
            .filter(move |s| s.suffix == suffix)
            .filter_map(|s| match s.surface {
                Surface::Plane { origin, normal } => Some((normal, origin)),
                _ => None,
            })
    };
    // A start face looks against the line.
    let first = planes("start")
        .map(|(n, _)| dot(n, frame.along))
        .chain(planes("end").map(|(n, _)| -dot(n, frame.along)))
        .find(|d| d.abs() > 1e-9)?;
    if first > 0.0 {
        frame.along = scale(frame.along, -1.0);
    }
    // For each end: how far along the line it reaches, and its angle.
    let end = |way: f64| -> Option<(f64, f64)> {
        let suffix = if way < 0.0 { "start" } else { "end" };
        let mut faces: Vec<(V3, P3)> = planes(suffix).collect();
        if faces.is_empty() {
            // Cut back by something else: any flat face across the line at that end.
            faces = sides
                .iter()
                .filter_map(|s| match s.surface {
                    Surface::Plane { origin, normal } => Some((normal, origin)),
                    _ => None,
                })
                .collect();
        }
        faces
            .into_iter()
            .filter_map(|(n, o)| {
                let n = unit(n)?;
                let across = dot(n, frame.along) * way;
                if across <= 1e-6 {
                    return None;
                }
                // The outline's points stand `x nx + y ny` further towards the normal.
                let back = [-dot(n, frame.x), -dot(n, frame.y)];
                let reach = section_reach(designation, back)?;
                let at = (dot(n, sub(o, frame.centre)) + reach) / across;
                Some((at, across.min(1.0).acos().to_degrees()))
            })
            .max_by(|a, b| a.0.total_cmp(&b.0))
    };
    let (start, end) = (end(-1.0)?, end(1.0)?);
    let mut angles = [start.1, end.1];
    angles.sort_by(f64::total_cmp);
    Some(Sawn {
        length: start.0 + end.0,
        angles,
    })
}

/// The member body listed under a feature name that is not a member.
struct Line {
    description: String,
    sawn: Option<Sawn>,
    /// Tells apart bodies without a length.
    size: f64,
    body: BodyKey,
}

/// Lengths within this and angles within a hundredth of a degree are one item.
const SAME: f64 = 0.01;

fn same(a: &Line, b: &Line) -> bool {
    let sawn = match (a.sawn, b.sawn) {
        (Some(a), Some(b)) => {
            (a.length - b.length).abs() < SAME
                && (0..2).all(|k| (a.angles[k] - b.angles[k]).abs() < SAME)
        }
        (None, None) => (a.size - b.size).abs() < SAME,
        _ => false,
    };
    sawn && a.description == b.description
}

/// The cut list of `bodies`, built from `features`: the members, grouped, then every other
/// body. `None` if no body is a member.
pub(super) fn cut_list<'a>(
    bodies: impl IntoIterator<Item = &'a Body>,
    features: &[std::sync::Arc<Feature>],
    unit: Unit,
) -> Option<CutList> {
    let feature = |id: &FeatureId| features.iter().find(|f| &f.id == id);
    let is_member =
        |id: &FeatureId| feature(id).is_some_and(|f| f.feature_type.as_str() == MEMBER_TYPE);
    let mut lines = Vec::new();
    let mut members = 0;
    let mut unread = 0;
    for body in bodies {
        let mut sides = sides(body);
        // The member most of the faces belong to.
        let count = |s: &Side<'_>| {
            let of = |o: &&Side<'_>| o.stem == s.stem && is_member(o.feature);
            sides.iter().filter(of).count()
        };
        let of = sides
            .iter()
            .filter(|s| is_member(s.feature))
            .max_by_key(|s| count(s))
            .map(|s| (s.feature, s.stem));
        let area: f64 = body.topology.faces.iter().map(|f| f.area).sum();
        let line = match of {
            Some((member, stem)) => {
                members += 1;
                let designation = feature(member).map(|f| member_size(&f.definition))?;
                sides.retain(|s| s.stem == stem && (s.feature == member || s.is_end()));
                let sawn = measure(&sides, designation);
                unread += usize::from(sawn.is_none());
                Line {
                    description: designation.to_owned(),
                    sawn,
                    size: area,
                    body: body.key.clone(),
                }
            }
            None => Line {
                description: feature(&body.key.feature)
                    .map_or_else(|| "Body".to_owned(), |f| f.name.clone()),
                sawn: None,
                size: area,
                body: body.key.clone(),
            },
        };
        lines.push(line);
    }
    if members == 0 {
        return None;
    }
    // Members first, by size and then the longest first.
    lines.sort_by(|a, b| {
        let key = |l: &Line| l.sawn.map_or((0.0, [0.0; 2]), |s| (s.length, s.angles));
        let (a_key, b_key) = (key(a), key(b));
        a.sawn
            .is_none()
            .cmp(&b.sawn.is_none())
            .then_with(|| a.description.cmp(&b.description))
            .then_with(|| b_key.0.total_cmp(&a_key.0))
            .then_with(|| a_key.1[0].total_cmp(&b_key.1[0]))
            .then_with(|| a_key.1[1].total_cmp(&b_key.1[1]))
            .then_with(|| b.size.total_cmp(&a.size))
    });
    let mut groups: Vec<Vec<Line>> = Vec::new();
    for line in lines {
        match groups.iter_mut().find(|g| same(&g[0], &line)) {
            Some(group) => group.push(line),
            None => groups.push(vec![line]),
        }
    }
    let mut out = CutList::default();
    for (n, group) in groups.into_iter().enumerate() {
        let item = (n + 1).to_string();
        let first = &group[0];
        let [long, a, b] = match first.sawn {
            Some(s) => [
                length(s.length, unit, None),
                angle(s.angles[0], None),
                angle(s.angles[1], None),
            ],
            None => Default::default(),
        };
        out.rows.push(vec![
            item.clone(),
            group.len().to_string(),
            first.description.clone(),
            long,
            a,
            b,
        ]);
        out.items
            .extend(group.into_iter().map(|l| (l.body, item.clone())));
    }
    out.problem = (unread > 0).then(|| format!("{unread} member(s) are cut too far to measure"));
    Some(out)
}
