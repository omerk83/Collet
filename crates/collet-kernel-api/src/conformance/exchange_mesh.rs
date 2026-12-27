//! Tier 5: exchange. Tier 6: tessellation.

use std::f64::consts::PI;

use super::helpers::*;
use super::sweeps::plate_profile;
use super::{Case, CaseResult, Needs};
use crate::adapter::{BodyId, ExchangeFormat, KernelAdapter, TessTol};
use crate::caps::Op;
use crate::geom::{Plane, cross, dot, norm, sub};
use crate::profile::{Extent, Loop, Profile};
use crate::topology::{FaceId, Surface};

pub(super) fn cases() -> Vec<Case> {
    let step = Needs {
        ops: &[
            Op::Extrude,
            Op::Import,
            Op::Export,
            Op::MassProperties,
            Op::Check,
        ],
        step: true,
        ..Needs::default()
    };
    let mesh = Needs {
        ops: &[Op::Extrude, Op::Tessellate, Op::MassProperties],
        ..Needs::default()
    };
    let curved = Needs {
        arcs: true,
        holes: true,
        ..mesh
    };
    vec![
        Case {
            name: "step-round-trip",
            tier: 5,
            needs: step,
            run: step_round_trip,
        },
        Case {
            name: "step-rejects-garbage",
            tier: 5,
            needs: step,
            run: step_rejects_garbage,
        },
        Case {
            name: "mesh-box",
            tier: 6,
            needs: mesh,
            run: mesh_box,
        },
        Case {
            name: "mesh-l-prism",
            tier: 6,
            needs: mesh,
            run: mesh_l_prism,
        },
        Case {
            name: "mesh-curved",
            tier: 6,
            needs: curved,
            run: mesh_curved,
        },
    ]
}

fn step_round_trip(k: &mut dyn KernelAdapter) -> CaseResult {
    let body = standard_block(k)?.id;
    let bytes = ok("export", k.export(ExchangeFormat::Step, &[body]))?;
    ensure(bytes.starts_with(b"ISO-10303-21"), || {
        "the export is not a STEP file".to_owned()
    })?;
    let imported = ok("import", k.import(ExchangeFormat::Step, &bytes))?;
    let [back] = imported.as_slice() else {
        return Err(format!("one body went out, {} came back", imported.len()));
    };
    solid(k, *back, 8000.0, 1e-7)?;
    expect_classes(&topology(k, *back)?, &[("plane", 6)])
}

fn step_rejects_garbage(k: &mut dyn KernelAdapter) -> CaseResult {
    let result = k.import(ExchangeFormat::Step, b"this is not a STEP file");
    ensure(result.is_err(), || {
        "garbage was imported without an error".to_owned()
    })?;
    // The adapter still works.
    standard_block(k).map(|_| ())
}

