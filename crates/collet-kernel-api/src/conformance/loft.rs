//! Loft through sections (`Op::Loft`, tier 1 and tier 4 history): ruled cone frustum, square
//! prismoid, crossing-sections refusal, and history/naming stability.

use std::f64::consts::PI;

use super::helpers::*;
use super::{Case, CaseResult, Needs};
use crate::adapter::KernelAdapter;
use crate::caps::Op;
use crate::geom::Plane;
use crate::history::{CapEnd, Change, Origin};
use crate::profile::{EntityTag, Loop, Profile};

/// The tier 1 cases, then the tier 4 ones.
pub(super) fn cases() -> (Vec<Case>, Vec<Case>) {
    let measure = Needs {
        ops: &[Op::Loft, Op::MassProperties, Op::Check],
        ..Needs::default()
    };
    let arcs = Needs {
        arcs: true,
        ..measure
    };
    let history = Needs {
        ops: &[Op::Loft],
        history: &[Op::Loft],
        ..Needs::default()
    };
    let mut all = vec![
        Case {
            name: "loft-ruled-cone-frustum",
            tier: 1,
            needs: arcs,
            run: ruled_cone_frustum,
        },
        Case {
            name: "loft-ruled-square-prismoid",
            tier: 1,
            needs: measure,
            run: ruled_square_prismoid,
        },
        Case {
            name: "loft-refuses-crossing-sections",
            tier: 1,
            needs: measure,
            run: refuses_crossing_sections,
        },
        Case {
            name: "history-loft-prismoid",
            tier: 4,
            needs: history,
            run: history_prismoid,
        },
    ];
    let history = all.split_off(3);
    (all, history)
}

fn plane_at_z(z: f64) -> Plane {
    Plane::new([0.0, 0.0, z], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]).expect("valid plane")
}

fn centered_square(side: f64, first_tag: u32) -> Profile {
    let h = side / 2.0;
    Profile::of(Loop::polygon(
        &[[-h, -h], [h, -h], [h, h], [-h, h]],
        first_tag,
    ))
}

/// Ruled loft from r = 20 circle at z = 0 to r = 10 circle at z = 30: cone frustum.
/// Volume = pi * h * (R^2 + R*r + r^2) / 3.
fn ruled_cone_frustum(k: &mut dyn KernelAdapter) -> CaseResult {
    let (r1, r2, h) = (20.0, 10.0, 30.0);
    let p0 = Profile::of(Loop::circle([0.0, 0.0], r1, 0));
    let p1 = Profile::of(Loop::circle([0.0, 0.0], r2, 0));
    let pl0 = plane_at_z(0.0);
    let pl1 = plane_at_z(h);
    let out = ok(
        "loft",
        k.loft(&[(p0.clone(), pl0), (p1.clone(), pl1)], true),
    )?;
    let body = one("loft", out)?.id;
    let expected = PI * h * (r1 * r1 + r1 * r2 + r2 * r2) / 3.0;
    solid(k, body, expected, 1e-4)?;
    Ok(())
}

/// Ruled loft from 40x40 square at z = 0 to 20x20 square at z = 30: prismoid.
/// Volume = h / 3 * (A1 + sqrt(A1*A2) + A2) = 30 / 3 * (1600 + 800 + 400) = 28000.
fn ruled_square_prismoid(k: &mut dyn KernelAdapter) -> CaseResult {
    let (s1, s2, h) = (40.0, 20.0, 30.0);
    let p0 = centered_square(s1, 0);
    let p1 = centered_square(s2, 0);
    let pl0 = plane_at_z(0.0);
    let pl1 = plane_at_z(h);
    let out = ok(
        "loft",
        k.loft(&[(p0.clone(), pl0), (p1.clone(), pl1)], true),
    )?;
    let body = one("loft", out)?.id;
    let expected = h / 3.0 * (s1 * s1 + s1 * s2 + s2 * s2);
    solid(k, body, expected, 1e-4)?;
    let topo = topology(k, body)?;
    if topo.faces.len() != 6 {
        return Err(format!("expected 6 faces, got {}", topo.faces.len()));
    }
    let planes = topo
        .faces
        .iter()
        .filter(|f| f.surface.class() == "plane")
        .count();
    if planes < 2 {
        return Err(format!(
            "expected at least 2 planar cap faces, got {planes}"
        ));
    }
    Ok(())
}

/// Two sections whose planes intersect right through both squares must fail cleanly with no body.
fn refuses_crossing_sections(k: &mut dyn KernelAdapter) -> CaseResult {
    let p0 = centered_square(20.0, 0);
    let p1 = centered_square(20.0, 0);
    let pl0 = plane_at_z(0.0);
    let pl1 =
        Plane::new([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]).ok_or("bad tilted plane")?;
    match k.loft(&[(p0.clone(), pl0), (p1.clone(), pl1)], true) {
        Err(_) => Ok(()),
        Ok(_) => Err("loft with crossing sections unexpectedly succeeded".to_owned()),
    }
}

/// History of a square prismoid loft: 4 side faces from the first section's tags + Start/End caps.
fn history_prismoid(k: &mut dyn KernelAdapter) -> CaseResult {
    let p0 = centered_square(40.0, 10);
    let p1 = centered_square(20.0, 20);
    let pl0 = plane_at_z(0.0);
    let pl1 = plane_at_z(30.0);
    let out = ok(
        "loft",
        k.loft(&[(p0.clone(), pl0), (p1.clone(), pl1)], true),
    )?;
    let made = one("loft", out)?;
    let mut tags = Vec::new();
    let mut start = 0usize;
    let mut end = 0usize;
    for fh in &made.history.faces {
        if fh.change != Change::Generated {
            return Err(format!("expected Generated change, got {:?}", fh.change));
        }
        for origin in &fh.origins {
            match *origin {
                Origin::ProfileSegment { tag } => tags.push(tag),
                Origin::Cap { end: CapEnd::Start } => start += 1,
                Origin::Cap { end: CapEnd::End } => end += 1,
                other => return Err(format!("unexpected origin {other:?}")),
            }
        }
    }
    tags.sort();
    let expected_tags = vec![EntityTag(10), EntityTag(11), EntityTag(12), EntityTag(13)];
    if tags != expected_tags || start != 1 || end != 1 {
        return Err(format!(
            "expected tags {expected_tags:?} + 1 start + 1 end cap, got tags {tags:?}, start={start}, end={end}"
        ));
    }
    Ok(())
}
