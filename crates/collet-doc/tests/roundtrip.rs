//! File format guarantees: byte-identical round trip, nothing dropped, small diffs.

use std::path::Path;
use std::sync::Arc;

use collet_core::{DocId, FeatureId, ParamId, Unit};
use collet_doc::json::to_canonical;
use collet_doc::{
    DiskFiles, DocEntry, Document, Feature, FeatureType, Files, LoadError, MemFiles, Object,
    Parameter, Part, Project, SaveError, Units, load, save,
};
use proptest::prelude::*;
use serde_json::{Value, json};

const GOLDEN_FILES: [&str; 5] = [
    "project.json",
    "parts/bracket/part.json",
    "parts/bracket/features/f_7kq2m9xa.sketch.json",
    "parts/bracket/features/f_p03hz1vd.extrude.json",
    "parts/bracket/features/f_m4c8y2ne.fillet.json",
];

/// The golden project, copied into memory. Line endings are normalised because a Windows
/// checkout may convert them; the format itself is LF only.
fn golden() -> MemFiles {
    let disk = DiskFiles::new(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/bracket"));
    let mut files = MemFiles::default();
    for path in GOLDEN_FILES {
        let text = disk
            .read(path)
            .expect("readable")
            .expect("present")
            .replace("\r\n", "\n");
        files.files.insert(path.to_owned(), text);
    }
    files
}

#[test]
fn golden_project_loads_as_expected() {
    let loaded = load(&golden()).expect("loads");
    assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
    let project = loaded.project;
    assert_eq!(project.name, "Bracket");
    assert_eq!(
        project.units,
        Units {
            length: Unit::Mm,
            angle: Unit::Deg
        }
    );
    assert_eq!(
        project.parameters[0].note.as_deref(),
        Some("shared by all parts")
    );
    let part = project.parts().next().expect("one part");
    assert_eq!(part.path, "parts/bracket");
    assert_eq!(part.parameters[1].expr, "width / 20");
    let order: Vec<&str> = part.features.iter().map(|f| f.id.as_str()).collect();
    assert_eq!(order, ["f_7kq2m9xa", "f_p03hz1vd", "f_m4c8y2ne"]);
    let fillet = &part.features[2];
    assert_eq!(fillet.feature_type, FeatureType::builtin("fillet"));
    assert_eq!(fillet.definition["radius"], json!("corner_r"));
    assert_eq!(fillet.definition["edges"][0]["hint"], json!([40, 0, 5]));
}

#[test]
fn golden_project_round_trips_byte_for_byte() {
    let original = golden();
    let project = load(&original).expect("loads").project;

    // Saving over the loaded files touches nothing.
    let mut same = original.clone();
    let report = save(&project, &mut same).expect("saves");
    assert_eq!(
        (report.written.len(), report.removed.len()),
        (0, 0),
        "{report:?}"
    );
    assert_eq!(report.unchanged, GOLDEN_FILES.len());

    // Saving into an empty folder writes the same bytes.
    let mut fresh = MemFiles::default();
    save(&project, &mut fresh).expect("saves");
    assert_eq!(fresh, original);
}

#[test]
fn body_looks_round_trip_byte_for_byte_and_an_empty_set_leaves_no_key() {
    let mut files = golden();
    let path = "parts/bracket/part.json";
    // No looks: no `bodies` key is written.
    let loaded = load(&files).expect("loads");
    assert!(
        loaded
            .project
            .parts()
            .next()
            .expect("part")
            .bodies
            .is_empty()
    );
    assert!(!files.files[path].contains("bodies"));

    // Looks, with a key this version does not know inside one entry.
    let mut project = loaded.project;
    let Document::Part(part) = &mut project.documents[0] else {
        panic!("a part");
    };
    let part = Arc::make_mut(part);
    part.bodies.insert(
        "f_p03hz1vd/0".to_owned(),
        serde_json::from_value(json!({"name": "Lug", "color": "#c0392b", "hidden": true, "x": 1}))
            .expect("a look"),
    );
    save(&project, &mut files).expect("saves");
    let first = files.files.clone();
    assert!(first[path].contains("\"bodies\""));
    let again = load(&files).expect("loads again");
    save(&again.project, &mut files).expect("saves again");
    assert_eq!(files.files, first, "load then save changes nothing");
    let look = &again.project.parts().next().expect("part").bodies["f_p03hz1vd/0"];
    assert_eq!(look.name.as_deref(), Some("Lug"));
    assert_eq!(look.extra["x"], json!(1));
}

#[test]
fn sketch_choices_round_trip_byte_for_byte_and_an_empty_set_leaves_no_key() {
    let mut files = golden();
    let path = "parts/bracket/part.json";
    let loaded = load(&files).expect("loads");
    assert!(!files.files[path].contains("sketches"));
    let mut project = loaded.project;
    let Document::Part(part) = &mut project.documents[0] else {
        panic!("a part");
    };
    let part = Arc::make_mut(part);
    part.sketches.insert(
        "f_p03hz1vd".to_owned(),
        serde_json::from_value(json!({"hidden": false, "x": 1})).expect("a choice"),
    );
    save(&project, &mut files).expect("saves");
    let first = files.files.clone();
    assert!(first[path].contains("\"sketches\""));
    let again = load(&files).expect("loads again");
    save(&again.project, &mut files).expect("saves again");
    assert_eq!(files.files, first, "load then save changes nothing");
    let choice = &again.project.parts().next().expect("part").sketches["f_p03hz1vd"];
    assert!(!choice.hidden);
    assert_eq!(choice.extra["x"], json!(1));
}

#[test]
fn unknown_feature_types_and_unknown_keys_survive() {
    let mut files = golden();
    let path = "parts/bracket/features/f_zz9plural.pocket.json";
    let written_by_hand = r##"{
  "format": 1,
  "id": "f_zz9plural",
  "type": "script/hex-nut-pocket/pocket@1.2.0",
  "name": "Nut pocket",
  "definition": {
    "size": "M5",
    "clearance": 0.15,
    "from_the_future": {"nested": [1, 2.5, {"deep": null}]}
  },
  "colour": "#ff8800",
  "review": {"by": "qa", "ok": true}
}
"##;
    // A hand-written file is normalised once; after that it never changes.
    let text = to_canonical(&serde_json::from_str::<Value>(written_by_hand).expect("json"));
    files
        .files
        .insert(path.to_owned(), written_by_hand.to_owned());
    let part_path = "parts/bracket/part.json";
    let part_text = files.files[part_path]
        .replace("\"f_m4c8y2ne\"\n", "\"f_m4c8y2ne\",\n    \"f_zz9plural\"\n")
        .replace(
            "\"name\": \"Bracket\",\n",
            "\"name\": \"Bracket\",\n  \"finish\": \"PETG\",\n",
        );
    files.files.insert(part_path.to_owned(), part_text);

    let loaded = load(&files).expect("loads");
    let part = loaded.project.parts().next().expect("one part");
    let pocket = part.features.last().expect("four features");
    assert_eq!(
        pocket.feature_type.as_str(),
        "script/hex-nut-pocket/pocket@1.2.0"
    );
    assert_eq!(pocket.extra["colour"], json!("#ff8800"));
    assert_eq!(part.extra["finish"], json!("PETG"));

    let mut out = MemFiles::default();
    save(&loaded.project, &mut out).expect("saves");
    assert_eq!(out.files[path], text);
    // Unknown keys of part.json are written after the known ones.
    let saved: Value = serde_json::from_str(&out.files[part_path]).expect("json");
    assert_eq!(saved["finish"], json!("PETG"));
    assert_eq!(load(&out).expect("loads again").project, loaded.project);
}

