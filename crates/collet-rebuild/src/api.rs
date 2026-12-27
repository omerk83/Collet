//! What a feature may do while it is built.

use collet_core::DocId;
use std::sync::Arc;

use collet_core::{EntityId, FeatureId};
use collet_doc::{Feature, Selection};
use collet_kernel_api::{BoolOp, ChamferSpec, Curve2, Extent, P3, Plane, Transform, V3};
use collet_naming::Entity as Named;
use collet_sketch::space::{Entity3, Geom3};
use collet_sketch::{Entity, Geom, Region};

/// A body the feature can work with: one of the part's bodies, or one the feature made and
/// has not yet added to the part. Valid only while the feature is being built.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BodyRef(pub(crate) u32);

/// What a sketch feature hands to the features after it.
#[derive(Debug, Clone, PartialEq)]
pub struct Sketch {
    /// The sketch feature.
    pub feature: FeatureId,
    /// Where the sketch lies.
    pub plane: Plane,
    /// Its entities, at their solved positions.
    pub entities: Vec<Entity>,
    /// How well defined it is.
    pub freedom: Freedom,
    /// For a 3D sketch (ADR-0072), its entities in part coordinates at their solved
    /// positions; `plane` then means nothing and `entities` is empty. `None` for a 2D one.
    pub space: Option<Vec<Entity3>>,
}

/// A straight line in space that a structural member (or any frame) follows: what a sketch
/// gives to the features that build along its lines. A 2D sketch gives its lines in its
/// plane; a 3D sketch gives lines that need not lie in one.
#[derive(Debug, Clone, PartialEq)]
pub struct Segment3 {
    /// The sketch entity. Faces made along the segment are named after it.
    pub entity: EntityId,
    /// Its start.
    pub from: P3,
    /// Its end.
    pub to: P3,
    /// The direction a profile's height points, unit length: the sketch's normal, or for a
    /// 3D sketch the part's +Z (+X for a vertical line). The part of it square to the
    /// segment is what counts.
    pub up: V3,
}

impl Sketch {
    /// The sketch's straight lines in part coordinates, in the order they are drawn.
    /// Construction lines, curves and lines with no length are left out.
    pub fn segments(&self) -> Vec<Segment3> {
        if let Some(space) = &self.space {
            return space.iter().filter_map(space_segment).collect();
        }
        self.entities
            .iter()
            .filter(|entity| !entity.construction)
            .filter_map(|entity| match entity.geom {
                Geom::Line { from, to } if (to[0] - from[0]).hypot(to[1] - from[1]) > 1e-9 => {
                    Some(Segment3 {
                        entity: entity.id.clone(),
                        from: self.plane.point(from, 0.0),
                        to: self.plane.point(to, 0.0),
                        up: self.plane.normal,
                    })
                }
                _ => None,
            })
            .collect()
    }
}

/// The segment a 3D entity gives, if it is a line that features build along.
fn space_segment(entity: &Entity3) -> Option<Segment3> {
    let Geom3::Line { from, to } = entity.geom else {
        return None;
    };
    let d: [f64; 3] = std::array::from_fn(|i| to[i] - from[i]);
    let length = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    if entity.construction || length <= 1e-9 {
        return None;
    }
    let vertical = d[0].hypot(d[1]) <= 1e-6 * length;
    Some(Segment3 {
        entity: entity.id.clone(),
        from,
        to,
        up: if vertical {
            [1.0, 0.0, 0.0]
        } else {
            [0.0, 0.0, 1.0]
        },
    })
}

/// How much of a sketch its constraints and dimensions leave open.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Freedom {
    /// Degrees of freedom left; 0 for a fully defined sketch.
    pub dof: usize,
    /// The entities that can still move, in the sketch's order.
    pub free: Vec<EntityId>,
    /// Reference entities whose model edge or vertex was not found at this rebuild. They
    /// stay where they were last seen.
    pub lost: Vec<EntityId>,
}

