//! Each composition rule, with hand-built histories and with the mock kernel.
#![allow(clippy::unwrap_used)]

mod common;

use std::collections::BTreeMap;

use collet_kernel_api::mock::MockKernel;
use collet_kernel_api::{
    CapEnd, Change, EdgeId, Extent, FaceId, HistoryLevel, KernelAdapter, Origin, Plane, Profile,
    VertexId,
};
use collet_naming::{ComposeError, Context, NameTable, compose};
use common::*;
use proptest::prelude::*;

fn names(table: &NameTable) -> Vec<String> {
    table
        .face_ids()
        .map(|id| table.face_name(id).unwrap().to_string())
        .collect()
}

#[test]
fn an_extrude_names_sides_after_sketch_entities_and_caps_by_role() {
    let table = box_table();
    assert_eq!(
        names(&table),
        [
            "f_box/cap-start",
            "f_box/cap-end",
            "f_box/side/e_b0",
            "f_box/side/e_b1",
            "f_box/side/e_b2",
            "f_box/side/e_b3",
        ]
    );
    assert_eq!(table.unverified_faces(), 0);
    assert_eq!(
        table.edge_name(EdgeId(8)).unwrap().to_string(),
        "(f_box/side/e_b0|f_box/side/e_b1)"
    );
    assert_eq!(
        table.edges_named(&edge(&["f_box/side/e_b1", "f_box/side/e_b0"])),
        [EdgeId(8)]
    );
}

#[test]
fn the_mock_kernel_box_gets_26_distinct_names() {
    let mut kernel = MockKernel::new();
    let out = kernel
        .extrude(
            &Profile::rectangle(40.0, 20.0),
            &Plane::XY,
            &Extent::blind(10.0),
        )
        .unwrap();
    let body = &out.bodies[0];
    let topology = kernel.topology(body.id).unwrap();
    let f = fid("f_p03hz1vd");
    let table = compose(
        &ctx(&f, std::slice::from_ref(&f), &entities("a", 4)),
        &body.history,
        &topology,
        &[],
    )
    .unwrap();
    let listing = table.listing();
    assert_eq!(listing.len(), 6 + 12 + 8, "{listing:#?}");
    assert!(listing.contains(&"face f_p03hz1vd/side/e_a1".to_owned()));
    assert!(listing.contains(&"face f_p03hz1vd/cap-end".to_owned()));
    assert!(listing.contains(&"edge (f_p03hz1vd/side/e_a0|f_p03hz1vd/cap-end)".to_owned()));
    assert!(listing.contains(
        &"vertex <f_p03hz1vd/side/e_a0|f_p03hz1vd/side/e_a1|f_p03hz1vd/cap-end>".to_owned()
    ));
    // Every entity has a name of its own.
    assert!(
        listing.iter().all(|line| !line.contains(" x")),
        "{listing:#?}"
    );
    for id in table.vertex_ids() {
        assert_eq!(table.vertex_name(id).unwrap().faces().len(), 3);
    }
}

#[test]
fn a_fillet_face_is_named_after_the_edge_it_replaces_and_other_faces_keep_their_names() {
    let table = filleted_box();
    assert_eq!(names(&table)[..6], names(&box_table())[..]);
    assert_eq!(
        table.face_name(FaceId(6)).unwrap().to_string(),
        "f_fil/blend/(f_box/side/e_b0|f_box/side/e_b1)"
    );
    assert!(
        table
            .edges_named(&edge(&["f_box/side/e_b0", "f_box/side/e_b1"]))
            .is_empty()
    );
}

#[test]
fn a_corner_patch_is_named_after_the_faces_that_met_at_the_vertex() {
    // Three faces meeting at one vertex; the vertex is replaced by a patch.
    let mut t = topo(3, &[&[0, 1], &[1, 2], &[2, 0]]);
    t.vertices.push(collet_kernel_api::Vertex {
        point: [0.0; 3],
        edges: vec![EdgeId(0), EdgeId(1), EdgeId(2)],
    });
    for e in &mut t.edges {
        e.vertices = vec![VertexId(0)];
    }
    let f = fid("f_a");
    let input = compose(
        &ctx(&f, std::slice::from_ref(&f), &entities("a", 3)),
        &history(vec![swept(0), swept(1), swept(2)]),
        &t,
        &[],
    )
    .unwrap();
    let g = fid("f_g");
    let out = compose(
        &ctx(&g, &[f.clone(), g.clone()], &BTreeMap::new()),
        &history(vec![
            kept(0, 0),
            kept(0, 1),
            kept(0, 2),
            (
                vec![Origin::InputVertex {
                    operand: 0,
                    vertex: VertexId(0),
                }],
                Change::Generated,
            ),
        ]),
        &topo(4, &[&[0, 1], &[1, 2], &[2, 0], &[3, 0], &[3, 1], &[3, 2]]),
        &[&input],
    )
    .unwrap();
    assert_eq!(
        out.face_name(FaceId(3)).unwrap().to_string(),
        "f_g/blend/[f_a/side/e_a0],[f_a/side/e_a1],[f_a/side/e_a2]"
    );
}

