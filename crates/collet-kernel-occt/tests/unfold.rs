//! Sheet metal unfolding (ADR-0069) against closed forms. Runs only in a build with OCCT.
#![cfg(occt)]

use std::f64::consts::{FRAC_PI_2, PI};

use collet_kernel_api::{
    Axis, BendRow, BendRule, BodyId, BoolOp, Curve, Curve2, EdgeId, EntityTag, ExchangeFormat,
    Extent, FaceId, FlatBoundary, FlatCurve, FlatPattern, KernelAdapter, KernelError, Loop, P2,
    Plane, Profile, Segment, Surface, Transform,
};
use collet_kernel_occt::OcctKernel;

const T: f64 = 2.0;
const R: f64 = 3.0;
const K: f64 = 0.44;
const W: f64 = 40.0;

/// One piece of a sheet's cross-section: a flat stretch, or a bend turning by so many degrees
/// (positive is counter-clockwise, upwards from a sheet running along +X).
#[derive(Clone, Copy)]
enum Leg {
    Flat(f64),
    Bend(f64),
}
use Leg::{Bend, Flat};

fn kernel() -> OcctKernel {
    OcctKernel::new().expect("kernel")
}

/// The XZ plane, sketch Y along +Z, extruding towards -Y.
fn xz() -> Plane {
    Plane::new([0.0; 3], [1.0, 0.0, 0.0], [0.0, -1.0, 0.0]).expect("plane")
}

fn extrude(k: &mut OcctKernel, profile: &Profile, plane: &Plane, from: f64, to: f64) -> BodyId {
    let extent = Extent { from, to };
    k.extrude(profile, plane, &extent).expect("extrude").bodies[0].id
}

/// A sheet of thickness `T` and inside radius `R`, `width` wide: its bottom starts at z = 0 and
/// runs along +X from the origin, and it covers y in -width..0.
fn sheet(k: &mut OcctKernel, legs: &[Leg], width: f64) -> BodyId {
    let (mut x, mut y, mut h) = (0.0_f64, T / 2.0, 0.0_f64);
    let off = |x: f64, y: f64, h: f64, d: f64| [x - d * h.sin(), y + d * h.cos()];
    // The side below (right of travel) and the side above, both in the direction of travel.
    let mut sides: [Vec<Curve2>; 2] = [Vec::new(), Vec::new()];
    let start = [off(x, y, h, -T / 2.0), off(x, y, h, T / 2.0)];
    let mut end = start;
    for leg in legs {
        let (nx, ny, nh, turn) = match *leg {
            Flat(length) => (x + length * h.cos(), y + length * h.sin(), h, None),
            Bend(degrees) => {
                let a = degrees.to_radians();
                let s = a.signum();
                let rm = R + T / 2.0;
                let c = off(x, y, h, s * rm);
                let (nx, ny) = (c[0] + s * rm * (h + a).sin(), c[1] - s * rm * (h + a).cos());
                (nx, ny, h + a, Some((c, a > 0.0)))
            }
        };
        for (side, d) in [(0, -T / 2.0), (1, T / 2.0)] {
            let (from, to) = (off(x, y, h, d), off(nx, ny, nh, d));
            sides[side].push(match turn {
                None => Curve2::Line { from, to },
                Some((center, ccw)) => Curve2::Arc {
                    from,
                    to,
                    center,
                    ccw,
                },
            });
            end[side] = to;
        }
        (x, y, h) = (nx, ny, nh);
    }
    let back = |curve: &Curve2| match *curve {
        Curve2::Line { from, to } => Curve2::Line { from: to, to: from },
        Curve2::Arc {
            from,
            to,
            center,
            ccw,
        } => Curve2::Arc {
            from: to,
            to: from,
            center,
            ccw: !ccw,
        },
        ref other => other.clone(),
    };
    let mut curves = sides[0].clone();
    curves.push(Curve2::Line {
        from: end[0],
        to: end[1],
    });
    curves.extend(sides[1].iter().rev().map(back));
    curves.push(Curve2::Line {
        from: start[1],
        to: start[0],
    });
    let segments = curves
        .into_iter()
        .enumerate()
        .map(|(i, curve)| Segment {
            tag: EntityTag(i as u32),
            curve,
        })
        .collect();
    extrude(k, &Profile::of(Loop { segments }), &xz(), 0.0, width)
}

