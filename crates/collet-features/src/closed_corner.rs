//! `builtin/closed_corner`: two edge flanges that leave a gap at a corner are run on to meet
//! each other there, mitred (SolidWorks' Closed Corner).
//!
//! ```json
//! {"bends": [{"face": "f_1/side/e_inbend"}, {"face": "f_2/side/e_inbend"}], "gap": "0.1 mm"}
//! ```
//!
//! - `bends` are the inner curved faces of the two flanges' bends.
//! - `gap` is left between the two walls along the mitre.

use collet_doc::{AnyName, EntityKind, Feature, Object, Selection};
use collet_rebuild::{
    BodyRef, BoolOp, CylinderFace, Entity, Extent, FeatureError, FeatureKind, ModelingApi, P3,
    Param, ParamKind, Plane, V3,
};
use serde_json::{Value, json};

use crate::corner_relief::crossing;
use crate::edge_wall::{Shape, drawn};
use crate::fields::{only, ordered};
use crate::miter_flange::miter;
use crate::sheet::{Sheet, face_id, of_part, or_default, positive, region};

const KEYS: [&str; 2] = ["bends", "gap"];
const GAP: &str = "0.1 mm";

/// The closed corner feature.
#[derive(Debug, Clone, Copy, Default)]
pub struct ClosedCorner;

struct Definition {
    bends: Vec<Selection>,
    gap: String,
}

fn read(definition: &Object) -> Result<Definition, String> {
    only(definition, &KEYS, "")?;
    let bends = match definition.get("bends") {
        Some(Value::Array(list)) if list.len() == 2 => list
            .iter()
            .enumerate()
            .map(|(i, item)| Selection::from_json(item).map_err(|e| format!("bends[{i}]: {e}")))
            .collect::<Result<Vec<_>, _>>()?,
        _ => return Err("bends: pick the two bends that meet at the corner".to_owned()),
    };
    Ok(Definition {
        bends,
        gap: or_default(definition, "gap", GAP)?,
    })
}

fn add(a: P3, b: V3, k: f64) -> P3 {
    [a[0] + k * b[0], a[1] + k * b[1], a[2] + k * b[2]]
}

fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn sub(a: V3, b: V3) -> V3 {
    add(a, b, -1.0)
}

fn unit(a: V3) -> V3 {
    let n = dot(a, a).sqrt();
    a.map(|v| v / n)
}

/// One of the two flanges: its bend, and how its wall lies across it.
struct Wall {
    body: BodyRef,
    bend: CylinderFace,
    shape: Shape,
    /// Out of the sheet, and away from the face its edge was picked on.
    out: V3,
    up: V3,
}

fn face_normal(api: &mut dyn ModelingApi, name: &str) -> Result<V3, FeatureError> {
    let selection = Selection::from_json(&json!({"face": name}))
        .map_err(|e| FeatureError::kernel(e.to_string()))?;
    let found = api.select(&selection)?;
    let Some(&item) = found.items.first() else {
        return Err(FeatureError::lost(format!(
            "bends: the flange's face `{name}` no longer exists"
        )));
    };
    Ok(api.plane_of(item)?.normal)
}

fn wall(
    api: &mut dyn ModelingApi,
    selection: &Selection,
    sheet: Sheet,
) -> Result<Wall, FeatureError> {
    let not_a_bend =
        || FeatureError::invalid("bends: pick the inner curved face of a flange's bend");
    let Selection::Ref {
        name: AnyName::Face(name),
        ..
    } = selection
    else {
        return Err(not_a_bend());
    };
    let id = name.feature.clone();
    let flange = api
        .built(&id)
        .filter(|f| f.feature_type.as_str() == crate::edge_flange::TYPE)
        .ok_or_else(|| {
            FeatureError::invalid("bends: a closed corner joins the bends of two edge flanges")
        })?;
    let d = crate::edge_flange::read(&flange.definition).map_err(FeatureError::invalid)?;
    let found = api.select(selection)?;
    let [item] = found.items[..] else {
        return Err(FeatureError::lost("bends: the bend no longer exists"));
    };
    if !matches!(item.1, Entity::Face(_)) {
        return Err(not_a_bend());
    }
    let bend = api.cylinder_of(item)?;
    let mut sheet = sheet;
    if let Some(radius) = &d.radius {
        sheet.radius = positive(api, "radius", radius)?;
    }
    if (bend.radius - sheet.radius).abs() > 1e-6 {
        return Err(not_a_bend());
    }
    let angle = api.angle(&d.angle)?;
    let length = positive(api, "length", &d.length)?;
    let half = (angle / 2.0).tan();
    let (outer, inner) = ((sheet.radius + sheet.thickness) * half, sheet.radius * half);
    let straight = length - if d.from_outer { outer } else { inner };
    let shape = Shape {
        sheet,
        angle,
        start: match d.position.as_str() {
            "material_inside" => -outer,
            "material_outside" => -inner,
            _ => 0.0,
        },
        straight,
        reverse: d.reverse,
    };
    // The wall runs along `end`'s normal; `inside` points from the bend's axis to the wall.
    let end = face_normal(api, &format!("{id}/side/e_end"))?;
    let inside = face_normal(api, &format!("{id}/side/e_in"))?.map(|v| -v);
    let (sin, cos) = angle.sin_cos();
    let out = unit(add(end.map(|v| v * cos), inside, sin));
    // From the axis towards the sheet, where the bend starts.
    let back = unit(add(inside.map(|v| v * cos), end, -sin));
    let up = if d.reverse { back } else { back.map(|v| -v) };
    Ok(Wall {
        body: item.0,
        bend,
        shape,
        out,
        up,
    })
}

