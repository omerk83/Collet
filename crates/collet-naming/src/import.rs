//! Names for faces that came from a file.
//!
//! A STEP file has no face names, and the order in which a kernel lists its faces is never a
//! reference (rule N1). An imported face is therefore named from its own geometry, in the
//! part's frame:
//!
//! 1. The **class key**: the surface class and its parameters. A plane is its outward normal
//!    and its offset along it; a cylinder is its axis direction (the sign does not matter), the
//!    point of the axis nearest the part's origin and its radius; a cone, a sphere and a torus
//!    likewise. Lengths are quantised to a millionth of the part's size, angles and directions
//!    to a millionth. Anything else is its area.
//! 2. Faces that share a class key (two halves of one cylinder) are told apart by a second,
//!    geometric key: the point the kernel reports on each face, quantised the same way.
//! 3. Faces that still share a key keep one name, are marked unverified, and the import
//!    reports a warning: a reference to that name then selects all of them. Nothing is guessed.
//!
//! The name is `feature/imported/#k` where `k` is a 32-bit digest of the key text. The same
//! file always gives the same names, and an edited file keeps the names of the faces it did
//! not change as long as the part stays within the same power of ten in size (the quantum
//! is a power of ten for exactly that reason).

use std::collections::BTreeMap;

use collet_core::FeatureId;
use collet_doc::{Role, Source, TopoName};
use collet_kernel_api::geom::{P3, V3, dot};
use collet_kernel_api::{Surface, Topology};

/// The names of an imported body's faces, in the topology's face order, and what is worth
/// telling the user about them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedNames {
    /// One name per face.
    pub names: Vec<TopoName>,
    /// True for a face whose name no other face of the body has: the geometry names it
    /// exactly. A face that shares its name (a tie) is not verified.
    pub verified: Vec<bool>,
    /// Faces that geometry could not tell apart, one sentence per shared name.
    pub warnings: Vec<String>,
    /// A digest of the body's geometry, independent of the kernel's face order: the same for
    /// the same body whatever order the kernel lists its faces in.
    pub fingerprint: String,
}

/// Names the faces of an imported body from their geometry. `feature` is the import feature.
pub fn imported_names(feature: &FeatureId, topology: &Topology) -> ImportedNames {
    let unit = quantum(topology);
    let q = |v: f64| (v / unit).round() as i64;
    let qp = |p: P3| format!("{},{},{}", q(p[0]), q(p[1]), q(p[2]));
    let qd = |d: V3| {
        let r = |v: f64| (v * 1e6).round() as i64;
        format!("{},{},{}", r(d[0]), r(d[1]), r(d[2]))
    };

    let class_keys: Vec<String> = topology
        .faces
        .iter()
        .map(|face| match face.surface {
            Surface::Plane { origin, normal } => {
                format!("plane n={} d={}", qd(normal), q(dot(normal, origin)))
            }
            Surface::Cylinder {
                origin,
                axis,
                radius,
            } => {
                let axis = canonical(axis);
                format!(
                    "cylinder a={} p={} r={}",
                    qd(axis),
                    qp(on_axis(origin, axis)),
                    q(radius)
                )
            }
            Surface::Cone {
                apex,
                axis,
                half_angle,
            } => format!(
                "cone a={} p={} h={}",
                qd(axis),
                qp(apex),
                (half_angle * 1e6).round() as i64
            ),
            Surface::Sphere { center, radius } => {
                format!("sphere c={} r={}", qp(center), q(radius))
            }
            Surface::Torus {
                center,
                axis,
                major,
                minor,
            } => format!(
                "torus a={} c={} R={} r={}",
                qd(canonical(axis)),
                qp(center),
                q(major),
                q(minor)
            ),
            Surface::Other => format!("other s={}", (face.area / (unit * unit)).round() as i64),
        })
        .collect();

    let mut by_class: BTreeMap<&str, usize> = BTreeMap::new();
    for key in &class_keys {
        *by_class.entry(key).or_default() += 1;
    }
    let keys: Vec<String> = topology
        .faces
        .iter()
        .zip(&class_keys)
        .map(|(face, key)| {
            if by_class[key.as_str()] > 1 {
                format!("{key} at={}", qp(face.point))
            } else {
                key.clone()
            }
        })
        .collect();

    let names: Vec<TopoName> = keys
        .iter()
        .map(|key| {
            TopoName::new(feature.clone(), Role::Imported).from(Source::Index(digest32(key)))
        })
        .collect();

    let mut shared: BTreeMap<&TopoName, Vec<usize>> = BTreeMap::new();
    for (i, name) in names.iter().enumerate() {
        shared.entry(name).or_default().push(i);
    }
    let verified = names.iter().map(|name| shared[name].len() == 1).collect();
    let warnings = shared
        .values()
        .filter(|faces| faces.len() > 1)
        .map(|faces| {
            let first = &class_keys[faces[0]];
            let what = first.split(' ').next().unwrap_or("face");
            format!(
                "{} imported {what} faces cannot be told apart by their geometry and share one \
                 name, so a reference to one of them selects all {}",
                faces.len(),
                faces.len()
            )
        })
        .collect();

    let mut sorted = keys;
    sorted.sort();
    ImportedNames {
        names,
        verified,
        warnings,
        fingerprint: format!("{:016x}", digest64(&sorted.join(";"))),
    }
}

