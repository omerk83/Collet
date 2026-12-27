//! `builtin/rib`: a thin wall from an open sketch profile to the next faces of the part.
//!
//! ```json
//! {"profile": {"sketch": "f_7kq2m9xa"}, "thickness": "3 mm"}
//! ```
//!
//! - The profile is the sketch's lines and arcs that are not construction, joined end to end
//!   into open chains (`profile.chains` chooses them by entity id, as for a thin extrude).
//!   The ends should reach the walls the rib stands against; a line that runs on into them
//!   is trimmed there.
//! - `direction` (SolidWorks' extrusion direction): `parallel` (the default) to the sketch
//!   plane: the rib fills from a straight line, in the sketch plane, to the faces it meets,
//!   and is `thickness` thick across that plane. Only one straight line per chain.
//!   `normal` to the sketch plane: the wall is `thickness` wide in the sketch plane and
//!   runs along the sketch normal to the faces below it. Lines and arcs.
//! - `side` puts the thickness `mid` (both sides, the default), `first` or `second`. For
//!   `parallel`, first is along the sketch normal; for `normal`, first is left of travel.
//! - The rib grows towards whichever side of the profile has material ahead of its middle.
//!   `flip` chooses between them when both do: `no` prefers left of the line (or along the
//!   sketch normal), `yes` the other.
//!
//! A rib joins the part's one body. It fails if any of it would run past the body.

use collet_core::EntityId;
use collet_doc::{Feature, Object};
use collet_rebuild::{
    BOUNDS_SLACK, BoolOp, Extent, FeatureError, FeatureKind, Freedom, ModelingApi, Param,
    ParamKind, Plane, Sketch,
};
use collet_sketch::{Geom, Loop, Path, Region, Segment};

use crate::extrude::through;
use crate::fields::{choice, expression, object, only, ordered, string};
use crate::thin;

/// The rib feature.
#[derive(Debug, Clone, Copy, Default)]
pub struct Rib;

const KEYS: [&str; 5] = ["profile", "thickness", "side", "direction", "flip"];
const SIDES: [&str; 3] = ["mid", "first", "second"];
const DIRECTIONS: [&str; 2] = ["parallel", "normal"];
const FLIP: [&str; 2] = ["no", "yes"];

/// Ends closer than this are the same point, in millimetres.
const TOLERANCE: f64 = 1e-6;

struct Definition {
    sketch: collet_core::FeatureId,
    chains: Option<Vec<Vec<EntityId>>>,
    thickness: String,
    side: String,
    direction: String,
    flip: bool,
}

fn read(definition: &Object) -> Result<Definition, String> {
    only(definition, &KEYS, "")?;
    let profile = object(definition, "profile")?;
    only(profile, &["sketch", "chains"], "profile: ")?;
    let sketch = collet_core::FeatureId::parse(
        string(profile, "sketch").map_err(|e| format!("profile.{e}"))?,
    )
    .map_err(|e| format!("profile.sketch: {e}"))?;
    Ok(Definition {
        sketch,
        chains: thin::read_chains(profile)?,
        thickness: expression(definition, "thickness")?,
        side: choice(definition, "side", &SIDES, "mid")?.to_owned(),
        direction: choice(definition, "direction", &DIRECTIONS, "parallel")?.to_owned(),
        flip: choice(definition, "flip", &FLIP, "no")? == "yes",
    })
}

