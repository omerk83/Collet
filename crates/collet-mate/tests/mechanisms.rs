//! Mechanisms whose degrees of freedom are known in closed form, and the solver's verdicts on
//! them (ADR-0047).

use collet_kernel_api::geom::{Axis, P3, Transform, V3, add, cross, dot, norm, sub};
use collet_mate::{
    Alignment, Body, BodyState, Element, Kind, MAX_PIECES, Mate, MateStatus, Piece, Problem, Shape,
    Swing, drag, solve,
};

const X: V3 = [1.0, 0.0, 0.0];
const Y: V3 = [0.0, 1.0, 0.0];
const Z: V3 = [0.0, 0.0, 1.0];
const O: P3 = [0.0, 0.0, 0.0];

/// A pose at `at`, turned `degrees` about the line through it along `axis`.
fn pose(at: P3, axis: V3, degrees: f64) -> Transform {
    let mut t = Transform::rotation(
        &Axis {
            origin: O,
            dir: axis,
        },
        degrees.to_radians(),
    )
    .expect("a rotation");
    t.translation = at;
    t
}

fn ground() -> Body {
    Body {
        pose: Transform::IDENTITY,
        fixed: true,
    }
}

fn free(at: P3, axis: V3, degrees: f64) -> Body {
    Body {
        pose: pose(at, axis, degrees),
        fixed: false,
    }
}

fn plane(body: usize, p: P3, normal: V3) -> Element {
    Element {
        body,
        shape: Shape::Plane { p, normal },
    }
}

fn line(body: usize, p: P3, dir: V3) -> Element {
    Element {
        body,
        shape: Shape::Line { p, dir },
    }
}

fn point(body: usize, p: P3) -> Element {
    Element {
        body,
        shape: Shape::Point { p },
    }
}

fn cylinder(body: usize, p: P3, dir: V3, radius: f64) -> Element {
    Element {
        body,
        shape: Shape::Cylinder { p, dir, radius },
    }
}

fn sphere(body: usize, center: P3, radius: f64) -> Element {
    Element {
        body,
        shape: Shape::Sphere { center, radius },
    }
}

fn mate(kind: Kind, a: Element, b: Element, alignment: Alignment) -> Mate {
    Mate {
        kind,
        a,
        b,
        alignment,
    }
}

/// A hinge pin along Z: concentric axes and end faces on each other.
fn revolute(a: usize, at_a: P3, b: usize, at_b: P3) -> [Mate; 2] {
    [
        mate(
            Kind::Concentric,
            line(a, at_a, Z),
            line(b, at_b, Z),
            Alignment::Aligned,
        ),
        mate(
            Kind::Coincident,
            plane(a, at_a, Z),
            plane(b, at_b, Z),
            Alignment::Aligned,
        ),
    ]
}

fn world(solution: &collet_mate::Solution, body: usize, local: P3) -> P3 {
    solution.poses[body].point(local)
}

fn near(a: P3, b: P3) {
    assert!(norm(sub(a, b)) < 1e-5, "{a:?} is not {b:?}");
}

fn all_satisfied(solution: &collet_mate::Solution) {
    for (i, status) in solution.mates.iter().enumerate() {
        assert_eq!(*status, MateStatus::Satisfied, "mate {i}");
    }
}

#[test]
fn a_hinge_has_one_freedom() {
    let problem = Problem {
        bodies: vec![ground(), free([30.0, 5.0, 7.0], [1.0, 1.0, 0.0], 25.0)],
        mates: revolute(0, [10.0, 0.0, 0.0], 1, O).to_vec(),
    };
    let s = solve(&problem);
    all_satisfied(&s);
    assert_eq!(s.dof, 1);
    assert_eq!(s.bodies, [BodyState::Fixed, BodyState::Under]);
    near(world(&s, 1, O), [10.0, 0.0, 0.0]);
    near(s.poses[1].direction(Z), Z);
    assert!(s.poses[1].is_rigid());
}

/// The three faces of a corner, one more mate at a time: 3, 1 and 0 freedoms.
#[test]
fn a_block_in_a_corner_loses_its_freedoms_mate_by_mate() {
    let faces = [(Z, [0.0; 3]), (X, [0.0; 3]), (Y, [0.0; 3])];
    let mates: Vec<Mate> = faces
        .iter()
        .map(|(n, p)| {
            mate(
                Kind::Coincident,
                plane(0, *p, *n),
                plane(1, *p, n.map(|x| -x)),
                Alignment::Anti,
            )
        })
        .collect();
    for (count, dof) in [(1, 3), (2, 1), (3, 0)] {
        let problem = Problem {
            bodies: vec![ground(), free([4.0, -9.0, 12.0], [1.0, 2.0, 3.0], 70.0)],
            mates: mates[..count].to_vec(),
        };
        let s = solve(&problem);
        all_satisfied(&s);
        assert_eq!(s.dof, dof, "{count} mates");
        let want = if dof == 0 {
            BodyState::Full
        } else {
            BodyState::Under
        };
        assert_eq!(s.bodies[1], want);
    }
}

