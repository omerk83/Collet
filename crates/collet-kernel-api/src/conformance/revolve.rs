//! Revolve beyond the shaft cases of [`super::sweeps`]: about an edge of the profile, cones
//! and tori, a refused axis (tier 1), and where the faces of a revolve come from (tier 4).

use std::collections::BTreeMap;
use std::f64::consts::PI;

use super::helpers::*;
use super::{Case, CaseResult, Needs};
use crate::adapter::{KernelAdapter, KernelError};
use crate::caps::Op;
use crate::geom::{Axis, P2, Plane, dot, norm, sub};
use crate::history::{CapEnd, Change, Origin};
use crate::profile::{Loop, Profile};
use crate::topology::Surface;

/// The tier 1 cases, then the tier 4 ones.
pub(super) fn cases() -> (Vec<Case>, Vec<Case>) {
    let measure = Needs {
        ops: &[Op::Revolve, Op::MassProperties, Op::Check],
        ..Needs::default()
    };
    let arcs = Needs {
        arcs: true,
        ..measure
    };
    let history = Needs {
        ops: &[Op::Revolve],
        history: &[Op::Revolve],
        ..Needs::default()
    };
    let mut all = vec![
        Case {
            name: "revolve-about-an-edge",
            tier: 1,
            needs: measure,
            run: about_an_edge,
        },
        Case {
            name: "revolve-cone",
            tier: 1,
            needs: measure,
            run: cone,
        },
        Case {
            name: "revolve-torus",
            tier: 1,
            needs: arcs,
            run: torus,
        },
        Case {
            name: "revolve-tilted-plane",
            tier: 1,
            needs: measure,
            run: tilted_plane,
        },
        Case {
            name: "revolve-refuses-a-crossing-axis",
            tier: 1,
            needs: Needs {
                ops: &[Op::Revolve],
                ..Needs::default()
            },
            run: crossing_axis,
        },
        Case {
            name: "history-revolve-partial",
            tier: 4,
            needs: history,
            run: history_partial,
        },
        Case {
            name: "history-revolve-full",
            tier: 4,
            needs: history,
            run: history_full,
        },
    ];
    let history = all.split_off(5);
    (all, history)
}

/// The sketch Y axis of the XY plane: the axis every case here turns about.
fn y_axis() -> Axis {
    Axis {
        origin: [0.0; 3],
        dir: Plane::XY.y(),
    }
}

/// A 4 by 10 rectangle with its left side on the Y axis: a cylinder of radius 4, height 10.
fn about_an_edge(k: &mut dyn KernelAdapter) -> CaseResult {
    let profile = Profile::rectangle(4.0, 10.0);
    let out = ok(
        "revolve",
        k.revolve(&profile, &Plane::XY, &y_axis(), 2.0 * PI),
    )?;
    let body = one("revolve", out)?.id;
    solid(k, body, PI * 16.0 * 10.0, 1e-9)?;
    let mass = ok("mass properties", k.mass_properties(body))?;
    close(
        "area",
        mass.area,
        2.0 * PI * 16.0 + 2.0 * PI * 4.0 * 10.0,
        1e-9,
    )?;
    close_point("centroid", mass.centroid, [0.0, 5.0, 0.0], 1e-6)?;
    let topology = topology(k, body)?;
    expect_classes(&topology, &[("plane", 2), ("cylinder", 1)])?;
    for face in &topology.faces {
        if let Surface::Cylinder { axis, radius, .. } = face.surface {
            close("radius", radius, 4.0, 1e-9)?;
            close("axis along Y", axis[1].abs(), 1.0, 1e-9)?;
        }
    }
    Ok(())
}

/// A right triangle with one leg on the axis: a cone, radius 5, height 12.
fn cone(k: &mut dyn KernelAdapter) -> CaseResult {
    let profile = Profile::of(Loop::polygon(&[[0.0, 0.0], [5.0, 0.0], [0.0, 12.0]], 0));
    let out = ok(
        "revolve",
        k.revolve(&profile, &Plane::XY, &y_axis(), 2.0 * PI),
    )?;
    let body = one("revolve", out)?.id;
    solid(k, body, PI * 25.0 * 12.0 / 3.0, 1e-9)?;
    let mass = ok("mass properties", k.mass_properties(body))?;
    close("area", mass.area, PI * 25.0 + PI * 5.0 * 13.0, 1e-9)?;
    let topology = topology(k, body)?;
    expect_classes(&topology, &[("plane", 1), ("cone", 1)])?;
    for face in &topology.faces {
        if let Surface::Cone {
            apex, half_angle, ..
        } = face.surface
        {
            close_point("apex", apex, [0.0, 12.0, 0.0], 1e-6)?;
            close("half angle", half_angle, (5.0f64 / 12.0).atan(), 1e-9)?;
        }
    }
    Ok(())
}

