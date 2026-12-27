//! Reference entities: model edges and vertices projected into a sketch plane.
//!
//! A reference entity of a sketch names a model edge or vertex by a selection. At each
//! rebuild the selection is resolved and the edge is projected onto the sketch plane. The
//! shape in the file is where the edge was last seen; if the selection no longer finds
//! exactly one edge, that stays and the reference is reported lost.

use collet_doc::Selection;
use collet_doc::external::{CapturedShape, ExternalReference};
use collet_rebuild::Entity as Named;
use collet_rebuild::{ErrorKind, ModelShape, ModelingApi, P3, Plane, V3};
use collet_sketch::{Entity, Geom, P2};

fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Where a model point lies in the sketch, ignoring its height above the plane.
fn project(plane: &Plane, p: P3) -> P2 {
    let d = [
        p[0] - plane.origin[0],
        p[1] - plane.origin[1],
        p[2] - plane.origin[2],
    ];
    [dot(d, plane.x), dot(d, plane.y())]
}

/// Edges at a larger angle to the plane than this (the sine) are not circles in the sketch.
const FLAT: f64 = 1e-6;

/// What a model shape is in the sketch, for a reference entity of the shape `like`.
fn shape(plane: &Plane, model: ModelShape, like: &Geom) -> Result<Geom, String> {
    let facing = |axis: V3| dot(axis, plane.normal);
    let round = |axis: V3| {
        if facing(axis).abs() < 1.0 - FLAT {
            Err(
                "the edge is a circle seen at an angle, which would be an ellipse; Convert \
                 Entities handles straight edges and circles parallel to the sketch"
                    .to_owned(),
            )
        } else {
            Ok(())
        }
    };
    Ok(match (model, like) {
        (ModelShape::Point(p), Geom::Point { .. }) => Geom::Point {
            at: project(plane, p),
        },
        (
            ModelShape::Circle { center, .. } | ModelShape::Arc { center, .. },
            Geom::Point { .. },
        ) => Geom::Point {
            at: project(plane, center),
        },
        (ModelShape::Line { from, to }, Geom::Line { .. }) => {
            let (from, to) = (project(plane, from), project(plane, to));
            if (to[0] - from[0]).hypot(to[1] - from[1]) < 1e-9 {
                return Err("the edge is square to the sketch and is only a point here".to_owned());
            }
            Geom::Line { from, to }
        }
        (
            ModelShape::Arc {
                center,
                axis,
                from,
                to,
            },
            Geom::Arc { .. },
        ) => {
            round(axis)?;
            // Seen from the other side the arc turns the other way round.
            let (from, to) = if facing(axis) > 0.0 {
                (from, to)
            } else {
                (to, from)
            };
            Geom::Arc {
                center: project(plane, center),
                from: project(plane, from),
                to: project(plane, to),
            }
        }
        (
            ModelShape::Circle {
                center,
                axis,
                radius,
            },
            Geom::Circle { .. },
        ) => {
            round(axis)?;
            Geom::Circle {
                center: project(plane, center),
                radius,
            }
        }
        (ModelShape::Other, _) => {
            return Err("it is no longer a straight edge, an arc, a circle or a vertex".to_owned());
        }
        _ => return Err("it is no longer the same kind of shape".to_owned()),
    })
}

fn captured(shape: CapturedShape) -> ModelShape {
    match shape {
        CapturedShape::Plane { .. } => ModelShape::Other,
        CapturedShape::Point(p) => ModelShape::Point(p),
        CapturedShape::Line { from, to } => ModelShape::Line { from, to },
        CapturedShape::Arc {
            center,
            axis,
            from,
            to,
        } => ModelShape::Arc {
            center,
            axis,
            from,
            to,
        },
        CapturedShape::Circle {
            center,
            axis,
            radius,
        } => ModelShape::Circle {
            center,
            axis,
            radius,
        },
    }
}

/// Moves every reference entity to where the model puts it now. Returns the ids of those
/// that could not be found; they keep their last place.
pub fn refresh(
    api: &mut dyn ModelingApi,
    plane: &Plane,
    entities: &mut [Entity],
) -> Result<Vec<collet_core::EntityId>, collet_rebuild::FeatureError> {
    let mut lost = Vec::new();
    for entity in entities.iter_mut() {
        let Some(reference) = &entity.reference else {
            continue;
        };
        // A neighbour's shape is in the file already (ADR-0052).
        if let Some(external) = ExternalReference::read(reference) {
            match external.and_then(|r| shape(plane, captured(r.shape), &entity.geom)) {
                Ok(geom) => entity.geom = geom,
                Err(why) => {
                    api.warn(format!(
                        "external reference `{}`: {why}; it stays where it was",
                        entity.id
                    ));
                    lost.push(entity.id.clone());
                }
            }
            continue;
        }
        let selection = Selection::from_json(reference).map_err(|e| e.to_string());
        let outcome =
            match selection {
                Err(why) => Err(why),
                Ok(selection) => match api.select(&selection) {
                    // The model is not ready yet: this sketch waits too.
                    Err(e) if e.kind == ErrorKind::Waiting => return Err(e),
                    Err(e) => Err(e.message),
                    Ok(found) => match found.items[..] {
                        [one @ (_, Named::Face(_))] => match api.section_of(one, plane) {
                            Ok(curves) => match curves[..] {
                                [curve] => Ok(curve),
                                [] => Err("the face no longer crosses the sketch plane".to_owned()),
                                _ => Err("the face crosses the sketch plane in several curves"
                                    .to_owned()),
                            },
                            Err(e) => Err(e.message),
                        },
                        [one] => api.shape_of(one).map_err(|e| e.message),
                        [] => Err("the edge no longer exists".to_owned()),
                        _ => Err("it is now several edges".to_owned()),
                    },
                }
                .and_then(|model| shape(plane, model, &entity.geom)),
            };
        match outcome {
            Ok(geom) => entity.geom = geom,
            Err(why) => {
                api.warn(format!(
                    "reference `{}` follows nothing now: {why}; it stays where it was",
                    entity.id
                ));
                lost.push(entity.id.clone());
            }
        }
    }
    Ok(lost)
}
