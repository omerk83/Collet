//! The engine on the mock kernel, with small feature types defined here. The built-in
//! features are tested in `collet-app-core`, which may see both them and a kernel.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicUsize, Ordering};

use collet_core::{EntityId, FeatureId, Unit};
use collet_doc::{Feature, FeatureType, Object, Parameter, Part, Project, Selection};
use collet_kernel_api::mock::MockKernel;
use collet_kernel_api::{
    BodyId, Capabilities, KResult, KernelAdapter, KernelInfo, MassProps, OpOutput, Profile,
    Surface, Topology,
};
use collet_rebuild::{
    Cancelled, Engine, Extent, FeatureError, FeatureKind, FeatureSet, Freedom, ModelingApi,
    Options, Outcome, PartState, Plane, Status,
};
use collet_sketch::{Entity, Geom, regions};
use serde_json::{Value, json};

// ---- A kernel that counts the bodies it holds ------------------------------------------

struct Counting {
    inner: MockKernel,
    held: Arc<AtomicIsize>,
}

impl KernelAdapter for Counting {
    fn info(&self) -> KernelInfo {
        self.inner.info()
    }
    fn capabilities(&self) -> &Capabilities {
        self.inner.capabilities()
    }
    fn extrude(&mut self, profile: &Profile, plane: &Plane, extent: &Extent) -> KResult<OpOutput> {
        let out = self.inner.extrude(profile, plane, extent)?;
        self.held
            .fetch_add(out.bodies.len() as isize, Ordering::Relaxed);
        Ok(out)
    }
    fn topology(&self, body: BodyId) -> KResult<Topology> {
        self.inner.topology(body)
    }
    fn mass_properties(&self, body: BodyId) -> KResult<MassProps> {
        self.inner.mass_properties(body)
    }
    fn release(&mut self, body: BodyId) {
        if self.inner.topology(body).is_ok() {
            self.held.fetch_sub(1, Ordering::Relaxed);
        }
        self.inner.release(body);
    }
}

// ---- Feature types for the tests --------------------------------------------------------

fn text<'a>(definition: &'a Object, key: &str) -> Result<&'a str, FeatureError> {
    definition
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| FeatureError::invalid(format!("{key}: missing")))
}

fn rectangle(prefix: &str, w: f64, h: f64) -> Vec<Entity> {
    let p = [[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]];
    (0..4)
        .map(|i| Entity {
            id: EntityId::parse(&format!("e_{prefix}{}", i + 1)).unwrap(),
            geom: Geom::Line {
                from: p[i],
                to: p[(i + 1) % 4],
            },
            construction: false,
            reference: None,
            follows: None,
        })
        .collect()
}

/// `{"width": expr, "height": expr}` on the XY plane, or `{"face": selection, ...}`.
struct RectSketch {
    builds: Arc<AtomicUsize>,
}

impl FeatureKind for RectSketch {
    fn type_name(&self) -> &str {
        "test/rect"
    }
    fn check(&self, definition: Object) -> Result<Object, String> {
        Ok(definition)
    }
    fn build(&self, feature: &Feature, api: &mut dyn ModelingApi) -> Result<(), FeatureError> {
        self.builds.fetch_add(1, Ordering::Relaxed);
        let d = &feature.definition;
        let w = api.length(text(d, "width")?)?;
        let h = api.length(text(d, "height")?)?;
        let plane = match d.get("face") {
            None => Plane::XY,
            Some(face) => {
                let selection =
                    Selection::from_json(face).map_err(|e| FeatureError::invalid(e.to_string()))?;
                let selected = api.select(&selection)?;
                match selected.items[..] {
                    [one] => api.plane_of(one)?,
                    _ => return Err(FeatureError::lost("face: not exactly one face")),
                }
            }
        };
        let prefix = text(d, "prefix").unwrap_or("a");
        api.publish_sketch(plane, rectangle(prefix, w, h), Freedom::default());
        Ok(())
    }
}