/// The shape of one model edge or vertex, in part coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ModelShape {
    /// A vertex.
    Point(P3),
    /// A straight edge.
    Line {
        /// Its start.
        from: P3,
        /// Its end.
        to: P3,
    },
    /// A circular arc, counter-clockwise about `axis` from `from` to `to`.
    Arc {
        /// The centre.
        center: P3,
        /// The axis the arc turns about, unit length.
        axis: V3,
        /// The ends, in the order that makes the arc counter-clockwise about `axis`.
        from: P3,
        /// The end.
        to: P3,
    },
    /// A full circle.
    Circle {
        /// The centre.
        center: P3,
        /// The axis, unit length.
        axis: V3,
        /// The radius.
        radius: f64,
    },
    /// Anything else (a spline, a face).
    Other,
}

/// The shape of a vertex or edge of a body with this topology; [`ModelShape::Other`] for
/// anything that is not a point, straight edge, arc or circle.
pub fn model_shape(
    topology: &collet_kernel_api::Topology,
    item: collet_naming::Entity,
) -> ModelShape {
    let vertex =
        |id: collet_kernel_api::VertexId| topology.vertices.get(id.0 as usize).map(|v| v.point);
    match item {
        collet_naming::Entity::Vertex(id) => {
            vertex(id).map_or(ModelShape::Other, ModelShape::Point)
        }
        collet_naming::Entity::Edge(id) => {
            let Some(edge) = topology.edge(id) else {
                return ModelShape::Other;
            };
            let ends: Vec<P3> = edge.vertices.iter().filter_map(|v| vertex(*v)).collect();
            match (&edge.curve, &ends[..]) {
                (collet_kernel_api::Curve::Line { .. }, [from, to]) => ModelShape::Line {
                    from: *from,
                    to: *to,
                },
                (
                    collet_kernel_api::Curve::Circle {
                        center,
                        axis,
                        radius,
                    },
                    [],
                ) => ModelShape::Circle {
                    center: *center,
                    axis: *axis,
                    radius: *radius,
                },
                (collet_kernel_api::Curve::Circle { center, axis, .. }, [a, b]) => {
                    // Counter-clockwise about the axis from the first end to the second when
                    // the midpoint is on that side, otherwise the other way round.
                    let turn = |p: P3, q: P3| {
                        let u: [f64; 3] = std::array::from_fn(|k| p[k] - center[k]);
                        let v: [f64; 3] = std::array::from_fn(|k| q[k] - center[k]);
                        axis[0] * (u[1] * v[2] - u[2] * v[1])
                            + axis[1] * (u[2] * v[0] - u[0] * v[2])
                            + axis[2] * (u[0] * v[1] - u[1] * v[0])
                    };
                    let (from, to) =
                        if turn(*a, edge.midpoint) >= 0.0 && turn(edge.midpoint, *b) >= 0.0 {
                            (*a, *b)
                        } else {
                            (*b, *a)
                        };
                    ModelShape::Arc {
                        center: *center,
                        axis: *axis,
                        from,
                        to,
                    }
                }
                _ => ModelShape::Other,
            }
        }
        collet_naming::Entity::Face(_) => ModelShape::Other,
    }
}

/// The outer boundary of a face.
#[derive(Debug, Clone, PartialEq)]
pub struct FaceRim {
    /// A point on the face.
    pub point: P3,
    /// The sketch entity the face's name starts from, if it has one.
    pub drawn: Option<EntityId>,
    /// The edges of its outer loop, in no particular order or direction.
    pub edges: Vec<ModelShape>,
}

/// The entities a selection stands for, each with the body it belongs to.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Selected {
    /// Sorted, each once.
    pub items: Vec<(BodyRef, Named)>,
    /// How many references in the selection were lost. They are also reported on the
    /// feature; a feature that can work with what is left may carry on.
    pub lost: usize,
}

/// A cylindrical face as a thread needs it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CylinderFace {
    /// A point on the axis.
    pub origin: P3,
    /// The axis direction, unit length.
    pub axis: V3,
    /// The radius.
    pub radius: f64,
    /// Where the face starts and ends along the axis, measured from `origin`.
    pub span: (f64, f64),
    /// True for the outside of a shaft, false for the wall of a hole.
    pub outer: bool,
}