/// The flat face with outward `normal` at `at` along it.
fn face(k: &OcctKernel, body: BodyId, normal: [f64; 3], at: f64) -> FaceId {
    let topology = k.topology(body).expect("topology");
    let found: Vec<FaceId> = (0..topology.faces.len())
        .filter(|&i| match topology.faces[i].surface {
            Surface::Plane { origin, normal: n } => {
                let along: f64 = (0..3).map(|j| n[j] * normal[j]).sum();
                let height: f64 = (0..3).map(|j| origin[j] * normal[j]).sum();
                along > 1.0 - 1e-9 && (height - at).abs() < 1e-6
            }
            _ => false,
        })
        .map(|i| FaceId(i as u32))
        .collect();
    assert!(!found.is_empty(), "no face {normal:?} at {at}");
    found[0]
}

/// The top and bottom of the first flat stretch of a [`sheet`].
fn top(k: &OcctKernel, body: BodyId) -> FaceId {
    face(k, body, [0.0, 0.0, 1.0], T)
}
fn bottom(k: &OcctKernel, body: BodyId) -> FaceId {
    face(k, body, [0.0, 0.0, -1.0], 0.0)
}

fn flat(k: &mut OcctKernel, body: BodyId, from: FaceId) -> FlatPattern {
    k.unfold(body, from, &BendRule::KFactor(K)).expect("unfold")
}

fn points(curve: &FlatCurve) -> Vec<P2> {
    match curve {
        FlatCurve::Line { from, to } => vec![*from, *to],
        FlatCurve::Arc {
            center,
            radius,
            start,
            sweep,
        } => (0..=2000)
            .map(|i| {
                let a = start + sweep * f64::from(i) / 2000.0;
                [center[0] + radius * a.cos(), center[1] + radius * a.sin()]
            })
            .collect(),
        FlatCurve::Polyline(points) => points.clone(),
    }
}

/// Area of the blank by Green's theorem: every line runs with the material on its left.
fn area(pattern: &FlatPattern) -> f64 {
    pattern
        .edges
        .iter()
        .map(|e| {
            points(&e.curve)
                .windows(2)
                .map(|w| (w[0][0] * w[1][1] - w[1][0] * w[0][1]) / 2.0)
                .sum::<f64>()
        })
        .sum()
}

/// Width and height of the box around the blank.
fn size(pattern: &FlatPattern) -> [f64; 2] {
    let mut low = [f64::MAX; 2];
    let mut high = [f64::MIN; 2];
    for p in pattern.edges.iter().flat_map(|e| points(&e.curve)) {
        for i in 0..2 {
            low[i] = low[i].min(p[i]);
            high[i] = high[i].max(p[i]);
        }
    }
    [high[0] - low[0], high[1] - low[1]]
}

fn near(a: f64, b: f64, tolerance: f64) {
    assert!((a - b).abs() < tolerance, "{a} != {b}");
}

/// Flat length of a cross-section with the K factor.
fn length(legs: &[Leg]) -> f64 {
    legs.iter()
        .map(|leg| match leg {
            Flat(l) => *l,
            Bend(a) => a.abs().to_radians() * (R + K * T),
        })
        .sum()
}