/// The open chains of the sketch's lines and arcs, each run head to tail. A chain starts at
/// whichever of its two free ends comes first in the sketch, so the order is the document's.
fn chains_of(sketch: &Sketch) -> Result<Vec<Vec<Segment>>, FeatureError> {
    let mut all = Vec::new();
    for entity in sketch.entities.iter().filter(|e| !e.construction) {
        let path = match entity.geom {
            Geom::Line { from, to } => Path::Line { from, to },
            Geom::Arc { center, from, to } => Path::Arc {
                center,
                from,
                to,
                ccw: true,
            },
            Geom::Circle { .. } => {
                return Err(FeatureError::invalid(format!(
                    "profile: `{}` is a circle; a rib needs an open profile",
                    entity.id
                )));
            }
            Geom::Ellipse { .. } | Geom::Spline { .. } => {
                return Err(FeatureError::invalid(format!(
                    "profile: `{}` is an ellipse or a spline, which features cannot use yet",
                    entity.id
                )));
            }
            Geom::Text { .. } => {
                return Err(FeatureError::invalid(format!(
                    "profile: `{}` is text, which a rib cannot use",
                    entity.id
                )));
            }
            Geom::Point { .. } => continue,
        };
        all.push(Segment {
            entity: entity.id.clone(),
            path,
        });
    }
    if all.is_empty() {
        return Err(FeatureError::invalid(
            "profile: the sketch has no line or arc",
        ));
    }
    let ends: Vec<_> = all.iter().map(thin::point_ends).collect::<Result<_, _>>()?;
    let near = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).hypot(a[1] - b[1]) <= TOLERANCE;
    // How many segment ends lie at `p`.
    let degree = |p: [f64; 2]| {
        ends.iter()
            .map(|&(a, b)| usize::from(near(a, p)) + usize::from(near(b, p)))
            .sum::<usize>()
    };
    if ends.iter().any(|&(a, b)| degree(a) > 2 || degree(b) > 2) {
        return Err(FeatureError::invalid(
            "profile: the curves branch; a rib chain has no junctions",
        ));
    }
    let mut used = vec![false; all.len()];
    let mut chains = Vec::new();
    for first in 0..all.len() {
        let (a, b) = ends[first];
        if used[first] || (degree(a) != 1 && degree(b) != 1) {
            continue;
        }
        let mut chain = Vec::new();
        let (mut at, mut next) = (first, if degree(a) == 1 { a } else { b });
        loop {
            used[at] = true;
            let (start, end) = ends[at];
            let forward = near(start, next);
            let mut segment = vec![all[at].clone()];
            if !forward {
                segment = thin::reverse_segments(segment);
            }
            chain.append(&mut segment);
            next = if forward { end } else { start };
            let Some(follow) = (0..all.len())
                .find(|&i| !used[i] && (near(ends[i].0, next) || near(ends[i].1, next)))
            else {
                break;
            };
            at = follow;
        }
        chains.push(chain);
    }
    if used.iter().any(|u| !u) {
        return Err(FeatureError::invalid(
            "profile: the curves close on themselves; a rib needs an open profile",
        ));
    }
    Ok(chains)
}

/// One sweep towards the material: the sketch to sweep it from, its regions, and the
/// direction, for both ways.
struct Way {
    sketch: Sketch,
    regions: Vec<Region>,
    /// The sign of the extent, along the normal of `sketch`.
    sign: f64,
    /// A sliver at the middle of the profile, to see whether material lies this way.
    probe: Region,
    /// The middle of the sliver.
    middle: [f64; 3],
}

/// Half the width of the sliver that looks for material, in millimetres.
const PROBE: f64 = 0.01;

/// The rectangle from `lo` to `hi`, counter-clockwise, its sides named after `entity` with
/// `names` (bottom, right, top, left).
fn rectangle(
    entity: &EntityId,
    lo: [f64; 2],
    hi: [f64; 2],
    names: [&str; 4],
) -> Result<Region, FeatureError> {
    let corners = [lo, [hi[0], lo[1]], hi, [lo[0], hi[1]]];
    let segments = (0..4)
        .map(|i| thin::cap_segment(entity, names[i], corners[i], corners[(i + 1) % 4]))
        .collect::<Result<_, _>>()?;
    Ok(Region {
        outer: Loop { segments },
        holes: Vec::new(),
        depth: 0,
    })
}

/// The two ways a rib parallel to its sketch can grow: left and right of each line. The
/// swept face is the rectangle of the line and the thickness, square to the growth.
fn parallel_ways(
    d: &Definition,
    sketch: &Sketch,
    chains: &[Vec<Segment>],
    thickness: f64,
) -> Result<Vec<[Way; 2]>, FeatureError> {
    let (lo, hi) = match d.side.as_str() {
        "first" => (0.0, thickness),
        "second" => (-thickness, 0.0),
        _ => (-thickness / 2.0, thickness / 2.0),
    };
    let n = sketch.plane.normal;
    chains
        .iter()
        .map(|chain| {
            let [segment] = &chain[..] else {
                return Err(FeatureError::invalid(
                    "profile: a rib parallel to the sketch takes single straight lines; use \
                     direction normal for a chain",
                ));
            };
            let Path::Line { from, to } = segment.path else {
                return Err(FeatureError::invalid(format!(
                    "profile: `{}` is an arc; a rib parallel to the sketch takes straight lines, \
                     use direction normal",
                    segment.entity
                )));
            };
            let length = (to[0] - from[0]).hypot(to[1] - from[1]);
            if length <= TOLERANCE {
                return Err(FeatureError::invalid("profile: the line has no length"));
            }
            let (ux, uy) = ((to[0] - from[0]) / length, (to[1] - from[1]) / length);
            let origin = sketch.plane.point(from, 0.0);
            let direction = |v: [f64; 2]| {
                let p = sketch.plane.point([from[0] + v[0], from[1] + v[1]], 0.0);
                [p[0] - origin[0], p[1] - origin[1], p[2] - origin[2]]
            };
            let way = |turn: f64| -> Result<Way, FeatureError> {
                let grow = direction([-uy * turn, ux * turn]);
                let plane = Plane::new(origin, direction([ux, uy]), grow)
                    .ok_or_else(|| FeatureError::kernel("rib: degenerate sketch plane"))?;
                // The rectangle's y is along the sketch normal or against it.
                let y = plane.y();
                let s = (0..3).map(|k| y[k] * n[k]).sum::<f64>().signum();
                let (y0, y1) = ((s * lo).min(s * hi), (s * lo).max(s * hi));
                // Faces are named by the side of the sketch plane they are on.
                let (bottom, top) = if s > 0.0 {
                    ("out", "in")
                } else {
                    ("in", "out")
                };
                let middle = [length / 2.0, (y0 + y1) / 2.0];
                Ok(Way {
                    sketch: Sketch {
                        feature: sketch.feature.clone(),
                        plane,
                        entities: Vec::new(),
                        freedom: Freedom::default(),
                        space: None,
                    },
                    regions: vec![rectangle(
                        &segment.entity,
                        [0.0, y0],
                        [length, y1],
                        [bottom, "cape", top, "caps"],
                    )?],
                    sign: 1.0,
                    probe: rectangle(
                        &segment.entity,
                        [middle[0] - PROBE, y0],
                        [middle[0] + PROBE, y1],
                        ["p1", "p2", "p3", "p4"],
                    )?,
                    middle: plane.point(middle, 0.0),
                })
            };
            Ok([way(1.0)?, way(-1.0)?])
        })
        .collect()
}

