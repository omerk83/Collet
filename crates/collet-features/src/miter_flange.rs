//! `builtin/miter_flange`: one profile run along several edges of a sheet, the walls mitred
//! where the edges meet (SolidWorks' Miter Flange).
//!
//! ```json
//! {
//!   "profile": {"sketch": "f_7kq2m9xa"},
//!   "edges": [{"edge": ["f_b/cap-end", "f_b/side/e_a1"]}, {"edge": ["f_b/cap-end", "f_b/side/e_a2"]}],
//!   "gap": "0.25 mm"
//! }
//! ```
//!
//! - `profile` is an open path of lines and arcs, drawn on a plane square to one of the edges.
//!   It starts on that edge, or on the edge below it (the other face of the sheet). The face it
//!   starts on is the side of the wall that continues that face; the bend between the sheet and
//!   the first segment is put in, with the sheet's inside radius (`radius` overrides it).
//! - `edges` are straight edges of one face of the sheet. Every edge gets the same walls.
//! - `gap` is left between the walls where two edges meet.

use collet_doc::{EntityKind, Feature, Object, Selection};
use collet_rebuild::{
    BodyRef, BoolOp, Extent, FeatureError, FeatureKind, FlatEdge, ModelingApi, P3, Param,
    ParamKind, Plane, Sketch, V3,
};
use collet_sketch::{Path, Segment};
use serde_json::Value;

use crate::edge_wall::{across, drawn, picked, sides};
use crate::fields::{only, ordered};
use crate::sheet::{
    Sheet, bend_corners, chain, face_id, line, of_part, or_default, positive, region,
};
use crate::sheet_line::read_line;

const KEYS: [&str; 4] = ["profile", "edges", "radius", "gap"];
const GAP: &str = "0.25 mm";
/// Points closer than this are the same point, in millimetres.
const SAME: f64 = 1e-6;

/// The miter flange feature.
#[derive(Debug, Clone, Copy, Default)]
pub struct MiterFlange;

struct Definition {
    profile: collet_core::FeatureId,
    edges: Vec<Selection>,
    radius: Option<String>,
    gap: String,
}

fn read(definition: &Object) -> Result<Definition, String> {
    only(definition, &KEYS, "")?;
    let edges = match definition.get("edges") {
        Some(Value::Array(list)) if !list.is_empty() => list
            .iter()
            .enumerate()
            .map(|(i, item)| Selection::from_json(item).map_err(|e| format!("edges[{i}]: {e}")))
            .collect::<Result<Vec<_>, _>>()?,
        Some(Value::Array(_)) | None => return Err("edges: pick an edge".to_owned()),
        Some(_) => return Err("edges: expected a list of edge selections".to_owned()),
    };
    let radius = or_default(definition, "radius", "")?;
    Ok(Definition {
        profile: read_line(definition)?,
        edges,
        radius: (!radius.is_empty()).then_some(radius),
        gap: or_default(definition, "gap", GAP)?,
    })
}