/// A body measured as a sheet of one thickness.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SheetShape {
    /// Material thickness, millimetres.
    pub thickness: f64,
    /// The smallest inside radius of its bends; `None` if it has none.
    pub radius: Option<f64>,
}

/// A straight edge where two flat faces of a body meet, as a sheet metal feature needs it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FlatEdge {
    /// The body the edge belongs to.
    pub body: BodyRef,
    /// One end.
    pub from: P3,
    /// The other end.
    pub to: P3,
    /// The two faces that meet here.
    pub faces: [FlatSide; 2],
}

/// One of the two faces of a [`FlatEdge`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FlatSide {
    /// Its normal, pointing out of the material.
    pub normal: V3,
    /// How far the face reaches away from the edge, measured straight back from the other
    /// face: the sheet's thickness for the face across the sheet's cut side.
    pub reach: f64,
}

/// The kind of a feature's failure. It decides how the feature is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    /// The definition is wrong: a missing field, an expression that does not evaluate, a
    /// value out of range.
    Invalid,
    /// A reference no longer finds anything.
    Lost,
    /// Something the feature needs is suppressed, failed, or after the rollback bar. The
    /// feature waits; this is not shown as an error.
    Waiting,
    /// The kernel could not do it.
    Kernel,
    /// The rebuild was cancelled.
    Cancelled,
}

/// Why a feature could not be built.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct FeatureError {
    /// What kind of failure.
    pub kind: ErrorKind,
    /// The message for the user and the agent. Names the field or reference at fault.
    pub message: String,
}

impl FeatureError {
    /// A failure of `kind`.
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    /// The definition is wrong.
    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Invalid, message)
    }

    /// A reference was lost.
    pub fn lost(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Lost, message)
    }

    /// The feature has to wait for something.
    pub fn waiting(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Waiting, message)
    }

    /// The kernel failed.
    pub fn kernel(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Kernel, message)
    }
}

/// How far [`ModelingApi::part_bounds`] may fall short of a curved face, in millimetres.
pub const BOUNDS_SLACK: f64 = 0.5;

/// Everything a feature may do while it is built.
///
/// Lengths are millimetres and angles radians. A feature never sees a kernel handle, a face
/// index it could store, or anything outside the part.
pub trait ModelingApi {
    /// Evaluates a length expression (`"10 mm"`, `"width / 2"`). A plain number is in the
    /// project's length unit.
    fn length(&mut self, expr: &str) -> Result<f64, FeatureError>;

    /// Evaluates an angle expression. A plain number is in the project's angle unit.
    fn angle(&mut self, expr: &str) -> Result<f64, FeatureError>;

    /// Builds the earlier feature `seed` again as copy number `instance` of itself, moved by
    /// `motion`: the material it adds or cuts is repeated, joined or cut the same way.
    fn replay(
        &mut self,
        _seed: &FeatureId,
        _motion: &Transform,
        _instance: [u32; 2],
    ) -> Result<(), FeatureError> {
        Err(FeatureError::invalid("this host cannot repeat a feature"))
    }

    /// Evaluates an expression that must be a plain number.
    fn number(&mut self, expr: &str) -> Result<f64, FeatureError>;

    /// The sketch that feature `id` published. Waits if that feature is suppressed, failed
    /// or after this one.
    fn sketch(&mut self, id: &FeatureId) -> Result<Arc<Sketch>, FeatureError>;

    /// Makes this feature a sketch that later features can use.
    fn publish_sketch(&mut self, plane: Plane, entities: Vec<Entity>, freedom: Freedom);
    /// Publishes the feature as a 3D sketch.
    fn publish_space_sketch(&mut self, entities: Vec<Entity3>, freedom: Freedom);

    /// Makes this feature a reference plane that later features can use (a sketch on it, a
    /// draft's neutral plane). Stored as a sketch with nothing drawn, so a sketch may also
    /// serve as a plane.
    fn publish_plane(&mut self, plane: Plane) {
        self.publish_sketch(plane, Vec::new(), Freedom::default());
    }