/// The two ways a rib normal to its sketch can grow: along the sketch normal and against it.
fn normal_ways(
    api: &mut dyn ModelingApi,
    d: &Definition,
    sketch: &Sketch,
    chains: &[Vec<Segment>],
) -> Result<Vec<[Way; 2]>, FeatureError> {
    let (thin, flip) = match d.side.as_str() {
        "first" => ("one_side", "no"),
        "second" => ("one_side", "yes"),
        _ => ("mid", "no"),
    };
    let sides = thin::sides(api, thin, &Some(d.thickness.clone()), &None, flip)?;
    chains
        .iter()
        .map(|chain| {
            let regions = thin::walls_along(std::slice::from_ref(chain), &sides)?;
            let Some(first) = chain.first() else {
                return Err(FeatureError::invalid("profile: the chain is empty"));
            };
            let m = midpoint(&first.path);
            let probe = rectangle(
                &first.entity,
                [m[0] - PROBE, m[1] - PROBE],
                [m[0] + PROBE, m[1] + PROBE],
                ["p1", "p2", "p3", "p4"],
            )?;
            let way = |sign| Way {
                sketch: sketch.clone(),
                regions: regions.clone(),
                sign,
                probe: probe.clone(),
                middle: sketch.plane.point(m, 0.0),
            };
            Ok([way(1.0), way(-1.0)])
        })
        .collect()
}

/// The middle of a line or arc.
fn midpoint(path: &Path) -> [f64; 2] {
    match *path {
        Path::Line { from, to } => [(from[0] + to[0]) / 2.0, (from[1] + to[1]) / 2.0],
        Path::Arc {
            center,
            from,
            to,
            ccw,
        } => {
            let angle = |p: [f64; 2]| (p[1] - center[1]).atan2(p[0] - center[0]);
            let (a, b) = if ccw {
                (angle(from), angle(to))
            } else {
                (angle(to), angle(from))
            };
            let half = a + (b - a).rem_euclid(std::f64::consts::TAU) / 2.0;
            let radius = (from[0] - center[0]).hypot(from[1] - center[1]);
            [
                center[0] + radius * half.cos(),
                center[1] + radius * half.sin(),
            ]
        }
        Path::Circle { center, .. } | Path::Ellipse { center, .. } => center,
        // Ribs take lines and arcs only, so no profile of one has a spline.
        Path::Spline { ref spans } => spans.first().map_or([0.0; 2], |b| b[0]),
    }
}

/// How far the part's box reaches along `along`.
fn reach(api: &mut dyn ModelingApi, along: [f64; 3]) -> Option<f64> {
    let (low, high) = api.part_bounds()?;
    Some(
        (0..3)
            .map(|k| (low[k] * along[k]).max(high[k] * along[k]))
            .sum(),
    )
}

/// The extent of a way, through the whole part.
fn extent(api: &mut dyn ModelingApi, way: &Way) -> Result<Extent, FeatureError> {
    let far = through(api, &way.sketch, way.sign, "rib")?;
    let (a, b) = (0.0_f64, way.sign * far);
    Ok(Extent {
        from: a.min(b),
        to: a.max(b),
    })
}

