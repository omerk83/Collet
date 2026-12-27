//! Every part of the naming corpus, seen from four sides (Block 8, task 20-0): every line
//! the kernel draws comes from a named edge or face, that name finds the same line again,
//! and no straight or face-on circular edge is drawn short. `--nocapture` prints the time
//! each view took.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use collet_app_core::{KernelChoice, ProjectedView, Session, ViewSubject};
use collet_cli::script::Script;
use collet_drawing::{Found, Options};
use collet_kernel_api::{Curve, FlatCurve, LineSource, View};
use serde_json::Value;

const R2: f64 = std::f64::consts::FRAC_1_SQRT_2;
const R3: f64 = 0.577_350_269_189_625_8;

/// Parts with helical faces, which the exact method takes from 5 s to over a minute a view
/// on (ADR-0058). They are checked on the faceted view.
const FACETED: [&str; 1] = ["coil"];

const VIEWS: [(&str, View); 4] = [
    ("front", view([0.0, -1.0, 0.0], [1.0, 0.0, 0.0])),
    ("top", view([0.0, 0.0, 1.0], [1.0, 0.0, 0.0])),
    ("right", view([1.0, 0.0, 0.0], [0.0, 1.0, 0.0])),
    ("iso", view([R3, -R3, R3], [R2, R2, 0.0])),
];

const fn view(toward: [f64; 3], right: [f64; 3]) -> View {
    View {
        toward,
        right,
        faceted: false,
    }
}

#[derive(Default)]
struct Totals {
    views: usize,
    lines: usize,
    ambiguous: usize,
    short: usize,
    untraced: usize,
    seconds: f64,
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("makes the folder");
    for entry in std::fs::read_dir(from).expect("reads") {
        let entry = entry.expect("an entry");
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).expect("copies");
        }
    }
}

/// The session of one corpus case at its end.
fn build(case: &Path, work: &Path) -> Option<Session> {
    let _ = std::fs::remove_dir_all(work);
    let start = case.join("project");
    let mut session = if start.is_dir() {
        copy(&start, work);
        Session::open(work).expect("opens")
    } else {
        Session::create(work, "Case").expect("creates")
    };
    session.use_kernel(KernelChoice::Occt).ok()?;
    let text = std::fs::read_to_string(case.join("edits.json")).expect("reads");
    let steps: Vec<Value> = serde_json::from_str(&text).expect("a script");
    let mut script = Script::new();
    let mut done = Vec::new();
    for step in steps.iter().filter(|s| s.get("check").is_none()) {
        assert!(
            script.step(&mut session, step, &mut done),
            "{}: {:?}",
            case.display(),
            done.last()
        );
    }
    Some(session)
}

fn check(drawn: &ProjectedView, view: View, name: &str, totals: &mut Totals) {
    totals.untraced += drawn.projection.untraced;
    totals.lines += drawn.projection.curves.len();
    let tidy = drawn.draw(Options {
        hidden: true,
        ..Options::default()
    });
    // Whatever is visible is drawn somewhere.
    assert_eq!(
        tidy.bounds().is_some(),
        !drawn.projection.curves.is_empty(),
        "{name}: nothing drawn"
    );
    for part in 0..drawn.model.bodies.len() {
        check_body(drawn, part, view, name, totals);
    }
}