#[test]
fn cross_sections_unfold_to_their_flat_length_from_either_side() {
    let cases: [(&str, &[Leg]); 7] = [
        ("L", &[Flat(30.0), Bend(90.0), Flat(20.0)]),
        ("acute L", &[Flat(30.0), Bend(135.0), Flat(20.0)]),
        ("obtuse L down", &[Flat(30.0), Bend(-30.0), Flat(20.0)]),
        (
            "U channel",
            &[Flat(20.0), Bend(90.0), Flat(50.0), Bend(90.0), Flat(20.0)],
        ),
        (
            "Z",
            &[Flat(20.0), Bend(90.0), Flat(15.0), Bend(-90.0), Flat(20.0)],
        ),
        ("hem", &[Flat(30.0), Bend(180.0), Flat(8.0)]),
        (
            "hat",
            &[
                Flat(10.0),
                Bend(90.0),
                Flat(15.0),
                Bend(-90.0),
                Flat(30.0),
                Bend(-90.0),
                Flat(15.0),
                Bend(90.0),
                Flat(10.0),
            ],
        ),
    ];
    let mut k = kernel();
    for (name, legs) in cases {
        let body = sheet(&mut k, legs, W);
        let expected = length(legs);
        for from in [top(&k, body), bottom(&k, body)] {
            let pattern = flat(&mut k, body, from);
            near(pattern.thickness, T, 1e-7);
            near(area(&pattern), expected * W, 1e-6);
            let [x, y] = size(&pattern);
            near(x, expected, 1e-6);
            near(y, W, 1e-6);
            let bends = legs.iter().filter(|l| matches!(l, Bend(_))).count();
            assert_eq!(pattern.bends.len(), bends, "{name}");
            assert!(
                pattern
                    .edges
                    .iter()
                    .all(|e| e.boundary == FlatBoundary::Outline),
                "{name}"
            );
        }
    }
}

#[test]
fn a_bend_says_where_it_is_and_which_way_it_folds() {
    let mut k = kernel();
    let body = sheet(&mut k, &[Flat(30.0), Bend(90.0), Flat(20.0)], W);
    let allowance = FRAC_PI_2 * (R + K * T);
    let (above, below) = (top(&k, body), bottom(&k, body));
    for (from, sign) in [(above, 1.0), (below, -1.0)] {
        let pattern = flat(&mut k, body, from);
        let [bend] = &pattern.bends[..] else {
            panic!("{pattern:?}");
        };
        near(bend.angle, sign * FRAC_PI_2, 1e-9);
        near(bend.radius, R, 1e-7);
        near(bend.allowance, allowance, 1e-9);
        // The centre line: across the whole width, half the strip past the flat leg.
        near(bend.line[0][0], 30.0 + allowance / 2.0, 1e-6);
        near(bend.line[1][0], 30.0 + allowance / 2.0, 1e-6);
        near((bend.line[1][1] - bend.line[0][1]).abs(), W, 1e-6);
        // The face stays where it is: its corners are where the body has them, x as part X.
        let xs: Vec<f64> = pattern
            .edges
            .iter()
            .flat_map(|e| points(&e.curve))
            .map(|p| p[0])
            .collect();
        near(xs.iter().copied().fold(f64::MAX, f64::min), 0.0, 1e-6);
        let topology = k.topology(body).expect("topology");
        assert!(matches!(
            topology.faces[bend.face.0 as usize].surface,
            Surface::Cylinder { .. }
        ));
    }
}

#[test]
fn every_rule_gives_its_own_length() {
    let mut k = kernel();
    let body = sheet(&mut k, &[Flat(30.0), Bend(90.0), Flat(20.0)], W);
    let from = top(&k, body);
    let table = BendRule::Table(vec![BendRow {
        thickness: T,
        radius: R,
        angle: FRAC_PI_2,
        allowance: 6.25,
    }]);
    // A deduction is taken off the two outside lengths, each up to the sharp corner.
    let deduction = 30.0 + 20.0 + 2.0 * (R + T) - 3.5;
    for (rule, expected) in [
        (BendRule::Allowance(5.0), 55.0),
        (table, 56.25),
        (BendRule::Deduction(3.5), deduction),
    ] {
        let pattern = k.unfold(body, from, &rule).expect("unfold");
        near(size(&pattern)[0], expected, 1e-6);
    }
    let empty = k.unfold(body, from, &BendRule::Table(Vec::new()));
    assert!(
        matches!(&empty, Err(KernelError::InvalidInput(m)) if m.contains("no line")),
        "{empty:?}"
    );
}