/// A circle of radius 5 centred 20 from the axis: a torus.
fn torus(k: &mut dyn KernelAdapter) -> CaseResult {
    let profile = Profile::of(Loop::circle([20.0, 3.0], 5.0, 0));
    let out = ok(
        "revolve",
        k.revolve(&profile, &Plane::XY, &y_axis(), 2.0 * PI),
    )?;
    let body = one("revolve", out)?.id;
    // Pappus: the area times the path of its centroid.
    solid(k, body, PI * 25.0 * 2.0 * PI * 20.0, 1e-9)?;
    let full = topology(k, body)?;
    expect_classes(&full, &[("torus", 1)])?;
    if let Surface::Torus {
        center,
        major,
        minor,
        ..
    } = full.faces[0].surface
    {
        close_point("centre", center, [0.0, 3.0, 0.0], 1e-6)?;
        close("major radius", major, 20.0, 1e-9)?;
        close("minor radius", minor, 5.0, 1e-9)?;
    }
    // A third of a turn: a third of the volume, with two round caps.
    let out = ok(
        "revolve",
        k.revolve(&profile, &Plane::XY, &y_axis(), 2.0 * PI / 3.0),
    )?;
    let body = one("revolve", out)?.id;
    solid(k, body, PI * 25.0 * 2.0 * PI * 20.0 / 3.0, 1e-9)?;
    expect_classes(&topology(k, body)?, &[("plane", 2), ("torus", 1)])
}

/// A rectangle 30 from an axis that is not through the plane's origin, on a tilted plane:
/// Pappus with the centroid's path.
fn tilted_plane(k: &mut dyn KernelAdapter) -> CaseResult {
    let plane = Plane::new([5.0, -2.0, 7.0], [1.0, 1.0, 0.0], [-1.0, 1.0, 1.0])
        .ok_or("could not build the plane")?;
    // The axis: the sketch line x = -30, along sketch Y.
    let axis = Axis {
        origin: plane.point([-30.0, 0.0], 0.0),
        dir: plane.y(),
    };
    let profile = Profile::of(Loop::polygon(
        &[[0.0, 0.0], [6.0, 0.0], [6.0, 4.0], [0.0, 4.0]],
        0,
    ));
    let out = ok("revolve", k.revolve(&profile, &plane, &axis, PI / 2.0))?;
    let body = one("revolve", out)?.id;
    // Area 24, centroid 33 from the axis, a quarter turn.
    solid(k, body, 24.0 * 33.0 * PI / 2.0, 1e-9)?;
    expect_classes(&topology(k, body)?, &[("plane", 4), ("cylinder", 2)])
}

fn crossing_axis(k: &mut dyn KernelAdapter) -> CaseResult {
    let profile = Profile::rectangle(10.0, 4.0);
    let crossing = Axis {
        origin: [5.0, 0.0, 0.0],
        dir: Plane::XY.y(),
    };
    let off_plane = Axis {
        origin: [-5.0, 0.0, 1.0],
        dir: Plane::XY.y(),
    };
    for (what, axis) in [
        ("crosses the profile", crossing),
        ("is off the plane", off_plane),
    ] {
        match k.revolve(&profile, &Plane::XY, &axis, PI) {
            Err(KernelError::InvalidInput(_)) => {}
            Err(other) => {
                return Err(format!(
                    "an axis that {what}: expected invalid input, got {other}"
                ));
            }
            Ok(_) => return Err(format!("an axis that {what} was accepted")),
        }
    }
    match k.revolve(&profile, &Plane::XY, &y_axis(), 0.0) {
        Err(KernelError::InvalidInput(_)) => Ok(()),
        _ => Err("a turn of zero was not refused as invalid input".to_owned()),
    }
}

