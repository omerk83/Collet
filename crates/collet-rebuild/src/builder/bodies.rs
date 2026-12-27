//! Whole bodies of the part moved, copied and removed.

use std::collections::BTreeMap;
use std::sync::Arc;

use collet_core::DocId;
use collet_kernel_api::geom::{P3, cross, dot, scale, sub, unit};
use collet_kernel_api::{
    BodyId, Curve2, PathSegment, Plane, ResultBody, SectionCurve, Surface, SweepOptions, SweepPath,
    TessTol, Transform,
};
use collet_naming::Entity as Named;
use collet_sketch::Region;

use super::{Builder, Loose, Slot, from_kernel, tagged_profile};
use crate::api::{BodyRef, CylinderFace, FeatureError, ModelShape, Sketch};
use crate::state::Body;

impl Builder<'_> {
    /// A cylindrical face's axis, radius, extent and side, the extent and side read from its
    /// mesh.
    pub(super) fn cylinder_face(
        &mut self,
        face: (BodyRef, Named),
    ) -> Result<CylinderFace, FeatureError> {
        let (id, _, topology) = self.parts_of(face.0)?;
        let Named::Face(wanted) = face.1 else {
            return Err(FeatureError::invalid("a thread needs a cylindrical face"));
        };
        let Some(Surface::Cylinder {
            origin,
            axis,
            radius,
        }) = topology.face(wanted).map(|f| f.surface)
        else {
            return Err(FeatureError::invalid("a thread needs a cylindrical face"));
        };
        let mut axis =
            unit(axis).ok_or_else(|| FeatureError::kernel("a cylinder without an axis"))?;
        // Point it the positive way (by Z, then Y, then X): the kernel's choice of direction
        // must not decide which end a thread starts from.
        let leading = [2, 1, 0].into_iter().find(|&i| axis[i].abs() > 1e-9);
        if leading.is_some_and(|i| axis[i] < 0.0) {
            axis = scale(axis, -1.0);
        }
        let tolerance = TessTol {
            linear: crate::api::BOUNDS_SLACK,
            angular: 0.5,
        };
        let mesh = self
            .site
            .kernel
            .tessellate(id, &tolerance)
            .map_err(from_kernel)?;
        let mut span = (f64::INFINITY, f64::NEG_INFINITY);
        let mut outward = 0.0;
        for (triangle, of) in mesh.triangles.iter().zip(&mesh.triangle_face) {
            if *of != wanted {
                continue;
            }
            let [a, b, c] = triangle.map(|i| mesh.positions[i as usize]);
            for p in [a, b, c] {
                let h = dot(sub(p, origin), axis);
                span = (span.0.min(h), span.1.max(h));
            }
            // The mesh faces out of the material; compare with the way out from the axis.
            let from_axis = sub(a, origin);
            let radial = sub(from_axis, scale(axis, dot(from_axis, axis)));
            outward += dot(cross(sub(b, a), sub(c, a)), radial);
        }
        if span.1 <= span.0 || !(span.1 - span.0).is_finite() {
            return Err(FeatureError::kernel("the face has no length"));
        }
        Ok(CylinderFace {
            origin,
            axis,
            radius,
            span,
            outer: outward > 0.0,
        })
    }

    /// Points whose box is the body's: the corners of the kernel's own box, or for a kernel
    /// without one, the points of a coarse mesh (they lie on the faces, so the box is never
    /// too large, and it falls short of a curved face by no more than the mesh's tolerance).
    pub(super) fn points_around(&mut self, id: BodyId) -> Option<Vec<P3>> {
        if let Ok((low, high)) = self.site.kernel.bounds(id) {
            return Some(vec![low, high]);
        }
        let tolerance = TessTol {
            linear: crate::api::BOUNDS_SLACK,
            angular: 0.5,
        };
        Some(self.site.kernel.tessellate(id, &tolerance).ok()?.positions)
    }

    /// Both lofts of the modelling API: between the sections, or along a centreline.
    pub(super) fn lofted(
        &mut self,
        sections: &[(&Sketch, &Region)],
        ruled: bool,
        centreline: Option<(&[Curve2], Plane)>,
    ) -> Result<Vec<BodyRef>, FeatureError> {
        self.check_cancelled()?;
        if sections.len() < 2 {
            return Err(FeatureError::invalid("a loft needs at least two sections"));
        }
        let mut built = Vec::with_capacity(sections.len());
        let mut first_entities = BTreeMap::new();
        for (i, &(sketch, region)) in sections.iter().enumerate() {
            let (profile, entities) = tagged_profile(std::slice::from_ref(region));
            if i == 0 {
                first_entities = entities;
            }
            built.push((profile, sketch.plane));
        }
        let out = match centreline {
            None => self.site.kernel.loft(&built, ruled),
            Some((curves, plane)) => {
                let spine = from_plane(
                    sweep_path(curves, &plane, "centreline")?,
                    &built[0].1,
                    "centreline: neither end of it is in the first profile's plane",
                )?;
                self.site.kernel.loft_along(&built, &spine)
            }
        }
        .map_err(|e| FeatureError::kernel(e.to_string()))?;
        self.sweep_results(out, &first_entities, false)
    }

    /// Both sweeps of the modelling API: plain, twisted or guided.
    pub(super) fn swept(
        &mut self,
        profile: &Sketch,
        regions: &[Region],
        path: &[Curve2],
        path_plane: Plane,
        twist: f64,
        guide: Option<(&[Curve2], Plane)>,
    ) -> Result<Vec<BodyRef>, FeatureError> {
        self.check_cancelled()?;
        let spine = from_plane(
            sweep_path(path, &path_plane, "path")?,
            &profile.plane,
            "path: neither end of the path is in the profile's plane; a sweep starts at its profile",
        )?;
        let guide = match guide {
            None => None,
            Some((curves, plane)) => Some(sweep_path(curves, &plane, "guide")?),
        };
        let (profile_data, entities) = tagged_profile(regions);
        let out = self
            .site
            .kernel
            .sweep_with(
                &profile_data,
                &profile.plane,
                &spine,
                &SweepOptions { twist, guide },
            )
            .map_err(|e| FeatureError::kernel(e.to_string()))?;
        self.sweep_results(out, &entities, false)
    }

    /// `from` moved by `motion`: named as copy `k` of itself, or with no `k` keeping its
    /// names.
    pub(super) fn moved(
        &mut self,
        from: Loose,
        motion: &Transform,
        k: Option<[u32; 2]>,
    ) -> Result<Loose, FeatureError> {
        let out = self
            .site
            .kernel
            .transform(from.kernel, motion)
            .map_err(from_kernel)?;
        self.warnings.extend(out.warnings);
        self.created.extend(out.bodies.iter().map(|b| b.id));
        let Ok([body]) = <[ResultBody; 1]>::try_from(out.bodies) else {
            return Err(FeatureError::kernel("a motion made more than one body"));
        };
        self.adopt(body, &BTreeMap::new(), false, &[&from.names], k)
    }

    /// [`crate::api::ModelingApi::section_of`].
    pub(super) fn face_section(
        &mut self,
        face: (BodyRef, Named),
        plane: &Plane,
    ) -> Result<Vec<ModelShape>, FeatureError> {
        self.check_cancelled()?;
        let Named::Face(id) = face.1 else {
            return Err(FeatureError::invalid("only a face can be cut by a plane"));
        };
        let (body, _, _) = self.parts_of(face.0)?;
        let curves = self
            .site
            .kernel
            .section(body, id, plane)
            .map_err(from_kernel)?;
        Ok(curves
            .into_iter()
            .map(|curve| match curve {
                SectionCurve::Line { from, to } => ModelShape::Line { from, to },
                SectionCurve::Arc {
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
                SectionCurve::Circle {
                    center,
                    axis,
                    radius,
                } => ModelShape::Circle {
                    center,
                    axis,
                    radius,
                },
                SectionCurve::Other => ModelShape::Other,
            })
            .collect())
    }

    /// [`crate::api::ModelingApi::insert_part`].
    pub(super) fn copy_in(&mut self, part: &DocId) -> Result<Vec<BodyRef>, FeatureError> {
        self.check_cancelled()?;
        let Some(found) = self.site.inserted.get(part) else {
            return Err(FeatureError::invalid(
                "this feature did not name the part as one it builds from",
            ));
        };
        let sources = found.as_ref().map_err(Clone::clone)?.clone();
        let mut made = Vec::with_capacity(sources.len());
        for source in sources {
            // A kernel body of the host's own, so that the two parts share nothing.
            let loose = self.moved(as_loose(&source), &Transform::IDENTITY, Some([1, 0]))?;
            made.push(self.push(Slot::Loose(Box::new(loose))));
        }
        Ok(made)
    }

    /// Where the body is among the part's bodies, and the body.
    fn part_body(&self, body: BodyRef) -> Result<(usize, Arc<Body>), FeatureError> {
        let place = self.part.iter().position(|r| *r == body);
        match (place, self.slot(body)?) {
            (Some(place), Slot::Part(found)) => Ok((place, found.clone())),
            _ => Err(FeatureError::invalid(
                "this is not one of the part's bodies",
            )),
        }
    }

    /// [`crate::api::ModelingApi::move_body`].
    pub(super) fn move_part_body(
        &mut self,
        body: BodyRef,
        motion: &Transform,
    ) -> Result<BodyRef, FeatureError> {
        self.check_cancelled()?;
        let (place, from) = self.part_body(body)?;
        let loose = self.moved(as_loose(&from), motion, None)?;
        let moved = self.push(part(from.key.clone(), loose));
        self.part[place] = moved;
        self.slots[body.0 as usize] = Slot::Gone;
        Ok(moved)
    }

    /// [`crate::api::ModelingApi::copy_body`].
    pub(super) fn copy_part_body(
        &mut self,
        body: BodyRef,
        motion: &Transform,
        instance: [u32; 2],
    ) -> Result<BodyRef, FeatureError> {
        self.check_cancelled()?;
        let (_, from) = self.part_body(body)?;
        let loose = self.moved(as_loose(&from), motion, Some(instance))?;
        let key = self.new_key();
        let copy = self.push(part(key, loose));
        self.part.push(copy);
        Ok(copy)
    }

    /// [`crate::api::ModelingApi::remove_body`].
    pub(super) fn remove_part_body(&mut self, body: BodyRef) -> Result<(), FeatureError> {
        self.check_cancelled()?;
        let (place, _) = self.part_body(body)?;
        self.part.remove(place);
        self.slots[body.0 as usize] = Slot::Gone;
        Ok(())
    }
}

