//! Tier 7: robustness. Tier 8: determinism.

use super::helpers::*;
use super::{Case, CaseResult, Needs};
use crate::adapter::{BodyId, KernelAdapter, KernelError, TessTol};
use crate::caps::Op;
use crate::geom::{Plane, Transform};
use crate::profile::{Extent, Loop, Profile};
use crate::topology::EdgeId;

pub(super) fn cases() -> Vec<Case> {
    let extrude = Needs {
        ops: &[Op::Extrude],
        ..Needs::default()
    };
    let transform = Needs {
        ops: &[Op::Extrude, Op::Transform],
        ..Needs::default()
    };
    let fillet = Needs {
        ops: &[Op::Extrude, Op::Fillet],
        ..Needs::default()
    };
    let native = Needs {
        ops: &[Op::Extrude, Op::NativeSerialization, Op::MassProperties],
        ..Needs::default()
    };
    vec![
        Case {
            name: "bad-profiles",
            tier: 7,
            needs: extrude,
            run: bad_profiles,
        },
        Case {
            name: "stale-handles",
            tier: 7,
            needs: extrude,
            run: stale_handles,
        },
        Case {
            name: "inputs-are-not-consumed",
            tier: 7,
            needs: transform,
            run: inputs_survive,
        },
        Case {
            name: "fillet-too-large",
            tier: 7,
            needs: fillet,
            run: fillet_too_large,
        },
        Case {
            name: "same-call-same-topology",
            tier: 8,
            needs: extrude,
            run: same_call,
        },
        Case {
            name: "native-round-trip",
            tier: 8,
            needs: native,
            run: native_round_trip,
        },
    ]
}

fn bad_profiles(k: &mut dyn KernelAdapter) -> CaseResult {
    let square = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
    let mut open = Loop::polygon(&square, 0);
    open.segments.pop();
    let bow_tie = Loop::polygon(&[[0.0, 0.0], [10.0, 10.0], [10.0, 0.0], [0.0, 10.0]], 0);
    let flat = Loop::polygon(&[[0.0, 0.0], [10.0, 0.0], [20.0, 0.0]], 0);
    let not_a_number = Loop::polygon(&[[0.0, 0.0], [f64::NAN, 0.0], [10.0, 10.0]], 0);
    let good = Extent::blind(5.0);
    let attempts: [(&str, Profile, Extent); 7] = [
        ("an open loop", Profile::of(open), good),
        ("a loop that crosses itself", Profile::of(bow_tie), good),
        ("a loop without area", Profile::of(flat), good),
        (
            "a coordinate that is not a number",
            Profile::of(not_a_number),
            good,
        ),
        (
            "an empty profile",
            Profile {
                regions: Vec::new(),
            },
            good,
        ),
        (
            "a zero height",
            Profile::rectangle(10.0, 10.0),
            Extent { from: 2.0, to: 2.0 },
        ),
        (
            "a negative height",
            Profile::rectangle(10.0, 10.0),
            Extent { from: 5.0, to: 0.0 },
        ),
    ];
    for (what, profile, extent) in attempts {
        ensure(k.extrude(&profile, &Plane::XY, &extent).is_err(), || {
            format!("{what} was extruded without an error")
        })?;
    }
    let bad_plane = Plane {
        normal: [0.0; 3],
        ..Plane::XY
    };
    ensure(
        k.extrude(&Profile::rectangle(1.0, 1.0), &bad_plane, &good)
            .is_err(),
        || "a plane without a normal was accepted".to_owned(),
    )?;
    // After all that the adapter still works.
    standard_block(k).map(|_| ())
}

fn stale<T>(what: &str, result: Result<T, KernelError>) -> CaseResult {
    match result {
        Err(KernelError::StaleHandle) => Ok(()),
        Err(other) => Err(format!(
            "{what} on a released body: expected a stale handle, got {other}"
        )),
        Ok(_) => Err(format!("{what} on a released body succeeded")),
    }
}

fn stale_handles(k: &mut dyn KernelAdapter) -> CaseResult {
    let body = standard_block(k)?.id;
    k.release(body);
    k.release(body); // Releasing twice is harmless.
    for gone in [body, BodyId(u64::MAX - 7)] {
        stale("topology", k.topology(gone))?;
        let capabilities = k.capabilities().clone();
        if capabilities.supports(Op::MassProperties) {
            stale("mass properties", k.mass_properties(gone))?;
        }
        if capabilities.supports(Op::Tessellate) {
            stale("tessellate", k.tessellate(gone, &TessTol::default()))?;
        }
        if capabilities.supports(Op::Check) {
            stale("check", k.check(gone))?;
        }
        if capabilities.supports(Op::Transform) {
            stale("transform", k.transform(gone, &Transform::IDENTITY))?;
        }
        if capabilities.supports(Op::Fillet) {
            stale("fillet", k.fillet(gone, &[(EdgeId(0), 1.0)]))?;
        }
        if capabilities.supports(Op::NativeSerialization) {
            stale("save", k.save_native(gone))?;
        }
    }
    Ok(())
}

