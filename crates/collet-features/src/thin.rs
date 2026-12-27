//! The wall a thin extrude sweeps.
//!
//! The sketch curve is the centre of a mid wall and one face of a one-sided wall. The wall's
//! profile is the area between two offsets of that curve (the offset geometry of
//! [`collet_sketch::tools::offset_paths`]), then swept by the same extrude as a solid region.
//! A counter-clockwise region offsets to its left for the inside. An open chain offsets to
//! the left of the direction it is drawn.

use collet_core::EntityId;
use collet_doc::Object;
use collet_rebuild::{FeatureError, ModelingApi, Sketch};
use collet_sketch::{Geom, Loop, Path, Region, Segment, tools::offset_paths};

/// How far the wall stands to the left of the curve (`inward` on a counter-clockwise
/// region) and to the right (`outward`).
pub(crate) struct Sides {
    inward: f64,
    outward: f64,
}

impl Sides {
    /// `inward` to the left of the curve and `outward` to its right, in millimetres.
    pub(crate) fn of(inward: f64, outward: f64) -> Sides {
        Sides { inward, outward }
    }
}

/// The two offsets of a thin extrude, in millimetres. `flip` is `thin_flip`: `yes` puts a
/// one-sided wall on the right of the curve.
pub(crate) fn sides(
    api: &mut dyn ModelingApi,
    thin: &str,
    thickness: &Option<String>,
    thickness2: &Option<String>,
    flip: &str,
) -> Result<Sides, FeatureError> {
    let mut length = |key: &str, text: &Option<String>| -> Result<f64, FeatureError> {
        let Some(text) = text.as_deref() else {
            return Err(FeatureError::invalid(format!("{key}: missing")));
        };
        let value = api.length(text)?;
        if value <= 0.0 {
            return Err(FeatureError::invalid(format!(
                "{key}: `{text}` is {value} mm; it must be more than zero"
            )));
        }
        Ok(value)
    };
    let thickness = length("thickness", thickness)?;
    Ok(match thin {
        "one_side" if flip == "yes" => Sides {
            inward: 0.0,
            outward: thickness,
        },
        "one_side" => Sides {
            inward: thickness,
            outward: 0.0,
        },
        "mid" => Sides {
            inward: thickness / 2.0,
            outward: thickness / 2.0,
        },
        "two_sides" => Sides {
            inward: thickness,
            outward: length("thickness2", thickness2)?,
        },
        _ => {
            return Err(FeatureError::invalid(format!(
                "thin: `{thin}` is not a thin extrude"
            )));
        }
    })
}

/// One wall region per closed region: the band between the inward and outward offsets of
/// its outer loop. Holes of the sketch region are not given walls of their own.
pub(crate) fn closed_walls(regions: &[Region], sides: &Sides) -> Result<Vec<Region>, FeatureError> {
    regions
        .iter()
        .map(|region| {
            let outer = tag(&moved(&region.outer.segments, -sides.outward, true)?, "out")?;
            let inner = tag(
                &reverse_segments(moved(&region.outer.segments, sides.inward, true)?),
                "in",
            )?;
            Ok(Region {
                outer: Loop { segments: outer },
                holes: vec![Loop { segments: inner }],
                depth: 0,
            })
        })
        .collect()
}

/// One wall region per open chain. The chain is the entities in the order given, each run
/// in the direction it was drawn. A chain that closes on itself is refused: that is a region.
pub(crate) fn open_walls(
    sketch: &Sketch,
    chains: &[Vec<EntityId>],
    sides: &Sides,
) -> Result<Vec<Region>, FeatureError> {
    let segments = chains
        .iter()
        .map(|chain| chain_segments(sketch, chain))
        .collect::<Result<Vec<_>, _>>()?;
    walls_along(&segments, sides)
}

/// One wall region per open chain of segments that already run head to tail.
pub(crate) fn walls_along(
    chains: &[Vec<Segment>],
    sides: &Sides,
) -> Result<Vec<Region>, FeatureError> {
    chains
        .iter()
        .map(|segments| {
            let left = moved(segments, sides.inward, false)?;
            let right = moved(segments, -sides.outward, false)?;
            let (right_start, right_end) = ends_of(&right)?;
            let (left_start, left_end) = ends_of(&left)?;
            let end_entity = match right.last() {
                Some(segment) => segment.entity.clone(),
                None => {
                    return Err(FeatureError::invalid(
                        "profile.chains: a chain needs at least one entity",
                    ));
                }
            };
            let start_entity = match right.first() {
                Some(segment) => segment.entity.clone(),
                None => {
                    return Err(FeatureError::invalid(
                        "profile.chains: a chain needs at least one entity",
                    ));
                }
            };
            let mut loop_segments = tag(&right, "out")?;
            loop_segments.push(cap_segment(&end_entity, "cape", right_end, left_end)?);
            loop_segments.extend(tag(&reverse_segments(left), "in")?);
            loop_segments.push(cap_segment(&start_entity, "caps", left_start, right_start)?);
            Ok(Region {
                outer: Loop {
                    segments: loop_segments,
                },
                holes: Vec::new(),
                depth: 0,
            })
        })
        .collect()
}

fn moved(segments: &[Segment], distance: f64, closed: bool) -> Result<Vec<Segment>, FeatureError> {
    offset_paths(segments, distance, closed).map_err(FeatureError::invalid)
}