#[test]
fn offsets_and_pattern_copies_are_named_after_the_face_they_come_from() {
    let input = box_table();
    let (_, t) = box_body();
    let f = fid("f_new");
    let order = [fid("f_box"), f.clone()];
    let none = BTreeMap::new();

    let offset = history(
        (0..6)
            .map(|i| {
                (
                    vec![Origin::OffsetOf {
                        operand: 0,
                        face: FaceId(i),
                    }],
                    Change::Generated,
                )
            })
            .collect(),
    );
    let shell = compose(&ctx(&f, &order, &none), &offset, &t, &[&input]).unwrap();
    assert_eq!(
        shell.face_name(FaceId(1)).unwrap().to_string(),
        "f_new/offset/[f_box/cap-end]"
    );

    let copy = Context {
        instance: Some([3, 0]),
        ..ctx(&f, &order, &none)
    };
    let kept_all = history((0..6).map(|i| kept(0, i)).collect());
    let instance = compose(&copy, &kept_all, &t, &[&input]).unwrap();
    assert_eq!(
        instance.face_name(FaceId(2)).unwrap().to_string(),
        "f_new/instance/[f_box/side/e_b0],#3"
    );
    let sides = entities("n", 4);
    let flipped = Context {
        swap_caps: true,
        ..ctx(&f, &order, &sides)
    };
    let (h, _) = box_body();
    let swapped = compose(&flipped, &h, &t, &[]).unwrap();
    assert_eq!(
        swapped.face_name(FaceId(0)).unwrap().to_string(),
        "f_new/cap-end"
    );
    assert_eq!(
        swapped.face_name(FaceId(1)).unwrap().to_string(),
        "f_new/cap-start"
    );
    // A copy does not continue the original: a reference to the original must not follow it.
    assert!(instance.continued_by(&name("f_box/side/e_b0")).is_empty());
    assert!(instance.faces_named(&name("f_box/side/e_b0")).is_empty());
}

#[test]
fn imports_are_named_from_geometry_and_derived_histories_are_unverified() {
    let (mut h, t) = box_body();
    let f = fid("f_imp");
    let order = [f.clone(), fid("f_next")];
    let none = BTreeMap::new();
    let imported = compose(
        &Context {
            imported: true,
            ..ctx(&f, &order[..1], &none)
        },
        &h,
        &t,
        &[],
    )
    .unwrap();
    // Imported faces are named from their geometry (not by position). The fixture's faces
    // all have the same geometry, so they tie: unverified, and they stay so downstream.
    // (Faces with names of their own are verified: see import.rs and the corpus.)
    assert_eq!(imported.unverified_faces(), 6);
    assert!(names(&imported)[4].starts_with("f_imp/imported/#"));
    let next = fid("f_next");
    let kept_all = history((0..6).map(|i| kept(0, i)).collect());
    let after = compose(&ctx(&next, &order, &none), &kept_all, &t, &[&imported]).unwrap();
    assert_eq!(after.unverified_faces(), 6);

    // A history that was derived from geometry gives unverified names.
    h.level = HistoryLevel::Derived;
    let b = fid("f_box");
    let derived = compose(
        &ctx(&b, std::slice::from_ref(&b), &entities("b", 4)),
        &h,
        &t,
        &[],
    )
    .unwrap();
    assert_eq!(derived.unverified_faces(), 6);
    assert_eq!(names(&derived), names(&box_table()));
}

