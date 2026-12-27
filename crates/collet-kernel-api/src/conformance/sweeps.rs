//! Tier 1: sweeps, with closed-form volumes, areas and face classes.

use std::f64::consts::PI;

use super::helpers::*;
use super::{Case, CaseResult, Needs};
use crate::adapter::KernelAdapter;
use crate::caps::Op;
use crate::geom::{Axis, Plane, dot};
use crate::profile::{Extent, Loop, Profile, Region};
use crate::topology::{Convexity, Surface};

const MEASURE: &[Op] = &[Op::Extrude, Op::MassProperties, Op::Check];

pub(super) fn cases() -> Vec<Case> {
    let basic = Needs {
        ops: MEASURE,
        ..Needs::default()
    };
    let curved = Needs {
        ops: MEASURE,
        arcs: true,
        holes: true,
        ..Needs::default()
    };
    let revolve = Needs {
        ops: &[Op::Revolve, Op::MassProperties, Op::Check],
        ..Needs::default()
    };
    vec![
        Case {
            name: "box",
            tier: 1,
            needs: basic,
            run: box_,
        },
        Case {
            name: "l-prism",
            tier: 1,
            needs: basic,
            run: l_prism,
        },
        Case {
            name: "tilted-box",
            tier: 1,
            needs: basic,
            run: tilted_box,
        },
        Case {
            name: "two-areas",
            tier: 1,
            needs: basic,
            run: two_areas,
        },
        Case {
            name: "plate-with-hole",
            tier: 1,
            needs: curved,
            run: plate_with_hole,
        },
        Case {
            name: "revolve-full",
            tier: 1,
            needs: revolve,
            run: revolve_full,
        },
        Case {
            name: "revolve-quarter",
            tier: 1,
            needs: revolve,
            run: revolve_quarter,
        },
    ]
}

fn box_(k: &mut dyn KernelAdapter) -> CaseResult {
    let body = standard_block(k)?.id;
    solid(k, body, 8000.0, 1e-9)?;
    let mass = ok("mass properties", k.mass_properties(body))?;
    close("area", mass.area, 2.0 * (800.0 + 400.0 + 200.0), 1e-9)?;
    close_point("centroid", mass.centroid, [20.0, 10.0, 5.0], 1e-6)?;
    let topology = topology(k, body)?;
    expect_classes(&topology, &[("plane", 6)])?;
    ensure(
        topology.edges.len() == 12 && topology.vertices.len() == 8,
        || {
            format!(
                "expected 12 edges and 8 vertices, got {} and {}",
                topology.edges.len(),
                topology.vertices.len()
            )
        },
    )?;
    let total: f64 = topology.faces.iter().map(|f| f.area).sum();
    close("sum of face areas", total, mass.area, 1e-9)?;
    for (i, edge) in topology.edges.iter().enumerate() {
        ensure(edge.faces.len() == 2 && edge.vertices.len() == 2, || {
            format!("edge {i} of a box must have two faces and two vertices")
        })?;
    }
    // Every face's own point lies on its surface, and normals point outward.
    for (i, face) in topology.faces.iter().enumerate() {
        let Surface::Plane { normal, .. } = face.surface else {
            continue;
        };
        close(
            &format!("face {i} point on its plane"),
            plane_distance(&face.surface, face.point).unwrap_or(1.0),
            0.0,
            1e-7,
        )?;
        let outward = dot(crate::geom::sub(face.point, mass.centroid), normal);
        ensure(outward > 0.0, || {
            format!("the normal of face {i} points into the material")
        })?;
    }
    Ok(())
}

fn l_prism(k: &mut dyn KernelAdapter) -> CaseResult {
    let profile = Profile::of(Loop::polygon(&L_POINTS, 0));
    let output = ok(
        "extrude",
        k.extrude(
            &profile,
            &Plane::XY,
            &Extent {
                from: -5.0,
                to: 5.0,
            },
        ),
    )?;
    let body = one("extrude", output)?.id;
    solid(k, body, 5000.0, 1e-9)?;
    let mass = ok("mass properties", k.mass_properties(body))?;
    // Centroid of the L: foot 300 at (15, 5), leg 200 at (5, 20).
    close_point("centroid", mass.centroid, [11.0, 11.0, 0.0], 1e-6)?;
    let topology = topology(k, body)?;
    expect_classes(&topology, &[("plane", 8)])?;
    let upright = edges_along(&topology, [0.0, 0.0, 1.0]);
    ensure(upright.len() == 6, || {
        format!("expected 6 upright edges, got {}", upright.len())
    })?;
    let convexity: Vec<Convexity> = upright
        .iter()
        .filter_map(|e| topology.edge(*e).and_then(|e| e.convexity))
        .collect();
    if convexity.len() == upright.len() {
        let concave = convexity
            .iter()
            .filter(|c| **c == Convexity::Concave)
            .count();
        ensure(concave == 1, || {
            format!("expected one concave upright edge, got {concave}")
        })?;
    }
    Ok(())
}