#[test]
fn tangency_leaves_four_freedoms_for_a_cylinder_and_five_for_a_ball() {
    let floor = plane(0, O, Z);
    for (element, dof) in [(cylinder(1, O, X, 5.0), 4), (sphere(1, O, 5.0), 5)] {
        let problem = Problem {
            bodies: vec![ground(), free([3.0, 4.0, 20.0], [0.0, 1.0, 1.0], 30.0)],
            mates: vec![mate(Kind::Tangent, floor, element, Alignment::Anti)],
        };
        let s = solve(&problem);
        all_satisfied(&s);
        assert_eq!(s.dof, dof);
        assert!((world(&s, 1, O)[2] - 5.0).abs() < 1e-6);
        // The same mate with the shapes the other way round.
        let swapped = Problem {
            mates: vec![mate(Kind::Tangent, element, floor, Alignment::Anti)],
            ..problem
        };
        let s = solve(&swapped);
        all_satisfied(&s);
        assert!((world(&s, 1, O)[2] - 5.0).abs() < 1e-6);
    }
}

#[test]
fn a_roller_inside_another_keeps_its_axis_parallel() {
    let problem = Problem {
        bodies: vec![ground(), free([9.0, 1.0, 2.0], X, 15.0)],
        mates: vec![mate(
            Kind::Tangent,
            cylinder(0, O, Z, 10.0),
            cylinder(1, O, Z, 3.0),
            Alignment::Aligned,
        )],
    };
    let s = solve(&problem);
    all_satisfied(&s);
    let c = world(&s, 1, O);
    assert!((c[0].hypot(c[1]) - 7.0).abs() < 1e-6, "{c:?}");
    near(cross(s.poses[1].direction(Z), Z), O);
}

/// Outside, two cylinders may cross: they then touch at a point, and only that is held.
#[test]
fn crossed_rollers_touch_outside() {
    let problem = Problem {
        bodies: vec![ground(), free([9.0, 1.0, 2.0], X, 40.0)],
        mates: vec![mate(
            Kind::Tangent,
            cylinder(0, O, Z, 10.0),
            cylinder(1, O, Z, 3.0),
            Alignment::Anti,
        )],
    };
    let s = solve(&problem);
    all_satisfied(&s);
    assert_eq!(s.dof, 5);
    let axis = s.poses[1].direction(Z);
    let normal = cross(Z, axis);
    assert!(norm(normal) > 0.1, "the axes stay crossed");
    let gap = dot(world(&s, 1, O), normal).abs() / norm(normal);
    assert!((gap - 13.0).abs() < 1e-6, "{gap}");
}

/// Ground pivots at (0,0) and (100,0); crank 40, coupler 120, rocker 80.
fn four_bar() -> Problem {
    let mut mates = Vec::new();
    mates.extend(revolute(0, O, 1, O));
    mates.extend(revolute(1, [40.0, 0.0, 0.0], 2, O));
    mates.extend(revolute(2, [120.0, 0.0, 0.0], 3, [80.0, 0.0, 0.0]));
    mates.extend(revolute(3, O, 0, [100.0, 0.0, 0.0]));
    Problem {
        bodies: vec![
            ground(),
            free([3.0, 2.0, 1.0], Z, 85.0),
            free([2.0, 43.0, -2.0], Z, 25.0),
            free([102.0, 2.0, 1.0], Z, 75.0),
        ],
        mates,
    }
}

#[test]
fn a_four_bar_linkage_has_one_freedom() {
    // Twenty equations for eighteen unknowns, of rank seventeen. Sharing is normal; only the
    // end face that closes the loop says nothing at all.
    let s = solve(&four_bar());
    assert!(s.solved());
    assert_eq!(s.dof, 1);
    assert_eq!(s.mates[..7], vec![MateStatus::Satisfied; 7]);
    assert_eq!(s.mates[7], MateStatus::Redundant);
    near(world(&s, 1, [40.0, 0.0, 0.0]), world(&s, 2, O));
    near(
        world(&s, 2, [120.0, 0.0, 0.0]),
        world(&s, 3, [80.0, 0.0, 0.0]),
    );
    near(world(&s, 3, O), [100.0, 0.0, 0.0]);
}

#[test]
fn a_slider_crank_has_one_freedom() {
    // Crank 30 from the origin, rod 100, piston sliding on the X axis.
    let mut mates = Vec::new();
    mates.extend(revolute(0, O, 1, O));
    mates.extend(revolute(1, [30.0, 0.0, 0.0], 2, O));
    mates.extend(revolute(2, [100.0, 0.0, 0.0], 3, O));
    mates.push(mate(
        Kind::Coincident,
        line(0, O, X),
        line(3, O, X),
        Alignment::Aligned,
    ));
    let problem = Problem {
        bodies: vec![
            ground(),
            free(O, Z, 80.0),
            free([5.0, 31.0, 0.0], Z, -20.0),
            free([95.0, 1.0, 0.0], Z, 3.0),
        ],
        mates,
    };
    let s = solve(&problem);
    all_satisfied(&s);
    assert_eq!(s.dof, 1);
}

#[test]
fn the_later_of_two_equal_hinges_is_redundant() {
    let mut mates = revolute(0, O, 1, O).to_vec();
    mates.extend(revolute(0, O, 1, O));
    let s = solve(&Problem {
        bodies: vec![ground(), free([30.0, 5.0, 7.0], Z, 20.0)],
        mates,
    });
    assert_eq!(s.mates[..2], [MateStatus::Satisfied, MateStatus::Satisfied]);
    assert_eq!(s.mates[2..], [MateStatus::Redundant, MateStatus::Redundant]);
    assert_eq!(s.dof, 1);
    assert!(s.solved());
}