fn sub(a: P3, b: P3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn add(a: P3, b: V3, k: f64) -> P3 {
    [a[0] + k * b[0], a[1] + k * b[1], a[2] + k * b[2]]
}

fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn unit(a: V3) -> V3 {
    let n = dot(a, a).sqrt();
    [a[0] / n, a[1] / n, a[2] / n]
}

fn close(a: P3, b: P3) -> bool {
    let d = sub(a, b);
    dot(d, d) <= SAME * SAME
}

/// One picked edge: the body, the edge, and which way its wall goes.
struct Side {
    edge: FlatEdge,
    out: V3,
    up: V3,
    plane: Plane,
    run: f64,
}

/// The profile in the frame of a wall: `x` out of the sheet from the edge, `y` out of the
/// picked face, which is `y = 0`. It starts on the edge.
struct Profile {
    path: Vec<Segment>,
    /// The wall stands to the right of the path: it starts on the picked face.
    right: bool,
}

fn profile(sketch: &Sketch, side: &Side, thickness: f64) -> Result<Profile, FeatureError> {
    let normal = sketch.plane.normal;
    let along = side.plane.normal;
    if dot(normal, along).abs() < 1.0 - 1e-6 {
        return Err(FeatureError::invalid(
            "profile: draw the profile on a plane square to one of the edges",
        ));
    }
    let flipped = dot(normal, along) < 0.0;
    let local = |p: [f64; 2]| {
        let d = sub(sketch.plane.point(p, 0.0), side.plane.origin);
        [dot(d, side.out), dot(d, side.up)]
    };
    let mut path: Vec<Segment> = chain(sketch, None)?
        .into_iter()
        .map(|s| Segment {
            entity: s.entity,
            path: match s.path {
                Path::Line { from, to } => Path::Line {
                    from: local(from),
                    to: local(to),
                },
                Path::Arc {
                    center,
                    from,
                    to,
                    ccw,
                } => Path::Arc {
                    center: local(center),
                    from: local(from),
                    to: local(to),
                    ccw: ccw != flipped,
                },
                other => other,
            },
        })
        .collect();
    let on_edge = |p: [f64; 2]| {
        (p[0].abs() <= SAME && (p[1].abs() <= SAME || (p[1] + thickness).abs() <= SAME))
            .then_some(p[1].abs() <= SAME)
    };
    let ends = |s: &Segment| match s.path {
        Path::Line { from, to } | Path::Arc { from, to, .. } => Some((from, to)),
        _ => None,
    };
    let head = path.first().and_then(ends).map(|e| e.0);
    let tail = path.last().and_then(ends).map(|e| e.1);
    let right = match (head.and_then(on_edge), tail.and_then(on_edge)) {
        (Some(right), _) => right,
        (None, Some(right)) => {
            path.reverse();
            for s in &mut path {
                s.path = match s.path {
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
                    ref other => other.clone(),
                };
            }
            right
        }
        (None, None) => {
            return Err(FeatureError::invalid(
                "profile: start the profile on one of the edges, at either face of the sheet",
            ));
        }
    };
    Ok(Profile { path, right })
}

/// The path with the bend from the sheet put in, and where on `x` that bend starts.
fn bent(profile: &Profile, sheet: Sheet) -> Result<(Vec<Segment>, f64), FeatureError> {
    let start = match profile.path.first().map(|s| &s.path) {
        Some(Path::Line { from, .. } | Path::Arc { from, .. }) => *from,
        _ => return Err(FeatureError::invalid("profile: the profile is empty")),
    };
    // A run of sheet long enough for any bend, from inwards to the profile's start.
    let long = 4.0 * (sheet.radius + sheet.thickness) / 1e-2;
    let mut path = vec![line("e_sheet", [start[0] - long, start[1]], start)?];
    path.extend(profile.path.iter().cloned());
    let mut path = bend_corners(path, sheet, profile.right)?;
    let stub = path.remove(0);
    let (Path::Line { to, .. }, false) = (&stub.path, path.is_empty()) else {
        return Err(FeatureError::invalid("profile: the profile is empty"));
    };
    let bend_at = to[0];
    if !matches!(path.first().map(|s| &s.path), Some(Path::Arc { .. })) {
        return Err(FeatureError::invalid(
            "profile: the profile must turn away from the sheet where it starts",
        ));
    }
    Ok((path, bend_at))
}

/// The wall's outline, its faces named for the wall's place in the list of edges.
fn outline(
    path: &[Segment],
    sheet: Sheet,
    right: bool,
    index: usize,
) -> Result<Vec<collet_sketch::Region>, FeatureError> {
    let named = path
        .iter()
        .map(|s| {
            Ok(Segment {
                entity: face_id(&format!("{}w{index}", s.entity))?,
                path: s.path.clone(),
            })
        })
        .collect::<Result<Vec<_>, FeatureError>>()?;
    let sides = crate::thin::Sides::of(
        if right { 0.0 } else { sheet.thickness },
        if right { sheet.thickness } else { 0.0 },
    );
    crate::thin::walls_along(&[named], &sides)
}

/// Cuts from `wall` what lies past the mitre plane through `corner`: `bisector` runs along the
/// plane, across the sheet's normal `up`, and `away` is square to it towards the other edge.
#[allow(clippy::too_many_arguments)]
pub(crate) fn miter(
    api: &mut dyn ModelingApi,
    feature: &Feature,
    wall: BodyRef,
    corner: P3,
    bisector: V3,
    away: V3,
    up: V3,
    gap: f64,
    size: f64,
    name: &str,
) -> Result<BodyRef, FeatureError> {
    let origin = add(corner, away, -gap / 2.0);
    let plane = Plane::new(origin, bisector, up)
        .ok_or_else(|| FeatureError::kernel("a corner without a direction"))?;
    // The plane's y is `up x bisector`: towards `away`, or against it.
    let y = [
        up[1] * bisector[2] - up[2] * bisector[1],
        up[2] * bisector[0] - up[0] * bisector[2],
        up[0] * bisector[1] - up[1] * bisector[0],
    ];
    let far = size.copysign(dot(y, away));
    let at = [[-size, 0.0], [size, 0.0], [size, far], [-size, far]];
    let segments = (0..4)
        .map(|k| line(&format!("e_{name}{k}"), at[k], at[(k + 1) % 4]))
        .collect::<Result<Vec<_>, _>>()?;
    let tool = api.extrude(
        &drawn(feature, plane),
        &[region(segments)],
        Extent {
            from: -size,
            to: size,
        },
    )?;
    let left = api.boolean(BoolOp::Subtract, wall, &tool)?;
    let [one] = left[..] else {
        return Err(FeatureError::invalid(
            "edges: the mitre cuts a wall apart; make the flange shorter or the gap smaller",
        ));
    };
    Ok(one)
}

impl FeatureKind for MiterFlange {
    fn type_name(&self) -> &str {
        "builtin/miter_flange"
    }

    fn label(&self) -> &str {
        "Miter flange"
    }

    fn params(&self) -> Vec<Param> {
        vec![
            Param::new(
                "profile",
                "Profile",
                "An open profile on a plane square to one of the edges, starting on that edge.",
                ParamKind::Profile,
            ),
            Param::new(
                "edges",
                "Along edges",
                "Straight edges of one face of the sheet.",
                ParamKind::Select {
                    entity: EntityKind::Edge,
                    faces_too: false,
                },
            ),
            Param::new(
                "radius",
                "Bend radius",
                "Inside radius. Empty: the sheet's.",
                ParamKind::Length {
                    default: String::new(),
                },
            )
            .optional(),
            Param::new(
                "gap",
                "Gap distance",
                "Left between the walls at a corner.",
                ParamKind::Length {
                    default: GAP.to_owned(),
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
        let Some(mut sheet) = of_part(api)? else {
            return Err(FeatureError::invalid(
                "a miter flange needs a base flange before it",
            ));
        };
        if let Some(radius) = &d.radius {
            sheet.radius = positive(api, "radius", radius)?;
        }
        let gap = positive(api, "gap", &d.gap)?;

        let mut walls: Vec<Side> = Vec::new();
        let mut body = None;
        for selection in &d.edges {
            let item = picked(api, std::slice::from_ref(selection))?;
            let edge = api.flat_edge(item)?;
            let (face, cut) = sides(&edge, sheet.thickness)?;
            let (plane, run) = across(&edge, cut.normal, face.normal)?;
            if *body.get_or_insert(edge.body) != edge.body {
                return Err(FeatureError::invalid("edges: pick edges of one sheet"));
            }
            if walls
                .first()
                .is_some_and(|w| dot(w.up, face.normal) < 1.0 - 1e-6)
            {
                return Err(FeatureError::invalid(
                    "edges: pick edges of the same face of the sheet",
                ));
            }
            walls.push(Side {
                edge,
                out: cut.normal,
                up: face.normal,
                plane,
                run,
            });
        }
        let Some(mut body) = body else {
            return Err(FeatureError::invalid("edges: pick an edge"));
        };

        // The sketch belongs to whichever edge it is square to and starts on.
        let sketch = api.sketch(&d.profile)?;
        let mut found = None;
        let mut refused = None;
        for wall in &walls {
            match profile(&sketch, wall, sheet.thickness) {
                Ok(p) => {
                    found = Some(p);
                    break;
                }
                Err(e) => refused = refused.or(Some(e)),
            }
        }
        let Some(found) = found else {
            return Err(refused.unwrap_or_else(|| FeatureError::invalid("edges: pick an edge")));
        };
        let (path, start) = bent(&found, sheet)?;

        // How far a wall reaches out of its edge.
        let reach = path
            .iter()
            .flat_map(|s| match s.path {
                Path::Line { from, to } => vec![from, to],
                Path::Arc {
                    center, from, to, ..
                } => {
                    let r = (from[0] - center[0]).hypot(from[1] - center[1]);
                    vec![
                        from,
                        to,
                        [center[0] + r, center[1]],
                        [center[0] - r, center[1]],
                    ]
                }
                _ => Vec::new(),
            })
            .fold(0.0_f64, |m, p| m.max(p[0].abs()))
            + sheet.thickness;

        let mut made = Vec::new();
        for (i, wall) in walls.iter().enumerate() {
            let zero = wall.plane.origin;
            let one = add(zero, wall.plane.normal, wall.run);
            // The corners at this wall's two ends: where another picked edge ends too.
            let mut corners = Vec::new();
            for (j, other) in walls.iter().enumerate() {
                if i == j {
                    continue;
                }
                for (at_start, here) in [(true, zero), (false, one)] {
                    let far = if close(other.edge.from, here) {
                        other.edge.to
                    } else if close(other.edge.to, here) {
                        other.edge.from
                    } else {
                        continue;
                    };
                    let mine = unit(sub(if at_start { one } else { zero }, here));
                    let theirs = unit(sub(far, here));
                    // Edges in one line need no mitre.
                    let cos = dot(mine, theirs);
                    if cos.abs() < 1.0 - 1e-9 {
                        corners.push((at_start, here, mine, theirs, cos));
                    }
                }
            }
            let mut span = Extent {
                from: 0.0,
                to: wall.run,
            };
            for &(at_start, .., cos) in &corners {
                let more = reach * ((1.0 + cos) / (1.0 - cos)).sqrt() + reach;
                if at_start {
                    span.from = -more;
                } else {
                    span.to = wall.run + more;
                }
            }
            let sketch = drawn(feature, wall.plane);
            let regions = outline(&path, sheet, found.right, i)?;
            let built = api.extrude(&sketch, &regions, span)?;
            let [mut piece] = built[..] else {
                return Err(FeatureError::invalid("profile: the wall is in pieces"));
            };
            // A boolean's target must be a body of the part; the union below takes it back.
            if !corners.is_empty() {
                api.add_body(piece)?;
            }
            for (k, &(_, corner, mine, theirs, cos)) in corners.iter().enumerate() {
                let bisector = unit(add(mine, theirs, 1.0));
                let away = unit(add(
                    sub(theirs, mine),
                    bisector,
                    -dot(sub(theirs, mine), bisector),
                ));
                let size = 4.0 * (reach * ((1.0 + cos) / (1.0 - cos)).sqrt() + reach + wall.run);
                piece = miter(
                    api,
                    feature,
                    piece,
                    corner,
                    bisector,
                    away,
                    wall.up,
                    gap,
                    size,
                    &format!("miter{i}c{k}n"),
                )?;
            }
            made.push(piece);
        }

        // Where a bend starts inside the sheet, the sheet gives way to it.
        if start < -1e-9 {
            for (i, wall) in walls.iter().enumerate() {
                let low = -sheet.thickness;
                let rect = [[start, low], [1.0, low], [1.0, 0.0], [start, 0.0]];
                let segments = (0..4)
                    .map(|k| line(&format!("e_trim{i}n{k}"), rect[k], rect[(k + 1) % 4]))
                    .collect::<Result<Vec<_>, _>>()?;
                let tool = api.extrude(
                    &drawn(feature, wall.plane),
                    &[region(segments)],
                    Extent {
                        from: 0.0,
                        to: wall.run,
                    },
                )?;
                let left = api.boolean(BoolOp::Subtract, body, &tool)?;
                let [one] = left[..] else {
                    return Err(FeatureError::invalid(
                        "edges: trimming the sheet for these walls would cut it apart",
                    ));
                };
                body = one;
            }
        }
        let joined = api.boolean(BoolOp::Union, body, &made)?;
        if joined.len() != 1 {
            return Err(FeatureError::kernel("the walls did not join the sheet"));
        }
        Ok(())
    }
}