fn tilted_box(k: &mut dyn KernelAdapter) -> CaseResult {
    let plane = Plane::new([10.0, -5.0, 3.0], [1.0, -1.0, 0.0], [1.0, 1.0, 1.0])
        .ok_or("could not build the plane")?;
    let output = ok(
        "extrude",
        k.extrude(
            &Profile::rectangle(40.0, 20.0),
            &plane,
            &Extent::blind(10.0),
        ),
    )?;
    let body = one("extrude", output)?.id;
    solid(k, body, 8000.0, 1e-9)?;
    let mass = ok("mass properties", k.mass_properties(body))?;
    close_point(
        "centroid",
        mass.centroid,
        plane.point([20.0, 10.0], 5.0),
        1e-6,
    )?;
    let topology = topology(k, body)?;
    let along_normal = topology
        .faces
        .iter()
        .filter(|f| matches!(f.surface, Surface::Plane { normal, .. } if dot(normal, plane.normal).abs() > 1.0 - 1e-9))
        .count();
    ensure(along_normal == 2, || {
        format!("expected 2 caps normal to the plane, got {along_normal}")
    })
}

fn two_areas(k: &mut dyn KernelAdapter) -> CaseResult {
    let region = |x: f64, size: f64, tag: u32| Region {
        outer: Loop::polygon(
            &[[x, 0.0], [x + size, 0.0], [x + size, size], [x, size]],
            tag,
        ),
        holes: Vec::new(),
    };
    let profile = Profile {
        regions: vec![region(0.0, 10.0, 0), region(50.0, 20.0, 4)],
    };
    let output = ok(
        "extrude",
        k.extrude(&profile, &Plane::XY, &Extent::blind(5.0)),
    )?;
    ensure(output.bodies.len() == 2, || {
        format!(
            "two separate areas give two bodies, got {}",
            output.bodies.len()
        )
    })?;
    let mut volumes = Vec::new();
    for body in &output.bodies {
        volumes.push(volume(k, body.id)?);
    }
    volumes.sort_by(f64::total_cmp);
    close("smaller body", volumes[0], 500.0, 1e-9)?;
    close("larger body", volumes[1], 2000.0, 1e-9)
}

/// The benchmark plate: 40 x 20 x 10 with a through hole of radius 5.
pub(super) fn plate_profile() -> Profile {
    Profile::rectangle(40.0, 20.0).with_hole(Loop::circle([20.0, 10.0], 5.0, 4))
}

fn plate_with_hole(k: &mut dyn KernelAdapter) -> CaseResult {
    let body = extrude(k, &plate_profile(), 10.0)?.id;
    solid(k, body, (800.0 - 25.0 * PI) * 10.0, 1e-9)?;
    let topology = topology(k, body)?;
    expect_classes(&topology, &[("plane", 6), ("cylinder", 1)])?;
    for face in &topology.faces {
        if let Surface::Cylinder { axis, radius, .. } = face.surface {
            close("hole radius", radius, 5.0, 1e-9)?;
            close("hole axis along Z", axis[2].abs(), 1.0, 1e-9)?;
            close("hole wall area", face.area, 2.0 * PI * 5.0 * 10.0, 1e-9)?;
        }
    }
    Ok(())
}

/// A stepped ring: radii 8 to 30 for a height of 6, then 8 to 15 for 44 more.
fn shaft() -> (Profile, Axis, f64) {
    let points = [
        [8.0, 0.0],
        [30.0, 0.0],
        [30.0, 6.0],
        [15.0, 6.0],
        [15.0, 50.0],
        [8.0, 50.0],
    ];
    let axis = Axis {
        origin: [0.0; 3],
        dir: Plane::XY.y(),
    };
    let volume = PI * ((30.0f64.powi(2) - 64.0) * 6.0 + (15.0f64.powi(2) - 64.0) * 44.0);
    (Profile::of(Loop::polygon(&points, 0)), axis, volume)
}

fn revolve_full(k: &mut dyn KernelAdapter) -> CaseResult {
    let (profile, axis, expected) = shaft();
    let output = ok("revolve", k.revolve(&profile, &Plane::XY, &axis, 2.0 * PI))?;
    let body = one("revolve", output)?.id;
    solid(k, body, expected, 1e-9)?;
    expect_classes(&topology(k, body)?, &[("plane", 3), ("cylinder", 3)])
}

fn revolve_quarter(k: &mut dyn KernelAdapter) -> CaseResult {
    let (profile, axis, expected) = shaft();
    let output = ok("revolve", k.revolve(&profile, &Plane::XY, &axis, PI / 2.0))?;
    let body = one("revolve", output)?.id;
    solid(k, body, expected / 4.0, 1e-9)?;
    // Three rings, three walls and the two flat ends of the quarter.
    expect_classes(&topology(k, body)?, &[("plane", 5), ("cylinder", 3)])
}