    /// The plane that feature `id` published: a reference plane, or a sketch's plane. Waits
    /// as [`ModelingApi::sketch`] does.
    fn feature_plane(&mut self, id: &FeatureId) -> Result<Plane, FeatureError> {
        let sketch = self.sketch(id)?;
        match sketch.space {
            None => Ok(sketch.plane),
            Some(_) => Err(FeatureError::invalid("a 3D sketch has no plane")),
        }
    }

    /// The curves where a selected face crosses `plane` (SolidWorks' Intersection Curve);
    /// none if they do not meet.
    fn section_of(
        &mut self,
        face: (BodyRef, Named),
        plane: &Plane,
    ) -> Result<Vec<ModelShape>, FeatureError> {
        let _ = (face, plane);
        Err(FeatureError::kernel(
            "intersection curves are not available here",
        ))
    }

    /// Resolves a selection against the part's bodies as they are before this feature.
    /// Fails with [`ErrorKind::Waiting`] if the selection depends on something suspended.
    fn select(&mut self, selection: &Selection) -> Result<Selected, FeatureError>;

    /// The plane of a selected planar face, for sketching on it: its normal points out of
    /// the material, and its origin is the part's origin projected onto the face's plane, so
    /// it does not move when the face's outline changes.
    fn plane_of(&mut self, face: (BodyRef, Named)) -> Result<Plane, FeatureError>;

    /// The outer boundary of a selected face, for end caps and gussets.
    fn face_rim(&mut self, face: (BodyRef, Named)) -> Result<FaceRim, FeatureError> {
        let _ = face;
        Err(FeatureError::kernel("faces cannot be outlined here"))
    }

    /// The axis, radius and length of a selected cylindrical face, for threads.
    fn cylinder_of(&mut self, face: (BodyRef, Named)) -> Result<CylinderFace, FeatureError> {
        let _ = face;
        Err(FeatureError::kernel(
            "cylindrical faces cannot be measured here",
        ))
    }

    /// The shape of a selected edge or vertex. A face is [`ModelShape::Other`].
    fn shape_of(&mut self, item: (BodyRef, Named)) -> Result<ModelShape, FeatureError>;

    /// A box around the part's bodies as they are now (smallest and largest corner), from the
    /// kernel's surfaces, or from a coarse mesh where it has no box: then it may fall short of
    /// a curved face by up to [`BOUNDS_SLACK`] mm. `None`
    /// with no bodies or a kernel that cannot tell. For end conditions such as "through all".
    fn part_bounds(&mut self) -> Option<(P3, P3)> {
        None
    }

    /// Where the material of the part first ends inside `probe`, a body this feature made and
    /// has not added. Distances are measured from `origin` along the unit vector `along`: the
    /// far end of the first stretch of material, and where the next one starts if there is
    /// one. `None` if the probe meets no material. The part is not changed.
    fn first_stretch(
        &mut self,
        probe: BodyRef,
        origin: P3,
        along: V3,
    ) -> Result<Option<(f64, Option<f64>)>, FeatureError> {
        let _ = (probe, origin, along);
        Err(FeatureError::kernel("up to next is not available here"))
    }

    /// The part's bodies as they are now, in the order they were added.
    fn bodies(&self) -> Vec<BodyRef>;

    /// The volume of a body, or `None` where the kernel cannot tell. A feature uses it to see
    /// whether an operation did anything.
    fn volume(&mut self, body: BodyRef) -> Option<f64> {
        let _ = body;
        None
    }

    /// Sweeps `regions` of `sketch` along its plane normal. Returns one new body per region.
    /// The bodies are not part of the part until [`ModelingApi::add_body`] or a boolean
    /// puts them there. Sides are named after their sketch entities; `cap-start` is the cap
    /// nearer the sketch plane and `cap-end` the other one.
    fn extrude(
        &mut self,
        sketch: &Sketch,
        regions: &[Region],
        extent: Extent,
    ) -> Result<Vec<BodyRef>, FeatureError>;