fn inputs_survive(k: &mut dyn KernelAdapter) -> CaseResult {
    let source = standard_block(k)?.id;
    let before = topology(k, source)?;
    let moved = ok(
        "transform",
        k.transform(source, &Transform::translation([5.0, 0.0, 0.0])),
    )?;
    let moved = one("transform", moved)?;
    ensure(moved.id != source, || {
        "an operation must return a new body".to_owned()
    })?;
    ensure(topology(k, source)? == before, || {
        "the input body changed when it was used as an operand".to_owned()
    })?;
    let skew = Transform {
        rotation: [[1.0, 0.5, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        translation: [0.0; 3],
    };
    ensure(k.transform(source, &skew).is_err(), || {
        "a motion that is not rigid was accepted".to_owned()
    })
}

fn fillet_too_large(k: &mut dyn KernelAdapter) -> CaseResult {
    let body = standard_block(k)?.id;
    let before = topology(k, body)?;
    let edges = edges_along(&before, [0.0, 0.0, 1.0]);
    let request: Vec<_> = edges.iter().map(|e| (*e, 50.0)).collect();
    ensure(k.fillet(body, &request).is_err(), || {
        "a radius of 50 on a 40 x 20 block cannot succeed".to_owned()
    })?;
    ensure(k.fillet(body, &[(EdgeId(9999), 1.0)]).is_err(), || {
        "an edge that does not exist was accepted".to_owned()
    })?;
    ensure(k.fillet(body, &[(edges[0], -1.0)]).is_err(), || {
        "a negative radius was accepted".to_owned()
    })?;
    ensure(topology(k, body)? == before, || {
        "a failed fillet changed its input".to_owned()
    })
}

fn same_call(k: &mut dyn KernelAdapter) -> CaseResult {
    let profile = Profile::of(Loop::polygon(&L_POINTS, 7));
    let plane = Plane::new([1.0, 2.0, 3.0], [1.0, 1.0, 0.0], [0.0, 1.0, 2.0])
        .ok_or("could not build the plane")?;
    let extent = Extent { from: 1.0, to: 4.0 };
    let first = one(
        "extrude",
        ok("extrude", k.extrude(&profile, &plane, &extent))?,
    )?;
    let second = one(
        "extrude",
        ok("extrude", k.extrude(&profile, &plane, &extent))?,
    )?;
    ensure(first.history == second.history, || {
        "the same extrude reported different histories".to_owned()
    })?;
    let (a, b) = (topology(k, first.id)?, topology(k, second.id)?);
    // Bit for bit: the same inputs must give the same description, not merely a similar one.
    ensure(a == b, || {
        "the same extrude gave two different topology descriptions".to_owned()
    })?;
    ensure(topology(k, first.id)? == a, || {
        "asking for the topology twice gave different answers".to_owned()
    })
}

fn native_round_trip(k: &mut dyn KernelAdapter) -> CaseResult {
    let profile = Profile::of(Loop::polygon(&L_POINTS, 0));
    let plane = Plane::new([0.1, 0.2, 0.3], [1.0, 2.0, 3.0], [3.0, -1.0, 0.5])
        .ok_or("could not build the plane")?;
    let body = one(
        "extrude",
        ok("extrude", k.extrude(&profile, &plane, &Extent::blind(7.5)))?,
    )?
    .id;
    let bytes = ok("save", k.save_native(body))?;
    let loaded = ok("load", k.load_native(&bytes))?;
    ensure(loaded != body, || "loading must give a new body".to_owned())?;
    // Face, edge and vertex numbering survives, so names computed before saving still apply.
    same_topology(&topology(k, body)?, &topology(k, loaded)?, 1e-12)?;
    close("volume", volume(k, loaded)?, volume(k, body)?, 1e-12)?;
    ensure(k.load_native(b"garbage").is_err(), || {
        "garbage was loaded without an error".to_owned()
    })?;
    // A second generation is still the same body. The bytes themselves need not repeat: a
    // kernel may renormalise a direction on loading and print a different last digit.
    let again = ok("save", k.save_native(loaded))?;
    let reloaded = ok("load", k.load_native(&again))?;
    same_topology(&topology(k, body)?, &topology(k, reloaded)?, 1e-9)
}