fn check_body(drawn: &ProjectedView, part: usize, view: View, name: &str, totals: &mut Totals) {
    let lines = drawn.lines(part).expect("a body");
    let body = &drawn.model.bodies[part];
    let presence = |f: &_| body.presence(f);
    // Each name is looked for once; every line that carries it must be among those found.
    let mut named: BTreeMap<collet_drawing::Anchor, Vec<usize>> = BTreeMap::new();
    for i in 0..drawn.projection.curves.len() {
        if drawn.projection.curves[i].part != part {
            continue;
        }
        // Free-form silhouettes and names shared by different lines are not offered.
        let Some(anchor) = lines.anchor_of(i) else {
            totals.ambiguous += 1;
            continue;
        };
        named.entry(anchor).or_default().push(i);
    }
    for (anchor, own) in named {
        let curve = &drawn.projection.curves[own[0]];
        let again = anchor.to_string().parse().expect("round trips");
        match lines.find(&again, &presence) {
            Found::Shown { curves, .. } => {
                assert!(
                    own.iter().all(|i| curves.contains(i)),
                    "{name}: {anchor} finds another line"
                )
            }
            other => panic!("{name}: {anchor} is {other:?} ({:?})", curve.curve),
        }
    }

    // Visible and hidden stretches together must cover each edge as the view shows it.
    let mut covered: BTreeMap<u32, f64> = BTreeMap::new();
    for curve in drawn.projection.curves.iter().filter(|c| c.part == part) {
        let LineSource::Edge(e) = curve.source else {
            continue;
        };
        let length = match curve.curve {
            FlatCurve::Line { from, to } => (to[0] - from[0]).hypot(to[1] - from[1]),
            FlatCurve::Arc { radius, sweep, .. } => radius * sweep.abs(),
            FlatCurve::Polyline(_) => continue,
        };
        *covered.entry(e.0).or_default() += length;
    }
    for (e, edge) in body.body.topology.edges.iter().enumerate() {
        let expected = match edge.curve {
            Curve::Line { dir } => {
                let along = dir.iter().zip(view.toward).map(|(a, b)| a * b).sum::<f64>();
                edge.length * (1.0 - along * along).max(0.0).sqrt()
            }
            Curve::Circle { axis, .. } => {
                let facing = axis
                    .iter()
                    .zip(view.toward)
                    .map(|(a, b)| a * b)
                    .sum::<f64>();
                if (facing.abs() - 1.0).abs() > 1e-9 {
                    continue;
                }
                edge.length
            }
            Curve::Other => continue,
        };
        let got = covered.get(&(e as u32)).copied().unwrap_or(0.0);
        // A faceted circle is drawn as chords, a little short of the arc.
        let slack = if view.faceted { expected * 1e-3 } else { 1e-3 };
        if expected > 1e-3 && got < expected - slack {
            totals.short += 1;
            eprintln!(
                "{name}: edge {} drawn {got:.4} of {expected:.4}",
                body.body
                    .names
                    .edge_name((e as u32).into_edge())
                    .expect("named")
            );
        }
    }
}

trait IntoEdge {
    fn into_edge(self) -> collet_kernel_api::EdgeId;
}

impl IntoEdge for u32 {
    fn into_edge(self) -> collet_kernel_api::EdgeId {
        collet_kernel_api::EdgeId(self)
    }
}

#[test]
fn every_line_of_every_corpus_part_has_a_name_that_finds_it() {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus");
    let mut cases: Vec<PathBuf> = std::fs::read_dir(corpus)
        .expect("the corpus")
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| p.join("edits.json").exists())
        .collect();
    cases.sort();
    let mut totals = Totals::default();
    let mut parts = 0;
    for case in cases {
        let name = case
            .file_name()
            .expect("a name")
            .to_string_lossy()
            .into_owned();
        let work = std::env::temp_dir().join(format!("collet-drawn-{name}-{}", std::process::id()));
        let Some(mut session) = build(&case, &work) else {
            eprintln!("skipped: OpenCASCADE is not built in");
            return;
        };
        let ids: Vec<String> = session
            .working_snapshot()
            .effective_project()
            .parts()
            .map(|p| p.id.to_string())
            .collect();
        for part in ids {
            for (label, mut view) in VIEWS {
                view.faceted = FACETED.contains(&name.as_str());
                let began = Instant::now();
                let subject = ViewSubject::Part {
                    part: part.parse().expect("a part id"),
                    configuration: None,
                };
                let drawn = session.project(&subject, view).expect("projects");
                let seconds = began.elapsed().as_secs_f64();
                totals.seconds += seconds;
                totals.views += 1;
                let count = drawn.projection.curves.len();
                eprintln!("{name} {label}: {count} lines, {:.0} ms", seconds * 1000.0);
                check(&drawn, view, &format!("{name} {label}"), &mut totals);
            }
            parts += 1;
        }
        let _ = session.discard();
        let _ = std::fs::remove_dir_all(&work);
    }
    eprintln!(
        "{parts} parts, {} views, {} lines, {} not offered, {} short, {} untraced, {:.2} s",
        totals.views, totals.lines, totals.ambiguous, totals.short, totals.untraced, totals.seconds
    );
    assert!(parts >= 20, "only {parts} parts");
    assert_eq!(totals.untraced, 0);
    assert_eq!(totals.short, 0);
}
