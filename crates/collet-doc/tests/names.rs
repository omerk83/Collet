//! Names and selections: one text form, one JSON form, both exact.

use std::path::Path;

use collet_core::{EntityId, FeatureId};
use collet_doc::{
    AnyName, BodyPick, Direction, EdgeName, EntityKind, GeomFilter, Piece, Query, Role, Selection,
    Source, SurfaceKind, TopoName, VertexName,
};
use proptest::prelude::*;
use serde_json::{Value, json};

fn feature(id: &str) -> FeatureId {
    FeatureId::parse(id).expect("valid id")
}

fn side(feature_id: &str, entity: &str) -> TopoName {
    TopoName::new(feature(feature_id), Role::Side).from(Source::SketchEntity(
        EntityId::parse(entity).expect("valid id"),
    ))
}

#[test]
fn the_text_form_of_each_kind_of_name() {
    let a1 = side("f_p03hz1vd", "e_a1");
    let a2 = side("f_p03hz1vd", "e_a2");
    assert_eq!(a1.to_string(), "f_p03hz1vd/side/e_a1");
    let cap = TopoName::new(feature("f_p03hz1vd"), Role::CapEnd);
    assert_eq!(cap.to_string(), "f_p03hz1vd/cap-end");

    // An edge is the same edge whichever face is named first.
    let edge = EdgeName::new(vec![a2.clone(), a1.clone()], None).expect("an edge");
    assert_eq!(
        edge,
        EdgeName::new(vec![a1.clone(), a2.clone()], None).expect("an edge")
    );
    assert_eq!(
        edge.to_string(),
        "(f_p03hz1vd/side/e_a1|f_p03hz1vd/side/e_a2)"
    );

    let blend =
        TopoName::new(feature("f_m4c8y2ne"), Role::Blend).from(Source::Edge(Box::new(edge)));
    assert_eq!(
        blend.to_string(),
        "f_m4c8y2ne/blend/(f_p03hz1vd/side/e_a1|f_p03hz1vd/side/e_a2)"
    );

    let copy = TopoName::new(feature("f_pat"), Role::Instance)
        .from(Source::Face(Box::new(a1.clone())))
        .from(Source::Index(3));
    assert_eq!(copy.to_string(), "f_pat/instance/[f_p03hz1vd/side/e_a1],#3");

    let mut split = cap.clone();
    split.piece = Some(Piece::neighbours(vec![a2.clone(), a1.clone()]));
    assert_eq!(
        split.to_string(),
        "f_p03hz1vd/cap-end~[f_p03hz1vd/side/e_a1|f_p03hz1vd/side/e_a2]"
    );
    split.piece = Some(Piece::Ordinal(2));
    assert_eq!(split.to_string(), "f_p03hz1vd/cap-end~2");

    let floor = TopoName::new(
        feature("f_s"),
        Role::script("pocket-floor").expect("a role"),
    );
    assert_eq!(floor.to_string(), "f_s/script:pocket-floor");

    let vertex = VertexName::new(vec![cap, a1, a2], Some(1)).expect("a vertex");
    assert_eq!(
        vertex.to_string(),
        "<f_p03hz1vd/side/e_a1|f_p03hz1vd/side/e_a2|f_p03hz1vd/cap-end>#1"
    );

    for name in [blend, copy, split, floor] {
        assert_eq!(name.to_string().parse::<TopoName>(), Ok(name));
    }
    assert_eq!(vertex.to_string().parse::<VertexName>(), Ok(vertex));
}

#[test]
fn text_that_is_not_a_name_is_refused() {
    for bad in [
        "",
        "f_a",
        "f_a/",
        "f_a/walls",
        "e_a/side",
        "f_a/side/",
        "f_a/side/e_1,",
        "f_a/side/x_1",
        "f_a/side/#01",
        "f_a/side/#99999999999",
        "f_a/side/[f_b/side",
        "f_a/side/()",
        "f_a/side~",
        "f_a/side~[]",
        "f_a/side e_1",
        "f_a/side/e_1 ",
        "F_A/side",
        "f_a/script:",
        "f_a/script:Has-Caps",
        "f_a/script:1starts-with-digit",
        "(f_a/side",
        "f_a/side/e_1|f_b/side/e_2",
    ] {
        assert!(bad.parse::<TopoName>().is_err(), "{bad:?}");
    }
    assert!("()".parse::<EdgeName>().is_err());
    assert!("<f_a/side/e_1>".parse::<EdgeName>().is_err());
    assert!(Role::script("has space").is_err());
    // Nesting is bounded, so a hostile file cannot exhaust the stack.
    let deep = "f_a/offset/[".repeat(40) + "f_a/side" + &"]".repeat(40);
    assert!(deep.parse::<TopoName>().is_err());
    let fine = "f_a/offset/[".repeat(10) + "f_a/side" + &"]".repeat(10);
    assert!(fine.parse::<TopoName>().is_ok());
}