#[test]
fn a_feature_file_outside_the_order_is_kept_as_detached() {
    let mut files = golden();
    let part_path = "parts/bracket/part.json";
    let text = files.files[part_path].replace("    \"f_p03hz1vd\",\n", "");
    files.files.insert(part_path.to_owned(), text);

    let loaded = load(&files).expect("loads");
    let part = loaded.project.parts().next().expect("one part");
    assert_eq!(part.features.len(), 2);
    assert_eq!(part.detached.len(), 1);
    assert_eq!(part.detached[0].id.as_str(), "f_p03hz1vd");
    assert_eq!(loaded.warnings.len(), 1);

    let report = save(&loaded.project, &mut files).expect("saves");
    assert!(
        report.written.is_empty() && report.removed.is_empty(),
        "{report:?}"
    );
}

#[test]
fn saving_removes_files_of_deleted_and_retyped_features_only() {
    let mut files = golden();
    files.files.insert(
        "parts/bracket/features/notes.txt".to_owned(),
        "mine".to_owned(),
    );
    let loaded = load(&files).expect("loads");
    assert_eq!(loaded.warnings.len(), 1, "the stray file is reported");

    let mut project = loaded.project;
    let Document::Part(part) = &mut project.documents[0] else {
        panic!("a part")
    };
    let part = Arc::make_mut(part);
    part.features.remove(2);
    Arc::make_mut(&mut part.features[1]).feature_type = FeatureType::builtin("cut");

    let report = save(&project, &mut files).expect("saves");
    assert_eq!(
        report.written,
        [
            "parts/bracket/features/f_p03hz1vd.cut.json",
            "parts/bracket/part.json"
        ]
    );
    assert_eq!(
        report.removed,
        [
            "parts/bracket/features/f_m4c8y2ne.fillet.json",
            "parts/bracket/features/f_p03hz1vd.extrude.json"
        ]
    );
    assert!(files.files.contains_key("parts/bracket/features/notes.txt"));
    assert_eq!(load(&files).expect("loads").project, project);
}