fn as_loose(body: &Body) -> Loose {
    Loose {
        kernel: body.kernel,
        names: body.names.clone(),
        topology: body.topology.clone(),
    }
}

fn part(key: crate::state::BodyKey, loose: Loose) -> Slot {
    Slot::Part(Arc::new(Body {
        key,
        kernel: loose.kernel,
        names: loose.names,
        topology: loose.topology,
    }))
}

fn sweep_path(curves: &[Curve2], plane: &Plane, what: &str) -> Result<SweepPath, FeatureError> {
    if curves.is_empty() {
        return Err(FeatureError::invalid(format!("the sweep {what} is empty")));
    }
    SweepPath::planar(curves, plane).ok_or_else(|| {
        FeatureError::invalid(format!(
            "the sweep {what} must be lines and arcs, not a full circle"
        ))
    })
}

/// `path` run from whichever end lies in `plane`, where the profile is.
fn from_plane(path: SweepPath, plane: &Plane, refused: &str) -> Result<SweepPath, FeatureError> {
    let off = |p: P3| dot(sub(p, plane.origin), plane.normal).abs() > 1e-6;
    if !off(path.from) {
        return Ok(path);
    }
    let mut starts = vec![path.from];
    for segment in &path.segments {
        starts.push(match *segment {
            PathSegment::Line { to } | PathSegment::Arc { to, .. } => to,
        });
    }
    let end = starts[path.segments.len()];
    if off(end) {
        return Err(FeatureError::invalid(refused));
    }
    let segments = path
        .segments
        .iter()
        .zip(&starts)
        .rev()
        .map(|(segment, &start)| match *segment {
            PathSegment::Line { .. } => PathSegment::Line { to: start },
            PathSegment::Arc { via, .. } => PathSegment::Arc { via, to: start },
        })
        .collect();
    Ok(SweepPath {
        from: end,
        segments,
    })
}