    /// Sweeps `regions` along `extent`, as [`ModelingApi::extrude`], then cuts each back to
    /// where it first meets the part's one body: "up to next". The end face is named after
    /// the face it meets. An error if there is not exactly one body, if nothing lies ahead, or
    /// if the sketch lies inside the body.
    fn extrude_up_to_next(
        &mut self,
        sketch: &Sketch,
        regions: &[Region],
        extent: Extent,
    ) -> Result<Vec<BodyRef>, FeatureError> {
        let _ = (sketch, regions, extent);
        Err(FeatureError::kernel("up to next is not available here"))
    }

    /// Turns `regions` of `sketch` about the line through `axis` (two points in sketch
    /// coordinates; the turn is right-handed about the direction from the first to the
    /// second) from angle `turn.from` to `turn.to`, in radians from the sketch plane. A turn
    /// of 2π or more is a full turn, without caps. Returns one new body per region, as
    /// [`ModelingApi::extrude`]; sides are named after their sketch entities, and
    /// `cap-start` is the cap nearer the sketch plane.
    fn revolve(
        &mut self,
        sketch: &Sketch,
        regions: &[Region],
        axis: [[f64; 2]; 2],
        turn: Extent,
    ) -> Result<Vec<BodyRef>, FeatureError>;

    /// Sweeps `regions` of `profile` along `path` (drawn in `path_plane`). Returns one new body
    /// per region, not part of the part until [`ModelingApi::add_body`] or a boolean puts them
    /// there. Sides are named after their profile sketch entities; `cap-start` and `cap-end` are
    /// the ends of an open path.
    fn sweep(
        &mut self,
        profile: &Sketch,
        regions: &[Region],
        path: &[Curve2],
        path_plane: Plane,
    ) -> Result<Vec<BodyRef>, FeatureError> {
        let _ = (profile, regions, path, path_plane);
        Err(FeatureError::kernel("sweep is not available here"))
    }

    /// [`ModelingApi::sweep`] with the profile turned by `twist` (radians) from one end to the
    /// other, or grown in proportion to the distance of a `guide` curve (drawn in its plane)
    /// from the path. One of the two at most. Faces are named as for a plain sweep.
    fn sweep_shaped(
        &mut self,
        profile: &Sketch,
        regions: &[Region],
        path: &[Curve2],
        path_plane: Plane,
        twist: f64,
        guide: Option<(&[Curve2], Plane)>,
    ) -> Result<Vec<BodyRef>, FeatureError> {
        if twist == 0.0 && guide.is_none() {
            return self.sweep(profile, regions, path, path_plane);
        }
        Err(FeatureError::kernel(
            "twisted and guided sweeps are not available here",
        ))
    }

    /// A smooth [`ModelingApi::loft`] whose sections follow a centreline: `path`, lines and
    /// arcs drawn in `path_plane`, starting in the first section's plane and passing through the
    /// others in order. Named as a loft.
    fn loft_along(
        &mut self,
        sections: &[(&Sketch, &Region)],
        path: &[Curve2],
        path_plane: Plane,
    ) -> Result<Vec<BodyRef>, FeatureError> {
        let _ = (sections, path, path_plane);
        Err(FeatureError::kernel("loft is not available here"))
    }

    /// Carries `regions` of `profile` along a helix about `axis`, a line of the sketch plane in
    /// sketch coordinates, climbing from its first point towards its second. Returns one new
    /// body per region, not part of the part yet. Named as a sweep.
    fn helix(
        &mut self,
        profile: &Sketch,
        regions: &[Region],
        axis: [[f64; 2]; 2],
        helix: collet_kernel_api::geom::Helix,
    ) -> Result<Vec<BodyRef>, FeatureError> {
        let _ = (profile, regions, axis, helix);
        Err(FeatureError::kernel(
            "helical sweeps are not available here",
        ))
    }