#[test]
fn a_conflict_names_the_mates_and_leaves_the_others_met() {
    let face = |value| {
        mate(
            Kind::Distance(value),
            plane(0, O, Z),
            plane(1, O, Z),
            Alignment::Aligned,
        )
    };
    let side = mate(
        Kind::Coincident,
        plane(0, O, X),
        plane(1, O, X),
        Alignment::Aligned,
    );
    let s = solve(&Problem {
        bodies: vec![ground(), free([1.0, 2.0, 3.0], Y, 10.0)],
        mates: vec![side, face(10.0), face(20.0)],
    });
    assert_eq!(s.mates[0], MateStatus::Satisfied);
    assert_eq!(s.mates[1], MateStatus::Satisfied);
    assert_eq!(s.mates[2], MateStatus::Conflicting { with: vec![1] });
    assert_eq!(s.bodies[1], BodyState::Over);
    assert!((world(&s, 1, O)[2] - 10.0).abs() < 1e-6);
    assert!(!s.solved());
}

#[test]
fn a_distance_keeps_to_the_side_of_its_sign() {
    for value in [15.0, -15.0] {
        let s = solve(&Problem {
            bodies: vec![ground(), free([0.0, 0.0, 2.0], X, 5.0)],
            mates: vec![mate(
                Kind::Distance(value),
                plane(0, O, Z),
                plane(1, O, Z),
                Alignment::Anti,
            )],
        });
        all_satisfied(&s);
        assert!((world(&s, 1, O)[2] - value).abs() < 1e-6);
        near(s.poses[1].direction(Z), [0.0, 0.0, -1.0]);
    }
}

#[test]
fn distances_between_points_lines_and_axes() {
    let cases = [
        (point(0, O), point(1, O), 6),
        (line(0, O, Z), point(1, O), 6 - 1),
        (line(0, O, Z), line(1, O, Z), 6 - 3),
    ];
    for (a, b, dof) in cases {
        let s = solve(&Problem {
            bodies: vec![ground(), free([2.0, 1.0, 4.0], Y, 40.0)],
            mates: vec![mate(Kind::Distance(25.0), a, b, Alignment::Aligned)],
        });
        all_satisfied(&s);
        let p = world(&s, 1, O);
        let got = match a.shape {
            Shape::Point { .. } => norm(p),
            _ => p[0].hypot(p[1]),
        };
        assert!((got - 25.0).abs() < 1e-6, "{p:?}");
        let expected = if matches!(a.shape, Shape::Point { .. }) {
            5
        } else {
            dof
        };
        assert_eq!(s.dof, expected, "{a:?} {b:?}");
    }
}

#[test]
fn angles_parallels_and_perpendiculars() {
    let tilted = |kind| {
        solve(&Problem {
            bodies: vec![ground(), free([5.0, 0.0, 0.0], X, 12.0)],
            mates: vec![mate(
                kind,
                plane(0, O, Z),
                plane(1, O, Z),
                Alignment::Aligned,
            )],
        })
    };
    for degrees in [30.0, 90.0, 135.0, 180.0, 0.0] {
        let s = tilted(Kind::Angle(f64::to_radians(degrees)));
        all_satisfied(&s);
        let cos = dot(s.poses[1].direction(Z), Z);
        assert!(
            (cos - degrees.to_radians().cos()).abs() < 1e-6,
            "{degrees}: {cos}"
        );
    }
    let s = tilted(Kind::Parallel);
    assert_eq!((s.solved(), s.dof), (true, 4));
    near(s.poses[1].direction(Z), Z);
    let s = tilted(Kind::Perpendicular);
    assert_eq!((s.solved(), s.dof), (true, 5));
    assert!(dot(s.poses[1].direction(Z), Z).abs() < 1e-6);
}

#[test]
fn a_part_flips_from_exactly_the_wrong_way_round() {
    let s = solve(&Problem {
        bodies: vec![ground(), free([0.0, 0.0, 8.0], Z, 0.0)],
        mates: vec![mate(
            Kind::Coincident,
            plane(0, O, Z),
            plane(1, O, Z),
            Alignment::Anti,
        )],
    });
    all_satisfied(&s);
    near(s.poses[1].direction(Z), [0.0, 0.0, -1.0]);
}

/// Starts where the residual has no slope: points in one place, directions already parallel.
#[test]
fn a_start_without_a_slope_is_still_solved() {
    for (kind, a, b) in [
        (Kind::Distance(12.0), point(0, O), point(1, O)),
        (Kind::Distance(12.0), line(0, O, Z), line(1, O, Z)),
        (Kind::Angle(0.6), plane(0, O, Z), plane(1, O, Z)),
    ] {
        let s = solve(&Problem {
            bodies: vec![ground(), free(O, Z, 0.0)],
            mates: vec![mate(kind, a, b, Alignment::Aligned)],
        });
        all_satisfied(&s);
    }
}

#[test]
fn a_lock_holds_the_offset() {
    let offset = pose([10.0, 0.0, 5.0], Z, 90.0);
    let lock = mate(
        Kind::Lock(offset),
        point(1, O),
        point(2, O),
        Alignment::Aligned,
    );
    let problem = Problem {
        bodies: vec![
            ground(),
            free([1.0, 1.0, 1.0], X, 33.0),
            free([50.0, 0.0, 0.0], Y, 71.0),
        ],
        mates: vec![lock],
    };
    let s = solve(&problem);
    all_satisfied(&s);
    assert_eq!(s.dof, 6);
    near(world(&s, 2, O), world(&s, 1, offset.translation));
    near(
        s.poses[2].direction(X),
        s.poses[1].direction(offset.direction(X)),
    );
    near(
        s.poses[2].direction(Y),
        s.poses[1].direction(offset.direction(Y)),
    );
}