#[test]
fn editing_one_feature_changes_one_line_of_one_file() {
    let mut files = golden();
    let before = files.clone();
    let mut project = load(&files).expect("loads").project;
    let Document::Part(part) = &mut project.documents[0] else {
        panic!("a part")
    };
    let feature = Arc::make_mut(&mut Arc::make_mut(part).features[1]);
    feature
        .definition
        .insert("depth".to_owned(), json!("12 mm"));

    let report = save(&project, &mut files).expect("saves");
    assert_eq!(
        report.written,
        ["parts/bracket/features/f_p03hz1vd.extrude.json"]
    );
    let path = &report.written[0];
    let changed = before.files[path]
        .lines()
        .zip(files.files[path].lines())
        .filter(|(a, b)| a != b)
        .count();
    assert_eq!(changed, 1);
}

#[test]
fn inconsistent_projects_are_refused_with_the_file_named() {
    type Damage = fn(&mut MemFiles);
    let cases: [(&str, Damage); 5] = [
        ("parts/bracket/part.json", |f| {
            f.files
                .remove("parts/bracket/features/f_p03hz1vd.extrude.json");
        }),
        ("parts/bracket/part.json", |f| {
            let t = f.files["parts/bracket/part.json"].replace("f_p03hz1vd", "f_7kq2m9xa");
            f.files.insert("parts/bracket/part.json".to_owned(), t);
        }),
        ("parts/bracket/part.json", |f| {
            let t = f.files["parts/bracket/part.json"].replace("d_b7r1x9mc", "d_other000");
            f.files.insert("parts/bracket/part.json".to_owned(), t);
        }),
        ("parts/bracket/features/f_p03hz1vd.extrude.json", |f| {
            let t = f.files["parts/bracket/features/f_p03hz1vd.extrude.json"].clone();
            f.files
                .insert("parts/bracket/features/f_p03hz1vd.cut.json".to_owned(), t);
        }),
        ("project.json", |f| {
            let t = f.files["project.json"].replace("parts/bracket", "../outside");
            f.files.insert("project.json".to_owned(), t);
        }),
    ];
    for (i, (expected, damage)) in cases.into_iter().enumerate() {
        let mut files = golden();
        damage(&mut files);
        match load(&files) {
            Err(LoadError::Invalid { path, .. }) | Err(LoadError::Missing { path }) => {
                assert_eq!(path, expected, "case {i}")
            }
            other => panic!("case {i}: {other:?}"),
        }
    }
}

#[test]
fn save_refuses_duplicates_and_unsafe_paths() {
    let mut project = Project::new("P");
    let mut part = Part::new("A", "parts/a");
    let feature = Arc::new(Feature::new(
        FeatureType::builtin("extrude"),
        "E",
        Object::new(),
    ));
    part.features = vec![feature.clone(), feature];
    project.documents.push(Document::Part(Arc::new(part)));
    assert!(matches!(
        save(&project, &mut MemFiles::default()),
        Err(SaveError::Invalid(_))
    ));

    let mut project = Project::new("P");
    project
        .documents
        .push(Document::Part(Arc::new(Part::new("A", "parts/a"))));
    project
        .documents
        .push(Document::Part(Arc::new(Part::new("B", "parts/A"))));
    assert!(matches!(
        save(&project, &mut MemFiles::default()),
        Err(SaveError::Invalid(_))
    ));

    let mut project = Project::new("P");
    project
        .documents
        .push(Document::Part(Arc::new(Part::new("A", "../a"))));
    let mut files = MemFiles::default();
    assert!(matches!(
        save(&project, &mut files),
        Err(SaveError::Invalid(_))
    ));
    assert!(
        files.files.is_empty(),
        "nothing is written when the project is refused"
    );
}

