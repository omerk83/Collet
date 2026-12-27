//! A body moved to where an assembly puts its component.

use collet_doc::Pose;
use collet_kernel_api::geom::Transform;
use collet_kernel_api::{Curve, Surface};

use crate::measure::Shape;
use crate::modeling::DisplayBody;
use crate::transform_of;

fn surface(surface: Surface, t: &Transform) -> Surface {
    let p = |p| t.point(p);
    let d = |d| t.direction(d);
    match surface {
        Surface::Plane { origin, normal } => Surface::Plane {
            origin: p(origin),
            normal: d(normal),
        },
        Surface::Cylinder {
            origin,
            axis,
            radius,
        } => Surface::Cylinder {
            origin: p(origin),
            axis: d(axis),
            radius,
        },
        Surface::Sphere { center, radius } => Surface::Sphere {
            center: p(center),
            radius,
        },
        Surface::Cone {
            apex,
            axis,
            half_angle,
        } => Surface::Cone {
            apex: p(apex),
            axis: d(axis),
            half_angle,
        },
        Surface::Torus {
            center,
            axis,
            major,
            minor,
        } => Surface::Torus {
            center: p(center),
            axis: d(axis),
            major,
            minor,
        },
        Surface::Other => Surface::Other,
    }
}

fn shape(shape: Shape, t: &Transform) -> Shape {
    match shape {
        Shape::Other => Shape::Other,
        Shape::Face {
            surface: s,
            area,
            point,
        } => Shape::Face {
            surface: surface(s, t),
            area,
            point: t.point(point),
        },
        Shape::Edge {
            curve,
            length,
            point,
            round,
        } => Shape::Edge {
            curve: match curve {
                Curve::Line { dir } => Curve::Line {
                    dir: t.direction(dir),
                },
                Curve::Circle {
                    center,
                    axis,
                    radius,
                } => Curve::Circle {
                    center: t.point(center),
                    axis: t.direction(axis),
                    radius,
                },
                Curve::Other => Curve::Other,
            },
            length,
            point: t.point(point),
            round,
        },
        Shape::Point(p) => Shape::Point(t.point(p)),
    }
}

impl DisplayBody {
    /// This body (in part coordinates) where `pose` puts it, mesh and measured shapes alike.
    pub fn placed(&self, pose: &Pose) -> DisplayBody {
        let t = transform_of(pose);
        let mut body = self.clone();
        for p in &mut body.mesh.positions {
            *p = t.point(*p);
        }
        for line in &mut body.mesh.edges {
            for p in &mut line.points {
                *p = t.point(*p);
            }
        }
        for entity in body.faces.iter_mut().chain(&mut body.edges) {
            entity.shape = shape(entity.shape, &t);
        }
        for (entity, at) in &mut body.vertices {
            entity.shape = shape(entity.shape, &t);
            *at = t.point(*at);
        }
        body
    }
}