#[test]
fn nearest_reads_the_signs_from_the_bodies() {
    let problem = Problem {
        bodies: vec![ground(), free([0.0, 0.0, -7.0], X, 180.0)],
        mates: Vec::new(),
    };
    let new = mate(
        Kind::Distance(3.0),
        plane(0, O, Z),
        plane(1, O, Z),
        Alignment::Aligned,
    );
    let got = problem.nearest(&new).expect("both bodies exist");
    assert_eq!(got.alignment, Alignment::Anti);
    assert_eq!(got.kind, Kind::Distance(-3.0));
    // A lock takes the offset the bodies have, so solving it moves nothing.
    let lock = problem
        .nearest(&Mate {
            kind: Kind::Lock(Transform::IDENTITY),
            ..new
        })
        .expect("both bodies exist");
    let s = solve(&Problem {
        mates: vec![lock],
        ..problem
    });
    assert_eq!(s.moved, [false, false]);
}

#[test]
fn nearest_tangency_reads_inside_from_either_side() {
    let problem = Problem {
        bodies: vec![ground(), free([2.0, 0.0, 40.0], Z, 0.0)],
        mates: Vec::new(),
    };
    let (ball, bore) = (sphere(1, O, 1.0), cylinder(0, O, Z, 10.0));
    for (a, b) in [(ball, bore), (bore, ball)] {
        let new = mate(Kind::Tangent, a, b, Alignment::Anti);
        let got = problem.nearest(&new).expect("both bodies exist");
        assert_eq!(got.alignment, Alignment::Aligned);
    }
}

#[test]
fn a_solved_assembly_is_not_touched_again() {
    let problem = four_bar();
    let first = solve(&problem);
    let again = Problem {
        bodies: problem
            .bodies
            .iter()
            .zip(&first.poses)
            .map(|(b, pose)| Body { pose: *pose, ..*b })
            .collect(),
        ..problem
    };
    let second = solve(&again);
    assert_eq!(second.poses, first.poses);
    assert!(second.moved.iter().all(|m| !m));
    // And the same problem gives the same numbers.
    assert_eq!(solve(&four_bar()), first);
}

#[test]
fn what_a_kind_cannot_join_is_said_not_guessed() {
    let s = solve(&Problem {
        bodies: vec![ground(), free(O, Z, 0.0)],
        mates: vec![
            mate(
                Kind::Concentric,
                plane(0, O, Z),
                plane(1, O, Z),
                Alignment::Aligned,
            ),
            mate(
                Kind::Parallel,
                point(0, O),
                plane(1, O, Z),
                Alignment::Aligned,
            ),
            mate(
                Kind::Parallel,
                line(0, O, O),
                line(1, O, Z),
                Alignment::Aligned,
            ),
            mate(
                Kind::Coincident,
                point(0, O),
                point(9, O),
                Alignment::Aligned,
            ),
        ],
    });
    for status in &s.mates {
        assert!(matches!(status, MateStatus::Unsupported(_)), "{status:?}");
    }
    assert_eq!(s.dof, 6);
}

#[test]
fn a_mate_between_fixed_bodies_holds_or_conflicts() {
    let other = Body {
        pose: pose([0.0, 0.0, 4.0], Z, 0.0),
        fixed: true,
    };
    let at = |value| {
        mate(
            Kind::Distance(value),
            plane(0, O, Z),
            plane(1, O, Z),
            Alignment::Aligned,
        )
    };
    let s = solve(&Problem {
        bodies: vec![ground(), other],
        mates: vec![at(4.0), at(5.0)],
    });
    assert_eq!(s.mates[0], MateStatus::Redundant);
    assert_eq!(s.mates[1], MateStatus::Conflicting { with: Vec::new() });
    assert_eq!(s.moved, [false, false]);
}

#[test]
fn dragging_a_hinge_swings_it() {
    let problem = Problem {
        bodies: vec![ground(), free(O, Z, 0.0)],
        mates: revolute(0, O, 1, O).to_vec(),
    };
    let tip = [50.0, 0.0, 0.0];
    // Toward a point out of reach: the tip goes as near as the circle of radius 50 allows.
    let s = drag(&problem, 1, tip, [0.0, 80.0, 30.0]);
    all_satisfied(&s);
    // The optimum is flat, so the drag stops within a micrometre of angle times radius.
    assert!(norm(sub(world(&s, 1, tip), [0.0, 50.0, 0.0])) < 1e-3);
    near(world(&s, 1, O), O);
}

#[test]
fn dragging_follows_a_linkage_and_a_loose_part() {
    let problem = four_bar();
    let start = solve(&problem);
    let joint = world(&start, 1, [40.0, 0.0, 0.0]);
    let s = drag(&problem, 1, [40.0, 0.0, 0.0], add(joint, [-10.0, 0.0, 0.0]));
    assert!(s.solved());
    let now = world(&s, 1, [40.0, 0.0, 0.0]);
    assert!(now[0] < joint[0] - 5.0, "{joint:?} to {now:?}");
    assert!((norm(now) - 40.0).abs() < 1e-6);

    let loose = Problem {
        bodies: vec![ground(), free([1.0, 2.0, 3.0], Y, 30.0)],
        mates: Vec::new(),
    };
    let grabbed = [4.0, 0.0, 0.0];
    let to = [100.0, -20.0, 7.0];
    let s = drag(&loose, 1, grabbed, to);
    near(world(&s, 1, grabbed), to);
    // It follows without turning.
    near(s.poses[1].direction(X), loose.bodies[1].pose.direction(X));
}