/// `{"sketch": id, "depth": expr, "reverse": bool}`: a new body per region.
struct Pad {
    builds: Arc<AtomicUsize>,
}

impl FeatureKind for Pad {
    fn type_name(&self) -> &str {
        "test/pad"
    }
    fn check(&self, definition: Object) -> Result<Object, String> {
        Ok(definition)
    }
    fn build(&self, feature: &Feature, api: &mut dyn ModelingApi) -> Result<(), FeatureError> {
        self.builds.fetch_add(1, Ordering::Relaxed);
        let d = &feature.definition;
        let sketch = api.sketch(&FeatureId::parse(text(d, "sketch")?).unwrap())?;
        let depth = api.length(text(d, "depth")?)?;
        let found =
            regions(&sketch.entities, 1e-9).map_err(|e| FeatureError::invalid(e.to_string()))?;
        let extent = if d.get("reverse") == Some(&json!(true)) {
            Extent {
                from: -depth,
                to: 0.0,
            }
        } else {
            Extent::blind(depth)
        };
        for body in api.extrude(&sketch, &found, extent)? {
            api.add_body(body)?;
        }
        if d.contains_key("then_fail") {
            return Err(FeatureError::invalid(
                "then_fail: asked to fail after making a body",
            ));
        }
        Ok(())
    }
}

struct Fixture {
    engine: Engine,
    held: Arc<AtomicIsize>,
    sketch_builds: Arc<AtomicUsize>,
    pad_builds: Arc<AtomicUsize>,
    project: Project,
    part: Part,
}

fn fid(text: &str) -> FeatureId {
    FeatureId::parse(text).unwrap()
}

fn feature(id: &str, kind: &str, definition: Value) -> Arc<Feature> {
    let Value::Object(definition) = definition else {
        panic!("a definition is an object");
    };
    let mut f = Feature::new(FeatureType(kind.to_owned()), id, definition);
    f.id = fid(id);
    Arc::new(f)
}

/// A 40 × 20 sketch (`width` × 20) and a pad of 10.
fn fixture() -> Fixture {
    let held = Arc::new(AtomicIsize::new(0));
    let sketch_builds = Arc::new(AtomicUsize::new(0));
    let pad_builds = Arc::new(AtomicUsize::new(0));
    let kinds = FeatureSet::new()
        .with(Arc::new(RectSketch {
            builds: sketch_builds.clone(),
        }))
        .with(Arc::new(Pad {
            builds: pad_builds.clone(),
        }));
    let engine = Engine::new(
        Box::new(Counting {
            inner: MockKernel::new(),
            held: held.clone(),
        }),
        Arc::new(kinds),
    );
    let project = Project::new("Test");
    let mut part = Part::new("Plate", "parts/plate");
    part.parameters = vec![
        Parameter::new("width", "40 mm"),
        Parameter::new("unused", "1"),
    ];
    part.features = vec![
        feature(
            "f_sk",
            "test/rect",
            json!({"width": "width", "height": "20 mm"}),
        ),
        feature(
            "f_pad",
            "test/pad",
            json!({"sketch": "f_sk", "depth": "10 mm"}),
        ),
    ];
    Fixture {
        engine,
        held,
        sketch_builds,
        pad_builds,
        project,
        part,
    }
}

impl Fixture {
    fn rebuild(&mut self) -> PartState {
        self.engine
            .rebuild(&self.project, &self.part, &Options::default())
            .unwrap()
    }

    fn builds(&self) -> (usize, usize) {
        (
            self.sketch_builds.load(Ordering::Relaxed),
            self.pad_builds.load(Ordering::Relaxed),
        )
    }

    fn volumes(&self, state: &PartState) -> Vec<f64> {
        state
            .bodies()
            .iter()
            .map(|b| {
                self.engine
                    .kernel()
                    .mass_properties(b.kernel)
                    .unwrap()
                    .volume
            })
            .collect()
    }

