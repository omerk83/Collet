//! The five outcomes, queries, and invariant N2.
#![allow(clippy::unwrap_used)]

mod common;

use std::collections::{BTreeMap, BTreeSet};

use collet_core::FeatureId;
use collet_doc::{
    AnyName, BodyPick, Direction, EntityKind, GeomFilter, Piece, Query, Role, Selection,
    SurfaceKind, TopoName,
};
use collet_kernel_api::mock::MockKernel;
use collet_kernel_api::{
    Change, Curve, EdgeId, EntityTag, Extent, FaceId, KernelAdapter, Origin, Plane, Profile,
    Topology, Vertex, VertexId,
};
use collet_naming::{
    Entity, Env, NameTable, Outcome, Presence, QueryError, compose, evaluate, resolve_edge,
    resolve_face, resolve_vertex,
};
use common::*;
use proptest::prelude::*;

fn no_lengths(_: &str) -> Result<f64, String> {
    Err("no parameters here".to_owned())
}

const ENV: Env<'static> = Env {
    presence: &built,
    length: &no_lengths,
    body: None,
};

fn face_ref(text: &str) -> Selection {
    Selection::of(AnyName::Face(name(text)))
}

fn edges_of(text: &str) -> Selection {
    Selection::Query(Query::EdgesOf(Box::new(face_ref(text))))
}

#[test]
fn exact_when_the_name_exists() {
    let table = box_table();
    assert_eq!(
        resolve_face(&table, &name("f_box/cap-end"), &built),
        Outcome::Exact(FaceId(1))
    );
    assert_eq!(
        resolve_edge(
            &table,
            &edge(&["f_box/side/e_b0", "f_box/side/e_b1"]),
            &built
        ),
        Outcome::Exact(EdgeId(8))
    );
}

#[test]
fn alias_when_the_face_was_merged_into_another() {
    let a = fid("f_a");
    let c = fid("f_c");
    let order = [a.clone(), c.clone()];
    let first = compose(
        &ctx(&a, &order[..1], &entities("a", 3)),
        &history(vec![swept(0), swept(1), swept(2)]),
        &topo(3, &[&[0, 1], &[1, 2], &[2, 0]]),
        &[],
    )
    .unwrap();
    let merged = (
        vec![
            Origin::InputFace {
                operand: 0,
                face: FaceId(0),
            },
            Origin::InputFace {
                operand: 0,
                face: FaceId(1),
            },
        ],
        Change::Merged,
    );
    let second = compose(
        &ctx(&c, &order, &BTreeMap::new()),
        &history(vec![kept(0, 2), merged]),
        &topo(2, &[&[0, 1]]),
        &[&first],
    )
    .unwrap();
    assert_eq!(
        resolve_face(&second, &name("f_a/side/e_a1"), &built),
        Outcome::Alias(FaceId(1))
    );
    assert_eq!(
        resolve_face(&second, &name("f_a/side/e_a0"), &built),
        Outcome::Exact(FaceId(1))
    );
    // The edge between the merged face's old half and the third face follows it.
    assert_eq!(
        resolve_edge(&second, &edge(&["f_a/side/e_a1", "f_a/side/e_a2"]), &built),
        Outcome::Alias(EdgeId(0))
    );
    // The edge between the two halves is gone: no edge lies on both.
    assert_eq!(
        resolve_edge(&second, &edge(&["f_a/side/e_a0", "f_a/side/e_a1"]), &built),
        Outcome::Lost
    );
}