#[test]
fn a_tray_with_four_flanges() {
    let mut k = kernel();
    let half = W / 2.0;
    let height = 15.0;
    let plate = extrude(&mut k, &Profile::rectangle(W, W), &Plane::XY, 0.0, T);
    let centred = Transform {
        translation: [-half, -half, 0.0],
        ..Transform::IDENTITY
    };
    let plate = k.transform(plate, &centred).expect("move").bodies[0].id;
    // One flange off the +X edge: the bend alone, starting flat at the edge.
    let flange = sheet(&mut k, &[Bend(90.0), Flat(height)], W);
    let at_edge = Transform {
        translation: [half, half, 0.0],
        ..Transform::IDENTITY
    };
    let flange = k.transform(flange, &at_edge).expect("move").bodies[0].id;
    let flanges: Vec<BodyId> = (0..4)
        .map(|quarter| {
            let (s, c) = (f64::from(quarter) * FRAC_PI_2).sin_cos();
            let turn = Transform {
                rotation: [[c, -s, 0.0], [s, c, 0.0], [0.0, 0.0, 1.0]],
                translation: [0.0; 3],
            };
            k.transform(flange, &turn).expect("turn").bodies[0].id
        })
        .collect();
    let tray = k
        .boolean(BoolOp::Union, plate, &flanges)
        .expect("union")
        .bodies[0]
        .id;
    let from = face(&k, tray, [0.0, 0.0, 1.0], T);
    let pattern = flat(&mut k, tray, from);
    let strip = height + FRAC_PI_2 * (R + K * T);
    near(area(&pattern), W * W + 4.0 * W * strip, 1e-6);
    let [x, y] = size(&pattern);
    near(x, W + 2.0 * strip, 1e-6);
    near(y, W + 2.0 * strip, 1e-6);
    assert_eq!(pattern.bends.len(), 4);
    assert!(pattern.bends.iter().all(|b| b.angle > 0.0));
}

#[test]
fn a_round_hole_in_a_flange_stays_round() {
    let mut k = kernel();
    let body = sheet(&mut k, &[Flat(30.0), Bend(90.0), Flat(20.0)], W);
    let drill = Profile::of(Loop::circle([10.0, -20.0], 4.0, 0));
    let drill = extrude(&mut k, &drill, &Plane::XY, -5.0, 5.0);
    let body = k
        .boolean(BoolOp::Subtract, body, &[drill])
        .expect("cut")
        .bodies[0]
        .id;
    let from = top(&k, body);
    let pattern = flat(&mut k, body, from);
    let holes: Vec<_> = pattern
        .edges
        .iter()
        .filter(|e| e.boundary == FlatBoundary::Hole)
        .collect();
    let [hole] = &holes[..] else {
        panic!("{holes:?}");
    };
    let FlatCurve::Arc {
        center,
        radius,
        sweep,
        ..
    } = hole.curve
    else {
        panic!("{hole:?}");
    };
    near(center[0], 10.0, 1e-7);
    near(center[1], -20.0, 1e-7);
    near(radius, 4.0, 1e-7);
    // Clockwise: the material is outside the hole.
    near(sweep, -2.0 * PI, 1e-7);
    near(
        area(&pattern),
        length(&[Flat(50.0), Bend(90.0)]) * W - 16.0 * PI,
        1e-3,
    );
}

