//! The free functions the builder uses.

use super::*;

/// The faces picked for a direct edit.
pub(super) fn picked_faces(
    faces: &[(BodyRef, Named)],
    verb: &str,
) -> Result<Vec<(BodyRef, FaceId)>, FeatureError> {
    let mut picked = Vec::with_capacity(faces.len());
    for (body, entity) in faces {
        let Named::Face(face) = entity else {
            return Err(FeatureError::invalid(format!(
                "only faces can be picked to {verb}"
            )));
        };
        picked.push((*body, *face));
    }
    if picked.is_empty() {
        return Err(FeatureError::invalid(format!(
            "there are no faces to {verb}"
        )));
    }
    Ok(picked)
}

/// Whether a flat face of `topology` lies in the plane through `origin` with `normal`.
pub(super) fn touches_plane(topology: &Topology, origin: &P3, normal: &[f64; 3]) -> bool {
    topology.faces.iter().any(|face| {
        let Surface::Plane {
            origin: at,
            normal: n,
        } = &face.surface
        else {
            return false;
        };
        let along: f64 = (0..3).map(|k| (at[k] - origin[k]) * normal[k]).sum();
        let parallel: f64 = (0..3).map(|k| n[k] * normal[k]).sum::<f64>().abs();
        along.abs() < 1e-6 && parallel > 1.0 - 1e-9
    })
}

/// The sort key of one piece of a body that fell apart: the largest volume first, then the
/// centre of volume by x, y, z, in the part's own coordinates to 0.1 µm, so it does not move
/// when the kernel lists things in another order. Volumes are compared in steps of a ten
/// thousandth of the `largest` piece: the two halves of a symmetric cut differ by rounding
/// noise only (the owner's part of 2026-11-16: 621.699 against 621.698 mm³), and noise must not
/// choose; their centres do. Two pieces the same in both are the same shape in the same place.
pub(super) fn geometric_order(volume: f64, centroid: [f64; 3], largest: f64) -> (i64, [i64; 3]) {
    let q = |x: f64| (x * 1e4).round() as i64;
    let step = (largest * 1e-4).max(1e-4);
    (
        -((volume / step).round() as i64),
        [q(centroid[0]), q(centroid[1]), q(centroid[2])],
    )
}

/// The order to make imported bodies in: the indices of `found` (the fingerprints in kernel
/// order) listed by `recorded`, then the others sorted by fingerprint. Also how many were
/// not recorded, when something was.
pub(super) fn body_order(found: &[&str], recorded: &[String]) -> (Vec<usize>, usize) {
    let mut taken = vec![false; found.len()];
    let mut sequence = Vec::with_capacity(found.len());
    for want in recorded {
        if let Some(i) = (0..found.len()).find(|i| !taken[*i] && found[*i] == want) {
            taken[i] = true;
            sequence.push(i);
        }
    }
    let mut rest: Vec<usize> = (0..found.len()).filter(|i| !taken[*i]).collect();
    // Equal fingerprints are bodies of identical geometry; which comes first cannot matter.
    rest.sort_by(|a, b| found[*a].cmp(found[*b]));
    let unlisted = if recorded.is_empty() { 0 } else { rest.len() };
    sequence.extend(rest);
    (sequence, unlisted)
}

pub(super) fn curve(path: &Path) -> Curve2 {
    match *path {
        Path::Line { from, to } => Curve2::Line { from, to },
        Path::Arc {
            center,
            from,
            to,
            ccw,
        } => Curve2::Arc {
            from,
            to,
            center,
            ccw,
        },
        Path::Circle { center, radius } => Curve2::Circle { center, radius },
        Path::Ellipse {
            center,
            major,
            minor,
        } => Curve2::Ellipse {
            center,
            major: [major[0] - center[0], major[1] - center[1]],
            minor: (minor[0] - center[0]).hypot(minor[1] - center[1]),
        },
        Path::Spline { ref spans } => Curve2::Spline {
            spans: spans.clone(),
        },
    }
}

/// The kernel's profile of `regions`, each segment tagged, and the sketch entity behind each
/// tag.
pub(super) fn tagged_profile(regions: &[Region]) -> (Profile, BTreeMap<EntityTag, EntityId>) {
    let mut entities = BTreeMap::new();
    let mut tagged = |lp: &collet_sketch::Loop| Loop {
        segments: lp
            .segments
            .iter()
            .map(|s| {
                let tag = EntityTag(entities.len() as u32);
                entities.insert(tag, s.entity.clone());
                Segment {
                    tag,
                    curve: curve(&s.path),
                }
            })
            .collect(),
    };
    let profile = Profile {
        regions: regions
            .iter()
            .map(|r| collet_kernel_api::Region {
                outer: tagged(&r.outer),
                holes: r.holes.iter().map(&mut tagged).collect(),
            })
            .collect(),
    };
    (profile, entities)
}

pub(super) fn name_text(name: &collet_doc::AnyName) -> String {
    match name {
        collet_doc::AnyName::Face(n) => n.to_string(),
        collet_doc::AnyName::Edge(n) => n.to_string(),
        collet_doc::AnyName::Vertex(n) => n.to_string(),
    }
}

/// The size of each picked edge, by body. An edge picked twice must have one size.
pub(super) fn sizes_by_edge<S: Copy + PartialEq>(
    edges: &[((BodyRef, Named), S)],
) -> Result<BTreeMap<BodyRef, BTreeMap<EdgeId, S>>, FeatureError> {
    let mut sizes: BTreeMap<BodyRef, BTreeMap<EdgeId, S>> = BTreeMap::new();
    for ((body, entity), size) in edges {
        let Named::Edge(edge) = entity else {
            return Err(FeatureError::invalid("only edges can be blended"));
        };
        let per_body = sizes.entry(*body).or_default();
        if let Some(had) = per_body.insert(*edge, *size)
            && had != *size
        {
            return Err(FeatureError::invalid(
                "an edge is listed twice with different sizes",
            ));
        }
    }
    if sizes.is_empty() {
        return Err(FeatureError::invalid("there are no edges to work on"));
    }
    Ok(sizes)
}

#[cfg(test)]
mod tests {
    use super::body_order;

    #[test]
    fn imported_bodies_keep_the_recorded_order_whatever_the_kernel_lists() {
        let recorded = ["c".to_owned(), "a".to_owned(), "b".to_owned()];
        let (order, unlisted) = body_order(&["a", "b", "c"], &recorded);
        assert_eq!((order, unlisted), (vec![2, 0, 1], 0));
        let (order, _) = body_order(&["b", "c", "a"], &recorded);
        assert_eq!(order, vec![1, 2, 0]);
    }

    #[test]
    fn bodies_the_record_lacks_follow_sorted_and_are_counted() {
        let recorded = ["b".to_owned()];
        let (order, unlisted) = body_order(&["z", "b", "a"], &recorded);
        assert_eq!((order, unlisted), (vec![1, 2, 0], 2));
    }

    #[test]
    fn without_a_record_the_bodies_are_sorted_by_fingerprint() {
        let (order, unlisted) = body_order(&["z", "a", "m"], &[]);
        assert_eq!((order, unlisted), (vec![1, 2, 0], 0));
    }

    #[test]
    fn a_recorded_body_that_is_gone_is_skipped() {
        let recorded = ["gone".to_owned(), "a".to_owned()];
        let (order, unlisted) = body_order(&["a"], &recorded);
        assert_eq!((order, unlisted), (vec![0], 0));
    }
}