const STEP: [P2; 6] = [
    [8.0, 0.0],
    [30.0, 0.0],
    [30.0, 6.0],
    [15.0, 6.0],
    [15.0, 50.0],
    [8.0, 50.0],
];

/// Checks that every face of a revolve of [`STEP`] names exactly one origin, that each
/// segment names one face that contains the segment, and that the caps are where the turn
/// starts and ends. Returns the caps found.
fn check_history(k: &mut dyn KernelAdapter, angle: f64) -> Result<Vec<CapEnd>, String> {
    let profile = Profile::of(Loop::polygon(&STEP, 0));
    let out = ok("revolve", k.revolve(&profile, &Plane::XY, &y_axis(), angle))?;
    let body = one("revolve", out)?;
    let topology = topology(k, body.id)?;
    ensure(
        body.history.level == k.capabilities().history(Op::Revolve),
        || "the result's history level is not the claimed one".to_owned(),
    )?;
    ensure(body.history.faces.len() == topology.faces.len(), || {
        "one history entry per face".to_owned()
    })?;
    let mut segments = BTreeMap::new();
    let mut caps = Vec::new();
    for (i, (history, face)) in body.history.faces.iter().zip(&topology.faces).enumerate() {
        ensure(history.change == Change::Generated, || {
            format!("face {i} of a revolve is generated")
        })?;
        match history.origins.as_slice() {
            [Origin::ProfileSegment { tag }] => {
                ensure(segments.insert(tag.0, i).is_none(), || {
                    format!("segment {} names two faces", tag.0)
                })?;
                // A segment along the axis sweeps a cylinder of its distance; one across it
                // a plane at its height.
                let (a, b) = (
                    STEP[tag.0 as usize],
                    STEP[(tag.0 as usize + 1) % STEP.len()],
                );
                let expected = if a[0] == b[0] { "cylinder" } else { "plane" };
                ensure(face.surface.class() == expected, || {
                    format!(
                        "face {i} from segment {} is a {}, expected a {expected}",
                        tag.0,
                        face.surface.class()
                    )
                })?;
                if let Surface::Cylinder { radius, .. } = face.surface {
                    close(&format!("radius of face {i}"), radius, a[0], 1e-9)?;
                }
                if let Surface::Plane { origin, normal } = face.surface {
                    close(&format!("normal of face {i}"), normal[1].abs(), 1.0, 1e-9)?;
                    close(&format!("height of face {i}"), origin[1], a[1], 1e-9)?;
                }
            }
            [Origin::Cap { end }] => {
                // The start cap lies in the sketch plane; the end cap is turned by `angle`.
                let Surface::Plane { normal, .. } = face.surface else {
                    return Err(format!("cap face {i} is not planar"));
                };
                let turned = [angle.sin(), 0.0, angle.cos()];
                let expected = match end {
                    CapEnd::Start => [0.0, 0.0, 1.0],
                    CapEnd::End => turned,
                };
                let across = norm(crate::geom::cross(normal, expected));
                ensure(across < 1e-9, || {
                    format!("cap face {i} ({end:?}) faces {normal:?}, expected along {expected:?}")
                })?;
                let point_off = dot(sub(face.point, [0.0; 3]), expected).abs();
                ensure(point_off < 1e-6, || {
                    format!("cap face {i} ({end:?}) is not where the turn starts or ends")
                })?;
                caps.push(*end);
            }
            other => return Err(format!("face {i} has origins {other:?}")),
        }
    }
    ensure(segments.len() == STEP.len(), || {
        format!("{} of {} segments named a face", segments.len(), STEP.len())
    })?;
    caps.sort();
    Ok(caps)
}

fn history_partial(k: &mut dyn KernelAdapter) -> CaseResult {
    let caps = check_history(k, 1.2)?;
    ensure(caps == [CapEnd::Start, CapEnd::End], || {
        format!("a partial turn has a start and an end cap, got {caps:?}")
    })
}

fn history_full(k: &mut dyn KernelAdapter) -> CaseResult {
    let caps = check_history(k, 2.0 * PI)?;
    ensure(caps.is_empty(), || {
        format!("a full turn has no caps, got {caps:?}")
    })
}