#[test]
fn split_when_the_face_is_now_several_pieces() {
    let table = slotted_box(["e_sl", "e_sr"]);
    assert_eq!(
        resolve_face(&table, &name("f_box/cap-end"), &built),
        Outcome::Split(vec![FaceId(1), FaceId(2)])
    );
    // A piece is found by its own name.
    let left = table.face_name(FaceId(1)).unwrap().clone();
    assert_eq!(
        resolve_face(&table, &left, &built),
        Outcome::Exact(FaceId(1))
    );
    // The edge between the top and the front side is now two edges, one per piece.
    assert_eq!(
        resolve_edge(&table, &edge(&["f_box/cap-end", "f_box/side/e_b0"]), &built),
        Outcome::Split(vec![EdgeId(9), EdgeId(13)])
    );
    // The edge between the top and the left side lies on one piece only.
    assert_eq!(
        resolve_edge(&table, &edge(&["f_box/cap-end", "f_box/side/e_b3"]), &built),
        Outcome::Alias(EdgeId(8))
    );
}

#[test]
fn a_piece_is_still_found_when_some_of_its_neighbours_changed() {
    // Stored while the slot's walls came from other sketch entities.
    let before = slotted_box(["e_old1", "e_old2"]);
    let stored = before.face_name(FaceId(1)).unwrap().clone();
    let after = slotted_box(["e_sl", "e_sr"]);
    assert_eq!(
        resolve_face(&after, &stored, &built),
        Outcome::Alias(FaceId(1))
    );
    // The other piece is never offered for it.
    let other = before.face_name(FaceId(2)).unwrap().clone();
    assert_eq!(
        resolve_face(&after, &other, &built),
        Outcome::Alias(FaceId(2))
    );
    // A piece none of whose neighbours is left is lost, not guessed.
    let stranger = TopoName {
        piece: Some(Piece::neighbours(vec![name("f_slot/side/e_gone")])),
        ..name("f_box/cap-end")
    };
    assert_eq!(resolve_face(&after, &stranger, &built), Outcome::Lost);
}

#[test]
fn suspended_when_a_feature_the_name_needs_did_not_run() {
    let plain = box_table();
    let slotted = slotted_box(["e_sl", "e_sr"]);
    let piece = slotted.face_name(FaceId(1)).unwrap().clone();
    let wall = name("f_slot/side/e_sl");
    let state = |slot: Presence| {
        move |f: &FeatureId| {
            if f == &fid("f_slot") {
                slot
            } else {
                Presence::Built
            }
        }
    };
    // With the slot suppressed the body is the plain box.
    let suppressed = state(Presence::Suspended);
    assert_eq!(resolve_face(&plain, &wall, &suppressed), Outcome::Suspended);
    assert_eq!(
        resolve_face(&plain, &piece, &suppressed),
        Outcome::Suspended
    );
    assert_eq!(
        resolve_edge(
            &plain,
            &edge(&["f_slot/side/e_sl", "f_slot/cap-start"]),
            &suppressed
        ),
        Outcome::Suspended
    );
    // The whole top is still exact.
    assert_eq!(
        resolve_face(&plain, &name("f_box/cap-end"), &suppressed),
        Outcome::Exact(FaceId(1))
    );
    // With the slot deleted the same references are lost. The piece does not fall back to
    // the whole face: that is what it came from, not what continues it.
    let deleted = state(Presence::Missing);
    assert_eq!(resolve_face(&plain, &wall, &deleted), Outcome::Lost);
    assert_eq!(resolve_face(&plain, &piece, &deleted), Outcome::Lost);
    assert_eq!(resolve_face(&plain, &piece, &built), Outcome::Lost);
}

#[test]
fn lost_when_nothing_continues_the_name() {
    let table = filleted_box();
    // The filleted edge was replaced by the blend face.
    assert_eq!(
        resolve_edge(
            &table,
            &edge(&["f_box/side/e_b0", "f_box/side/e_b1"]),
            &built
        ),
        Outcome::Lost
    );
    assert_eq!(
        resolve_face(&table, &name("f_box/side/e_zz"), &built),
        Outcome::Lost
    );
    let eval = evaluate(
        &face_ref("f_box/side/e_zz"),
        &table,
        &Topology::default(),
        &ENV,
    )
    .unwrap();
    assert!(eval.entities.is_empty());
    assert_eq!(eval.lost().count(), 1);
    assert!(!eval.is_suspended());
}