    /// Builds a solid through `sections` (at least two `(sketch, region)` pairs), either `ruled`
    /// or smooth. Returns the new body(s), not part of the part until [`ModelingApi::add_body`] or
    /// a boolean puts them there. Sides are named after the first section's sketch entities;
    /// `cap-start` and `cap-end` are the first and last sections.
    fn loft(
        &mut self,
        sections: &[(&Sketch, &Region)],
        ruled: bool,
    ) -> Result<Vec<BodyRef>, FeatureError> {
        let _ = (sections, ruled);
        Err(FeatureError::kernel("loft is not available here"))
    }

    /// Moves one of the part's bodies by `motion`. It stays the same body: its faces keep
    /// their names and it keeps its place among the bodies. The old handle is used up.
    fn move_body(&mut self, body: BodyRef, motion: &Transform) -> Result<BodyRef, FeatureError> {
        let _ = (body, motion);
        Err(FeatureError::kernel("moving a body is not available here"))
    }

    /// Adds to the part a copy of one of its bodies, moved by `motion`. The copy's faces are
    /// named as copy `instance` of the faces they repeat, so a feature that makes several
    /// copies of one body gives each its own number, counted from `[1, 0]`.
    fn copy_body(
        &mut self,
        body: BodyRef,
        motion: &Transform,
        instance: [u32; 2],
    ) -> Result<BodyRef, FeatureError> {
        let _ = (body, motion, instance);
        Err(FeatureError::kernel("copying a body is not available here"))
    }

    /// Takes one of the part's bodies out of the part. Its handle is used up.
    fn remove_body(&mut self, body: BodyRef) -> Result<(), FeatureError> {
        let _ = body;
        Err(FeatureError::kernel(
            "removing a body is not available here",
        ))
    }

    /// Combines `target`, one of the part's bodies, with `tools`. The results take the
    /// target's place in the part; faces keep the names they had. A tool that was a body of
    /// the part leaves the part; a tool the feature made can be used again.
    fn boolean(
        &mut self,
        op: BoolOp,
        target: BodyRef,
        tools: &[BodyRef],
    ) -> Result<Vec<BodyRef>, FeatureError>;

    /// Rounds `edges` of the part's bodies with `radius`. Each body that has one of the
    /// edges is replaced by its rounded form; its other faces keep their names, and each new
    /// face is named after the edge (or corner) it replaced.
    fn fillet(&mut self, edges: &[(BodyRef, Named)], radius: f64) -> Result<(), FeatureError>;

    /// Bevels `edges` of the part's bodies, `distance` back from the edge on both faces.
    /// Naming as for [`ModelingApi::fillet`].
    fn chamfer(&mut self, edges: &[(BodyRef, Named)], distance: f64) -> Result<(), FeatureError>;

    /// Rounds each edge with its own radius (SolidWorks' multiple radius fillet). Naming as
    /// for [`ModelingApi::fillet`]. An edge listed twice must have the same radius.
    fn fillet_each(&mut self, edges: &[((BodyRef, Named), f64)]) -> Result<(), FeatureError> {
        let _ = edges;
        Err(FeatureError::kernel(
            "rounding edges by different radii is not available here",
        ))
    }

    /// Bevels each edge by its own size: one distance, two distances, or a distance and an
    /// angle. Naming as for [`ModelingApi::fillet`]. An edge listed twice must have the same size.
    fn chamfer_each(
        &mut self,
        edges: &[((BodyRef, Named), ChamferSpec)],
    ) -> Result<(), FeatureError> {
        let _ = edges;
        Err(FeatureError::kernel(
            "bevels by size per edge are not available here",
        ))
    }

    /// Tilts `faces` by `angle` (radians) about the line where each crosses `neutral`, so the
    /// body narrows along `neutral.normal` (the pull direction) for a positive angle. Each body
    /// with one of the faces is replaced; every face keeps its name.
    fn draft(
        &mut self,
        faces: &[(BodyRef, Named)],
        neutral: Plane,
        angle: f64,
    ) -> Result<(), FeatureError> {
        let _ = (faces, neutral, angle);
        Err(FeatureError::kernel("draft is not available here"))
    }

