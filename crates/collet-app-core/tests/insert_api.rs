//! `ModelingApi::insert_part` through `collet_rebuild::Engine` on OpenCASCADE: a part built
//! from another follows its edits, keeps its names, and refuses circles and broken sources.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use collet_core::DocId;
use collet_doc::{Document, Feature, FeatureType, Object, Part, Project};
use collet_kernel_api::FaceId;
use collet_rebuild::{Engine, FeatureError, FeatureKind, ModelingApi, Options, PartState, Status};
use serde_json::{Value, json};

/// What the Insert Part feature does: the bodies of the part it names, added.
struct Insert;

fn source(feature: &Feature) -> Option<DocId> {
    feature.definition["part"].as_str()?.parse().ok()
}

impl FeatureKind for Insert {
    fn type_name(&self) -> &str {
        "builtin/test_insert"
    }
    fn label(&self) -> &str {
        "Insert"
    }
    fn check(&self, definition: Object) -> Result<Object, String> {
        Ok(definition)
    }
    fn source_parts(&self, feature: &Feature) -> Vec<DocId> {
        source(feature).into_iter().collect()
    }
    fn build(&self, feature: &Feature, api: &mut dyn ModelingApi) -> Result<(), FeatureError> {
        let part = source(feature).ok_or_else(|| FeatureError::invalid("no part"))?;
        for body in api.insert_part(&part)? {
            api.add_body(body)?;
        }
        Ok(())
    }
}

fn feature(id: &str, kind: &str, definition: Value) -> Arc<Feature> {
    let mut feature = Feature::new(
        FeatureType::builtin(kind),
        id,
        definition.as_object().unwrap().clone(),
    );
    feature.id = id.parse().unwrap();
    Arc::new(feature)
}

/// A `width` by 20 by 10 box.
fn boxed(name: &str, width: f64) -> Part {
    let mut part = Part::new(name, format!("parts/{name}/part.json"));
    let corners = [[0.0, 0.0], [width, 0.0], [width, 20.0], [0.0, 20.0]];
    let lines: Vec<Value> = (0..4)
        .map(|i| {
            json!({"id": format!("e_{i}"), "line": {"from": corners[i], "to": corners[(i + 1) % 4]}})
        })
        .collect();
    part.features.push(feature(
        &format!("f_{name}sk"),
        "sketch",
        json!({"plane": {"datum": "XY"}, "entities": lines}),
    ));
    part.features.push(feature(
        &format!("f_{name}ex"),
        "extrude",
        json!({"profile": {"sketch": format!("f_{name}sk")}, "depth": "10 mm"}),
    ));
    part
}

fn inserting(name: &str, of: &DocId) -> Part {
    let mut part = Part::new(name, format!("parts/{name}/part.json"));
    part.features.push(feature(
        &format!("f_{name}in"),
        "test_insert",
        json!({"part": of.as_str()}),
    ));
    part
}

fn project(parts: Vec<Part>) -> Project {
    let mut project = Project::new("Insert");
    project.documents = parts
        .into_iter()
        .map(|p| Document::Part(Arc::new(p)))
        .collect();
    project
}

fn rebuild(engine: &mut Engine, project: &Project, part: &DocId) -> PartState {
    let part = project.part(part).unwrap().clone();
    engine.rebuild(project, &part, &Options::default()).unwrap()
}

/// Volume of every body and the sorted names of their faces.
fn measure(engine: &Engine, state: &PartState) -> (Vec<f64>, Vec<String>) {
    assert!(
        state.is_clean(),
        "{:?}",
        state.features.iter().map(|f| &f.status).collect::<Vec<_>>()
    );
    let mut volumes = Vec::new();
    let mut names = Vec::new();
    for body in state.bodies() {
        let validity = engine.kernel().check(body.kernel).unwrap();
        assert!(validity.valid && validity.closed);
        assert_eq!(body.names.unverified_faces(), 0);
        volumes.push(engine.kernel().mass_properties(body.kernel).unwrap().volume);
        names.extend(
            (0..body.topology.faces.len())
                .map(|i| body.names.face(FaceId(i as u32)).unwrap().name.to_string()),
        );
    }
    names.sort();
    (volumes, names)
}

fn message(state: &PartState) -> String {
    match &state.features[0].status {
        Status::Error(message) => message.clone(),
        other => panic!("expected an error, got {other:?}"),
    }
}