#[test]
fn the_golden_fillet_refers_to_geometry_through_selections() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden/bracket/parts/bracket/features/f_m4c8y2ne.fillet.json");
    let file: Value =
        serde_json::from_str(&std::fs::read_to_string(path).expect("readable")).expect("json");
    let edges = file["definition"]["edges"].as_array().expect("edges");
    let selections: Vec<Selection> = edges
        .iter()
        .map(|e| Selection::from_json(e).expect("a selection"))
        .collect();
    // Reading and writing gives the same JSON, key order included.
    for (selection, original) in selections.iter().zip(edges) {
        assert_eq!(selection.to_json().to_string(), original.to_string());
    }

    let a1 = side("f_p03hz1vd", "e_a1");
    let a2 = side("f_p03hz1vd", "e_a2");
    assert_eq!(
        selections[0],
        Selection::Ref {
            name: AnyName::Edge(EdgeName::new(vec![a1, a2], None).expect("an edge")),
            hint: Some([40.0, 0.0, 5.0]),
            body: None,
        }
    );
    let sides = || {
        Box::new(Selection::Query(Query::CreatedBy {
            feature: feature("f_p03hz1vd"),
            kind: EntityKind::Face,
            role: Some(Role::Side),
        }))
    };
    assert_eq!(
        selections[1],
        Selection::Query(Query::Filter {
            input: Box::new(Query::EdgesBetween(sides(), sides())),
            filter: GeomFilter::ParallelTo(Direction::Z),
        })
    );
}

#[test]
fn selection_errors_say_where_and_what() {
    let cases = [
        (json!({"face": "f_a/walls"}), "face: `walls` is not a role"),
        (
            json!({"face": "f_a/side", "edge": {"between": []}}),
            "exactly one of",
        ),
        (
            json!({"face": "f_a/side", "index": 3}),
            "unknown key `index`",
        ),
        (
            json!({"edge": {"between": []}}),
            "edge.between: an edge name needs a face",
        ),
        (
            json!({"edge": {"between": ["f_a/side", 7]}}),
            "edge.between[1]: expected text",
        ),
        (
            json!({"edge": {"faces": ["f_a/side"]}}),
            "edge: unknown key `faces`",
        ),
        (
            json!({"face": "f_a/side", "hint": [1, 2]}),
            "hint: expected three numbers",
        ),
        (
            json!({"query": {"nearest": {"face": "f_a/side"}}}),
            "`nearest` is not a query",
        ),
        (
            json!({"query": {"edges_of": {"face": "f_a/side"}}, "hint": [0, 0, 0]}),
            "no `hint`",
        ),
        (
            json!({"query": {"created_by": {"feature": "f_a", "kind": "body"}}}),
            "query.created_by.kind: `body` is not one of face, edge, vertex",
        ),
        (
            json!({"query": {"filter": {"input": {"union": []}, "where": {"near": [0, 0, 0]}}}}),
            "query.filter.where: `near` is not a filter",
        ),
        (
            json!({"query": {"subtract": [{"union": []}]}}),
            "exactly two",
        ),
        (json!([1, 2, 3]), "expected an object"),
    ];
    for (value, expect) in cases {
        let error = Selection::from_json(&value).expect_err(expect).to_string();
        assert!(error.contains(expect), "{value}: {error}");
    }
    let mut deep = json!({"face": "f_a/side"});
    for _ in 0..40 {
        deep = json!({"query": {"edges_of": deep}});
    }
    assert!(Selection::from_json(&deep).is_err());
}

// ---- Property tests ---------------------------------------------------------------------------

fn feature_id() -> impl Strategy<Value = FeatureId> {
    "[a-z0-9]{1,8}".prop_map(|s| feature(&format!("f_{s}")))
}

fn role() -> impl Strategy<Value = Role> {
    prop_oneof![
        Just(Role::Side),
        Just(Role::CapStart),
        Just(Role::CapEnd),
        Just(Role::Blend),
        Just(Role::Offset),
        Just(Role::Instance),
        Just(Role::Imported),
        "[a-z][a-z0-9-]{0,12}".prop_map(|n| Role::script(&n).expect("valid role")),
    ]
}