/// A power of ten, a millionth of the part's size or less: names do not move when an edit
/// changes the size a little.
fn quantum(topology: &Topology) -> f64 {
    let mut low = [f64::INFINITY; 3];
    let mut high = [f64::NEG_INFINITY; 3];
    let points = topology
        .vertices
        .iter()
        .map(|v| v.point)
        .chain(topology.faces.iter().map(|f| f.point));
    for p in points {
        for axis in 0..3 {
            low[axis] = low[axis].min(p[axis]);
            high[axis] = high[axis].max(p[axis]);
        }
    }
    let size = (0..3)
        .map(|a| (high[a] - low[a]).max(0.0))
        .fold(0.0, f64::max);
    if size.is_finite() && size > 0.0 {
        10f64.powi(size.log10().floor() as i32 - 6)
    } else {
        1e-6
    }
}

/// An axis direction with a fixed sign: its first significant component is positive.
fn canonical(axis: V3) -> V3 {
    for c in axis {
        if c.abs() > 1e-9 {
            return if c < 0.0 { axis.map(|v| -v) } else { axis };
        }
    }
    axis
}

/// The point of the line through `origin` along unit `axis` that is nearest the world origin.
fn on_axis(origin: P3, axis: V3) -> P3 {
    let along = dot(origin, axis);
    [
        origin[0] - along * axis[0],
        origin[1] - along * axis[1],
        origin[2] - along * axis[2],
    ]
}

fn digest64(text: &str) -> u64 {
    // FNV-1a: stable across platforms and releases, which a name needs.
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn digest32(text: &str) -> u32 {
    let h = digest64(text);
    (h ^ (h >> 32)) as u32
}

#[cfg(test)]
mod tests {
    use super::*;
    use collet_kernel_api::{Face, Vertex};

    fn face(surface: Surface, point: P3) -> Face {
        Face {
            surface,
            loops: Vec::new(),
            area: 1.0,
            point,
        }
    }

    fn plane(normal: V3, offset: f64, point: P3) -> Face {
        let origin = [normal[0] * offset, normal[1] * offset, normal[2] * offset];
        face(Surface::Plane { origin, normal }, point)
    }

    fn half_cylinder(point: P3) -> Face {
        face(
            Surface::Cylinder {
                origin: [0.0, 0.0, 0.0],
                axis: [0.0, 0.0, 1.0],
                radius: 5.0,
            },
            point,
        )
    }

    fn body(faces: Vec<Face>) -> Topology {
        let corner = |p: P3| Vertex {
            point: p,
            edges: Vec::new(),
        };
        Topology {
            faces,
            edges: Vec::new(),
            vertices: vec![corner([-10.0, -10.0, 0.0]), corner([10.0, 10.0, 10.0])],
        }
    }

    fn feature() -> FeatureId {
        FeatureId::parse("f_7kq2m9xa").expect("id")
    }

    fn name_of(names: &ImportedNames, i: usize) -> String {
        names.names[i].to_string()
    }

    #[test]
    fn names_ignore_the_order_of_the_faces() {
        let a = plane([0.0, 0.0, 1.0], 10.0, [0.0, 0.0, 10.0]);
        let b = plane([0.0, 0.0, -1.0], 0.0, [0.0, 0.0, 0.0]);
        let c = half_cylinder([5.0, 0.0, 5.0]);
        let forward = imported_names(&feature(), &body(vec![a.clone(), b.clone(), c.clone()]));
        let backward = imported_names(&feature(), &body(vec![c, b, a]));
        assert_eq!(name_of(&forward, 0), name_of(&backward, 2));
        assert_eq!(name_of(&forward, 1), name_of(&backward, 1));
        assert_eq!(name_of(&forward, 2), name_of(&backward, 0));
        assert_eq!(forward.fingerprint, backward.fingerprint);
        assert!(forward.warnings.is_empty());
    }

    #[test]
    fn a_cylinder_axis_may_point_either_way() {
        let up = half_cylinder([5.0, 0.0, 5.0]);
        let mut down = up.clone();
        down.surface = Surface::Cylinder {
            origin: [0.0, 0.0, 7.0],
            axis: [0.0, 0.0, -1.0],
            radius: 5.0,
        };
        let a = imported_names(&feature(), &body(vec![up]));
        let b = imported_names(&feature(), &body(vec![down]));
        assert_eq!(a.names, b.names);
    }

    #[test]
    fn halves_of_a_cylinder_are_told_apart_by_a_second_key() {
        let names = imported_names(
            &feature(),
            &body(vec![
                half_cylinder([5.0, 0.0, 5.0]),
                half_cylinder([-5.0, 0.0, 5.0]),
            ]),
        );
        assert_ne!(names.names[0], names.names[1]);
        assert!(names.warnings.is_empty());
    }

    #[test]
    fn a_tie_that_survives_both_keys_is_a_warning() {
        let names = imported_names(
            &feature(),
            &body(vec![
                half_cylinder([5.0, 0.0, 5.0]),
                half_cylinder([5.0, 0.0, 5.0]),
            ]),
        );
        assert_eq!(names.names[0], names.names[1]);
        assert_eq!(names.warnings.len(), 1, "{:?}", names.warnings);
        assert!(names.warnings[0].contains("cylinder"));
    }

    #[test]
    fn a_small_edit_keeps_the_names_of_the_faces_it_did_not_touch() {
        let top = |height: f64| plane([0.0, 0.0, 1.0], height, [0.0, 0.0, height]);
        let side = || plane([1.0, 0.0, 0.0], 10.0, [10.0, 0.0, 5.0]);
        let before = imported_names(&feature(), &body(vec![top(10.0), side()]));
        let after = imported_names(&feature(), &body(vec![top(12.0), side()]));
        assert_ne!(
            before.names[0], after.names[0],
            "the moved face is a new face"
        );
        assert_eq!(before.names[1], after.names[1]);
    }
}
