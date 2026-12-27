//! `builtin/corner_relief`: a notch at the corners of a sheet, where bends meet (SolidWorks'
//! Corner Relief).
//!
//! ```json
//! {"bends": [{"face": "f_1/side/e_inbend"}, {"face": "f_2/side/e_inbend"}], "relief_size": "4 mm"}
//! ```
//!
//! - `bends` are the curved faces of the bends; a corner is wherever the axes of two of them
//!   cross at the end of both.
//! - `type` is `rectangular` (a square of side `relief_size`) or `circular` (a hole of diameter
//!   `relief_size`), centred where the two axes cross. Left out, `relief_size` is twice the sheet's thickness.
//! - The notch is cut square to the sheet, its sides along the bends, and reaches into the
//!   bends next to the corner. A notch wider than twice a bend's inside radius takes the whole
//!   of that bend, for the notch's width along it, so that every cut stays square to the sheet
//!   and the part still flattens.

use collet_doc::{EntityKind, Feature, Object, Query, Selection};
use collet_rebuild::{
    BodyRef, BoolOp, CylinderFace, Entity, Extent, FeatureError, FeatureKind, ModelingApi, P3,
    Param, ParamKind, Plane, V3,
};
use collet_sketch::{Loop, P2, Path, Region, Segment};
use serde_json::Value;

use crate::edge_wall::{cross, drawn};
use crate::fields::{choice, only, ordered};
use crate::sheet::{arc, face_id, line, of_part, or_default, positive, region};

const KEYS: [&str; 3] = ["bends", "type", "relief_size"];
const TYPES: [&str; 2] = ["rectangular", "circular"];

/// The corner relief feature.
#[derive(Debug, Clone, Copy, Default)]
pub struct CornerRelief;

struct Definition {
    bends: Vec<Selection>,
    circular: bool,
    size: Option<String>,
}

fn read(definition: &Object) -> Result<Definition, String> {
    only(definition, &KEYS, "")?;
    let bends = match definition.get("bends") {
        Some(Value::Array(list)) if !list.is_empty() => list
            .iter()
            .enumerate()
            .map(|(i, item)| Selection::from_json(item).map_err(|e| format!("bends[{i}]: {e}")))
            .collect::<Result<Vec<_>, _>>()?,
        Some(Value::Array(_)) | None => return Err("bends: pick the bends".to_owned()),
        Some(_) => return Err("bends: expected a list of face selections".to_owned()),
    };
    let size = or_default(definition, "relief_size", "")?;
    Ok(Definition {
        bends,
        circular: choice(definition, "type", &TYPES, TYPES[0])? == TYPES[1],
        size: (!size.is_empty()).then_some(size),
    })
}

fn add(a: P3, b: V3, k: f64) -> P3 {
    [a[0] + k * b[0], a[1] + k * b[1], a[2] + k * b[2]]
}

fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Where the corner of two bends lies: between the closest points of their axes, and the
/// direction square to both, along which the notch is cut. None if the axes are parallel or
/// pass each other away from the end of either bend.
pub(crate) fn crossing(a: &CylinderFace, b: &CylinderFace, reach: f64) -> Option<(P3, V3)> {
    let (d, e) = (a.axis, b.axis);
    let across = dot(d, e);
    let spread = 1.0 - across * across;
    if spread < 1e-6 {
        return None;
    }
    let w: V3 = std::array::from_fn(|k| a.origin[k] - b.origin[k]);
    let (p, q) = (dot(d, w), dot(e, w));
    let s = (across * q - p) / spread;
    let t = (q - across * p) / spread;
    let near =
        |face: &CylinderFace, at: f64| at >= face.span.0 - reach && at <= face.span.1 + reach;
    let (on_a, on_b) = (add(a.origin, d, s), add(b.origin, e, t));
    let gap: V3 = std::array::from_fn(|k| on_a[k] - on_b[k]);
    if !near(a, s) || !near(b, t) || dot(gap, gap).sqrt() > reach {
        return None;
    }
    let n = [
        d[1] * e[2] - d[2] * e[1],
        d[2] * e[0] - d[0] * e[2],
        d[0] * e[1] - d[1] * e[0],
    ];
    let size = dot(n, n).sqrt();
    let middle = std::array::from_fn(|k| f64::midpoint(on_a[k], on_b[k]));
    Some((middle, n.map(|v| v / size)))
}

fn sub(a: P3, b: P3) -> V3 {
    add(a, b, -1.0)
}

fn inner_radius(bend: &CylinderFace, thickness: f64) -> f64 {
    if bend.outer {
        bend.radius - thickness
    } else {
        bend.radius
    }
}

fn cut(
    api: &mut dyn ModelingApi,
    body: BodyRef,
    tool: &[BodyRef],
) -> Result<BodyRef, FeatureError> {
    let left = api.boolean(BoolOp::Subtract, body, tool)?;
    let [one] = left[..] else {
        return Err(FeatureError::invalid(
            "relief_size: the relief cuts the sheet apart; make it smaller",
        ));
    };
    Ok(one)
}

