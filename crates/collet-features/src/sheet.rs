//! What the sheet metal features share: the sheet's values and the outlines of their walls.

use collet_core::EntityId;
use collet_doc::{Feature, Object};
use collet_rebuild::{FeatureError, ModelingApi, Sketch};
use collet_sketch::{Geom, Loop, Path, Region, Segment};
use serde_json::Value;

use crate::fields::expression;

/// The inside bend radius of a new base flange.
pub(crate) const RADIUS: &str = "1 mm";
/// The thickness of a new base flange.
pub(crate) const THICKNESS: &str = "1 mm";
/// The K-factor of a new base flange.
pub(crate) const K_FACTOR: &str = "0.44";

/// Points of a sketch closer than this are the same point, in millimetres.
const SAME: f64 = 1e-6;

/// The values a sheet part is made with, in millimetres.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Sheet {
    /// Material thickness.
    pub thickness: f64,
    /// Inside bend radius.
    pub radius: f64,
    /// Where the neutral line lies, as a part of the thickness from the inside face.
    pub k_factor: f64,
}

/// A length that must be more than zero.
pub(crate) fn positive(
    api: &mut dyn ModelingApi,
    key: &str,
    expr: &str,
) -> Result<f64, FeatureError> {
    let value = api.length(expr)?;
    if value > 0.0 {
        Ok(value)
    } else {
        Err(FeatureError::invalid(format!(
            "{key}: must be more than zero, not `{expr}`"
        )))
    }
}

/// An expression field, or `default` when the definition leaves it out.
pub(crate) fn or_default(definition: &Object, key: &str, default: &str) -> Result<String, String> {
    match definition.get(key) {
        None => Ok(default.to_owned()),
        Some(Value::String(text)) if text.trim().is_empty() => Ok(default.to_owned()),
        Some(_) => expression(definition, key),
    }
}

/// The thickness, radius and K-factor of a base flange's definition, evaluated.
pub(crate) fn values_of(
    api: &mut dyn ModelingApi,
    definition: &Object,
) -> Result<Sheet, FeatureError> {
    let read = |key, default| or_default(definition, key, default).map_err(FeatureError::invalid);
    let thickness = read("thickness", THICKNESS)?;
    let radius = read("radius", RADIUS)?;
    let k = read("k_factor", K_FACTOR)?;
    let value = api.number(&k)?;
    if !(0.0..=1.0).contains(&value) {
        return Err(FeatureError::invalid(format!(
            "k_factor: `{k}` is {value}; it must be from 0 to 1"
        )));
    }
    Ok(Sheet {
        thickness: positive(api, "thickness", &thickness)?,
        radius: positive(api, "radius", &radius)?,
        k_factor: value,
    })
}

/// The sheet of the part's first base flange, or of the solid converted to sheet metal.
pub(crate) fn of_part(api: &mut dyn ModelingApi) -> Result<Option<Sheet>, FeatureError> {
    if let Some(base) = api.first_built(crate::base_flange::TYPE) {
        return values_of(api, &base.definition).map(Some);
    }
    let Some(made): Option<std::sync::Arc<Feature>> =
        api.first_built(crate::convert_to_sheet::TYPE)
    else {
        return Ok(None);
    };
    crate::convert_to_sheet::values_of(api, &made.definition).map(Some)
}

/// An entity id made from `base`, which names one face of a wall.
pub(crate) fn face_id(base: &str) -> Result<EntityId, FeatureError> {
    EntityId::parse(base)
        .map_err(|_| FeatureError::invalid(format!("`{base}` is not a usable entity id")))
}

/// A line segment of an outline.
pub(crate) fn line(id: &str, from: [f64; 2], to: [f64; 2]) -> Result<Segment, FeatureError> {
    Ok(Segment {
        entity: face_id(id)?,
        path: Path::Line { from, to },
    })
}

/// An arc segment of an outline.
pub(crate) fn arc(
    id: &str,
    center: [f64; 2],
    from: [f64; 2],
    to: [f64; 2],
    ccw: bool,
) -> Result<Segment, FeatureError> {
    Ok(Segment {
        entity: face_id(id)?,
        path: Path::Arc {
            center,
            from,
            to,
            ccw,
        },
    })
}

/// A region with one outline and no holes.
pub(crate) fn region(segments: Vec<Segment>) -> Region {
    Region {
        outer: Loop { segments },
        holes: Vec::new(),
        depth: 0,
    }
}