impl FeatureKind for ClosedCorner {
    fn type_name(&self) -> &str {
        "builtin/closed_corner"
    }

    fn label(&self) -> &str {
        "Closed corner"
    }

    fn params(&self) -> Vec<Param> {
        vec![
            Param::new(
                "bends",
                "Bends",
                "The inner curved faces of the two flanges that meet at the corner.",
                ParamKind::Select {
                    entity: EntityKind::Face,
                    faces_too: false,
                },
            ),
            Param::new(
                "gap",
                "Gap distance",
                "Left between the walls.",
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
        let Some(sheet) = of_part(api)? else {
            return Err(FeatureError::invalid(
                "a closed corner needs a base flange before it",
            ));
        };
        let gap = positive(api, "gap", &d.gap)?;
        let walls = [
            wall(api, &d.bends[0], sheet)?,
            wall(api, &d.bends[1], sheet)?,
        ];
        let body = walls[0].body;
        if walls[1].body != body {
            return Err(FeatureError::invalid("bends: pick bends of one sheet"));
        }
        let [a, b] = &walls;
        let near = sheet.radius + 2.0 * sheet.thickness;
        // The walls end short of where the axes cross, so look further than a relief does.
        let Some((corner, _)) = crossing(&a.bend, &b.bend, 2.0 * near) else {
            return Err(FeatureError::invalid(
                "bends: these two bends do not meet at a corner",
            ));
        };
        // For each wall: where it ends near the corner, and the way from the corner into it.
        let mut ends = Vec::new();
        for w in &walls {
            let u = w.bend.axis;
            let at = dot(sub(corner, w.bend.origin), u);
            let (start, stop) = w.bend.span;
            let (end, into) = if at >= f64::midpoint(start, stop) {
                (stop, u.map(|v| -v))
            } else {
                (start, u)
            };
            let point = add(w.bend.origin, u, end);
            let short = dot(sub(point, corner), into);
            if short < -1e-6 {
                return Err(FeatureError::invalid(
                    "bends: these walls already reach the corner; use flanges with the bend \
                     outside",
                ));
            }
            ends.push((point, into, short));
        }

        let mut made = Vec::new();
        for (i, w) in walls.iter().enumerate() {
            let (point, into, short) = ends[i];
            let other = ends[1 - i].1;
            let outline = w.shape.outline()?;
            let t = sheet.thickness;
            let (x0, radius) = (w.shape.start, w.shape.sheet.radius);
            // The point of the picked face at the edge, level with the wall's end.
            let above = if w.shape.reverse { t + radius } else { -radius };
            let origin = add(add(point, w.out, -x0), w.up, above);
            let normal = crate::edge_wall::cross(w.out, w.up);
            let plane = Plane::new(origin, w.out, normal)
                .ok_or_else(|| FeatureError::kernel("a face without a normal"))?;
            // Past the corner by all the wall reaches out, to be cut back by the mitre.
            let reach = x0.abs() + radius + t + w.shape.straight;
            let run = short + reach;
            let span = if dot(into, plane.normal) > 0.0 {
                Extent {
                    from: -run,
                    to: 0.0,
                }
            } else {
                Extent { from: 0.0, to: run }
            };
            let named = outline
                .into_iter()
                .map(|mut s| {
                    s.entity = face_id(&format!("{}c{i}", s.entity))?;
                    Ok(s)
                })
                .collect::<Result<Vec<_>, FeatureError>>()?;
            let built = api.extrude(&drawn(feature, plane), &[region(named)], span)?;
            let [piece] = built[..] else {
                return Err(FeatureError::kernel("the wall is in pieces"));
            };
            api.add_body(piece)?;
            let bisector = unit(add(into, other, 1.0));
            let across = sub(other, into);
            let away = unit(add(across, bisector, -dot(across, bisector)));
            made.push(miter(
                api,
                feature,
                piece,
                corner,
                bisector,
                away,
                w.up,
                gap,
                4.0 * (run + reach),
                &format!("corner{i}n"),
            )?);
        }
        let joined = api.boolean(BoolOp::Union, body, &made)?;
        if joined.len() != 1 {
            return Err(FeatureError::kernel("the walls did not join their flanges"));
        }
        Ok(())
    }
}