#[test]
fn edges_of_a_face_follow_the_face_when_it_gains_an_edge() {
    let (_, t) = box_body();
    let before = evaluate(&edges_of("f_box/cap-end"), &box_table(), &t, &ENV).unwrap();
    assert_eq!(before.edges().len(), 4);

    let table = filleted_box();
    let after = evaluate(
        &edges_of("f_box/cap-end"),
        &table,
        &filleted_topology(),
        &ENV,
    )
    .unwrap();
    assert_eq!(after.edges().len(), 5);
    assert_eq!(after.refs.len(), 1);
    assert_eq!(
        after.refs[0].outcome,
        Outcome::Exact(Entity::Face(FaceId(1)))
    );
    // The new edge is the one shared with the blend.
    let blend = name("f_fil/blend/(f_box/side/e_b0|f_box/side/e_b1)");
    assert!(
        after
            .edges()
            .iter()
            .any(|e| { table.edge_name(*e).unwrap().faces().contains(&blend) })
    );
}

/// The topology [`filleted_box`] was composed with.
fn filleted_topology() -> Topology {
    topo(
        7,
        &[
            &[0, 2],
            &[0, 3],
            &[0, 4],
            &[0, 5],
            &[1, 2],
            &[1, 3],
            &[1, 4],
            &[1, 5],
            &[3, 4],
            &[4, 5],
            &[5, 2],
            &[6, 2],
            &[6, 3],
            &[6, 0],
            &[6, 1],
        ],
    )
}

fn mock_box() -> (NameTable, Topology) {
    let mut kernel = MockKernel::new();
    let out = kernel
        .extrude(
            &Profile::rectangle(40.0, 20.0),
            &Plane::XY,
            &Extent::blind(10.0),
        )
        .unwrap();
    let topology = kernel.topology(out.bodies[0].id).unwrap();
    let f = fid("f_box");
    let table = compose(
        &ctx(&f, std::slice::from_ref(&f), &entities("b", 4)),
        &out.bodies[0].history,
        &topology,
        &[],
    )
    .unwrap();
    (table, topology)
}

fn created(kind: EntityKind, role: Option<Role>) -> Query {
    Query::CreatedBy {
        feature: fid("f_box"),
        kind,
        role,
    }
}

fn count(query: Query, table: &NameTable, topology: &Topology) -> usize {
    evaluate(&Selection::Query(query), table, topology, &ENV)
        .unwrap()
        .entities
        .len()
}