/// The direction a way grows in.
fn direction_of(way: &Way) -> [f64; 3] {
    way.sketch.plane.normal.map(|c| way.sign * c)
}

/// Whether any material of the part lies ahead of the middle of the profile this way.
fn faces_material(api: &mut dyn ModelingApi, way: &Way) -> Result<bool, FeatureError> {
    // `through` refuses a direction that leaves the part's box altogether.
    let Ok(extent) = extent(api, way) else {
        return Ok(false);
    };
    let probe = api.extrude(&way.sketch, std::slice::from_ref(&way.probe), extent)?;
    let Some(&probe) = probe.first() else {
        return Ok(false);
    };
    Ok(api
        .first_stretch(probe, way.middle, direction_of(way))?
        .is_some())
}

impl FeatureKind for Rib {
    fn type_name(&self) -> &str {
        "builtin/rib"
    }

    fn label(&self) -> &str {
        "Rib"
    }

    fn params(&self) -> Vec<Param> {
        let words = |list: &[&str]| list.iter().map(|w| (*w).to_owned()).collect();
        let choice = |key: &str, label: &str, help: &str, list: &[&str]| {
            Param::new(
                key,
                label,
                help,
                ParamKind::Choice {
                    options: words(list),
                    default: list[0].to_owned(),
                },
            )
            .optional()
        };
        vec![
            Param::new(
                "profile",
                "Sketch",
                "A sketch of open lines and arcs whose ends reach the walls.",
                ParamKind::Profile,
            ),
            Param::new(
                "thickness",
                "Thickness",
                "How thick the rib is, as a length or an expression.",
                ParamKind::Length {
                    default: "2 mm".to_owned(),
                },
            ),
            choice(
                "side",
                "Thickness side",
                "Both sides of the sketch, or only the first or the second.",
                &SIDES,
            ),
            choice(
                "direction",
                "Extrusion direction",
                "Parallel to the sketch fills from straight lines within the sketch plane; \
                 normal runs the wall square to it.",
                &DIRECTIONS,
            ),
            choice(
                "flip",
                "Flip material side",
                "Which way to grow when there is material both ways.",
                &FLIP,
            ),
        ]
    }

    fn check(&self, definition: Object) -> Result<Object, String> {
        read(&definition)?;
        Ok(ordered(definition, &KEYS))
    }

    fn build(&self, feature: &Feature, api: &mut dyn ModelingApi) -> Result<(), FeatureError> {
        let d = read(&feature.definition).map_err(FeatureError::invalid)?;
        let thickness = api.length(&d.thickness)?;
        if thickness <= 0.0 {
            return Err(FeatureError::invalid(format!(
                "thickness: `{}` is {thickness} mm; it must be more than zero",
                d.thickness
            )));
        }
        let sketch = api.sketch(&d.sketch)?;
        let chains = match &d.chains {
            Some(chains) => chains
                .iter()
                .map(|ids| thin::chain_segments(&sketch, ids))
                .collect::<Result<_, _>>()?,
            None => chains_of(&sketch)?,
        };
        let ways = if d.direction == "parallel" {
            parallel_ways(&d, &sketch, &chains, thickness)?
        } else {
            normal_ways(api, &d, &sketch, &chains)?
        };

        let targets = api.bodies();
        let [target] = targets[..] else {
            return Err(FeatureError::invalid(
                "a rib needs exactly one body in the part",
            ));
        };
        let mut pieces = Vec::new();
        let mut along = Vec::new();
        for [first, second] in &ways {
            let order = if d.flip {
                [second, first]
            } else {
                [first, second]
            };
            let mut chosen = None;
            for way in order {
                if faces_material(api, way)? {
                    chosen = Some(way);
                    break;
                }
            }
            let Some(way) = chosen else {
                return Err(FeatureError::invalid(
                    "rib: the profile has no face of the body ahead of it either way",
                ));
            };
            let extent = extent(api, way)?;
            let made = api.extrude_up_to_next(&way.sketch, &way.regions, extent)?;
            let grown = direction_of(way);
            pieces.extend(made);
            let before = reach(api, grown);
            along.push((grown, before));
        }
        api.boolean(BoolOp::Union, target, &pieces)?;
        // A rib that missed the body somewhere ran on past the far side of it.
        for (grown, before) in along {
            if let (Some(before), Some(after)) = (before, reach(api, grown))
                && after > before + 2.0 * BOUNDS_SLACK
            {
                return Err(FeatureError::invalid(
                    "rib: part of the profile misses the body; make the line end on the walls, or \
                     flip the material side",
                ));
            }
        }
        Ok(())
    }
}