#[test]
fn a_hole_drilled_slantwise_across_a_bend_is_one_hole() {
    let mut k = kernel();
    // The same part as spikes/sheet-metal-check, whose own script measured 71.15 mm2 removed.
    let body = sheet(&mut k, &[Flat(30.0), Bend(90.0), Flat(20.0)], W);
    let slant = Plane::new([24.0, -20.0, 15.0], [0.0, 1.0, 0.0], [1.0, 0.0, -1.0]).expect("plane");
    let drill = Profile::of(Loop::circle([0.0, 0.0], 4.0, 0));
    let drill = extrude(&mut k, &drill, &slant, 0.0, 40.0);
    let body = k
        .boolean(BoolOp::Subtract, body, &[drill])
        .expect("cut")
        .bodies[0]
        .id;
    let from = top(&k, body);
    let pattern = flat(&mut k, body, from);
    assert!(
        pattern
            .edges
            .iter()
            .any(|e| e.boundary == FlatBoundary::Hole)
    );
    let removed = length(&[Flat(50.0), Bend(90.0)]) * W - area(&pattern);
    eprintln!("REMOVED {removed}");
    near(removed, 71.15, 0.05);
}

#[test]
fn a_notch_through_a_bend() {
    let mut k = kernel();
    let body = sheet(&mut k, &[Flat(30.0), Bend(90.0), Flat(20.0)], W);
    // Everything past x = 25 goes, over 10 mm of the width.
    let notch = Profile::of(Loop::polygon(
        &[[25.0, -20.0], [60.0, -20.0], [60.0, -10.0], [25.0, -10.0]],
        0,
    ));
    let notch = extrude(&mut k, &notch, &Plane::XY, -10.0, 60.0);
    let body = k
        .boolean(BoolOp::Subtract, body, &[notch])
        .expect("cut")
        .bodies[0]
        .id;
    let from = top(&k, body);
    let pattern = flat(&mut k, body, from);
    let whole = length(&[Flat(50.0), Bend(90.0)]);
    near(area(&pattern), whole * W - (whole - 25.0) * 10.0, 1e-6);
    // The bend is now two, one each side of the notch.
    assert_eq!(pattern.bends.len(), 2);
}

#[test]
fn an_imported_sheet_unfolds_the_same() {
    let mut k = kernel();
    let legs = [Flat(20.0), Bend(90.0), Flat(15.0), Bend(-90.0), Flat(20.0)];
    let body = sheet(&mut k, &legs, W);
    let step = k.export(ExchangeFormat::Step, &[body]).expect("export");
    let body = k.import(ExchangeFormat::Step, &step).expect("import")[0];
    let from = bottom(&k, body);
    let pattern = flat(&mut k, body, from);
    near(area(&pattern), length(&legs) * W, 1e-6);
}

fn refused(k: &mut OcctKernel, body: BodyId, from: FaceId, words: &str) {
    let out = k.unfold(body, from, &BendRule::KFactor(K));
    let message = out.expect_err("refused").to_string();
    assert!(message.contains(words), "{message}");
}