#[test]
fn queries_on_a_real_box() {
    let (table, t) = mock_box();
    assert_eq!(count(created(EntityKind::Face, None), &table, &t), 6);
    assert_eq!(
        count(created(EntityKind::Face, Some(Role::Side)), &table, &t),
        4
    );
    assert_eq!(count(created(EntityKind::Edge, None), &table, &t), 12);
    assert_eq!(
        count(created(EntityKind::Edge, Some(Role::CapEnd)), &table, &t),
        4
    );
    assert_eq!(
        count(created(EntityKind::Vertex, Some(Role::CapEnd)), &table, &t),
        4
    );

    let filter = |input: Query, filter: GeomFilter| Query::Filter {
        input: Box::new(input),
        filter,
    };
    let edges = || created(EntityKind::Edge, None);
    let faces = || created(EntityKind::Face, None);
    assert_eq!(
        count(
            filter(edges(), GeomFilter::ParallelTo(Direction::Z)),
            &table,
            &t
        ),
        4
    );
    assert_eq!(
        count(
            filter(edges(), GeomFilter::PerpendicularTo(Direction::Z)),
            &table,
            &t
        ),
        8
    );
    assert_eq!(
        count(
            filter(
                edges(),
                GeomFilter::ParallelTo(Direction::Vector([-3.0, 0.0, 0.0]))
            ),
            &table,
            &t
        ),
        4
    );
    assert_eq!(
        count(
            filter(faces(), GeomFilter::ParallelTo(Direction::Z)),
            &table,
            &t
        ),
        2
    );
    assert_eq!(
        count(
            filter(faces(), GeomFilter::Surface(SurfaceKind::Plane)),
            &table,
            &t
        ),
        6
    );
    assert_eq!(
        count(
            filter(faces(), GeomFilter::Surface(SurfaceKind::Cylinder)),
            &table,
            &t
        ),
        0
    );
    assert_eq!(count(filter(edges(), GeomFilter::Convex), &table, &t), 12);
    assert_eq!(count(filter(edges(), GeomFilter::Concave), &table, &t), 0);

    // The vertical edges, said three ways.
    let vertical = filter(edges(), GeomFilter::ParallelTo(Direction::Z));
    let sides = Selection::Query(created(EntityKind::Face, Some(Role::Side)));
    let between = Query::EdgesBetween(Box::new(sides.clone()), Box::new(sides.clone()));
    let not_on_caps = Query::Subtract(
        Box::new(edges()),
        Box::new(Query::Union(vec![
            Query::EdgesOf(Box::new(face_ref("f_box/cap-end"))),
            Query::EdgesOf(Box::new(face_ref("f_box/cap-start"))),
        ])),
    );
    let run = |q: &Query| {
        evaluate(&Selection::Query(q.clone()), &table, &t, &ENV)
            .unwrap()
            .entities
    };
    assert_eq!(run(&vertical), run(&between));
    assert_eq!(run(&vertical), run(&not_on_caps));
    assert_eq!(
        count(
            Query::Intersect(vec![
                vertical.clone(),
                Query::EdgesOf(Box::new(face_ref("f_box/side/e_b0")))
            ]),
            &table,
            &t
        ),
        2
    );

    // Faces around the top: the four sides. Faces at one of its edges: the side.
    let around = Query::FacesAdjacentTo(Box::new(face_ref("f_box/cap-end")));
    assert_eq!(
        run(&around),
        run(&created(EntityKind::Face, Some(Role::Side)))
    );
    let top_edge = Selection::of(AnyName::Edge(edge(&["f_box/cap-end", "f_box/side/e_b0"])));
    assert_eq!(
        count(
            Query::FacesAdjacentTo(Box::new(top_edge.clone())),
            &table,
            &t
        ),
        2
    );

    // The loops an edge of the top belongs to: the top's rim and the side's rim, 4 + 4 - 1.
    assert_eq!(
        count(Query::LoopOf(Box::new(top_edge.clone())), &table, &t),
        7
    );
    // A box has no tangent continuations.
    assert_eq!(
        count(Query::TangentChain(Box::new(top_edge)), &table, &t),
        1
    );

    // Radius filters ask the caller for the value.
    let lengths = |expr: &str| {
        if expr == "r" {
            Ok(5.0)
        } else {
            Err("unknown".to_owned())
        }
    };
    let env = Env {
        presence: &built,
        length: &lengths,
        body: None,
    };
    let radius =
        |expr: &str| Selection::Query(filter(edges(), GeomFilter::Radius(expr.to_owned())));
    assert!(
        evaluate(&radius("r"), &table, &t, &env)
            .unwrap()
            .entities
            .is_empty()
    );
    assert!(matches!(
        evaluate(&radius("nope"), &table, &t, &env),
        Err(QueryError::Radius { .. })
    ));
}

#[test]
fn rules_reject_the_wrong_kind_of_entity() {
    let (table, t) = mock_box();
    let top = || Box::new(face_ref("f_box/cap-end"));
    assert!(matches!(
        evaluate(
            &Selection::Query(Query::TangentChain(top())),
            &table,
            &t,
            &ENV
        ),
        Err(QueryError::Kind {
            rule: "tangent_chain",
            ..
        })
    ));
    assert!(matches!(
        evaluate(&Selection::Query(Query::LoopOf(top())), &table, &t, &ENV),
        Err(QueryError::Kind {
            rule: "loop_of",
            ..
        })
    ));
    let an_edge = Box::new(Selection::of(AnyName::Edge(edge(&[
        "f_box/cap-end",
        "f_box/side/e_b0",
    ]))));
    assert!(matches!(
        evaluate(
            &Selection::Query(Query::EdgesBetween(top(), an_edge)),
            &table,
            &t,
            &ENV
        ),
        Err(QueryError::Kind {
            rule: "edges_between",
            ..
        })
    ));
    let zero = Query::Filter {
        input: Box::new(created(EntityKind::Edge, None)),
        filter: GeomFilter::ParallelTo(Direction::Vector([0.0; 3])),
    };
    assert_eq!(
        evaluate(&Selection::Query(zero), &table, &t, &ENV),
        Err(QueryError::Direction)
    );
}