/// The checks every mesh must pass, against the body's exact properties.
fn check_mesh(
    k: &dyn KernelAdapter,
    body: BodyId,
    tolerance: &TessTol,
    volume_error: f64,
) -> CaseResult {
    let mesh = ok("tessellate", k.tessellate(body, tolerance))?;
    let topology = topology(k, body)?;
    let mass = ok("mass properties", k.mass_properties(body))?;
    mesh.check_watertight(1e-6)?;
    ensure(
        mesh.triangle_face
            .iter()
            .all(|f| (f.0 as usize) < topology.faces.len()),
        || "a triangle is tagged with a face that does not exist".to_owned(),
    )?;
    close("mesh volume", mesh.volume(), mass.volume, volume_error)?;
    for (i, face) in topology.faces.iter().enumerate() {
        let id = FaceId(i as u32);
        ensure(mesh.triangle_face.contains(&id), || {
            format!("face {i} has no triangles")
        })?;
        if matches!(face.surface, Surface::Plane { .. }) {
            // A planar face is meshed exactly, whatever the tolerance.
            close(
                &format!("meshed area of face {i}"),
                mesh.area(Some(id)),
                face.area,
                volume_error.max(1e-9),
            )?;
        }
        // Triangles of a face lie on that face's surface, within the tolerance, and face
        // outward.
        for (triangle, _) in mesh
            .triangles
            .iter()
            .zip(&mesh.triangle_face)
            .filter(|(_, f)| **f == id)
        {
            let corners = triangle.map(|v| mesh.positions[v as usize]);
            for corner in corners {
                let off = match face.surface {
                    Surface::Plane { .. } => plane_distance(&face.surface, corner).unwrap_or(0.0),
                    Surface::Cylinder {
                        origin,
                        axis,
                        radius,
                    } => {
                        let from_axis = sub(corner, origin);
                        let radial = sub(from_axis, crate::geom::scale(axis, dot(from_axis, axis)));
                        (norm(radial) - radius).abs()
                    }
                    _ => 0.0,
                };
                ensure(off <= tolerance.linear + 1e-7, || {
                    format!("a mesh vertex of face {i} is {off} off its surface")
                })?;
            }
            if let Surface::Plane { normal, .. } = face.surface {
                let facing = dot(
                    cross(sub(corners[1], corners[0]), sub(corners[2], corners[0])),
                    normal,
                );
                ensure(facing > 0.0, || {
                    format!("a triangle of face {i} faces inward")
                })?;
            }
        }
    }
    // Every edge has a polyline that runs between its vertices.
    for (i, edge) in topology.edges.iter().enumerate() {
        let line = mesh
            .edges
            .iter()
            .find(|p| p.edge.0 as usize == i)
            .ok_or_else(|| format!("edge {i} has no polyline"))?;
        ensure(line.points.len() >= 2, || {
            format!("the polyline of edge {i} is too short")
        })?;
        if let [a, b] = edge.vertices.as_slice() {
            let ends = [
                topology.vertices[a.0 as usize].point,
                topology.vertices[b.0 as usize].point,
            ];
            let (first, last) = (line.points[0], line.points[line.points.len() - 1]);
            let direct = norm(sub(first, ends[0])) + norm(sub(last, ends[1]));
            let swapped = norm(sub(first, ends[1])) + norm(sub(last, ends[0]));
            ensure(direct.min(swapped) < 1e-6, || {
                format!("the polyline of edge {i} does not run between its vertices")
            })?;
        }
    }
    Ok(())
}

fn mesh_box(k: &mut dyn KernelAdapter) -> CaseResult {
    let body = standard_block(k)?.id;
    check_mesh(k, body, &TessTol::default(), 1e-9)?;
    let bad = TessTol {
        linear: 0.0,
        angular: 0.3,
    };
    ensure(k.tessellate(body, &bad).is_err(), || {
        "a zero tolerance must be refused".to_owned()
    })
}

fn mesh_l_prism(k: &mut dyn KernelAdapter) -> CaseResult {
    let plane = Plane::new([1.0, 2.0, 3.0], [0.0, 1.0, 0.0], [1.0, 0.0, 1.0])
        .ok_or("could not build the plane")?;
    let profile = Profile::of(Loop::polygon(&L_POINTS, 0));
    let output = ok(
        "extrude",
        k.extrude(
            &profile,
            &plane,
            &Extent {
                from: -3.0,
                to: 7.0,
            },
        ),
    )?;
    let body = one("extrude", output)?.id;
    check_mesh(k, body, &TessTol::default(), 1e-9)
}

fn mesh_curved(k: &mut dyn KernelAdapter) -> CaseResult {
    let body = extrude(k, &plate_profile(), 10.0)?.id;
    let fine = TessTol {
        linear: 0.01,
        angular: 0.2,
    };
    // A chord error of 0.01 on a radius of 5 changes the hole's area by well under 1 %.
    check_mesh(k, body, &fine, 1e-3)?;
    let coarse = ok(
        "tessellate",
        k.tessellate(
            body,
            &TessTol {
                linear: 0.5,
                angular: 0.8,
            },
        ),
    )?;
    let finer = ok("tessellate", k.tessellate(body, &fine))?;
    ensure(finer.triangles.len() > coarse.triangles.len(), || {
        "a finer tolerance must give more triangles on a curved body".to_owned()
    })?;
    let exact = (800.0 - 25.0 * PI) * 10.0;
    ensure(
        (finer.volume() - exact).abs() < (coarse.volume() - exact).abs(),
        || "a finer tolerance must give a volume closer to the exact one".to_owned(),
    )
}