/// The two directions from a bend's axis to where its curve starts and ends: square to the
/// flat faces that run on from it.
fn sector(
    api: &mut dyn ModelingApi,
    bend: &CylinderFace,
    selection: &Selection,
) -> Result<[V3; 2], FeatureError> {
    let around = Selection::Query(Query::FacesAdjacentTo(Box::new(selection.clone())));
    let mut found: Vec<V3> = Vec::new();
    for item in api.select(&around)?.items {
        // The neighbours that are not flat are not the ones looked for.
        let Ok(face) = api.plane_of(item) else {
            continue;
        };
        let out = dot(sub(face.origin, bend.origin), face.normal);
        let across = dot(face.normal, bend.axis).abs() < 1e-6;
        if across && (out.abs() - bend.radius).abs() < 1e-6 {
            let direction = face.normal.map(|v| v * out.signum());
            if !found.iter().any(|f| dot(*f, direction) > 1.0 - 1e-9) {
                found.push(direction);
            }
        }
    }
    // By direction, not by the order the kernel lists faces in: the notch's faces are named
    // from it.
    found.sort_by(|a, b| {
        a.map(|v| (v * 1e6).round())
            .partial_cmp(&b.map(|v| (v * 1e6).round()))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    match found[..] {
        [a, b] if dot(a, b) > -1.0 + 1e-9 => Ok([a, b]),
        _ => Err(FeatureError::invalid(
            "relief_size: a relief wider than twice the bend radius needs bends of less than \
             180 degrees with flat material on both sides; make it smaller",
        )),
    }
}

/// The quarter of the notch that lies on the sheet's side of both bend lines. `plane` has `x`
/// along the first bend; `other` runs along the second.
fn quadrant(
    plane: &Plane,
    other: V3,
    circular: bool,
    size: f64,
    index: usize,
) -> Result<Region, FeatureError> {
    let half = size / 2.0;
    let y = cross(plane.normal, plane.x);
    let b: P2 = [dot(other, plane.x), dot(other, y)];
    let (p, q): (P2, P2) = ([half, 0.0], [half * b[0], half * b[1]]);
    let zero = [0.0, 0.0];
    let name = |k: usize| format!("e_relief{index}n{k}");
    let mut sides = vec![line(&name(0), zero, p)?];
    if circular {
        sides.push(arc(&name(1), zero, p, q, b[1] > 0.0)?);
    } else {
        let corner = [p[0] + q[0], p[1] + q[1]];
        sides.push(line(&name(1), p, corner)?);
        sides.push(line(&name(2), corner, q)?);
    }
    sides.push(line(&name(3), q, zero)?);
    Ok(region(sides))
}

/// The bend's section, a little over on both faces: from `plane.x` round to `to`.
fn ring(
    plane: &Plane,
    to: V3,
    inner: f64,
    thickness: f64,
    index: usize,
    side: usize,
) -> Result<Region, FeatureError> {
    let y = cross(plane.normal, plane.x);
    let b: P2 = [dot(to, plane.x), dot(to, y)];
    let over = thickness / 4.0;
    let (small, big) = ((inner - over).max(inner / 2.0), inner + thickness + over);
    let at = |r: f64, v: P2| [r * v[0], r * v[1]];
    let start = [1.0, 0.0];
    let ccw = b[1] > 0.0;
    let name = |k: usize| format!("e_relief{index}b{side}n{k}");
    let zero = [0.0, 0.0];
    Ok(region(vec![
        arc(&name(0), zero, at(big, start), at(big, b), ccw)?,
        line(&name(1), at(big, b), at(small, b))?,
        arc(&name(2), zero, at(small, b), at(small, start), !ccw)?,
        line(&name(3), at(small, start), at(big, start))?,
    ]))
}

/// The outline of the notch about the origin.
fn notch(circular: bool, size: f64, index: usize) -> Result<Region, FeatureError> {
    let half = size / 2.0;
    if circular {
        let circle = Segment {
            entity: face_id(&format!("e_relief{index}"))?,
            path: Path::Circle {
                center: [0.0, 0.0],
                radius: half,
            },
        };
        return Ok(Region {
            outer: Loop {
                segments: vec![circle],
            },
            holes: Vec::new(),
            depth: 0,
        });
    }
    let at = [[-half, -half], [half, -half], [half, half], [-half, half]];
    let sides = (0..4)
        .map(|k| line(&format!("e_relief{index}n{k}"), at[k], at[(k + 1) % 4]))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(region(sides))
}

impl FeatureKind for CornerRelief {
    fn type_name(&self) -> &str {
        "builtin/corner_relief"
    }

    fn label(&self) -> &str {
        "Corner relief"
    }

    fn params(&self) -> Vec<Param> {
        vec![
            Param::new(
                "bends",
                "Bends",
                "The curved faces of the bends; corners are found where their axes cross.",
                ParamKind::Select {
                    entity: EntityKind::Face,
                    faces_too: false,
                },
            ),
            Param::new(
                "type",
                "Relief type",
                "A square notch or a round one.",
                ParamKind::Choice {
                    options: TYPES.iter().map(|w| (*w).to_owned()).collect(),
                    default: TYPES[0].to_owned(),
                },
            )
            .optional(),
            Param::new(
                "relief_size",
                "Relief size",
                "Side or diameter. Empty: twice the thickness.",
                ParamKind::Length {
                    default: String::new(),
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
        let Some(sheet) = of_part(api)? else {
            return Err(FeatureError::invalid(
                "a corner relief needs a base flange before it",
            ));
        };
        let size = match &d.size {
            Some(size) => positive(api, "relief_size", size)?,
            None => 2.0 * sheet.thickness,
        };
        // Every bend is read before the first cut, while all the picked faces are there.
        let mut bends = Vec::new();
        for selection in &d.bends {
            for item in api.select(selection)?.items {
                if !matches!(item.1, Entity::Face(_)) {
                    return Err(FeatureError::invalid(
                        "bends: pick the curved face of a bend",
                    ));
                }
                bends.push((item.0, api.cylinder_of(item)?, selection.clone()));
            }
        }
        let Some(&(first, ..)) = bends.first() else {
            return Err(FeatureError::lost("bends: the bends no longer exist"));
        };
        if bends.iter().any(|(body, ..)| *body != first) {
            return Err(FeatureError::invalid("bends: pick bends of one sheet"));
        }
        let half = size / 2.0;
        let reach = sheet.radius + 2.0 * sheet.thickness;
        let mut corners: Vec<(P3, V3, [usize; 2])> = Vec::new();
        for (i, (_, a, _)) in bends.iter().enumerate() {
            for (j, (_, b, _)) in bends.iter().enumerate().skip(i + 1) {
                if let Some((middle, normal)) = crossing(a, b, reach)
                    && !corners.iter().any(|c| {
                        let d: V3 = std::array::from_fn(|k| c.0[k] - middle[k]);
                        dot(d, d).sqrt() < 1e-6
                    })
                {
                    corners.push((middle, normal, [i, j]));
                }
            }
        }
        if corners.is_empty() {
            return Err(FeatureError::invalid(
                "bends: pick at least two bends that meet at a corner",
            ));
        }
        // Numbered by where they are, so that the order the bends were picked in is nothing.
        corners.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        // Deep enough for the sheet from the axes' height, whichever way the bends go.
        let deep = 2.0 * (sheet.radius + sheet.thickness);
        // Everything is read before the first cut, while all the picked faces are there: from
        // the corner along each bend, how far the bend runs on past it (its flange is in
        // another position than the other one), and, where the notch takes the bend by its
        // own section, which way the bend turns.
        let mut notches = Vec::new();
        for (middle, normal, pair) in corners {
            let ends = pair.map(|k| {
                let bend = &bends[k].1;
                let at = dot(sub(middle, bend.origin), bend.axis);
                let (low, high) = bend.span;
                if f64::midpoint(low, high) >= at {
                    (bend.axis, (at - low).max(0.0))
                } else {
                    (bend.axis.map(|v| -v), (high - at).max(0.0))
                }
            });
            // A square across both bends is enough only if it is narrow and both bends end
            // at the corner.
            let wide = pair.iter().zip(&ends).any(|(&k, end)| {
                half > inner_radius(&bends[k].1, sheet.thickness) + 1e-9 || end.1 > 1e-6
            });
            let turns = if wide {
                Some([
                    sector(api, &bends[pair[0]].1, &bends[pair[0]].2)?,
                    sector(api, &bends[pair[1]].1, &bends[pair[1]].2)?,
                ])
            } else {
                None
            };
            notches.push((middle, normal, pair, ends, turns));
        }
        let mut body = first;
        for (i, (middle, normal, pair, ends, turns)) in notches.into_iter().enumerate() {
            let plane = Plane::new(middle, ends[0].0, normal)
                .ok_or_else(|| FeatureError::kernel("a corner without a direction"))?;
            let outline = if turns.is_some() {
                quadrant(&plane, ends[1].0, d.circular, size, i)?
            } else {
                notch(d.circular, size, i)?
            };
            let tool = api.extrude(
                &drawn(feature, plane),
                &[outline],
                Extent {
                    from: -deep,
                    to: deep,
                },
            )?;
            body = cut(api, body, &tool)?;
            let Some(turns) = turns else {
                continue;
            };
            // Each bend goes for the notch's width, and with it what runs past the corner.
            for (side, &k) in pair.iter().enumerate() {
                let bend = &bends[k].1;
                let (along, beyond) = ends[side];
                let turn = turns[side];
                let at = dot(sub(middle, bend.origin), bend.axis);
                let centre = add(bend.origin, bend.axis, at);
                let plane = Plane::new(centre, turn[0], along)
                    .ok_or_else(|| FeatureError::kernel("a bend without a direction"))?;
                let inner = inner_radius(bend, sheet.thickness);
                let tool = api.extrude(
                    &drawn(feature, plane),
                    &[ring(&plane, turn[1], inner, sheet.thickness, i, side)?],
                    Extent {
                        from: -beyond,
                        to: half,
                    },
                )?;
                body = cut(api, body, &tool)?;
            }
        }
        Ok(())
    }
}