#[test]
fn inserted_parts_follow_their_source() {
    let Some(kernel) = collet_kernel_occt::open() else {
        let required = std::env::var("COLLET_REQUIRE_KERNELS").unwrap_or_default();
        assert!(
            !required.split(',').any(|k| k.trim() == "occt"),
            "COLLET_REQUIRE_KERNELS names occt, but this build does not have it"
        );
        return;
    };
    let kinds = Arc::new(collet_features::builtin().with(Arc::new(Insert)));
    let mut engine = Engine::new(kernel, kinds);

    // `middle` inserts `base`, `top` inserts `middle` twice over two features.
    let base = boxed("base", 40.0);
    let middle = inserting("mid", &base.id);
    let mut top = inserting("top", &middle.id);
    top.features.push(feature(
        "f_again",
        "test_insert",
        json!({"part": middle.id.as_str()}),
    ));
    // A round of one inserted edge.
    top.features.push(feature(
        "f_round",
        "fillet",
        json!({"edges": [{"edge": {"between": [
            "f_topin/instance/[f_midin/instance/[f_baseex/side/e_0],#1],#1",
            "f_topin/instance/[f_midin/instance/[f_baseex/side/e_1],#1],#1"
        ]}}], "radius": "2 mm"}),
    ));
    let (base_id, top_id) = (base.id.clone(), top.id.clone());
    let mut doc = project(vec![top, middle, base]);

    let state = rebuild(&mut engine, &doc, &top_id);
    let (volumes, names) = measure(&engine, &state);
    // Two copies of the box, one with a 2 mm round along 10 mm.
    let round = (4.0 - std::f64::consts::PI) * 10.0;
    assert_eq!(volumes.len(), 2);
    assert!(
        (volumes.iter().sum::<f64>() - (16000.0 - round)).abs() < 1e-6,
        "{volumes:?}"
    );
    assert_eq!(names.len(), 13);
    let mut unique = names.clone();
    unique.dedup();
    assert_eq!(unique, names, "two inserts of one part must not collide");

    // Editing the source changes the host, and the names and the round survive.
    let at = doc
        .documents
        .iter()
        .position(|d| d.id() == &base_id)
        .unwrap();
    let mut wider = boxed("base", 50.0);
    wider.id = base_id.clone();
    doc.documents[at] = Document::Part(Arc::new(wider));
    let state = rebuild(&mut engine, &doc, &top_id);
    let (volumes, after) = measure(&engine, &state);
    assert!(
        (volumes.iter().sum::<f64>() - (20000.0 - round)).abs() < 1e-6,
        "{volumes:?}"
    );
    assert_eq!(after, names);

    // A source with a failed feature says which.
    let mut broken = boxed("base", 50.0);
    broken.id = base_id.clone();
    broken.features.push(feature(
        "f_bad",
        "fillet",
        json!({"edges": [{"edge": {"between": ["f_baseex/side/e_0", "f_baseex/side/e_1"]}}], "radius": "90 mm"}),
    ));
    doc.documents[at] = Document::Part(Arc::new(broken));
    let state = rebuild(&mut engine, &doc, &top_id);
    let text = message(&state);
    assert!(
        text.contains("`mid`") && text.contains("does not build"),
        "{text}"
    );

    // A deleted source is lost.
    doc.documents.remove(at);
    let state = rebuild(&mut engine, &doc, &top_id);
    assert!(!state.is_clean());

    // Parts that insert each other are refused, with the circle spelled out.
    let mut one = Part::new("one", "parts/one/part.json");
    let two = inserting("two", &one.id);
    one.features.push(feature(
        "f_onein",
        "test_insert",
        json!({"part": two.id.as_str()}),
    ));
    let own = inserting("me", &one.id);
    let one_id = one.id.clone();
    let mut me = own.clone();
    let me_id = me.id.clone();
    me.features = vec![feature(
        "f_self",
        "test_insert",
        json!({"part": me_id.as_str()}),
    )];
    let doc = project(vec![one, two, me]);
    let state = rebuild(&mut engine, &doc, &one_id);
    let text = message(&state);
    assert!(text.contains("one inserts two inserts one"), "{text}");
    let state = rebuild(&mut engine, &doc, &me_id);
    assert!(
        message(&state).contains("me inserts me"),
        "{}",
        message(&state)
    );
}