    fn edit(&mut self, id: &str, change: impl FnOnce(&mut Feature)) {
        let at = self.part.position(&fid(id)).unwrap();
        let mut f = (*self.part.features[at]).clone();
        change(&mut f);
        self.part.features[at] = Arc::new(f);
    }

    fn statuses(state: &PartState) -> Vec<&Status> {
        state.features.iter().map(|f| &f.status).collect()
    }
}

fn set(feature: &mut Feature, key: &str, value: Value) {
    feature.definition.insert(key.to_owned(), value);
}

// ---- Tests ------------------------------------------------------------------------------

#[test]
fn a_sketch_and_a_pad_give_a_named_box_of_the_right_volume() {
    let mut fx = fixture();
    let state = fx.rebuild();
    assert_eq!(Fixture::statuses(&state), [&Status::Built, &Status::Built]);
    assert!(state.is_clean());
    assert_eq!(fx.volumes(&state), [8000.0]);
    let body = &state.bodies()[0];
    assert_eq!(body.key.feature, fid("f_pad"));
    assert_eq!(body.key.slot, 0);
    let listing = body.names.listing();
    assert_eq!(listing.len(), 26);
    assert!(listing.contains(&"face f_pad/side/e_a1".to_owned()));
    assert!(listing.contains(&"face f_pad/cap-end".to_owned()));
    // The sketch itself made no body and published its entities.
    assert!(state.features[0].bodies.is_empty());
    assert_eq!(state.features[0].sketch.as_ref().unwrap().entities.len(), 4);
}

#[test]
fn only_what_changed_is_built_again() {
    let mut fx = fixture();
    fx.rebuild();
    assert_eq!(fx.builds(), (1, 1));

    // Nothing changed.
    let again = fx.rebuild();
    assert_eq!(fx.builds(), (1, 1));
    assert!(again.features.iter().all(|f| f.reused));

    // A parameter nothing reads, a feature's label and a note do not matter.
    fx.part.parameters[1].expr = "2".to_owned();
    fx.edit("f_pad", |f| {
        f.name = "Base".to_owned();
        f.note = Some("the plate".to_owned());
    });
    fx.rebuild();
    assert_eq!(fx.builds(), (1, 1));

    // The depth changes: only the pad is built again.
    fx.edit("f_pad", |f| set(f, "depth", json!("12 mm")));
    let deeper = fx.rebuild();
    assert_eq!(fx.builds(), (1, 2));
    assert_eq!(fx.volumes(&deeper), [9600.0]);
    assert!(deeper.features[0].reused && !deeper.features[1].reused);

    // A parameter the sketch reads changes: both are built again.
    fx.part.parameters[0].expr = "60 mm".to_owned();
    let wider = fx.rebuild();
    assert_eq!(fx.builds(), (2, 3));
    assert_eq!(fx.volumes(&wider), [14400.0]);

    // Back to an earlier state: everything comes from the cache.
    fx.part.parameters[0].expr = "40 mm".to_owned();
    let back = fx.rebuild();
    assert_eq!(fx.builds(), (2, 3));
    assert_eq!(fx.volumes(&back), [9600.0]);
    // The same value written differently is the same input.
    fx.part.parameters[0].expr = "4 cm".to_owned();
    fx.rebuild();
    assert_eq!(fx.builds(), (2, 3));
}

#[test]
fn rebuilding_gives_the_same_names_and_a_dimension_change_keeps_them() {
    // N3 and N4 at the engine level.
    let mut fx = fixture();
    let first = fx.rebuild().bodies()[0].names.listing();
    let mut other = fixture();
    assert_eq!(other.rebuild().bodies()[0].names.listing(), first);
    fx.part.parameters[0].expr = "60 mm".to_owned();
    assert_eq!(fx.rebuild().bodies()[0].names.listing(), first);
}