#[test]
fn disk_round_trip() {
    let dir = std::env::temp_dir().join(format!("collet-doc-{}", DocId::mint()));
    let mut disk = DiskFiles::new(&dir);
    let project = load(&golden()).expect("loads").project;
    let report = save(&project, &mut disk).expect("saves");
    assert_eq!(report.written.len(), GOLDEN_FILES.len());
    assert_eq!(load(&disk).expect("loads").project, project);
    let again = save(&project, &mut disk).expect("saves");
    assert!(again.written.is_empty());
    let bytes = std::fs::read(dir.join("parts/bracket/part.json")).expect("file");
    assert!(!bytes.contains(&b'\r'), "LF only");
    let leftovers = disk.list("parts/bracket").expect("lists");
    assert_eq!(leftovers, ["part.json"], "no temporary files stay behind");
    std::fs::remove_dir_all(&dir).expect("cleanup");
}

// ---- Property tests ---------------------------------------------------------------------------

fn suffix() -> impl Strategy<Value = String> {
    "[a-z0-9]{8}"
}

fn text() -> impl Strategy<Value = String> {
    prop_oneof![
        "[a-zA-Z0-9 _.-]{0,12}",
        any::<String>().prop_map(|s| s.chars().take(8).collect()),
        Just("line\nbreak \"quoted\" \\ \u{1F529} \u{e9}".to_owned()),
    ]
}

fn number() -> impl Strategy<Value = Value> {
    prop_oneof![
        any::<i64>().prop_map(Value::from),
        any::<u64>().prop_map(Value::from),
        any::<f64>()
            .prop_filter("finite", |f| f.is_finite())
            .prop_map(Value::from),
        (-1000i32..1000, 0u32..4)
            .prop_map(|(n, d)| Value::from(f64::from(n) / 10f64.powi(d as i32))),
    ]
}

fn value() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::from),
        number(),
        text().prop_map(Value::from),
    ];
    leaf.prop_recursive(4, 24, 5, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..5).prop_map(Value::from),
            prop::collection::vec((text(), inner), 0..5)
                .prop_map(|pairs| Value::Object(pairs.into_iter().collect())),
        ]
    })
}

/// Unknown keys: anything that is not a key the format defines.
fn extra() -> impl Strategy<Value = Object> {
    prop::collection::vec(("x_[a-z]{1,6}", value()), 0..3)
        .prop_map(|pairs| pairs.into_iter().collect())
}

fn definition() -> impl Strategy<Value = Object> {
    prop::collection::vec((text(), value()), 0..5).prop_map(|pairs| pairs.into_iter().collect())
}

fn parameter() -> impl Strategy<Value = Parameter> {
    (suffix(), text(), text(), prop::option::of(text()), extra()).prop_map(
        |(id, name, expr, note, extra)| Parameter {
            id: ParamId::parse(&format!("p_{id}")).expect("valid id"),
            name,
            expr,
            note,
            extra,
        },
    )
}

fn feature() -> impl Strategy<Value = Feature> {
    let feature_type = prop_oneof![
        "builtin/[a-z]{1,8}",
        "script/[a-z-]{1,8}/[a-zA-Z_]{1,8}@[0-9]\\.[0-9]",
        text().prop_filter("not empty", |s| !s.is_empty()),
    ];
    (
        suffix(),
        feature_type,
        text(),
        any::<bool>(),
        prop::option::of(text()),
        definition(),
        extra(),
    )
        .prop_map(
            |(id, feature_type, name, suppressed, note, definition, extra)| Feature {
                id: FeatureId::parse(&format!("f_{id}")).expect("valid id"),
                feature_type: FeatureType(feature_type),
                name,
                suppressed,
                note,
                definition,
                extra,
            },
        )
}

fn part(index: usize) -> impl Strategy<Value = Part> {
    (
        (suffix(), text(), extra(), extra()),
        prop::collection::vec(parameter(), 0..4),
        prop::collection::vec(feature(), 0..6),
        prop::collection::vec(any::<bool>(), 6),
    )
        .prop_map(
            move |((id, name, extra, manifest_extra), parameters, all, detach)| {
                // Feature ids are unique within a part.
                let mut seen = std::collections::BTreeSet::new();
                let mut features = Vec::new();
                let mut detached = Vec::new();
                for (feature, detach) in all.into_iter().zip(detach) {
                    if seen.insert(feature.id.clone()) {
                        if detach {
                            detached.push(Arc::new(feature))
                        } else {
                            features.push(Arc::new(feature))
                        }
                    }
                }
                detached.sort_by(|a, b| a.id.cmp(&b.id));
                Part {
                    configurations: Vec::new(),
                    freeze: None,
                    id: DocId::parse(&format!("d_{id}{index}")).expect("valid id"),
                    name,
                    path: format!("parts/p{index}"),
                    parameters,
                    features,
                    detached,
                    bodies: Default::default(),
                    datums: Default::default(),
                    requirements: Default::default(),
                    material: None,
                    color: None,
                    feature_colors: Default::default(),
                    face_colors: Default::default(),
                    properties: Vec::new(),
                    sketches: Default::default(),
                    imports: Default::default(),
                    extra,
                    manifest_extra,
                }
            },
        )
}