#[test]
fn a_tangent_chain_runs_through_smooth_joints_and_stops_at_corners() {
    // Four edges in a row along the rim of face 0: line, arc tangent to it, line tangent to
    // the arc, then a line at a right angle.
    let mut t = topo(5, &[&[0, 1], &[0, 2], &[0, 3], &[0, 4]]);
    let points = [
        [0.0, 0.0, 0.0],
        [10.0, 0.0, 0.0],
        [15.0, 5.0, 0.0],
        [15.0, 9.0, 0.0],
        [11.0, 9.0, 0.0],
    ];
    for (i, p) in points.iter().enumerate() {
        let edges = (i.saturating_sub(1)..=i)
            .filter(|e| *e < 4)
            .map(|e| EdgeId(e as u32));
        t.vertices.push(Vertex {
            point: *p,
            edges: edges.collect(),
        });
    }
    for (i, e) in t.edges.iter_mut().enumerate() {
        e.vertices = vec![VertexId(i as u32), VertexId(i as u32 + 1)];
    }
    t.edges[0].curve = Curve::Line {
        dir: [1.0, 0.0, 0.0],
    };
    t.edges[1].curve = Curve::Circle {
        center: [10.0, 5.0, 0.0],
        axis: [0.0, 0.0, 1.0],
        radius: 5.0,
    };
    t.edges[2].curve = Curve::Line {
        dir: [0.0, -1.0, 0.0],
    };
    t.edges[3].curve = Curve::Line {
        dir: [1.0, 0.0, 0.0],
    };
    assert_eq!(t.check_consistency(), Ok(()));
    let f = fid("f_a");
    let table = compose(
        &ctx(&f, std::slice::from_ref(&f), &entities("a", 5)),
        &history((0..5).map(swept).collect()),
        &t,
        &[],
    )
    .unwrap();
    let seed = Selection::of(AnyName::Edge(edge(&["f_a/side/e_a0", "f_a/side/e_a1"])));
    let chain = evaluate(
        &Selection::Query(Query::TangentChain(Box::new(seed))),
        &table,
        &t,
        &ENV,
    )
    .unwrap();
    assert_eq!(chain.edges(), [EdgeId(0), EdgeId(1), EdgeId(2)]);
}

#[test]
fn a_query_on_a_suppressed_feature_waits() {
    let (table, t) = mock_box();
    let suppressed = |_: &FeatureId| Presence::Suspended;
    let env = Env {
        presence: &suppressed,
        length: &no_lengths,
        body: None,
    };
    let q = Selection::Query(Query::CreatedBy {
        feature: fid("f_gone"),
        kind: EntityKind::Face,
        role: None,
    });
    let eval = evaluate(&q, &table, &t, &env).unwrap();
    assert!(eval.entities.is_empty());
    assert!(eval.is_suspended());
    assert_eq!(eval.waiting_for, [fid("f_gone")]);
    let r = evaluate(&face_ref("f_gone/cap-end"), &table, &t, &env).unwrap();
    assert!(r.is_suspended());
    assert_eq!(
        resolve_vertex(
            &table,
            &collet_doc::VertexName::new(vec![name("f_gone/cap-end")], None).unwrap(),
            &suppressed
        ),
        Outcome::Suspended
    );
}