#[test]
fn a_failed_feature_passes_its_input_through_and_later_features_still_build() {
    let mut fx = fixture();
    fx.part.features.push(feature(
        "f_bad",
        "test/pad",
        json!({"sketch": "f_sk", "depth": "width +"}),
    ));
    fx.part.features.push(feature(
        "f_half",
        "test/pad",
        json!({"sketch": "f_sk", "depth": "10 mm", "then_fail": true}),
    ));
    fx.part.features.push(feature(
        "f_two",
        "test/pad",
        json!({"sketch": "f_sk", "depth": "1 mm"}),
    ));
    let state = fx.rebuild();
    let Status::Error(message) = &state.features[2].status else {
        panic!("expected an error, got {:?}", state.features[2].status);
    };
    assert!(message.starts_with("`width +`: "), "{message}");
    assert!(matches!(&state.features[3].status, Status::Error(m) if m.contains("then_fail")));
    assert!(!state.is_clean());
    // Bodies after the failed features are the bodies before them.
    assert_eq!(state.features[2].bodies, state.features[1].bodies);
    assert_eq!(state.features[3].bodies, state.features[1].bodies);
    assert_eq!(state.features[4].status, Status::Built);
    assert_eq!(fx.volumes(&state), [8000.0, 800.0]);
    // The body the half-built feature made was released: two bodies are alive.
    assert_eq!(fx.held.load(Ordering::Relaxed), 2);
}

#[test]
fn suppressing_a_sketch_makes_its_users_wait_and_unsuppressing_restores_them() {
    let mut fx = fixture();
    fx.rebuild();
    fx.edit("f_sk", |f| f.suppressed = true);
    let state = fx.rebuild();
    assert_eq!(state.features[0].status, Status::Suppressed);
    assert!(matches!(&state.features[1].status, Status::Waiting(m) if m.contains("f_sk")));
    assert!(state.bodies().is_empty());
    assert!(state.is_clean(), "waiting is not an error");

    fx.edit("f_sk", |f| f.suppressed = false);
    let state = fx.rebuild();
    assert_eq!(Fixture::statuses(&state), [&Status::Built, &Status::Built]);
    assert!(
        state.features.iter().all(|f| f.reused),
        "the earlier result is still cached"
    );
}

#[test]
fn the_rollback_bar_stops_the_build_in_front_of_a_feature() {
    let mut fx = fixture();
    let bar = fid("f_pad");
    let options = Options {
        rollbacks: None,
        rollback: Some(&bar),
        cancel: None,
    };
    let state = fx.engine.rebuild(&fx.project, &fx.part, &options).unwrap();
    assert_eq!(
        Fixture::statuses(&state),
        [&Status::Built, &Status::RolledBack]
    );
    assert!(state.bodies().is_empty());
    assert_eq!(fx.builds(), (1, 0));
}

#[test]
fn a_feature_moved_in_front_of_what_it_needs_waits_instead_of_failing() {
    // Reorder is a must-pass case.
    let mut fx = fixture();
    fx.rebuild();
    fx.part.features.swap(0, 1);
    let state = fx.rebuild();
    assert!(matches!(&state.features[0].status, Status::Waiting(m) if m.contains("comes later")));
    assert_eq!(state.features[1].status, Status::Built);
    assert!(state.bodies().is_empty());
    // Moving it back restores the body.
    fx.part.features.swap(0, 1);
    let state = fx.rebuild();
    assert_eq!(fx.volumes(&state), [8000.0]);
    // A sketch that does not exist is an error, not a wait.
    fx.edit("f_pad", |f| set(f, "sketch", json!("f_nope")));
    let state = fx.rebuild();
    assert!(matches!(&state.features[1].status, Status::Error(m) if m.contains("no sketch")));
    // A feature that is not a sketch.
    fx.part.features.push(feature(
        "f_on",
        "test/pad",
        json!({"sketch": "f_sk", "depth": "1"}),
    ));
    fx.part.features.push(feature(
        "f_x",
        "test/pad",
        json!({"sketch": "f_on", "depth": "1"}),
    ));
    let state = fx.rebuild();
    assert!(matches!(&state.features[3].status, Status::Error(m) if m.contains("not a sketch")));
}