#[test]
fn a_fully_defined_part_does_not_follow() {
    let mut mates = revolute(0, O, 1, O).to_vec();
    mates.push(mate(
        Kind::Parallel,
        plane(0, O, X),
        plane(1, O, X),
        Alignment::Aligned,
    ));
    let problem = Problem {
        bodies: vec![ground(), free(O, Z, 5.0)],
        mates,
    };
    let s = drag(&problem, 1, [50.0, 0.0, 0.0], [0.0, 50.0, 0.0]);
    assert_eq!(s.bodies[1], BodyState::Full);
    near(world(&s, 1, [50.0, 0.0, 0.0]), [50.0, 0.0, 0.0]);
}

/// A chain of hinges, as long as a robot arm with many links: it must stay quick.
#[test]
fn a_long_chain_solves() {
    let mut bodies = vec![ground()];
    let mut mates = Vec::new();
    for i in 1..=30 {
        bodies.push(free([f64::from(i) * 10.3, 0.7, 0.2], Z, f64::from(i % 5)));
        let before = if i == 1 { O } else { [10.0, 0.0, 0.0] };
        mates.extend(revolute(i as usize - 1, before, i as usize, O));
    }
    let s = solve(&Problem { bodies, mates });
    all_satisfied(&s);
    assert_eq!(s.dof, 30);
}

fn flat(p: P3, normal: V3) -> Shape {
    Shape::Plane { p, normal }
}

fn one(bodies: Vec<Body>, m: Mate) -> collet_mate::Solution {
    solve(&Problem {
        bodies,
        mates: vec![m],
    })
}

#[test]
fn a_width_mate_centres_the_tab_in_the_groove() {
    // A groove from x = 0 to 20, a tab 6 thick about its own x = 3.
    let kind = Kind::Width {
        a2: flat([20.0, 0.0, 0.0], [-1.0, 0.0, 0.0]),
        b2: Some(flat([6.0, 0.0, 0.0], X)),
    };
    let tab = mate(
        kind,
        plane(0, O, X),
        plane(1, O, [-1.0, 0.0, 0.0]),
        Alignment::Anti,
    );
    let s = one(vec![ground(), free([1.0, 2.0, 3.0], Y, 20.0)], tab);
    all_satisfied(&s);
    assert_eq!(s.dof, 3);
    assert!((world(&s, 1, [3.0, 0.0, 0.0])[0] - 10.0).abs() < 1e-6);
    near(s.poses[1].direction(X), X);

    // A pin across the same groove: it may also turn about its own axis and tip about x.
    let pin = mate(
        Kind::Width {
            a2: flat([20.0, 0.0, 0.0], [-1.0, 0.0, 0.0]),
            b2: None,
        },
        plane(0, O, X),
        cylinder(1, O, Z, 4.0),
        Alignment::Aligned,
    );
    let s = one(vec![ground(), free([1.0, 2.0, 3.0], Y, 20.0)], pin);
    all_satisfied(&s);
    assert_eq!(s.dof, 4);
    assert!((world(&s, 1, O)[0] - 10.0).abs() < 1e-6);
    assert!(dot(s.poses[1].direction(Z), X).abs() < 1e-6);
}

#[test]
fn symmetric_mirrors_points_faces_and_axes() {
    // The plane x = 5 of the assembly.
    let mirror = Kind::Symmetric {
        plane: plane(0, [5.0, 0.0, 0.0], X),
    };
    let bodies = || {
        vec![
            ground(),
            free([2.0, 1.0, 1.0], Z, 10.0),
            free([9.0, 4.0, 0.0], Y, 30.0),
        ]
    };
    let fix = |m: Mate| {
        let mut b = bodies();
        b[1].fixed = true;
        one(b, m)
    };
    let s = fix(mate(mirror, point(1, O), point(2, O), Alignment::Aligned));
    all_satisfied(&s);
    assert_eq!(s.dof, 3);
    near(world(&s, 2, O), [8.0, 1.0, 1.0]);

    for (a, b, dof) in [
        (plane(1, O, X), plane(2, O, X), 3),
        (line(1, O, X), line(2, O, X), 2),
    ] {
        let s = fix(mate(mirror, a, b, Alignment::Aligned));
        all_satisfied(&s);
        assert_eq!(s.dof, dof, "{a:?}");
        let d = bodies()[1].pose.direction(X);
        near(s.poses[2].direction(X), [-d[0], d[1], d[2]]);
    }
}

fn hinge(swing: Option<(f64, f64)>) -> Problem {
    let kind = Kind::Hinge {
        face_a: flat(O, Z),
        face_b: flat(O, [0.0, 0.0, -1.0]),
        swing: swing.map(|(min, max)| Swing {
            from: flat(O, X),
            to: flat(O, X),
            min: min.to_radians(),
            max: max.to_radians(),
        }),
    };
    Problem {
        bodies: vec![ground(), free([3.0, 1.0, 2.0], Z, 20.0)],
        mates: vec![mate(kind, line(0, O, Z), line(1, O, Z), Alignment::Aligned)],
    }
}

fn swung(s: &collet_mate::Solution) -> f64 {
    let d = s.poses[1].direction(X);
    d[1].atan2(d[0]).to_degrees()
}