    /// Removes `faces` and closes the gap by extending the faces around them. Faces left
    /// keep their names.
    fn delete_faces(&mut self, faces: &[(BodyRef, Named)]) -> Result<(), FeatureError> {
        let _ = faces;
        Err(FeatureError::kernel("deleting faces is not available here"))
    }

    /// Pushes each of `faces` along its outward normal by `distance` (negative: into the
    /// body). The faces around follow. Every face keeps its name.
    fn offset_faces(
        &mut self,
        faces: &[(BodyRef, Named)],
        distance: f64,
    ) -> Result<(), FeatureError> {
        let _ = (faces, distance);
        Err(FeatureError::kernel(
            "offsetting faces is not available here",
        ))
    }

    /// Moves `faces` by `by`. Flat faces only are pushed by the part of `by` along their
    /// normals; with a curved face among them they are one feature (a hole, a boss) that
    /// moves as a whole. Every face keeps its name.
    fn move_faces(&mut self, faces: &[(BodyRef, Named)], by: P3) -> Result<(), FeatureError> {
        let _ = (faces, by);
        Err(FeatureError::kernel("moving faces is not available here"))
    }

    /// Tilts the sides of bodies this feature made and has not added to the part (a sweep's
    /// result) about `neutral`, as [`ModelingApi::draft`] does for faces of the part: the
    /// body narrows along `neutral.normal` for a positive angle (widens for a negative one).
    /// Every face that is not a cap square to `neutral.normal` is tilted. The new bodies
    /// replace the old ones and keep their face names.
    fn draft_swept(
        &mut self,
        bodies: &[BodyRef],
        neutral: Plane,
        angle: f64,
    ) -> Result<Vec<BodyRef>, FeatureError> {
        let _ = (bodies, neutral, angle);
        Err(FeatureError::kernel("draft is not available here"))
    }

    /// Splits `target` (one of the part's bodies) by `plane`. The resulting bodies replace
    /// `target` in the part; continuing faces keep their names and new cut faces are named from
    /// this feature.
    fn split(&mut self, target: BodyRef, plane: Plane) -> Result<Vec<BodyRef>, FeatureError> {
        let _ = (target, plane);
        Err(FeatureError::kernel("split is not available here"))
    }

    /// Splits `target` (one of the part's bodies) along the surfaces of `tools` (bodies this
    /// feature made, not in the part): what lies outside them and what lies inside both stay,
    /// as bodies of the part. Faces keep their names and the cut faces are named after the
    /// tools' faces. An error if the tools do not cut the body.
    fn split_with(
        &mut self,
        target: BodyRef,
        tools: &[BodyRef],
    ) -> Result<Vec<BodyRef>, FeatureError> {
        let _ = (target, tools);
        Err(FeatureError::kernel("split is not available here"))
    }

    /// Rounds `centre`, a planar face of one of the part's bodies, across the whole of its width
    /// with a half-cylinder tangent to the two parallel planar `sides` (a full round, radius half
    /// the gap between them). The centre face is consumed; its name goes to the cylindrical
    /// face and every other face keeps its name. Fails with a reason if the sides are not
    /// parallel planes, the centre face is not square to them or does not run from one to the
    /// other, or the faces belong to different bodies.
    fn full_round(
        &mut self,
        centre: (BodyRef, Named),
        sides: [(BodyRef, Named); 2],
    ) -> Result<(), FeatureError> {
        let _ = (centre, sides);
        Err(FeatureError::kernel(
            "the kernel does not support a full round".to_owned(),
        ))
    }

    /// Rounds between two faces of one body that need not meet (a face fillet): two flat
    /// faces, or a flat face and a cylinder square to it. The faces between them are
    /// consumed, and the round face is named from both.
    fn face_fillet(
        &mut self,
        faces: [(BodyRef, Named); 2],
        radius: f64,
    ) -> Result<(), FeatureError> {
        let _ = (faces, radius);
        Err(FeatureError::kernel(
            "the kernel does not support a face fillet".to_owned(),
        ))
    }

