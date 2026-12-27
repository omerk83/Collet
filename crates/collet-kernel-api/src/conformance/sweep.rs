//! Sweep along a path (`Op::Sweep`, tier 1 and tier 4 history): 90-degree pipe elbow, square bar
//! along an L-path, self-intersecting bend refusal, and history/naming stability.

use std::collections::BTreeMap;
use std::f64::consts::PI;

use super::helpers::*;
use super::{Case, CaseResult, Needs};
use crate::adapter::KernelAdapter;
use crate::caps::Op;
use crate::geom::{Plane, SweepPath};
use crate::history::{CapEnd, Change, Origin};
use crate::profile::{Curve2, EntityTag, Loop, Profile, Segment};

/// The tier 1 cases, then the tier 4 ones.
pub(super) fn cases() -> (Vec<Case>, Vec<Case>) {
    let measure = Needs {
        ops: &[Op::Sweep, Op::MassProperties, Op::Check],
        ..Needs::default()
    };
    let arcs = Needs {
        arcs: true,
        ..measure
    };
    let history = Needs {
        ops: &[Op::Sweep],
        history: &[Op::Sweep],
        arcs: true,
        ..Needs::default()
    };
    let mut all = vec![
        Case {
            name: "sweep-90-elbow",
            tier: 1,
            needs: arcs,
            run: elbow_90,
        },
        Case {
            name: "sweep-square-l-path",
            tier: 1,
            needs: arcs,
            run: square_l_path,
        },
        Case {
            name: "sweep-refuses-self-intersecting-bend",
            tier: 1,
            needs: arcs,
            run: refuses_self_intersecting_bend,
        },
        Case {
            name: "history-sweep-elbow",
            tier: 4,
            needs: history,
            run: history_elbow,
        },
    ];
    let history = all.split_off(3);
    (all, history)
}

/// The path of a case as the kernel takes it: its curves drawn in the XY plane.
fn planar(path: &Loop) -> Result<SweepPath, String> {
    let curves: Vec<Curve2> = path.segments.iter().map(|s| s.curve.clone()).collect();
    SweepPath::planar(&curves, &Plane::XY).ok_or_else(|| "the path has no usable curves".to_owned())
}

/// 90-degree elbow: r = 5 mm circle swept along an R = 30 mm quarter-circle arc.
///
/// Path lies in XY: center (0, 0), arc from (30, 0) to (0, 30) ccw (tangent at start is +Y).
/// Profile lies in XZ (origin (30, 0, 0), x = +X, normal = +Y): circle at (0, 0) radius 5.
fn elbow_90(k: &mut dyn KernelAdapter) -> CaseResult {
    let (r, big_r) = (5.0, 30.0);
    let profile = Profile::of(Loop::circle([0.0, 0.0], r, 10));
    let profile_plane = Plane::new([big_r, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0])
        .ok_or("bad profile plane")?;
    let path = Loop {
        segments: vec![Segment {
            tag: EntityTag(0),
            curve: Curve2::Arc {
                from: [big_r, 0.0],
                to: [0.0, big_r],
                center: [0.0, 0.0],
                ccw: true,
            },
        }],
    };
    let out = ok("sweep", k.sweep(&profile, &profile_plane, &planar(&path)?))?;
    let body = one("sweep", out)?.id;
    let expected_vol = PI * PI * r * r * big_r / 2.0;
    solid(k, body, expected_vol, 1e-4)?;
    let topo = topology(k, body)?;
    expect_classes(&topo, &[("plane", 2), ("torus", 1)])?;
    Ok(())
}