#[test]
fn pieces_of_a_split_face_are_told_apart_by_the_neighbours_only_they_have() {
    let table = slotted_box(["e_sl", "e_sr"]);
    assert_eq!(
        table.face_name(FaceId(1)).unwrap().to_string(),
        "f_box/cap-end~[f_box/side/e_b3|f_slot/side/e_sl]"
    );
    assert_eq!(
        table.face_name(FaceId(2)).unwrap().to_string(),
        "f_box/cap-end~[f_box/side/e_b1|f_slot/side/e_sr]"
    );
    // The whole face is remembered, and the tool's faces carry the names their feature gave.
    assert_eq!(
        table.continued_by(&name("f_box/cap-end")),
        [FaceId(1), FaceId(2)]
    );
    assert!(table.faces_named(&name("f_box/cap-end")).is_empty());
    assert_eq!(
        table.face_name(FaceId(9)).unwrap().to_string(),
        "f_slot/cap-start"
    );
    // Two edges now lie between "the top" and the front side; they share a name per piece.
    assert_eq!(table.edge_count(), 24);
    assert!(table.listing().iter().all(|l| !l.contains(" x")));
}

#[test]
fn pieces_that_neighbours_cannot_tell_apart_share_the_name() {
    // One face split in two; both pieces touch the same single neighbour.
    let f = fid("f_a");
    let input = compose(
        &ctx(&f, std::slice::from_ref(&f), &entities("a", 2)),
        &history(vec![swept(0), swept(1)]),
        &topo(2, &[&[0, 1]]),
        &[],
    )
    .unwrap();
    let g = fid("f_g");
    let out = compose(
        &ctx(&g, &[f.clone(), g.clone()], &BTreeMap::new()),
        &history(vec![kept(0, 0), kept(0, 0), kept(0, 1)]),
        &topo(3, &[&[0, 2], &[1, 2]]),
        &[&input],
    )
    .unwrap();
    assert_eq!(
        out.faces_named(&name("f_a/side/e_a0")),
        [FaceId(0), FaceId(1)]
    );
    assert!(out.listing().contains(&"face f_a/side/e_a0 x2".to_owned()));
    assert!(
        out.listing()
            .contains(&"edge (f_a/side/e_a0|f_a/side/e_a1) x2".to_owned())
    );
}

#[test]
fn a_merged_face_keeps_the_oldest_name_and_remembers_the_others() {
    // Feature A made face 0, feature B made face 1; feature C merges them.
    let a = fid("f_a");
    let b = fid("f_b");
    let c = fid("f_c");
    let order = [a.clone(), b.clone(), c.clone()];
    let first = compose(
        &ctx(&a, &order[..1], &entities("a", 2)),
        &history(vec![swept(0), swept(1)]),
        &topo(2, &[&[0, 1]]),
        &[],
    )
    .unwrap();
    let second = compose(
        &ctx(&b, &order[..2], &entities("b", 1)),
        &history(vec![kept(0, 0), swept(0), kept(0, 1)]),
        &topo(3, &[&[0, 1], &[1, 2], &[2, 0]]),
        &[&first],
    )
    .unwrap();
    for origins in [[1u32, 0], [0, 1]] {
        let merged = (
            origins
                .iter()
                .map(|f| Origin::InputFace {
                    operand: 0,
                    face: FaceId(*f),
                })
                .collect(),
            Change::Merged,
        );
        let third = compose(
            &ctx(&c, &order, &BTreeMap::new()),
            &history(vec![merged, kept(0, 2)]),
            &topo(2, &[&[0, 1]]),
            &[&second],
        )
        .unwrap();
        assert_eq!(
            third.face_name(FaceId(0)).unwrap().to_string(),
            "f_a/side/e_a0"
        );
        assert_eq!(third.continued_by(&name("f_b/side/e_b0")), [FaceId(0)]);
        assert!(
            third
                .listing()
                .contains(&"former f_b/side/e_b0 -> f_a/side/e_a0".to_owned())
        );

        // The former name survives later operations that keep the face.
        let d = fid("f_d");
        let order4 = [a.clone(), b.clone(), c.clone(), d.clone()];
        let fourth = compose(
            &ctx(&d, &order4, &BTreeMap::new()),
            &history(vec![kept(0, 1), kept(0, 0)]),
            &topo(2, &[&[0, 1]]),
            &[&third],
        )
        .unwrap();
        assert_eq!(fourth.continued_by(&name("f_b/side/e_b0")), [FaceId(1)]);
    }

    // With the features in the other order, the other name wins.
    let swapped = [b.clone(), a.clone(), c.clone()];
    let third = compose(
        &ctx(&c, &swapped, &BTreeMap::new()),
        &history(vec![
            (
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
            ),
            kept(0, 2),
        ]),
        &topo(2, &[&[0, 1]]),
        &[&second],
    )
    .unwrap();
    assert_eq!(
        third.face_name(FaceId(0)).unwrap().to_string(),
        "f_b/side/e_b0"
    );
}