fn project() -> impl Strategy<Value = Project> {
    let units = (
        prop::sample::select(vec![Unit::Mm, Unit::Cm, Unit::M, Unit::In]),
        prop::sample::select(vec![Unit::Deg, Unit::Rad]),
    );
    let other = (suffix(), "[a-z]{3,8}", extra()).prop_map(|(id, kind, extra)| DocEntry {
        id: DocId::parse(&format!("d_{id}x")).expect("valid id"),
        kind: if kind == "part" {
            "assembly".to_owned()
        } else {
            kind
        },
        path: format!("other/{id}"),
        extra,
    });
    (
        (text(), units, extra()),
        prop::collection::vec(parameter(), 0..3),
        (part(0), part(1)),
        prop::option::of(other),
    )
        .prop_map(
            |((name, (length, angle), extra), parameters, (a, b), other)| {
                let mut documents = vec![Document::Part(Arc::new(a))];
                documents.extend(other.map(Document::Other));
                documents.push(Document::Part(Arc::new(b)));
                Project {
                    name,
                    units: Units { length, angle },
                    parameters,
                    documents,
                    extra,
                }
            },
        )
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(200))]

    /// Save then load gives the same project; saving again touches nothing; every file is
    /// already in canonical form.
    #[test]
    fn any_project_round_trips(project in project()) {
        let mut files = MemFiles::default();
        save(&project, &mut files).expect("saves");
        let loaded = load(&files).expect("loads");
        prop_assert_eq!(&loaded.project, &project);

        let before = files.clone();
        let report = save(&loaded.project, &mut files).expect("saves");
        prop_assert!(report.written.is_empty() && report.removed.is_empty());
        prop_assert_eq!(&files, &before);

        for (path, text) in &files.files {
            let parsed: Value = serde_json::from_str(text).expect("json");
            prop_assert_eq!(&to_canonical(&parsed), text, "{}", path);
            prop_assert!(!text.contains('\r') && text.ends_with('\n'));
        }
    }
}

#[test]
fn an_assembly_round_trips_and_keeps_an_unlisted_component() {
    use collet_doc::{Assembly, Component, ComponentSource, Pose};

    let mut assembly = Assembly::new("Gearbox", "assemblies/gearbox");
    for name in ["a<1>", "b<1>"] {
        assembly.components.push(Arc::new(Component {
            id: collet_core::ComponentId::mint(),
            name: name.to_owned(),
            source: ComponentSource {
                file: Some("parts/a.colletprt".to_owned()),
                document: collet_core::DocId::mint(),
                extra: Default::default(),
            },
            configuration: None,
            fixed: false,
            suppressed: false,
            hidden: false,
            flexible: false,
            pose: Pose {
                position: [0.1, -2.0, 30.0],
                rotation: [0.5, 0.5, 0.5, 0.5],
            },
            inner: Default::default(),
            seen: None,
            pattern: None,
            extra: Default::default(),
        }));
    }
    let mut project = Project::new("P");
    project
        .documents
        .push(Document::Assembly(Arc::new(assembly.clone())));
    let mut files = MemFiles::default();
    collet_doc::save(&project, &mut files).expect("saves");
    let loaded = collet_doc::load(&files).expect("loads");
    assert_eq!(loaded.project, project);
    assert!(loaded.warnings.is_empty());

    // A plain git merge can leave a file the order does not list; it is kept.
    let listing = "assemblies/gearbox/assembly.json";
    let second = assembly.components[1].id.to_string();
    let text = files.files[listing].replace(&format!(",\n    \"{second}\""), "");
    assert_ne!(text, files.files[listing]);
    files.files.insert(listing.to_owned(), text);
    let loaded = collet_doc::load(&files).expect("loads");
    assert_eq!(loaded.warnings.len(), 1, "{:?}", loaded.warnings);
    assert_eq!(loaded.project, project);
}