/// 10x10 square swept along an L-path in XY:
/// (0, 0) -> (20, 0), tangent R = 15 ccw arc centered at (20, 15) from (20, 0) to (35, 15),
/// then (35, 15) -> (35, 35).
/// Profile lies in YZ at x = 0 (normal = +X): square [-5, 5] x [-5, 5].
fn square_l_path(k: &mut dyn KernelAdapter) -> CaseResult {
    let profile = Profile::of(Loop::polygon(
        &[[-5.0, -5.0], [5.0, -5.0], [5.0, 5.0], [-5.0, 5.0]],
        0,
    ));
    let profile_plane =
        Plane::new([0.0, 0.0, 0.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]).ok_or("bad profile plane")?;
    let path = Loop {
        segments: vec![
            Segment {
                tag: EntityTag(0),
                curve: Curve2::Line {
                    from: [0.0, 0.0],
                    to: [20.0, 0.0],
                },
            },
            Segment {
                tag: EntityTag(1),
                curve: Curve2::Arc {
                    from: [20.0, 0.0],
                    to: [35.0, 15.0],
                    center: [20.0, 15.0],
                    ccw: true,
                },
            },
            Segment {
                tag: EntityTag(2),
                curve: Curve2::Line {
                    from: [35.0, 15.0],
                    to: [35.0, 35.0],
                },
            },
        ],
    };
    let out = ok("sweep", k.sweep(&profile, &profile_plane, &planar(&path)?))?;
    let body = one("sweep", out)?.id;
    let expected_vol = 100.0 * (40.0 + 15.0 * PI / 2.0);
    solid(k, body, expected_vol, 1e-4)?;
    let topo = topology(k, body)?;
    // Verify 2 cylindrical bend walls and planar walls + caps.
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for f in &topo.faces {
        *counts.entry(f.surface.class()).or_default() += 1;
    }
    if counts.get("cylinder").copied().unwrap_or(0) != 2 {
        return Err(format!("expected 2 cylinder faces, got {counts:?}"));
    }
    let planes = counts.get("plane").copied().unwrap_or(0);
    if planes != 10 && planes != 12 {
        return Err(format!("expected 10 or 12 plane faces, got {counts:?}"));
    }
    Ok(())
}

/// Self-intersecting bend: r = 10 mm circle swept along R = 8 mm 90-degree arc must fail cleanly
/// and leave no body in the kernel.
fn refuses_self_intersecting_bend(k: &mut dyn KernelAdapter) -> CaseResult {
    let (r, big_r) = (10.0, 8.0);
    let profile = Profile::of(Loop::circle([0.0, 0.0], r, 0));
    let profile_plane = Plane::new([big_r, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0])
        .ok_or("bad profile plane")?;
    let path = Loop {
        segments: vec![Segment {
            tag: EntityTag(0),
            curve: Curve2::Arc {
                from: [big_r, 0.0],
                to: [0.0, big_r],
                center: [0.0, 0.0],
                ccw: true,
            },
        }],
    };
    match k.sweep(&profile, &profile_plane, &planar(&path)?) {
        Err(_) => Ok(()),
        Ok(_) => Err("self-intersecting sweep (r=10 on R=8) unexpectedly succeeded".to_owned()),
    }
}

/// History of an open 90-degree elbow: 1 profile-segment side face + Start cap + End cap.
fn history_elbow(k: &mut dyn KernelAdapter) -> CaseResult {
    let (r, big_r) = (5.0, 30.0);
    let profile = Profile::of(Loop::circle([0.0, 0.0], r, 42));
    let profile_plane = Plane::new([big_r, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0])
        .ok_or("bad profile plane")?;
    let path = Loop {
        segments: vec![Segment {
            tag: EntityTag(0),
            curve: Curve2::Arc {
                from: [big_r, 0.0],
                to: [0.0, big_r],
                center: [0.0, 0.0],
                ccw: true,
            },
        }],
    };
    let out = ok("sweep", k.sweep(&profile, &profile_plane, &planar(&path)?))?;
    let made = one("sweep", out)?;
    let mut sides = 0usize;
    let mut start = 0usize;
    let mut end = 0usize;
    for fh in &made.history.faces {
        if fh.change != Change::Generated {
            return Err(format!("expected Generated change, got {:?}", fh.change));
        }
        for origin in &fh.origins {
            match origin {
                Origin::ProfileSegment { tag } if *tag == EntityTag(42) => sides += 1,
                Origin::Cap { end: CapEnd::Start } => start += 1,
                Origin::Cap { end: CapEnd::End } => end += 1,
                other => return Err(format!("unexpected origin {other:?}")),
            }
        }
    }
    if (sides, start, end) != (1, 1, 1) {
        return Err(format!(
            "expected (1 side, 1 start cap, 1 end cap), got ({sides}, {start}, {end})"
        ));
    }
    Ok(())
}