// ---------------------------------------------------------------------------------------
// N2: resolution never returns an entity that does not descend from the stored name.
//
// Random sequences of operations on abstract bodies. Each operation keeps, drops, splits and
// merges faces at random and adds new ones, with random adjacency. The test tracks the true
// lineage of every face and checks every resolution against it.

/// What one operation does to one input face.
#[derive(Debug, Clone, Copy)]
enum Fate {
    Keep,
    Drop,
    Split,
    /// Merge into the previous surviving face, if there is one.
    Merge,
}

#[derive(Debug, Clone)]
struct Step {
    fates: Vec<Fate>,
    /// Tags of new swept faces (a small range, so duplicates happen).
    new: Vec<u32>,
    /// Pairs of result faces that share an edge, as fractions of the face count.
    edges: Vec<(u16, u16)>,
}

fn step() -> impl Strategy<Value = Step> {
    let fate = prop_oneof![
        4 => Just(Fate::Keep),
        1 => Just(Fate::Drop),
        2 => Just(Fate::Split),
        2 => Just(Fate::Merge),
    ];
    (
        proptest::collection::vec(fate, 12),
        proptest::collection::vec(0u32..3, 0..3),
        proptest::collection::vec((any::<u16>(), any::<u16>()), 0..24),
    )
        .prop_map(|(fates, new, edges)| Step { fates, new, edges })
}

type Instance = (usize, u32);