#[test]
fn what_is_not_a_sheet_is_refused_with_a_reason() {
    let mut k = kernel();

    // From a bend face.
    let l = sheet(&mut k, &[Flat(30.0), Bend(90.0), Flat(20.0)], W);
    let topology = k.topology(l).expect("topology");
    let bend = (0..topology.faces.len())
        .find(|&i| matches!(topology.faces[i].surface, Surface::Cylinder { .. }))
        .expect("bend");
    refused(&mut k, l, FaceId(bend as u32), "must be flat");

    // A plate with a boss.
    let plate = extrude(&mut k, &Profile::rectangle(30.0, 30.0), &Plane::XY, 0.0, T);
    let boss = Profile::of(Loop::circle([15.0, 15.0], 3.0, 0));
    let boss = extrude(&mut k, &boss, &Plane::XY, T, 8.0);
    let bossed = k
        .boolean(BoolOp::Union, plate, &[boss])
        .expect("union")
        .bodies[0]
        .id;
    let from = face(&k, bossed, [0.0, 0.0, -1.0], 0.0);
    refused(&mut k, bossed, from, "not a sheet");

    // Two thicknesses.
    let step = Profile::of(Loop::polygon(
        &[[10.0, 0.0], [20.0, 0.0], [20.0, 30.0], [10.0, 30.0]],
        0,
    ));
    let step = extrude(&mut k, &step, &Plane::XY, T, T + 1.0);
    let stepped = k
        .boolean(BoolOp::Union, plate, &[step])
        .expect("union")
        .bodies[0]
        .id;
    let from = face(&k, stepped, [0.0, 0.0, -1.0], 0.0);
    refused(&mut k, stepped, from, "not a sheet");

    // A closed tube with rounded corners has no free edge to open at.
    let rounded = |half: f64, radius: f64| {
        let e = half - radius;
        let corner = |from: P2, to: P2, center: P2| Curve2::Arc {
            from,
            to,
            center,
            ccw: true,
        };
        let line = |from: P2, to: P2| Curve2::Line { from, to };
        let curves = [
            line([-e, -half], [e, -half]),
            corner([e, -half], [half, -e], [e, -e]),
            line([half, -e], [half, e]),
            corner([half, e], [e, half], [e, e]),
            line([e, half], [-e, half]),
            corner([-e, half], [-half, e], [-e, e]),
            line([-half, e], [-half, -e]),
            corner([-half, -e], [-e, -half], [-e, -e]),
        ];
        Loop {
            segments: curves
                .into_iter()
                .enumerate()
                .map(|(i, curve)| Segment {
                    tag: EntityTag(i as u32),
                    curve,
                })
                .collect(),
        }
    };
    let mut hole = rounded(20.0 - T, R);
    hole.segments.reverse();
    for segment in &mut hole.segments {
        match &mut segment.curve {
            Curve2::Line { from, to } => std::mem::swap(from, to),
            Curve2::Arc { from, to, ccw, .. } => {
                std::mem::swap(from, to);
                *ccw = false;
            }
            _ => {}
        }
    }
    let tube = Profile::of(rounded(20.0, R + T)).with_hole(hole);
    let tube = extrude(&mut k, &tube, &Plane::XY, 0.0, 10.0);
    let from = face(&k, tube, [0.0, -1.0, 0.0], 20.0);
    refused(&mut k, tube, from, "rip");
}