fn face() -> impl Strategy<Value = TopoName> {
    let leaf = (
        feature_id(),
        role(),
        prop::collection::vec(leaf_source(), 0..3),
        piece_ordinal(),
    )
        .prop_map(|(feature, role, sources, piece)| TopoName {
            feature,
            role,
            sources,
            piece,
        });
    leaf.prop_recursive(3, 20, 3, |inner| {
        let faces = prop::collection::vec(inner.clone(), 1..3);
        let source = prop_oneof![
            leaf_source(),
            inner.clone().prop_map(|f| Source::Face(Box::new(f))),
            (faces.clone(), prop::option::of(0u32..5))
                .prop_map(|(f, n)| Source::Edge(Box::new(EdgeName::new(f, n).expect("an edge")))),
        ];
        let piece = prop_oneof![
            Just(None),
            (0u32..9).prop_map(|n| Some(Piece::Ordinal(n))),
            faces.prop_map(|f| Some(Piece::neighbours(f))),
        ];
        (
            feature_id(),
            role(),
            prop::collection::vec(source, 0..3),
            piece,
        )
            .prop_map(|(feature, role, sources, piece)| TopoName {
                feature,
                role,
                sources,
                piece,
            })
    })
}

fn leaf_source() -> impl Strategy<Value = Source> {
    prop_oneof![
        "[a-z0-9]{1,6}".prop_map(|s| Source::SketchEntity(
            EntityId::parse(&format!("e_{s}")).expect("valid id")
        )),
        any::<u32>().prop_map(Source::Index),
    ]
}

fn piece_ordinal() -> impl Strategy<Value = Option<Piece>> {
    prop::option::of(any::<u32>().prop_map(Piece::Ordinal))
}

fn any_name() -> impl Strategy<Value = AnyName> {
    let faces = || prop::collection::vec(face(), 1..4);
    prop_oneof![
        face().prop_map(AnyName::Face),
        (faces(), prop::option::of(any::<u32>()))
            .prop_map(|(f, n)| AnyName::Edge(EdgeName::new(f, n).expect("an edge"))),
        (faces(), prop::option::of(any::<u32>()))
            .prop_map(|(f, n)| AnyName::Vertex(VertexName::new(f, n).expect("a vertex"))),
    ]
}

fn coordinate() -> impl Strategy<Value = f64> {
    prop_oneof![
        (-1000i32..1000).prop_map(|n| f64::from(n) / 8.0),
        -1e9..1e9f64
    ]
}

fn point() -> impl Strategy<Value = [f64; 3]> {
    [coordinate(), coordinate(), coordinate()]
}

fn filter() -> impl Strategy<Value = GeomFilter> {
    let direction = prop_oneof![
        Just(Direction::X),
        Just(Direction::Y),
        Just(Direction::Z),
        point().prop_map(Direction::Vector),
    ];
    prop_oneof![
        prop::sample::select(vec![
            SurfaceKind::Plane,
            SurfaceKind::Cylinder,
            SurfaceKind::Cone,
            SurfaceKind::Sphere,
            SurfaceKind::Torus,
            SurfaceKind::Other,
        ])
        .prop_map(GeomFilter::Surface),
        direction.clone().prop_map(GeomFilter::ParallelTo),
        direction.prop_map(GeomFilter::PerpendicularTo),
        "[a-z0-9 ./*+]{1,10}".prop_map(GeomFilter::Radius),
        Just(GeomFilter::Convex),
        Just(GeomFilter::Concave),
    ]
}