pub(crate) fn chain_segments(
    sketch: &Sketch,
    ids: &[EntityId],
) -> Result<Vec<Segment>, FeatureError> {
    if ids.is_empty() {
        return Err(FeatureError::invalid(
            "profile.chains: a chain needs at least one entity",
        ));
    }
    let mut segments = Vec::with_capacity(ids.len());
    for id in ids {
        let Some(entity) = sketch.entities.iter().find(|entity| &entity.id == id) else {
            return Err(FeatureError::lost(format!(
                "profile.chains: the sketch has no entity `{id}`"
            )));
        };
        if entity.construction {
            return Err(FeatureError::invalid(format!(
                "profile.chains: `{id}` is construction geometry"
            )));
        }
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
                    "profile.chains: `{id}` is a circle; a closed profile uses regions"
                )));
            }
            Geom::Ellipse { .. } | Geom::Spline { .. } => {
                return Err(FeatureError::invalid(format!(
                    "profile.chains: `{id}` is an ellipse or a spline, which features cannot \
                     use yet"
                )));
            }
            Geom::Text { .. } => {
                return Err(FeatureError::invalid(format!(
                    "profile.chains: `{id}` is text, which features cannot use yet"
                )));
            }
            Geom::Point { .. } => {
                return Err(FeatureError::invalid(format!(
                    "profile.chains: `{id}` is a point"
                )));
            }
        };
        segments.push(Segment {
            entity: id.clone(),
            path,
        });
    }
    let mut previous: Option<[f64; 2]> = None;
    let mut first_start = None;
    let mut last_end = [0.0, 0.0];
    for segment in &segments {
        let (start, end) = point_ends(segment)?;
        if first_start.is_none() {
            first_start = Some(start);
        }
        if let Some(previous) = previous
            && dist(previous, start) > 1e-6
        {
            return Err(FeatureError::invalid(format!(
                "profile.chains: `{}` does not meet the entity before it",
                segment.entity
            )));
        }
        previous = Some(end);
        last_end = end;
    }
    let Some(first_start) = first_start else {
        return Err(FeatureError::invalid(
            "profile.chains: a chain needs at least one entity",
        ));
    };
    if dist(first_start, last_end) <= 1e-6 {
        return Err(FeatureError::invalid(
            "profile.chains: the chain is closed; choose it with profile.regions",
        ));
    }
    Ok(segments)
}

pub(crate) fn point_ends(segment: &Segment) -> Result<([f64; 2], [f64; 2]), FeatureError> {
    match segment.path {
        Path::Line { from, to } | Path::Arc { from, to, .. } => Ok((from, to)),
        Path::Circle { .. } | Path::Ellipse { .. } | Path::Spline { .. } => {
            Err(FeatureError::invalid(format!(
                "`{}` is a circle, an ellipse or a spline",
                segment.entity
            )))
        }
    }
}

/// The start of the first segment and the end of the last.
fn ends_of(segments: &[Segment]) -> Result<([f64; 2], [f64; 2]), FeatureError> {
    let (Some(first), Some(last)) = (segments.first(), segments.last()) else {
        return Err(FeatureError::invalid("the chain is empty"));
    };
    let (start, _) = point_ends(first)?;
    let (_, end) = point_ends(last)?;
    Ok((start, end))
}

fn dist(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

pub(crate) fn cap_segment(
    entity: &EntityId,
    suffix: &str,
    from: [f64; 2],
    to: [f64; 2],
) -> Result<Segment, FeatureError> {
    Ok(Segment {
        entity: side_id(entity, suffix)?,
        path: Path::Line { from, to },
    })
}

pub(crate) fn tag(segments: &[Segment], suffix: &str) -> Result<Vec<Segment>, FeatureError> {
    segments
        .iter()
        .map(|segment| {
            Ok(Segment {
                entity: side_id(&segment.entity, suffix)?,
                path: segment.path.clone(),
            })
        })
        .collect()
}

fn side_id(id: &EntityId, suffix: &str) -> Result<EntityId, FeatureError> {
    EntityId::parse(&format!("{id}{suffix}")).map_err(|_| {
        FeatureError::invalid(format!(
            "the {suffix} side of `{id}` is not a usable entity id"
        ))
    })
}

pub(crate) fn reverse_segments(mut segments: Vec<Segment>) -> Vec<Segment> {
    segments.reverse();
    for segment in &mut segments {
        segment.path = match segment.path.clone() {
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
            closed @ (Path::Circle { .. } | Path::Ellipse { .. }) => closed,
            Path::Spline { spans } => Path::Spline {
                spans: spans
                    .iter()
                    .rev()
                    .map(|b| [b[3], b[2], b[1], b[0]])
                    .collect(),
            },
        };
    }
    segments
}

/// Which chains the profile asked for. `None` when the key is absent.
pub(crate) fn read_chains(profile: &Object) -> Result<Option<Vec<Vec<EntityId>>>, String> {
    match profile.get("chains") {
        None => Ok(None),
        Some(serde_json::Value::Array(list)) if !list.is_empty() => list
            .iter()
            .enumerate()
            .map(|(i, chain)| {
                let ids = chain
                    .as_array()
                    .filter(|ids| !ids.is_empty())
                    .ok_or_else(|| format!("profile.chains[{i}]: expected a list of entity ids"))?;
                ids.iter()
                    .map(|id| {
                        id.as_str()
                            .and_then(|text| EntityId::parse(text).ok())
                            .ok_or_else(|| {
                                format!("profile.chains[{i}]: expected entity ids such as `e_a1`")
                            })
                    })
                    .collect()
            })
            .collect::<Result<Vec<_>, _>>()
            .map(Some),
        Some(_) => Err("profile.chains: expected a list of chains".to_owned()),
    }
}