#[test]
fn flanges_that_would_collide_in_the_flat_are_refused() {
    let mut k = kernel();
    // An L-shaped plate with a flange off each edge of its notch.
    let plate = Profile::of(Loop::polygon(
        &[
            [0.0, 0.0],
            [40.0, 0.0],
            [40.0, 20.0],
            [20.0, 20.0],
            [20.0, 40.0],
            [0.0, 40.0],
        ],
        0,
    ));
    let plate = extrude(&mut k, &plate, &Plane::XY, 0.0, T);
    let flange = sheet(&mut k, &[Bend(90.0), Flat(15.0)], 13.0);
    // Off x = 20, over y 27..40; and, turned a quarter, off y = 20 over x 27..40.
    let east = Transform {
        translation: [20.0, 40.0, 0.0],
        ..Transform::IDENTITY
    };
    let east = k.transform(flange, &east).expect("move").bodies[0].id;
    let north = Transform {
        rotation: [[0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
        translation: [27.0, 20.0, 0.0],
    };
    let north = k.transform(flange, &north).expect("move").bodies[0].id;
    let body = k
        .boolean(BoolOp::Union, plate, &[east, north])
        .expect("union")
        .bodies[0]
        .id;
    let from = face(&k, body, [0.0, 0.0, 1.0], T);
    refused(&mut k, body, from, "lie over itself");
}

#[test]
fn the_end_of_a_strip_is_not_a_side() {
    let mut k = kernel();
    let body = sheet(&mut k, &[Flat(30.0), Bend(90.0), Flat(20.0)], W);
    let from = face(&k, body, [0.0, -1.0, 0.0], W);
    refused(&mut k, body, from, "pick a side");
}

#[test]
fn a_flat_plate_with_rounded_corners_and_bends_back_to_back() {
    let mut k = kernel();
    let plate = extrude(&mut k, &Profile::rectangle(30.0, 20.0), &Plane::XY, 0.0, T);
    let topology = k.topology(plate).expect("topology");
    let upright: Vec<_> = (0..topology.edges.len())
        .filter(|&i| matches!(topology.edges[i].curve, Curve::Line { dir } if dir[2].abs() > 0.5))
        .map(|i| (EdgeId(i as u32), 4.0))
        .collect();
    assert_eq!(upright.len(), 4);
    let plate = k.fillet(plate, &upright).expect("fillet").bodies[0].id;
    let from = face(&k, plate, [0.0, 0.0, 1.0], T);
    let pattern = flat(&mut k, plate, from);
    near(area(&pattern), 600.0 - (4.0 - PI) * 16.0, 1e-3);
    assert!(pattern.bends.is_empty());

    // An S: one bend runs straight into the other.
    let legs = [Flat(20.0), Bend(60.0), Bend(-60.0), Flat(20.0)];
    let body = sheet(&mut k, &legs, W);
    let from = top(&k, body);
    let pattern = flat(&mut k, body, from);
    near(area(&pattern), length(&legs) * W, 1e-6);
    assert_eq!(pattern.bends.len(), 2);
}

#[test]
fn a_hole_on_a_bend_line() {
    let mut k = kernel();
    let legs = [Flat(30.0), Bend(90.0), Flat(20.0)];
    let body = sheet(&mut k, &legs, W);
    // Straddles the line at x = 30 where the bend starts, cut upright through the sheet.
    let drill = Profile::of(Loop::circle([30.0, -20.0], 2.0, 0));
    let drill = extrude(&mut k, &drill, &Plane::XY, -5.0, 8.0);
    let body = k
        .boolean(BoolOp::Subtract, body, &[drill])
        .expect("cut")
        .bodies[0]
        .id;
    // Half the circle is on the flat leg. The other half lands on the bend, where a point x
    // past the line on a surface of radius r lies (r + K t) asin(x / r) past it in the flat.
    let expected = |r: f64| {
        let n = 20_000;
        let past: f64 = (0..n)
            .map(|i| {
                // x = 2 sin(u), which takes the root out of the integrand at the rim.
                let u = (f64::from(i) + 0.5) * FRAC_PI_2 / f64::from(n);
                let x = 2.0 * u.sin();
                let chord = 4.0 * u.cos();
                let stretch = (R + K * T) / (r * r - x * x).sqrt();
                chord * stretch * 2.0 * u.cos() * FRAC_PI_2 / f64::from(n)
            })
            .sum();
        2.0 * PI + past
    };
    for (from, radius) in [(top(&k, body), R), (bottom(&k, body), R + T)] {
        let pattern = flat(&mut k, body, from);
        assert!(
            pattern
                .edges
                .iter()
                .any(|e| e.boundary == FlatBoundary::Hole)
        );
        let removed = length(&legs) * W - area(&pattern);
        near(removed, expected(radius), 0.02);
    }
}

/// A round tool turned from `profile`, a polygon in (radius, height), about the upright axis
/// through `at`.
fn turned(k: &mut OcctKernel, at: [f64; 2], profile: &[P2]) -> BodyId {
    let plane = Plane::new([at[0], at[1], 0.0], [1.0, 0.0, 0.0], [0.0, -1.0, 0.0]).expect("plane");
    let axis = Axis {
        origin: [at[0], at[1], 0.0],
        dir: [0.0, 0.0, 1.0],
    };
    let profile = Profile::of(Loop::polygon(profile, 0));
    k.revolve(&profile, &plane, &axis, 2.0 * PI)
        .expect("revolve")
        .bodies[0]
        .id
}

/// Every hole of the flat as (centre, radius, swept angle).
fn round_holes(pattern: &FlatPattern) -> Vec<(P2, f64, f64)> {
    pattern
        .edges
        .iter()
        .filter(|e| e.boundary == FlatBoundary::Hole)
        .map(|e| match e.curve {
            FlatCurve::Arc {
                center,
                radius,
                sweep,
                ..
            } => (center, radius, sweep),
            ref other => panic!("{other:?}"),
        })
        .collect()
}

#[test]
fn countersinks_and_counterbores_leave_their_through_hole() {
    // Radius 2 right through; each widens over part of the 2 mm thickness.
    let counterbore_above: &[P2] = &[
        [0.0, -1.0],
        [2.0, -1.0],
        [2.0, 1.0],
        [4.0, 1.0],
        [4.0, 3.0],
        [0.0, 3.0],
    ];
    let countersink_above: &[P2] = &[[0.0, -1.0], [2.0, -1.0], [2.0, 0.8], [4.2, 3.0], [0.0, 3.0]];
    let counterbore_below: &[P2] = &[
        [0.0, -1.0],
        [4.0, -1.0],
        [4.0, 1.0],
        [2.0, 1.0],
        [2.0, 3.0],
        [0.0, 3.0],
    ];
    // A countersink through the whole thickness: the cut is its narrow end.
    let knife_edge: &[P2] = &[[0.0, -1.0], [1.0, -1.0], [5.0, 3.0], [0.0, 3.0]];
    let legs = [Flat(30.0), Bend(90.0), Flat(20.0)];
    let mut k = kernel();
    for profile in [
        counterbore_above,
        countersink_above,
        counterbore_below,
        knife_edge,
    ] {
        let body = sheet(&mut k, &legs, W);
        // In the middle of the flat leg, under a point the thickness is measured from.
        let tool = turned(&mut k, [15.0, -20.0], profile);
        let body = k
            .boolean(BoolOp::Subtract, body, &[tool])
            .expect("cut")
            .bodies[0]
            .id;
        for from in [top(&k, body), bottom(&k, body)] {
            let pattern = flat(&mut k, body, from);
            near(pattern.thickness, T, 1e-7);
            let holes = round_holes(&pattern);
            let turned: f64 = holes.iter().map(|h| h.2).sum();
            near(turned, -2.0 * PI, 1e-6);
            for (center, radius, _) in holes {
                near(center[0], 15.0, 1e-7);
                near(radius, 2.0, 1e-7);
            }
            near(area(&pattern), length(&legs) * W - 4.0 * PI, 1e-3);
        }
    }
}

#[test]
fn a_blind_counterbore_or_a_raised_collar_is_still_refused() {
    let mut k = kernel();
    let plate = extrude(&mut k, &Profile::rectangle(30.0, 30.0), &Plane::XY, 0.0, T);
    let blind = turned(
        &mut k,
        [15.0, 15.0],
        &[[0.0, 1.0], [4.0, 1.0], [4.0, 3.0], [0.0, 3.0]],
    );
    let pocketed = k
        .boolean(BoolOp::Subtract, plate, &[blind])
        .expect("cut")
        .bodies[0]
        .id;
    let from = face(&k, pocketed, [0.0, 0.0, -1.0], 0.0);
    refused(&mut k, pocketed, from, "not a sheet");

    let drill = turned(
        &mut k,
        [15.0, 15.0],
        &[[0.0, -1.0], [2.0, -1.0], [2.0, 8.0], [0.0, 8.0]],
    );
    let collar = turned(
        &mut k,
        [15.0, 15.0],
        &[[0.0, T], [4.0, T], [4.0, 5.0], [0.0, 5.0]],
    );
    let raised = k
        .boolean(BoolOp::Union, plate, &[collar])
        .expect("union")
        .bodies[0]
        .id;
    let raised = k
        .boolean(BoolOp::Subtract, raised, &[drill])
        .expect("cut")
        .bodies[0]
        .id;
    let from = face(&k, raised, [0.0, 0.0, -1.0], 0.0);
    refused(&mut k, raised, from, "not a sheet");
}

#[test]
fn a_cube_is_not_a_sheet() {
    let mut k = kernel();
    let cube = extrude(
        &mut k,
        &Profile::rectangle(20.0, 20.0),
        &Plane::XY,
        0.0,
        20.0,
    );
    let from = face(&k, cube, [0.0, 0.0, 1.0], 20.0);
    refused(&mut k, cube, from, "not a sheet");
}