#[test]
fn a_history_that_does_not_fit_is_an_error_not_a_guess() {
    let (h, t) = box_body();
    let f = fid("f_box");
    let order = [f.clone()];
    let map = entities("b", 4);
    let c = ctx(&f, &order, &map);
    let input = box_table();

    let short = entities("b", 3);
    assert_eq!(
        compose(&ctx(&f, &order, &short), &h, &t, &[]),
        Err(ComposeError::Tag(3))
    );
    assert_eq!(
        compose(&c, &h, &topo(5, &[]), &[]),
        Err(ComposeError::FaceCount {
            history: 6,
            topology: 5
        })
    );
    assert_eq!(
        compose(&c, &history(vec![kept(1, 0)]), &topo(1, &[]), &[&input]),
        Err(ComposeError::Operand {
            operand: 1,
            given: 1
        })
    );
    assert_eq!(
        compose(&c, &history(vec![kept(0, 6)]), &topo(1, &[]), &[&input]),
        Err(ComposeError::Missing {
            what: "face",
            operand: 0,
            index: 6
        })
    );
    assert_eq!(
        compose(
            &c,
            &history(vec![(Vec::new(), Change::Generated)]),
            &topo(1, &[]),
            &[]
        ),
        Err(ComposeError::NoHistory(0))
    );
}

fn permutation(n: usize) -> impl Strategy<Value = Vec<usize>> {
    Just((0..n).collect::<Vec<_>>()).prop_shuffle()
}

proptest! {
    /// N1: the order in which the kernel lists faces, edges and vertices changes no name.
    #[test]
    fn names_do_not_depend_on_enumeration_order(
        faces in permutation(6), edges in permutation(12), vertices in permutation(8),
    ) {
        let mut kernel = MockKernel::new();
        let out = kernel
            .extrude(&Profile::rectangle(40.0, 20.0), &Plane::XY, &Extent::blind(10.0))
            .unwrap();
        let topology = kernel.topology(out.bodies[0].id).unwrap();
        let f = fid("f_box");
        let order = [f.clone()];
        let map = entities("b", 4);
        let c = ctx(&f, &order, &map);
        let reference = compose(&c, &out.bodies[0].history, &topology, &[]).unwrap();
        let (h, t) = permute(&out.bodies[0].history, &topology, &faces, &edges, &vertices);
        prop_assert_eq!(t.check_consistency(), Ok(()));
        let shuffled = compose(&c, &h, &t, &[]).unwrap();
        prop_assert_eq!(reference.listing(), shuffled.listing());
        // And each face keeps its own name wherever it is listed.
        for (i, to) in faces.iter().enumerate() {
            prop_assert_eq!(
                reference.face_name(FaceId(i as u32)),
                shuffled.face_name(FaceId(*to as u32))
            );
        }
    }

    /// N1 for a split: piece qualifiers do not depend on the order either.
    #[test]
    fn piece_names_do_not_depend_on_enumeration_order(
        faces in permutation(10), edges in permutation(24),
    ) {
        let reference = slotted_box(["e_sl", "e_sr"]);
        // Rebuild the same result with the kernel listing things differently.
        let target = box_table();
        let slot = fid("f_slot");
        let order = [fid("f_box"), slot.clone()];
        let map: BTreeMap<_, _> = [
            (collet_kernel_api::EntityTag(0), eid("e_sl")),
            (collet_kernel_api::EntityTag(1), eid("e_sr")),
        ]
        .into();
        let tool = compose(
            &ctx(&slot, &order, &map),
            &history(vec![swept(0), swept(1), cap(CapEnd::Start)]),
            &topo(3, &[&[0, 2], &[1, 2]]),
            &[],
        )
        .unwrap();
        let (h, t) = slot_result();
        let (h, t) = permute(&h, &t, &faces, &edges, &[]);
        let shuffled = compose(&ctx(&slot, &order, &map), &h, &t, &[&target, &tool]).unwrap();
        prop_assert_eq!(reference.listing(), shuffled.listing());
    }
}

#[test]
fn rebuilding_the_same_thing_gives_the_same_table() {
    // N3 at the level of one operation.
    assert_eq!(slotted_box(["e_sl", "e_sr"]), slotted_box(["e_sl", "e_sr"]));
}