    /// Hollows one body inward by `thickness`, removing `faces` (an empty list hollows the
    /// part's single body as a closed hollow solid). All picked faces must belong to one body.
    /// Outer faces keep their names and each new inner face is named from the face it offset.
    fn shell(&mut self, faces: &[(BodyRef, Named)], thickness: f64) -> Result<(), FeatureError> {
        let _ = (faces, thickness);
        Err(FeatureError::kernel(
            "the kernel does not support shell".to_owned(),
        ))
    }

    /// Reads the STEP file the part keeps under `file` (the content hash that names it in
    /// [`collet_doc::Part::imports`]) and returns one new body per solid in it. The bodies
    /// are not part of the part until [`ModelingApi::add_body`] puts them there.
    ///
    /// Imported faces are named from their geometry (`feature/imported/#k`), so a reference
    /// survives a rebuild, a reload and a kernel that lists faces in another order. Faces that
    /// geometry cannot tell apart share a name and the import warns about them.
    ///
    /// `order` is one geometric fingerprint per body, in the order the feature recorded
    /// when the file was imported. Bodies come back in that order; bodies it does not list
    /// follow, sorted by fingerprint, with a warning. With an empty `order` all bodies are
    /// sorted by fingerprint. Either way the order never depends on the kernel.
    fn import_step(&mut self, file: &str, order: &[String]) -> Result<Vec<BodyRef>, FeatureError>;

    /// The bodies of another part of the project, as that part is built up to its rollback
    /// bar (hidden bodies too), in its body order. They are new bodies of this feature, not
    /// yet part of this part; their faces are named as copies of the source's faces. The
    /// feature must list the part in [`crate::FeatureKind::source_parts`].
    fn insert_part(&mut self, part: &DocId) -> Result<Vec<BodyRef>, FeatureError> {
        let _ = part;
        Err(FeatureError::kernel(
            "inserting a part is not available here",
        ))
    }

    /// The body of the planar face `from` measured as a sheet, by laying it flat with K-factor
    /// `k`; an error that says why if it cannot be.
    fn sheet_shape(
        &mut self,
        _from: (BodyRef, Named),
        _k: f64,
    ) -> Result<SheetShape, FeatureError> {
        Err(FeatureError::invalid("sheet metal is not available here"))
    }

    /// The first earlier feature of the part of type `type_name` that was built: where a
    /// sheet metal feature finds the sheet's thickness and bend radius.
    fn first_built(&mut self, type_name: &str) -> Option<Arc<Feature>> {
        let _ = type_name;
        None
    }

    /// Feature `id`, if it is earlier in the part and was built: where a feature that works
    /// on another feature reads what it was made with.
    fn built(&mut self, id: &FeatureId) -> Option<Arc<Feature>> {
        let _ = id;
        None
    }

    /// The straight edge `edge` and the two flat faces that meet there; an error if the
    /// edge is curved or a face is not flat.
    fn flat_edge(&mut self, edge: (BodyRef, Named)) -> Result<FlatEdge, FeatureError> {
        let _ = edge;
        Err(FeatureError::kernel("edges cannot be measured here"))
    }

    /// True if a flat face of the part lies in `plane` and faces the same way as its
    /// normal: the material is behind the plane, so a tab drawn there grows backwards.
    fn material_behind(&mut self, plane: &Plane) -> bool {
        let _ = plane;
        false
    }

    /// The centre of volume of a body, or `None` where the kernel cannot tell. Where a cut
    /// leaves two pieces, it says which is which.
    fn centre(&mut self, body: BodyRef) -> Option<P3> {
        let _ = body;
        None
    }

    /// The flat faces of `body` that lie in the plane through `origin` and face along
    /// `normal`: for each, how far it runs along `along`, measured from `origin`.
    fn end_faces(&mut self, body: BodyRef, origin: P3, normal: V3, along: V3) -> Vec<(f64, f64)> {
        let _ = (body, origin, normal, along);
        Vec::new()
    }

    /// Adds a body this feature made to the part.
    fn add_body(&mut self, body: BodyRef) -> Result<(), FeatureError>;

    /// Attaches a note to the feature without failing it.
    fn warn(&mut self, message: String);
}