#[test]
fn a_hinge_swings_between_its_stops() {
    let s = solve(&hinge(None));
    all_satisfied(&s);
    assert_eq!(s.dof, 1);
    near(world(&s, 1, O), O);

    let problem = hinge(Some((-30.0, 100.0)));
    let s = solve(&problem);
    all_satisfied(&s);
    // Inside its range it is as free as without one, and nothing turns it.
    assert_eq!(s.dof, 1);
    assert!((swung(&s) - 20.0).abs() < 1e-6);
    for (target, end) in [
        ([-50.0, -10.0, 0.0], None),
        ([0.0, -50.0, 0.0], Some(-30.0)),
    ] {
        let s = drag(&problem, 1, [50.0, 0.0, 0.0], target);
        all_satisfied(&s);
        let at = swung(&s);
        assert!((-30.001..=100.001).contains(&at), "{at}");
        if let Some(end) = end {
            assert!((at - end).abs() < 0.01, "{at}");
            assert_eq!(s.bodies[1], BodyState::Under);
        }
    }
    // Outside at the start, it is brought to the nearer stop.
    let s = solve(&hinge(Some((50.0, 80.0))));
    assert!((swung(&s) - 50.0).abs() < 1e-5, "{}", swung(&s));
    // A new hinge takes the side it is on.
    let new = hinge(Some((-40.0, -10.0)));
    let near_side = new.nearest(&new.mates[0]).expect("bodies exist");
    let Kind::Hinge { swing: Some(w), .. } = near_side.kind else {
        panic!("a hinge stays a hinge")
    };
    assert!((w.min.to_degrees() - 10.0).abs() < 1e-9);
}

#[test]
fn a_limit_distance_stops_at_both_ends() {
    let range = Kind::DistanceRange {
        min: 10.0,
        max: 30.0,
    };
    let problem = |z| Problem {
        bodies: vec![ground(), free([0.0, 0.0, z], Z, 0.0)],
        mates: vec![mate(
            range,
            plane(0, O, Z),
            plane(1, O, Z),
            Alignment::Aligned,
        )],
    };
    for (start, want) in [(20.0, 20.0), (50.0, 30.0), (-4.0, 10.0)] {
        let s = solve(&problem(start));
        all_satisfied(&s);
        assert!((world(&s, 1, O)[2] - want).abs() < 1e-6, "{start}");
        assert_eq!(s.dof, 4);
    }
    let s = drag(&problem(20.0), 1, O, [0.0, 0.0, 100.0]);
    assert!((world(&s, 1, O)[2] - 30.0).abs() < 1e-3);
    let s = drag(&problem(30.0), 1, O, [0.0, 0.0, 15.0]);
    assert!((world(&s, 1, O)[2] - 15.0).abs() < 1e-6);
    // Two ranges that do not meet conflict.
    let mut both = problem(20.0);
    let mut other = both.mates[0];
    other.kind = Kind::DistanceRange {
        min: 40.0,
        max: 50.0,
    };
    both.mates.push(other);
    let s = solve(&both);
    assert_eq!(s.mates[1], MateStatus::Conflicting { with: vec![0] });
}

#[test]
fn a_limit_angle_holds_the_range() {
    let range = Kind::AngleRange { min: 0.5, max: 1.0 };
    for (start, want) in [(40.0_f64, 40.0_f64.to_radians()), (80.0, 1.0), (5.0, 0.5)] {
        let s = one(
            vec![ground(), free(O, X, start)],
            mate(range, plane(0, O, Z), plane(1, O, Z), Alignment::Aligned),
        );
        all_satisfied(&s);
        let got = dot(s.poses[1].direction(Z), Z).acos();
        assert!((got - want).abs() < 1e-6, "{start}: {got}");
    }
}

#[test]
fn a_pin_runs_along_its_slot() {
    // A slot in body 1 from x = 0 to 40 (its own coordinates), the pin fixed in the assembly.
    let slot = |at| {
        mate(
            Kind::Slot {
                end: Shape::Cylinder {
                    p: [40.0, 0.0, 0.0],
                    dir: Z,
                    radius: 5.0,
                },
                at,
            },
            cylinder(0, O, Z, 5.0),
            cylinder(1, O, Z, 5.0),
            Alignment::Aligned,
        )
    };
    let bodies = || vec![ground(), free([-10.0, 6.0, 2.0], Z, 15.0)];
    let s = one(bodies(), slot(None));
    all_satisfied(&s);
    // Along the slot, about the pin and along the pin.
    assert_eq!(s.dof, 3);
    let pin = |s: &collet_mate::Solution| {
        let d = sub(O, s.poses[1].translation);
        [
            dot(d, s.poses[1].direction(X)),
            dot(d, s.poses[1].direction(Y)),
        ]
    };
    let [along, across] = pin(&s);
    assert!((0.0..=40.0).contains(&along) && across.abs() < 1e-6);
    let s = one(bodies(), slot(Some(0.5)));
    all_satisfied(&s);
    assert_eq!(s.dof, 2);
    assert!((pin(&s)[0] - 20.0).abs() < 1e-6);
    // Dragged past the end, it stops there.
    let problem = Problem {
        bodies: bodies(),
        mates: vec![slot(None)],
    };
    let s = drag(&problem, 1, O, [200.0, 0.0, 0.0]);
    all_satisfied(&s);
    let [along, _] = pin(&s);
    assert!((0.0..=40.001).contains(&along), "{along}");
}

/// How far a body with a hinge along Z has turned, in degrees within a half turn.
fn angle_of(t: &Transform) -> f64 {
    let x = t.direction(X);
    x[1].atan2(x[0]).to_degrees()
}