fn gap(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn ends(path: &Path) -> Option<([f64; 2], [f64; 2])> {
    match *path {
        Path::Line { from, to } | Path::Arc { from, to, .. } => Some((from, to)),
        _ => None,
    }
}

fn reversed(path: &Path) -> Path {
    match *path {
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
    }
}

/// The one open path the lines and arcs of `ids` make, each run head to tail. It runs the
/// way the first of them in the sketch's own order was drawn. With no `ids`, every line and
/// arc of the sketch that is not construction.
pub(crate) fn chain(
    sketch: &Sketch,
    ids: Option<&[EntityId]>,
) -> Result<Vec<Segment>, FeatureError> {
    let mut left = Vec::new();
    for entity in &sketch.entities {
        let wanted = match ids {
            Some(ids) => ids.contains(&entity.id),
            None => !entity.construction && !matches!(entity.geom, Geom::Point { .. }),
        };
        if !wanted {
            continue;
        }
        let path = match entity.geom {
            Geom::Line { from, to } => Path::Line { from, to },
            Geom::Arc { center, from, to } => Path::Arc {
                center,
                from,
                to,
                ccw: true,
            },
            _ => {
                return Err(FeatureError::invalid(format!(
                    "profile: `{}` cannot be part of a sheet metal profile; draw lines and arcs",
                    entity.id
                )));
            }
        };
        left.push(Segment {
            entity: entity.id.clone(),
            path,
        });
    }
    if let Some(missing) = ids
        .into_iter()
        .flatten()
        .find(|id| !left.iter().any(|s| &s.entity == *id))
    {
        return Err(FeatureError::lost(format!(
            "profile.chains: the sketch has no entity `{missing}`"
        )));
    }
    if left.is_empty() {
        return Err(FeatureError::invalid("profile: the sketch has no profile"));
    }
    let mut out = vec![left.remove(0)];
    // Grow at the tail, then at the head.
    for at_head in [false, true] {
        loop {
            let here = if at_head {
                out.first().and_then(|s| ends(&s.path)).map(|e| e.0)
            } else {
                out.last().and_then(|s| ends(&s.path)).map(|e| e.1)
            };
            let Some(here) = here else { break };
            let meets: Vec<usize> = (0..left.len())
                .filter(|i| {
                    ends(&left[*i].path)
                        .is_some_and(|(a, b)| gap(a, here) <= SAME || gap(b, here) <= SAME)
                })
                .collect();
            match meets[..] {
                [] => break,
                [i] => {
                    let mut next = left.remove(i);
                    let starts_here = ends(&next.path).is_some_and(|(a, _)| gap(a, here) <= SAME);
                    if starts_here == at_head {
                        next.path = reversed(&next.path);
                    }
                    if at_head {
                        out.insert(0, next);
                    } else {
                        out.push(next);
                    }
                }
                _ => {
                    return Err(FeatureError::invalid(
                        "profile: the profile branches; a flange follows one path",
                    ));
                }
            }
        }
    }
    if !left.is_empty() {
        return Err(FeatureError::invalid(
            "profile: the lines and arcs do not make one connected path",
        ));
    }
    let start = out.first().and_then(|s| ends(&s.path)).map(|e| e.0);
    let end = out.last().and_then(|s| ends(&s.path)).map(|e| e.1);
    if let (Some(start), Some(end)) = (start, end)
        && gap(start, end) <= SAME
    {
        return Err(FeatureError::invalid(
            "profile: the path is closed; a closed profile makes a flat plate",
        ));
    }
    Ok(out)
}

/// The direction of travel where a segment starts and where it ends.
fn headings(path: &Path) -> Option<([f64; 2], [f64; 2])> {
    let unit = |v: [f64; 2]| {
        let n = v[0].hypot(v[1]);
        (n > SAME).then(|| [v[0] / n, v[1] / n])
    };
    match *path {
        Path::Line { from, to } => {
            let d = unit([to[0] - from[0], to[1] - from[1]])?;
            Some((d, d))
        }
        Path::Arc {
            center,
            from,
            to,
            ccw,
        } => {
            let tangent = |p: [f64; 2]| {
                let r = unit([p[0] - center[0], p[1] - center[1]])?;
                Some(if ccw { [-r[1], r[0]] } else { [r[1], -r[0]] })
            };
            Some((tangent(from)?, tangent(to)?))
        }
        _ => None,
    }
}

/// Puts a bend into every sharp corner of a chain. The wall stands to the left of the path,
/// or to the right when `right`; the inside radius of each bend is `sheet.radius`, so where
/// the path is the outer face of a corner its arc is the thickness larger.
///
/// A corner's arc is named after the segment that leads into it.
pub(crate) fn bend_corners(
    mut chain: Vec<Segment>,
    sheet: Sheet,
    right: bool,
) -> Result<Vec<Segment>, FeatureError> {
    let mut bends = Vec::new();
    let mut taken = vec![0.0_f64; chain.len()];
    for i in 1..chain.len() {
        let (Some((_, d1)), Some((d2, _))) =
            (headings(&chain[i - 1].path), headings(&chain[i].path))
        else {
            return Err(FeatureError::invalid("profile: a segment has no length"));
        };
        let cross = d1[0] * d2[1] - d1[1] * d2[0];
        let angle = cross.atan2(d1[0] * d2[0] + d1[1] * d2[1]);
        if angle.abs() < 1e-7 {
            continue;
        }
        let (a, b) = (&chain[i - 1], &chain[i]);
        if !matches!(a.path, Path::Line { .. }) || !matches!(b.path, Path::Line { .. }) {
            return Err(FeatureError::invalid(format!(
                "profile: `{}` and `{}` meet at a corner; only two lines may, an arc must be \
                 tangent to its neighbours",
                a.entity, b.entity
            )));
        }
        if angle.abs() > std::f64::consts::PI - 1e-6 {
            return Err(FeatureError::invalid(format!(
                "profile: `{}` folds straight back; draw a hem as a feature of its own",
                b.entity
            )));
        }
        // Turning towards the wall, the path is the outer face of the bend.
        let outer = (angle > 0.0) != right;
        let radius = if outer {
            sheet.radius + sheet.thickness
        } else {
            sheet.radius
        };
        let setback = radius * (angle.abs() / 2.0).tan();
        taken[i - 1] += setback;
        taken[i] += setback;
        bends.push((i, angle, radius, setback, d1));
    }
    for (segment, taken) in chain.iter().zip(&taken) {
        if let Path::Line { from, to } = segment.path
            && *taken > gap(from, to) + SAME
        {
            return Err(FeatureError::invalid(format!(
                "profile: `{}` is too short for its bends; it needs {taken:.3} mm",
                segment.entity
            )));
        }
    }
    let mut arcs = Vec::new();
    for (i, angle, radius, setback, d1) in bends {
        let Path::Line { to: corner, .. } = chain[i - 1].path else {
            continue;
        };
        let Some((d2, _)) = headings(&chain[i].path) else {
            continue;
        };
        let start = [corner[0] - d1[0] * setback, corner[1] - d1[1] * setback];
        let end = [corner[0] + d2[0] * setback, corner[1] + d2[1] * setback];
        let side = if angle > 0.0 { radius } else { -radius };
        let center = [start[0] - d1[1] * side, start[1] + d1[0] * side];
        if let Path::Line { from, .. } = chain[i - 1].path {
            chain[i - 1].path = Path::Line { from, to: start };
        }
        if let Path::Line { to, .. } = chain[i].path {
            chain[i].path = Path::Line { from: end, to };
        }
        let id = format!("{}b", chain[i - 1].entity);
        arcs.push((i, arc(&id, center, start, end, angle > 0.0)?));
    }
    for (i, bend) in arcs.into_iter().rev() {
        chain.insert(i, bend);
    }
    // A line that two bends use up entirely is gone.
    chain.retain(|s| !matches!(s.path, Path::Line { from, to } if gap(from, to) <= SAME));
    Ok(chain)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const SHEET: Sheet = Sheet {
        thickness: 2.0,
        radius: 3.0,
        k_factor: 0.5,
    };

    fn corner(right: bool) -> Vec<Segment> {
        let l = vec![
            line("e_a", [0.0, 0.0], [20.0, 0.0]).unwrap(),
            line("e_b", [20.0, 0.0], [20.0, 30.0]).unwrap(),
        ];
        bend_corners(l, SHEET, right).unwrap()
    }

    #[test]
    fn a_corner_takes_the_radius_of_the_face_it_is_drawn_on() {
        for (right, radius) in [(false, 5.0), (true, 3.0)] {
            let made = corner(right);
            assert_eq!(made.len(), 3);
            let Path::Arc { center, ccw, .. } = made[1].path else {
                panic!("an arc");
            };
            assert!(ccw);
            assert_eq!(center, [20.0 - radius, radius]);
            assert_eq!(made[1].entity.as_str(), "e_ab");
        }
    }

    #[test]
    fn a_line_too_short_for_its_bend_is_refused() {
        let l = vec![
            line("e_a", [0.0, 0.0], [4.0, 0.0]).unwrap(),
            line("e_b", [4.0, 0.0], [4.0, 30.0]).unwrap(),
        ];
        assert!(bend_corners(l, SHEET, false).is_err());
    }
}