#[test]
fn a_type_that_is_not_installed_is_skipped_and_kept() {
    let mut fx = fixture();
    fx.part.features.insert(
        1,
        feature("f_scr", "script/acme/gear@1.2.0", json!({"teeth": 12})),
    );
    let state = fx.rebuild();
    assert_eq!(state.features[1].status, Status::Unknown);
    assert_eq!(state.features[2].status, Status::Built);
    assert_eq!(fx.volumes(&state), [8000.0]);
    assert!(
        !state.is_clean(),
        "a skipped feature leaves the part not clean"
    );
}

#[test]
fn a_sketch_on_a_face_follows_the_face() {
    let mut fx = fixture();
    let top = json!({"face": "f_pad/cap-end", "hint": [20, 10, 10]});
    fx.part.features.push(feature(
        "f_sk2",
        "test/rect",
        json!({"width": "10 mm", "height": "10 mm", "face": top, "prefix": "b"}),
    ));
    fx.part.features.push(feature(
        "f_boss",
        "test/pad",
        json!({"sketch": "f_sk2", "depth": "5 mm"}),
    ));
    let state = fx.rebuild();
    assert!(state.is_clean(), "{:?}", Fixture::statuses(&state));
    let sketch = state.features[2].sketch.as_ref().unwrap();
    assert_eq!(sketch.plane.origin, [0.0, 0.0, 10.0]);
    assert_eq!(sketch.plane.normal, [0.0, 0.0, 1.0]);
    assert_eq!(fx.volumes(&state), [8000.0, 500.0]);
    let reference = &state.features[2].references[0];
    assert!(matches!(&reference.outcome, Outcome::Exact((key, _)) if key.feature == fid("f_pad")));
    assert_eq!(state.bodies()[1].key.feature, fid("f_boss"));
    assert!(
        state.bodies()[1]
            .names
            .listing()
            .contains(&"face f_boss/side/e_b1".to_owned())
    );

    // The plate gets thicker: the sketch plane moves with its face, the reference is exact.
    fx.edit("f_pad", |f| set(f, "depth", json!("14 mm")));
    let state = fx.rebuild();
    assert_eq!(
        state.features[2].sketch.as_ref().unwrap().plane.origin,
        [0.0, 0.0, 14.0]
    );
    assert!(matches!(
        &state.features[2].references[0].outcome,
        Outcome::Exact(_)
    ));

    // The plate is suppressed: the sketch and the boss wait.
    fx.edit("f_pad", |f| f.suppressed = true);
    let state = fx.rebuild();
    assert!(matches!(&state.features[2].status, Status::Waiting(m) if m.contains("f_pad/cap-end")));
    assert!(matches!(&state.features[3].status, Status::Waiting(_)));
    assert!(matches!(
        &state.features[2].references[0].outcome,
        Outcome::Suspended
    ));

    // The plate is deleted: the reference is lost and says so.
    fx.part.features.remove(1);
    let state = fx.rebuild();
    assert!(matches!(&state.features[1].status, Status::Error(_)));
    assert!(matches!(
        &state.features[1].references[0].outcome,
        Outcome::Lost
    ));
    assert!(matches!(&state.features[2].status, Status::Waiting(_)));
}