/// Drags a wheel round by its rim, `turns` degrees in steps, and returns how far the wheel
/// and another body went, adding up the steps.
fn crank(
    problem: &mut Problem,
    wheel: usize,
    degrees: f64,
    mut read: impl FnMut(&[Transform]) -> f64,
) -> (f64, f64) {
    let rim = [8.0, 0.0, 0.0];
    let centre = problem.bodies[wheel].pose.translation;
    let steps = (degrees.abs() / 40.0).ceil() as usize;
    let (mut turned, mut other) = (0.0, 0.0);
    for _ in 0..steps {
        let before: Vec<Transform> = problem.bodies.iter().map(|b| b.pose).collect();
        let at = sub(before[wheel].point(rim), centre);
        let to = pose(O, Z, degrees / steps as f64).point(at);
        let s = drag(problem, wheel, rim, add(centre, to));
        all_satisfied(&s);
        let step = angle_of(&s.poses[wheel]) - angle_of(&before[wheel]);
        turned += step - 360.0 * (step / 360.0).round();
        let was = read(&before);
        let step = read(&s.poses) - was;
        other += step;
        for (body, pose) in problem.bodies.iter_mut().zip(&s.poses) {
            body.pose = *pose;
        }
    }
    (turned, other)
}

#[test]
fn gears_keep_their_ratio_while_dragged() {
    for (alignment, sense) in [(Alignment::Aligned, -1.0), (Alignment::Anti, 1.0)] {
        let mut mates = revolute(0, O, 1, O).to_vec();
        mates.extend(revolute(0, [30.0, 0.0, 0.0], 2, O));
        mates.push(mate(
            Kind::Gear { ratio: 1.5 },
            cylinder(1, O, Z, 9.0),
            // The kernel may give the other axis pointing down.
            cylinder(2, O, [0.0, 0.0, -1.0], 6.0),
            alignment,
        ));
        let mut problem = Problem {
            bodies: vec![ground(), free(O, Z, 0.0), free([30.0, 0.0, 0.0], Z, 10.0)],
            mates,
        };
        let s = solve(&problem);
        all_satisfied(&s);
        assert_eq!(s.dof, 1);
        assert!(
            !s.moved[1] && !s.moved[2],
            "a gear mate moves nothing by itself"
        );
        let mut last = 10.0;
        let mut total = 0.0;
        // More than a whole turn, one way.
        let (turned, _) = crank(&mut problem, 1, 500.0, |poses| {
            let now = angle_of(&poses[2]);
            let step = now - last;
            total += step - 360.0 * (step / 360.0).round();
            last = now;
            total
        });
        assert!((turned - 500.0).abs() < 1.0, "{turned}");
        assert!(
            (total - sense * 1.5 * turned).abs() < 1e-4,
            "{total} for {turned}"
        );
    }
}

#[test]
fn a_rack_rolls_on_its_pinion() {
    let mut mates = revolute(0, O, 1, O).to_vec();
    let below = [0.0, -20.0, 0.0];
    mates.push(mate(
        Kind::Coincident,
        plane(0, O, Z),
        plane(2, O, Z),
        Alignment::Aligned,
    ));
    mates.push(mate(
        Kind::Coincident,
        plane(0, below, Y),
        plane(2, below, Y),
        Alignment::Aligned,
    ));
    mates.push(mate(
        Kind::RackPinion { diameter: 20.0 },
        cylinder(1, O, Z, 9.0),
        line(2, [0.0, -10.0, 0.0], X),
        Alignment::Aligned,
    ));
    let mut problem = Problem {
        bodies: vec![ground(), free(O, Z, 0.0), free(O, Z, 0.0)],
        mates,
    };
    let s = solve(&problem);
    assert!(s.solved(), "{:?}", s.mates);
    assert_eq!(s.dof, 1);
    let (turned, along) = crank(&mut problem, 1, 270.0, |poses| poses[2].translation[0]);
    // Counterclockwise, the bottom of the pinion moves toward +x.
    assert!(turned > 260.0, "{turned}");
    assert!(
        (along - 10.0 * turned.to_radians()).abs() < 1e-5,
        "{along} for {turned}"
    );
}

#[test]
fn a_nut_advances_its_lead_each_turn() {
    for (alignment, hand) in [(Alignment::Aligned, 1.0), (Alignment::Anti, -1.0)] {
        let mut problem = Problem {
            bodies: vec![ground(), free([0.0, 0.0, 12.0], Z, 0.0)],
            mates: vec![mate(
                Kind::Screw { lead: 5.0 },
                cylinder(0, O, Z, 4.0),
                cylinder(1, O, Z, 4.0),
                alignment,
            )],
        };
        let s = solve(&problem);
        all_satisfied(&s);
        assert_eq!(s.dof, 1);
        assert!(!s.moved[1]);
        let (turned, up) = crank(&mut problem, 1, 720.0, |poses| poses[1].translation[2]);
        assert!(turned > 700.0, "{turned}");
        assert!(
            (up - hand * 5.0 * turned / 360.0).abs() < 1e-5,
            "{up} for {turned}"
        );
    }
}

fn edges(list: &[Piece]) -> [Option<Piece>; MAX_PIECES] {
    let mut out = [None; MAX_PIECES];
    for (slot, piece) in out.iter_mut().zip(list) {
        *slot = Some(*piece);
    }
    out
}

fn segment(from: P3, to: P3) -> Piece {
    Piece::Line { from, to }
}