fn selection() -> impl Strategy<Value = Selection> {
    let body = prop::option::of(
        (feature_id(), 0u32..4).prop_map(|(feature, slot)| BodyPick { feature, slot }),
    );
    let reference = (any_name(), prop::option::of(point()), body)
        .prop_map(|(name, hint, body)| Selection::Ref { name, hint, body });
    let created = (
        feature_id(),
        prop::sample::select(vec![EntityKind::Face, EntityKind::Edge, EntityKind::Vertex]),
        prop::option::of(role()),
    )
        .prop_map(|(feature, kind, role)| {
            Selection::Query(Query::CreatedBy {
                feature,
                kind,
                role,
            })
        });
    prop_oneof![reference, created].prop_recursive(4, 24, 3, |inner| {
        let boxed = || inner.clone().prop_map(Box::new);
        let query = || {
            inner.clone().prop_map(|s| match s {
                Selection::Query(q) => q,
                other => Query::EdgesOf(Box::new(other)),
            })
        };
        prop_oneof![
            boxed().prop_map(Query::EdgesOf),
            boxed().prop_map(Query::FacesAdjacentTo),
            (boxed(), boxed()).prop_map(|(a, b)| Query::EdgesBetween(a, b)),
            boxed().prop_map(Query::TangentChain),
            boxed().prop_map(Query::LoopOf),
            (query(), filter()).prop_map(|(input, filter)| Query::Filter {
                input: Box::new(input),
                filter
            }),
            prop::collection::vec(query(), 0..3).prop_map(Query::Union),
            prop::collection::vec(query(), 0..3).prop_map(Query::Intersect),
            (query(), query()).prop_map(|(a, b)| Query::Subtract(Box::new(a), Box::new(b))),
        ]
        .prop_map(Selection::Query)
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(300))]

    /// N-text: printing a name and parsing it gives the same name, and the text is stable.
    #[test]
    fn names_round_trip_through_text(name in any_name()) {
        match &name {
            AnyName::Face(face) => {
                let text = face.to_string();
                let back: TopoName = text.parse().expect("parses");
                prop_assert_eq!(&back, face);
                prop_assert_eq!(back.to_string(), text);
            }
            AnyName::Edge(edge) => {
                prop_assert_eq!(&edge.to_string().parse::<EdgeName>().expect("parses"), edge);
            }
            AnyName::Vertex(vertex) => {
                prop_assert_eq!(&vertex.to_string().parse::<VertexName>().expect("parses"), vertex);
            }
        }
    }

    /// Selections survive JSON, including through the text of a saved file.
    #[test]
    fn selections_round_trip_through_json(selection in selection()) {
        let value = selection.to_json();
        prop_assert_eq!(&Selection::from_json(&value).expect("parses"), &selection);
        let text = collet_doc::json::to_canonical(&value);
        let reread: Value = serde_json::from_str(&text).expect("json");
        prop_assert_eq!(Selection::from_json(&reread).expect("parses"), selection);
    }

    /// Arbitrary text never panics the parser.
    #[test]
    fn the_parser_never_panics(text in "[a-z0-9_/#~|,:()<>\\[\\] -]{0,40}") {
        let _ = text.parse::<TopoName>();
        let _ = text.parse::<EdgeName>();
        let _ = text.parse::<VertexName>();
    }
}

#[test]
fn a_reference_may_name_the_body_it_was_picked_on() {
    let on_body = json!({
        "edge": {"between": ["f_a/side/e_a1", "f_a/side/e_a2"]},
        "hint": [1, 2, 3],
        "body": {"feature": "f_cut", "slot": 1}
    });
    let selection = Selection::from_json(&on_body).expect("a selection");
    let Selection::Ref { body, .. } = &selection else {
        panic!("a reference");
    };
    assert_eq!(
        body,
        &Some(BodyPick {
            feature: feature("f_cut"),
            slot: 1
        })
    );
    assert_eq!(selection.to_json(), on_body);
    // Without it nothing changes: no key is written.
    let plain = json!({"face": "f_a/cap-end"});
    assert_eq!(Selection::from_json(&plain).expect("ok").to_json(), plain);
    // Mistakes are said where they are.
    for bad in [
        json!({"face": "f_a/cap-end", "body": {"feature": "f_cut"}}),
        json!({"face": "f_a/cap-end", "body": {"feature": "f_cut", "slot": -1}}),
        json!({"face": "f_a/cap-end", "body": {"feature": "f_cut", "slot": 0, "x": 1}}),
        json!({"query": {"edges_of": {"face": "f_a/cap-end"}}, "body": {"feature": "f_cut", "slot": 0}}),
    ] {
        assert!(Selection::from_json(&bad).is_err(), "{bad}");
    }
}

/// ADR-0028: a pattern copy names the seed face and its grid position; two directions give
/// two indices, written even when one is zero.
#[test]
fn pattern_instance_names_round_trip() {
    let seed = side("f_p03hz1vd", "e_a1");
    let one = TopoName::new(feature("f_m4c8y2ne"), Role::Instance)
        .from(Source::Face(Box::new(seed.clone())))
        .from(Source::Index(3));
    assert_eq!(
        one.to_string(),
        "f_m4c8y2ne/instance/[f_p03hz1vd/side/e_a1],#3"
    );
    let two = TopoName::new(feature("f_m4c8y2ne"), Role::Instance)
        .from(Source::Face(Box::new(seed)))
        .from(Source::Index(3))
        .from(Source::Index(0));
    assert_eq!(
        two.to_string(),
        "f_m4c8y2ne/instance/[f_p03hz1vd/side/e_a1],#3,#0"
    );
    for name in [one, two] {
        let text = name.to_string();
        assert_eq!(text.parse::<TopoName>().expect("parses"), name);
    }
}