/// The faces of `table` (the body at step `j`) that `name` stands for: those that have the
/// name and those that continue a face that had it. A piece is identified within its face,
/// so for a piece name: every piece of that face.
fn meant_by(table: &NameTable, name: &TopoName, j: usize) -> BTreeSet<Instance> {
    let whole = |n: &TopoName| TopoName {
        piece: None,
        ..n.clone()
    };
    table
        .face_ids()
        .filter(|y| {
            let other = table.face_name(*y).unwrap();
            other == name
                || table.continued_by(name).contains(y)
                || (name.piece.is_some()
                    && (whole(other) == whole(name)
                        || table.continued_by(&whole(name)).contains(y)))
        })
        .map(|y| (j, y.0))
        .collect()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(400))]

    #[test]
    fn resolution_only_returns_descendants(steps in proptest::collection::vec(step(), 1..7)) {
        let features: Vec<FeatureId> = (0..steps.len()).map(|i| fid(&format!("f_s{i}"))).collect();
        let map: BTreeMap<EntityTag, _> = entities("x", 3);
        let mut tables: Vec<NameTable> = Vec::new();
        // For each step, for each face: every earlier face (and itself) it descends from.
        let mut ancestors: Vec<Vec<BTreeSet<Instance>>> = Vec::new();

        for (k, step) in steps.iter().enumerate() {
            let mut faces = Vec::new();
            let mut lineage: Vec<BTreeSet<Instance>> = Vec::new();
            if let Some(prev) = tables.last() {
                let before = &ancestors[k - 1];
                for input in 0..prev.face_count() as u32 {
                    let fate = step.fates[input as usize % step.fates.len()];
                    let origin = Origin::InputFace { operand: 0, face: FaceId(input) };
                    let from = before[input as usize].clone();
                    match fate {
                        Fate::Drop => {}
                        Fate::Keep => {
                            faces.push((vec![origin], Change::Modified));
                            lineage.push(from);
                        }
                        Fate::Split => {
                            for _ in 0..2 {
                                faces.push((vec![origin], Change::Split));
                                lineage.push(from.clone());
                            }
                        }
                        Fate::Merge => match (faces.last_mut(), lineage.last_mut()) {
                            (Some((origins, change)), Some(into)) => {
                                origins.push(origin);
                                *change = Change::Merged;
                                into.extend(from);
                            }
                            _ => {
                                faces.push((vec![origin], Change::Modified));
                                lineage.push(from);
                            }
                        },
                    }
                }
            }
            for tag in &step.new {
                faces.push(swept(*tag));
                lineage.push(BTreeSet::new());
            }
            let n = faces.len();
            for (i, set) in lineage.iter_mut().enumerate() {
                set.insert((k, i as u32));
            }
            let pairs: Vec<[u32; 2]> = step
                .edges
                .iter()
                .filter(|_| n >= 2)
                .map(|(a, b)| [*a as u32 % n as u32, *b as u32 % n as u32])
                .filter(|[a, b]| a != b)
                .collect();
            let pair_refs: Vec<&[u32]> = pairs.iter().map(|p| &p[..]).collect();
            let t = topo(n, &pair_refs);
            let inputs: Vec<&NameTable> = tables.last().into_iter().collect();
            let c = ctx(&features[k], &features[..=k], &map);
            let h = history(faces);
            let table = compose(&c, &h, &t, &inputs).unwrap();
            // N3: the same inputs give the same table.
            prop_assert_eq!(&table, &compose(&c, &h, &t, &inputs).unwrap());
            tables.push(table);
            ancestors.push(lineage);
        }

        for (j, stored_in) in tables.iter().enumerate() {
            for x in stored_in.face_ids() {
                let stored = stored_in.face_name(x).unwrap();
                // The faces the stored name stood for when it was stored. A piece is
                // identified within its face, so for a piece: every piece of that face.
                let meant = meant_by(stored_in, stored, j);
                for (m, now) in tables.iter().enumerate().skip(j) {
                    let outcome = resolve_face(now, stored, &built);
                    if m == j {
                        prop_assert!(outcome.entities().contains(&x), "a name finds its own face");
                    }
                    match &outcome {
                        Outcome::Exact(_) | Outcome::Alias(_) => {}
                        Outcome::Split(pieces) => prop_assert!(pieces.len() > 1),
                        Outcome::Lost => {}
                        Outcome::Suspended => prop_assert!(false, "nothing is suspended here"),
                    }
                    for found in outcome.entities() {
                        let line = &ancestors[m][found.0 as usize];
                        prop_assert!(
                            line.iter().any(|i| meant.contains(i)),
                            "step {m}: `{stored}` (stored at step {j}) resolved to face {} named `{}`, \
                             which does not descend from it",
                            found.0,
                            now.face_name(found).unwrap()
                        );
                    }
                    // Edges: whatever an edge name resolves to lies on descendants only.
                    if m == j {
                        continue;
                    }
                    for e in stored_in.edge_ids() {
                        let edge_name = stored_in.edge_name(e).unwrap();
                        for found in resolve_edge(now, edge_name, &built).entities() {
                            for on in now.edge_faces(found) {
                                let line = &ancestors[m][on.0 as usize];
                                let ok = edge_name
                                    .faces()
                                    .iter()
                                    .any(|f| line.iter().any(|i| meant_by(stored_in, f, j).contains(i)));
                                prop_assert!(ok, "edge `{edge_name}` resolved onto a stranger face");
                            }
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn a_reference_that_names_another_body_does_not_resolve_here() {
    let table = box_table();
    let topology = Topology::default();
    let pick = |slot| BodyPick {
        feature: FeatureId::parse("f_cut").expect("an id"),
        slot,
    };
    let tagged = Selection::on_body(AnyName::Face(name("f_box/cap-end")), pick(1));
    let here = |body: Option<&BodyPick>| {
        let env = Env { body, ..ENV };
        evaluate(&tagged, &table, &topology, &env).expect("evaluates")
    };
    assert_eq!(here(Some(&pick(1))).entities.len(), 1);
    let other = here(Some(&pick(0)));
    assert!(other.entities.is_empty());
    assert_eq!(other.lost().count(), 1);
    // Where the bodies are not told apart, the tag changes nothing.
    assert_eq!(here(None).entities.len(), 1);
    // An untagged reference means the entity on every body.
    let plain = face_ref("f_box/cap-end");
    let env = Env {
        body: Some(&pick(0)),
        ..ENV
    };
    assert_eq!(
        evaluate(&plain, &table, &topology, &env)
            .expect("evaluates")
            .entities
            .len(),
        1
    );
}