#[test]
fn a_point_stays_on_its_path_round_corners() {
    // An L: along x to (40,0), then up to (40,30). Given out of order.
    let path = Kind::Path {
        pieces: edges(&[
            segment([40.0, 30.0, 0.0], [40.0, 0.0, 0.0]),
            segment(O, [40.0, 0.0, 0.0]),
        ]),
    };
    let mut problem = Problem {
        bodies: vec![ground(), free([10.0, 5.0, 3.0], Z, 0.0)],
        mates: vec![mate(path, point(1, O), line(0, O, X), Alignment::Aligned)],
    };
    let s = solve(&problem);
    all_satisfied(&s);
    near(world(&s, 1, O), [10.0, 0.0, 0.0]);
    // The point has one freedom and the body three turns.
    assert_eq!(s.dof, 4);
    for (to, want) in [
        ([40.0, 20.0, 0.0], [40.0, 20.0, 0.0]),
        ([60.0, 90.0, 0.0], [40.0, 30.0, 0.0]),
        ([5.0, -8.0, 0.0], [5.0, 0.0, 0.0]),
        ([-30.0, 0.0, 0.0], [0.0, 0.0, 0.0]),
        ([15.0, 0.0, 0.0], [15.0, 0.0, 0.0]),
    ] {
        let s = drag(&problem, 1, O, to);
        all_satisfied(&s);
        let at = world(&s, 1, O);
        assert!(norm(sub(at, want)) < 0.01, "to {to:?}: {at:?}");
        for (body, pose) in problem.bodies.iter_mut().zip(&s.poses) {
            body.pose = *pose;
        }
    }
}

#[test]
fn a_roller_rides_on_a_turning_eccentric_cam() {
    // A circle of radius 20, 5 off the axis of its hinge.
    let cam = Kind::Cam {
        pieces: edges(&[Piece::Arc {
            center: [5.0, 0.0, 0.0],
            axis: Z,
            from: [25.0, 0.0, 0.0],
            sweep: std::f64::consts::TAU,
        }]),
    };
    // The follower slides along y.
    let mut mates = revolute(0, O, 2, O).to_vec();
    mates.push(mate(
        Kind::Coincident,
        plane(0, O, X),
        plane(1, O, X),
        Alignment::Aligned,
    ));
    mates.push(mate(
        Kind::Coincident,
        plane(0, O, Z),
        plane(1, O, Z),
        Alignment::Aligned,
    ));
    mates.push(mate(
        cam,
        cylinder(1, O, Z, 2.0),
        Element {
            body: 2,
            shape: Shape::Circle {
                center: [5.0, 0.0, 0.0],
                axis: Z,
                radius: 20.0,
            },
        },
        Alignment::Aligned,
    ));
    let mut problem = Problem {
        bodies: vec![ground(), free([0.0, 30.0, 0.0], Z, 0.0), free(O, Z, 0.0)],
        mates,
    };
    let height = |degrees: f64| {
        let a = degrees.to_radians();
        5.0 * a.sin() + (22.0f64.powi(2) - (5.0 * a.cos()).powi(2)).sqrt()
    };
    let s = solve(&problem);
    all_satisfied(&s);
    assert_eq!(s.dof, 1);
    // The cam may have turned a little to meet the follower.
    let mut at = angle_of(&s.poses[2]);
    assert!((world(&s, 1, O)[1] - height(at)).abs() < 1e-6);
    for (body, pose) in problem.bodies.iter_mut().zip(&s.poses) {
        body.pose = *pose;
    }
    for _ in 0..4 {
        let (turned, _) = crank(&mut problem, 2, 90.0, |_| 0.0);
        at += turned;
        let y = problem.bodies[1].pose.translation[1];
        assert!((y - height(at)).abs() < 1e-5, "{y} at {at}");
    }
}

/// Each motion and outline mate given something it cannot use says so, and moves nothing.
#[test]
fn motion_and_outline_mates_refuse_what_they_cannot_use() {
    let wheel = |b| cylinder(b, O, Z, 5.0);
    let open = edges(&[segment(O, [10.0, 0.0, 0.0])]);
    let apart = edges(&[
        segment(O, [10.0, 0.0, 0.0]),
        segment([20.0, 0.0, 0.0], [30.0, 0.0, 0.0]),
    ]);
    let cases = [
        (
            Kind::Gear { ratio: 0.0 },
            wheel(0),
            wheel(1),
            "more than zero",
        ),
        (Kind::Gear { ratio: 2.0 }, plane(0, O, Z), wheel(1), "round"),
        (
            Kind::RackPinion { diameter: 10.0 },
            wheel(0),
            // Along the axis: nothing to roll on.
            line(1, [5.0, 0.0, 0.0], Z),
            "rack",
        ),
        (
            Kind::Screw { lead: -1.0 },
            wheel(0),
            wheel(1),
            "more than zero",
        ),
        (
            Kind::Path { pieces: apart },
            point(1, O),
            line(0, O, X),
            "join",
        ),
        (
            Kind::Cam { pieces: open },
            point(1, O),
            line(0, O, X),
            "closed",
        ),
    ];
    for (kind, a, b, says) in cases {
        let problem = Problem {
            bodies: vec![ground(), free([30.0, 2.0, 1.0], Z, 0.0)],
            mates: vec![mate(kind, a, b, Alignment::Aligned)],
        };
        let s = solve(&problem);
        assert!(
            matches!(&s.mates[0], MateStatus::Unsupported(why) if why.contains(says)),
            "{kind:?}: {:?}",
            s.mates[0]
        );
        assert!(!s.moved[1]);
    }
}