#[test]
fn cap_start_is_the_cap_on_the_sketch_plane_in_either_direction() {
    for reverse in [false, true] {
        let mut fx = fixture();
        fx.edit("f_pad", |f| set(f, "reverse", json!(reverse)));
        let state = fx.rebuild();
        let body = &state.bodies()[0];
        let [start] = body.names.faces_named(&"f_pad/cap-start".parse().unwrap()) else {
            panic!("one start cap");
        };
        let Surface::Plane { origin, .. } = body.topology.face(*start).unwrap().surface else {
            panic!("a planar cap");
        };
        assert_eq!(origin[2], 0.0, "reverse = {reverse}");
        assert_eq!(fx.volumes(&state), [8000.0]);
    }
}

#[test]
fn a_plain_parameter_takes_the_project_unit_where_it_is_used() {
    let mut fx = fixture();
    fx.part.parameters[0].expr = "2".to_owned();
    fx.project.units.length = Unit::In;
    fx.edit("f_sk", |f| set(f, "width", json!("40 mm")));
    fx.edit("f_pad", |f| set(f, "depth", json!("width")));
    let state = fx.rebuild();
    assert_eq!(fx.volumes(&state), [40.0 * 20.0 * 50.8]);

    fx.project.units.length = Unit::Mm;
    let state = fx.rebuild();
    assert_eq!(fx.volumes(&state), [40.0 * 20.0 * 2.0]);

    fx.part.parameters[0].expr = "2 in".to_owned();
    let state = fx.rebuild();
    assert_eq!(fx.volumes(&state), [40.0 * 20.0 * 50.8]);
}

#[test]
fn plain_numbers_use_the_project_units() {
    let mut fx = fixture();
    fx.project.units.length = Unit::In;
    fx.edit("f_pad", |f| set(f, "depth", json!("1")));
    let state = fx.rebuild();
    assert_eq!(fx.volumes(&state), [40.0 * 20.0 * 25.4]);
    // Changing the unit is a change.
    fx.project.units.length = Unit::Mm;
    let state = fx.rebuild();
    assert_eq!(fx.volumes(&state), [800.0]);
    // A length where an angle is wanted, and so on, is an error on the feature.
    fx.edit("f_pad", |f| set(f, "depth", json!("30 deg")));
    let state = fx.rebuild();
    assert!(
        matches!(&state.features[1].status, Status::Error(m) if m.contains("expected a length"))
    );
}

#[test]
fn a_cancelled_rebuild_stops_and_the_next_one_finishes() {
    let mut fx = fixture();
    let cancel = AtomicBool::new(true);
    let options = Options {
        rollbacks: None,
        rollback: None,
        cancel: Some(&cancel),
    };
    assert_eq!(
        fx.engine.rebuild(&fx.project, &fx.part, &options),
        Err(Cancelled)
    );
    assert_eq!(fx.builds(), (0, 0));
    cancel.store(false, Ordering::Relaxed);
    let state = fx.engine.rebuild(&fx.project, &fx.part, &options).unwrap();
    assert_eq!(fx.volumes(&state), [8000.0]);
}

#[test]
fn kernel_bodies_are_released_when_nothing_refers_to_them() {
    let mut fx = fixture();
    for depth in 1..=40 {
        fx.edit("f_pad", |f| set(f, "depth", json!(format!("{depth} mm"))));
        let state = fx.rebuild();
        assert_eq!(fx.volumes(&state), [800.0 * f64::from(depth)]);
    }
    // The cache keeps recent results only, and their bodies with them.
    let held = fx.held.load(Ordering::Relaxed);
    assert!(held <= 17, "{held} bodies held");
    assert_eq!(held as usize, fx.engine.live_bodies());
    assert!(
        fx.engine.cached() <= 18,
        "{} results cached",
        fx.engine.cached()
    );
    // A state someone still holds keeps its bodies alive, whatever the cache does.
    fx.edit("f_pad", |f| set(f, "depth", json!("100 mm")));
    let kept = fx.rebuild();
    for depth in 1..=40 {
        fx.edit("f_pad", |f| set(f, "depth", json!(format!("{depth} mm"))));
        fx.rebuild();
    }
    assert_eq!(fx.volumes(&kept), [80000.0]);
}
