//! The naming corpus.
//!
//! A corpus is a folder of cases. A case is a folder with
//!
//! - `edits.json`: a script (see [`crate::script`]) with one more kind of step,
//!   `{"check": "label", "volume": 7180.2655}`. A check builds the geometry and writes down
//!   the status of every feature, the outcome of every reference and the name of every face,
//!   edge and vertex. `volume` is optional: the closed-form volume of the one body, or a list
//!   with one volume per body, held to 1e-6 mm³;
//! - `names.txt`: what the checks wrote down when the case was recorded;
//! - optionally `project/`: the project the script starts from. Without it the script starts
//!   from an empty project.
//!
//! Next to the cases, `ratchet.json` holds per kernel and case how many names are unverified
//! and how many references are lost, summed over the checks (invariant N6), with a digest of
//! the script they were counted on.
//!
//! In a corpus run ids are not random: a feature made by a step kept as `e1` has the id
//! `f_e1`, so the same case gives the same names every time and a script may write
//! `f_e1/cap-end` directly.
//!
//! What a run guards:
//!
//! - every name and every reference outcome is the recorded one, on every kernel;
//! - **N1**: with `--renumber` the kernel lists faces, edges and vertices in another order
//!   and the names must still be the recorded ones;
//! - **N3**: at every check the part is also built from nothing on a second kernel instance,
//!   and that must give what the edited session gives;
//! - **N6**: the counts may not exceed the ratchet, and a count below it has to be recorded,
//!   so the ratchet only goes down. `--record` never raises a count of an unchanged script;
//!   that takes an edit of `ratchet.json` by hand, which a reviewer sees, and
//!   `cargo xtask ratchets` refuses it against the previous commit.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use collet_app_core::{KernelChoice, Modeler, Session};
use collet_commands::Snapshot;
use collet_core::{IdSource, RandomIds};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::script::Script;

/// The script of a case.
pub const EDITS: &str = "edits.json";
/// The recorded names of a case.
pub const NAMES: &str = "names.txt";
/// The counts that may only go down, next to the cases.
pub const RATCHET: &str = "ratchet.json";
const VOLUME_TOLERANCE: f64 = 1e-6;

/// How to run the corpus.
#[derive(Debug, Clone, Copy)]
pub struct Options {
    /// The kernel to build with.
    pub kernel: KernelChoice,
    /// If set, the kernel numbers faces, edges and vertices in another order (one per seed).
    pub renumber: Option<u64>,
}

impl Options {
    fn modeler(&self) -> Result<Modeler, String> {
        let kernel = match self.renumber {
            Some(seed) => self.kernel.open_renumbered(seed),
            None => self.kernel.open(),
        };
        kernel.map(Modeler::on).ok_or_else(|| {
            format!(
                "this build does not include the `{}` kernel",
                self.kernel.name()
            )
        })
    }
}

/// The numbers invariant N6 watches, summed over the checks of a case.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    /// Names that come from derived history.
    pub unverified: u64,
    /// References that no longer resolve to anything.
    pub lost: u64,
}

/// What running a case gave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    /// The text to compare with `names.txt`.
    pub text: String,
    /// The counts for the ratchet.
    pub counts: Counts,
}

enum CaseOutcome {
    Ran(Run),
    Skipped(String),
}

const UNSUPPORTED_PREFIX: &str = "the kernel does not support ";

/// If any feature in `report` failed because the kernel answered `Unsupported` at run time,
/// returns that feature's error message. Any other error returns `None`.
fn unsupported_in_report(report: &Value) -> Option<String> {
    for part in report["parts"].as_array().into_iter().flatten() {
        for feature in part["features"].as_array().into_iter().flatten() {
            if feature["status"].as_str() == Some("error")
                && let Some(message) = feature["message"].as_str()
                && message.contains(UNSUPPORTED_PREFIX)
            {
                return Some(message.to_owned());
            }
        }
    }
    None
}

/// If a failed script step's error is a runtime `Unsupported` from the kernel, returns that
/// error message.
fn unsupported_in_step(step_result: &Value) -> Option<String> {
    let message = step_result.get("error")?.get("message")?.as_str()?;
    message
        .contains(UNSUPPORTED_PREFIX)
        .then(|| message.to_owned())
}

/// Ids named after the step that makes them, so that a case gives the same document, and
/// with it the same names, in every run: the first id of a step kept as `e1` ends in `_e1`,
/// of the fourth step without a name in `_n4`, and further ids of a step in `x2`, `x3`.
#[derive(Clone, Default)]
struct StepIds(Arc<Mutex<(String, u32)>>);

impl StepIds {
    fn begin(&self, index: usize, step: &Value) {
        let kept = step.get("as").and_then(Value::as_str).unwrap_or_default();
        let mut label: String = kept
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .map(|c| c.to_ascii_lowercase())
            .take(24)
            .collect();
        if label.is_empty() {
            label = format!("n{}", index + 1);
        }
        if let Ok(mut state) = self.0.lock() {
            *state = (label, 0);
        }
    }
}

impl IdSource for StepIds {
    fn suffix(&mut self) -> String {
        let Ok(mut state) = self.0.lock() else {
            return RandomIds.suffix();
        };
        state.1 += 1;
        match state.1 {
            1 => state.0.clone(),
            n => format!("{}x{n}", state.0),
        }
    }
}

/// One check: the lines to record, the counts, the volume of every body, and the raw report.
fn describe(modeler: &mut Modeler, snapshot: &Snapshot) -> (Vec<String>, Counts, Vec<f64>, Value) {
    let states = modeler.rebuild(snapshot);
    let report = modeler.report(snapshot, &states);
    let mut lines = Vec::new();
    let mut counts = Counts::default();
    let mut volumes = Vec::new();
    let text = |v: &Value| v.as_str().unwrap_or("?").to_owned();
    for (state, part) in states
        .iter()
        .zip(report["parts"].as_array().into_iter().flatten())
    {
        lines.push(format!("part {}", text(&part["id"])));
        for feature in part["features"].as_array().into_iter().flatten() {
            lines.push(format!(
                "  feature {} {} {}",
                text(&feature["id"]),
                text(&feature["type"]),
                text(&feature["status"])
            ));
            for reference in feature["references"].as_array().into_iter().flatten() {
                let outcome = text(&reference["outcome"]);
                counts.lost += u64::from(outcome == "lost");
                lines.push(format!(
                    "    reference {} {outcome}",
                    text(&reference["name"])
                ));
            }
        }
        let bodies = part["bodies"].as_array().into_iter().flatten();
        for (body, measured) in state.bodies().iter().zip(bodies) {
            let volume = measured["volume"].as_f64().unwrap_or(f64::NAN);
            volumes.push(volume);
            counts.unverified += measured["unverified_names"].as_u64().unwrap_or(0);
            let surfaces: Vec<String> = measured["surfaces"]
                .as_object()
                .into_iter()
                .flatten()
                .map(|(class, n)| format!("{class} {n}"))
                .collect();
            let valid = match measured["valid"].as_bool() {
                Some(true) => "valid",
                Some(false) => "invalid",
                None => "unchecked",
            };
            lines.push(format!(
                "  body {}#{} {valid}, volume {volume:.3}, {}",
                text(&measured["feature"]),
                measured["slot"],
                surfaces.join(", ")
            ));
            // Whether a name is verified depends on the kernel; the ratchet counts it.
            let mut names: Vec<String> = body
                .names
                .listing()
                .iter()
                .map(|line| {
                    let line = line.strip_suffix(" unverified").unwrap_or(line);
                    format!("    {line}")
                })
                .collect();
            names.sort();
            lines.extend(names);
        }
    }
    (lines, counts, volumes, report)
}

fn volumes_match(step: &Value, volumes: &[f64]) -> Result<(), String> {
    let expected: Vec<f64> = match step.get("volume") {
        None => return Ok(()),
        Some(Value::Array(list)) => list.iter().filter_map(Value::as_f64).collect(),
        Some(one) => one.as_f64().into_iter().collect(),
    };
    let same = expected.len() == volumes.len()
        && expected
            .iter()
            .zip(volumes)
            .all(|(e, v)| (e - v).abs() < VOLUME_TOLERANCE);
    if same {
        Ok(())
    } else {
        Err(format!("volume: expected {expected:?}, built {volumes:?}"))
    }
}

fn copy_folder(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_folder(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

fn case_name(case: &Path) -> String {
    case.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Runs the case in folder `case` on a copy of its project. Fails if the script fails, a
/// closed-form volume is missed or a build from nothing disagrees with the session (N3).
pub fn run_case(case: &Path, options: Options) -> Result<Run, String> {
    match run_case_outcome(case, options)? {
        CaseOutcome::Ran(run) => Ok(run),
        CaseOutcome::Skipped(reason) => Err(reason),
    }
}

fn run_case_outcome(case: &Path, options: Options) -> Result<CaseOutcome, String> {
    let file = case.join(EDITS);
    let script: Value = std::fs::read_to_string(&file)
        .map_err(|e| e.to_string())
        .and_then(|text| serde_json::from_str(&text).map_err(|e| e.to_string()))
        .map_err(|e| format!("{}: {e}", file.display()))?;
    let steps = script
        .as_array()
        .ok_or_else(|| format!("{}: a script is a JSON array of steps", file.display()))?;

    let work = std::env::temp_dir().join(format!(
        "collet-corpus-{}-{}-{}-{}",
        case_name(case),
        options.kernel.name(),
        options.renumber.unwrap_or(0),
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&work);
    let start = case.join("project");
    let session = if start.is_dir() {
        copy_folder(&start, &work)
            .map_err(|e| format!("{}: {e}", start.display()))
            .and_then(|()| Session::open(&work).map_err(|e| e.to_string()))
    } else {
        Session::create(&work, &case_name(case)).map_err(|e| e.to_string())
    };
    let result = session.and_then(|mut session| {
        session.use_modeler(options.modeler()?);
        // The corpus's scripts are part of the program.
        session.trust_scripts();
        let result = edit(&mut session, steps, options);
        let _ = session.discard();
        result
    });
    let _ = std::fs::remove_dir_all(&work);
    result
}

fn edit(session: &mut Session, steps: &[Value], options: Options) -> Result<CaseOutcome, String> {
    let mut script = Script::new();
    let ids = StepIds::default();
    session.use_ids(Box::new(ids.clone()));
    let mut done = Vec::new();
    let mut text = String::new();
    let mut counts = Counts::default();
    for (index, step) in steps.iter().enumerate() {
        let Some(label) = step.get("check").and_then(Value::as_str) else {
            ids.begin(index, step);
            if !script.step(session, step, &mut done) {
                let last = done.last().cloned().unwrap_or(Value::Null);
                if let Some(reason) = unsupported_in_step(&last) {
                    return Ok(CaseOutcome::Skipped(format!(
                        "not run on {}: {reason}",
                        options.kernel.name()
                    )));
                }
                return Err(format!("step {}: {last}", index + 1));
            }
            continue;
        };
        let snapshot = session.bus().working().clone();
        let (lines, found, volumes, report) = describe(session.modeler(), &snapshot);
        if let Some(reason) = unsupported_in_report(&report) {
            return Ok(CaseOutcome::Skipped(format!(
                "not run on {}: {reason}",
                options.kernel.name()
            )));
        }
        let mut from_nothing = options.modeler()?;
        from_nothing.set_kinds(session.feature_types());
        let (fresh, _, _, _) = describe(&mut from_nothing, &snapshot);
        if fresh != lines {
            return Err(format!(
                "check `{label}`: building from nothing gives other names than the session \
                 (N3):\n{}",
                differences(&lines.join("\n"), &fresh.join("\n")).join("\n")
            ));
        }
        volumes_match(step, &volumes).map_err(|e| format!("check `{label}`: {e}"))?;
        counts.unverified += found.unverified;
        counts.lost += found.lost;
        text.push_str(&format!("== {label}\n"));
        for line in lines {
            text.push_str(&line);
            text.push('\n');
        }
    }
    Ok(CaseOutcome::Ran(Run { text, counts }))
}

/// Up to twenty lines that are in one text and not in the other: `-` recorded, `+` built.
fn differences(recorded: &str, built: &str) -> Vec<String> {
    let old: Vec<&str> = recorded.lines().collect();
    let new: Vec<&str> = built.lines().collect();
    let gone = old
        .iter()
        .filter(|l| !new.contains(l))
        .map(|l| format!("- {l}"));
    let come = new
        .iter()
        .filter(|l| !old.contains(l))
        .map(|l| format!("+ {l}"));
    let mut lines: Vec<String> = gone.chain(come).take(20).collect();
    if lines.is_empty() && recorded != built {
        lines.push("the same lines in another order or number".to_owned());
    }
    lines
}

/// The cases under `folder`: the folder itself if it is a case, otherwise its subfolders
/// that are. Returns the corpus folder (where the ratchet is) and the cases, sorted.
pub fn cases(folder: &Path) -> Result<(PathBuf, Vec<PathBuf>), String> {
    if folder.join(EDITS).is_file() {
        let root = folder.parent().unwrap_or(folder).to_owned();
        return Ok((root, vec![folder.to_owned()]));
    }
    let mut found: Vec<PathBuf> = std::fs::read_dir(folder)
        .map_err(|e| format!("{}: {e}", folder.display()))?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.join(EDITS).is_file())
        .collect();
    found.sort();
    if found.is_empty() {
        return Err(format!("{}: no case (no `{EDITS}`)", folder.display()));
    }
    Ok((folder.to_owned(), found))
}

/// One case on one kernel in the ratchet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Entry {
    /// The start of the SHA-256 of `edits.json`. Counts are sums over the checks of a case,
    /// so they mean something only for the script they were counted on: a changed script
    /// starts a new entry.
    edits: String,
    lost: u64,
    unverified: u64,
}

type Ratchet = BTreeMap<String, BTreeMap<String, Entry>>;

fn digest(text: &str) -> String {
    let hash = Sha256::digest(text.replace("\r\n", "\n").as_bytes());
    hash.iter().take(8).map(|b| format!("{b:02x}")).collect()
}

/// Compares what a run counted (`now`) with the ratchet's `entry`. Returns the entry to
/// write, if any. Only recording writes, and it never raises a count of an unchanged case.
fn ratchet(entry: Option<&Entry>, now: &Entry, record: bool) -> Result<Option<Entry>, String> {
    let fresh = |why: &str| {
        if record {
            Ok(Some(now.clone()))
        } else {
            Err(format!("{why}; run with --record"))
        }
    };
    let Some(entry) = entry else {
        return fresh("no entry in the ratchet");
    };
    if entry.edits != now.edits {
        return fresh("the script changed since its counts went into the ratchet");
    }
    for (what, count, limit) in [
        ("unverified names", now.unverified, entry.unverified),
        ("lost references", now.lost, entry.lost),
    ] {
        if count > limit {
            return Err(format!(
                "{what}: {count}, the ratchet allows {limit}. The ratchet only goes down \
                 (N6); if this rise is intended, edit {RATCHET} by hand and say why"
            ));
        }
    }
    if entry == now {
        Ok(None)
    } else {
        fresh("the counts are below the ratchet")
    }
}

/// The feature types a script creates, in order.
fn feature_types(steps: &[Value]) -> Vec<&str> {
    steps
        .iter()
        .filter(|step| step["command"] == "feature.create")
        .filter_map(|step| step["params"]["type"].as_str())
        .collect()
}

/// Why a case is not run on this kernel: the kernel lacks an operation one of its feature
/// types needs. `None` if the case can run, or if its script cannot be read (then running it
/// reports that).
fn skip_reason(case: &Path, options: Options) -> Option<String> {
    let text = std::fs::read_to_string(case.join(EDITS)).ok()?;
    let script: Value = serde_json::from_str(&text).ok()?;
    let types = feature_types(script.as_array()?);
    let (feature, op) = options
        .kernel
        .missing_operations(&types)
        .into_iter()
        .next()?;
    Some(format!(
        "not run on {}: the kernel has no {op:?}, which {feature} needs",
        options.kernel.name()
    ))
}

/// Runs every case under `folder` and compares it with what is recorded. With `record`,
/// lowers or adds ratchet entries and writes `names.txt` where it is missing or, on
/// OpenCASCADE only (the reference; another kernel has to agree with it), differs.
/// Returns whether everything agreed (after recording) and a JSON report.
pub fn check(folder: &Path, options: Options, record: bool) -> Result<(bool, Value), String> {
    let (root, list) = cases(folder)?;
    let ratchet_file = root.join(RATCHET);
    let mut limits: Ratchet = match std::fs::read_to_string(&ratchet_file) {
        Ok(text) => {
            serde_json::from_str(&text).map_err(|e| format!("{}: {e}", ratchet_file.display()))?
        }
        Err(_) => Ratchet::new(),
    };
    let mut limits_changed = false;
    let mut all_ok = true;
    let mut reports = Vec::new();
    for case in &list {
        let name = case_name(case);
        let mut report = Map::new();
        report.insert("case".into(), json!(name));
        let mut problems: Vec<String> = Vec::new();
        if let Some(reason) = skip_reason(case, options) {
            report.insert("ok".into(), json!(true));
            report.insert("skipped".into(), json!(reason));
            reports.push(Value::Object(report));
            continue;
        }
        match run_case_outcome(case, options) {
            Err(e) => problems.push(e),
            Ok(CaseOutcome::Skipped(reason)) => {
                report.insert("ok".into(), json!(true));
                report.insert("skipped".into(), json!(reason));
                reports.push(Value::Object(report));
                continue;
            }
            Ok(CaseOutcome::Ran(run)) => {
                report.insert("unverified".into(), json!(run.counts.unverified));
                report.insert("lost".into(), json!(run.counts.lost));
                let names = case.join(NAMES);
                let recorded = std::fs::read_to_string(&names).ok();
                if recorded.as_deref() == Some(run.text.as_str()) {
                    report.insert("names".into(), json!("as recorded"));
                } else if record && (options.kernel == KernelChoice::Occt || recorded.is_none()) {
                    std::fs::write(&names, &run.text)
                        .map_err(|e| format!("{}: {e}", names.display()))?;
                    report.insert("names".into(), json!("recorded now"));
                } else if let Some(recorded) = recorded {
                    problems.push(
                        "names differ from the recording (which is made on OpenCASCADE)".to_owned(),
                    );
                    problems.extend(differences(&recorded, &run.text));
                } else {
                    problems.push(format!("no `{NAMES}`; run with --record"));
                }
                let now = Entry {
                    edits: digest(&std::fs::read_to_string(case.join(EDITS)).unwrap_or_default()),
                    lost: run.counts.lost,
                    unverified: run.counts.unverified,
                };
                let kernel = limits.entry(options.kernel.name().to_owned()).or_default();
                match ratchet(kernel.get(&name), &now, record) {
                    Ok(Some(entry)) => {
                        kernel.insert(name.clone(), entry);
                        limits_changed = true;
                    }
                    Ok(None) => {}
                    Err(e) => problems.push(e),
                }
            }
        }
        all_ok &= problems.is_empty();
        report.insert("ok".into(), json!(problems.is_empty()));
        if !problems.is_empty() {
            report.insert("problems".into(), json!(problems));
        }
        reports.push(Value::Object(report));
    }
    if limits_changed {
        limits.retain(|_, cases| !cases.is_empty());
        let mut text = serde_json::to_string_pretty(&limits).unwrap_or_default();
        text.push('\n');
        std::fs::write(&ratchet_file, text)
            .map_err(|e| format!("{}: {e}", ratchet_file.display()))?;
    }
    let report = json!({
        "ok": all_ok,
        "kernel": options.kernel.name(),
        "renumber": options.renumber,
        "cases": reports,
    });
    Ok((all_ok, report))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(edits: &str, lost: u64, unverified: u64) -> Entry {
        Entry {
            edits: edits.to_owned(),
            lost,
            unverified,
        }
    }

    #[test]
    fn the_ratchet_only_goes_down() {
        let old = entry("a", 1, 10);
        // The same counts: nothing to do, recording or not.
        assert_eq!(ratchet(Some(&old), &old, false), Ok(None));
        assert_eq!(ratchet(Some(&old), &old, true), Ok(None));
        // More of either is refused even when recording.
        for more in [entry("a", 2, 10), entry("a", 1, 11), entry("a", 0, 11)] {
            assert!(ratchet(Some(&old), &more, false).is_err());
            assert!(ratchet(Some(&old), &more, true).is_err());
        }
        // Fewer has to be recorded, so that it cannot come back unnoticed.
        let fewer = entry("a", 1, 4);
        assert!(ratchet(Some(&old), &fewer, false).is_err());
        assert_eq!(ratchet(Some(&old), &fewer, true), Ok(Some(fewer)));
        // A new case and a changed script start an entry, when recording.
        let changed = entry("b", 3, 30);
        assert!(ratchet(None, &changed, false).is_err());
        assert!(ratchet(Some(&old), &changed, false).is_err());
        assert_eq!(ratchet(None, &changed, true), Ok(Some(changed.clone())));
        assert_eq!(ratchet(Some(&old), &changed, true), Ok(Some(changed)));
    }

    #[test]
    fn a_case_is_skipped_on_a_kernel_that_lacks_an_operation_it_uses() {
        let case = std::env::temp_dir().join(format!("corpus-skip-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&case);
        std::fs::create_dir_all(&case).expect("a temporary case folder");
        let script = r#"[{"command": "feature.create", "params": {"type": "builtin/sketch"}},
                         {"command": "feature.create", "params": {"type": "builtin/revolve"}}]"#;
        std::fs::write(case.join(EDITS), script).expect("a script");
        let mock = Options {
            kernel: KernelChoice::Mock,
            renumber: None,
        };
        let reason = skip_reason(&case, mock);
        let _ = std::fs::remove_dir_all(&case);
        let reason = reason.expect("the mock kernel has no revolve");
        assert!(reason.contains("not run on mock"), "{reason}");
        assert!(reason.contains("Revolve"), "{reason}");
        assert!(reason.contains("builtin/revolve"), "{reason}");
    }

    #[test]
    fn a_case_is_skipped_when_the_kernel_answers_unsupported_at_run_time() {
        let unsupported = json!({
            "parts": [{
                "features": [
                    {"id": "f_1", "status": "built"},
                    {
                        "id": "f_2",
                        "status": "error",
                        "message": "the kernel does not support Fillet: concave blends on revolved faces are not supported"
                    }
                ]
            }]
        });
        let reason = unsupported_in_report(&unsupported).expect("unsupported error is detected");
        assert!(reason.contains("Fillet"), "{reason}");
        assert!(reason.contains("concave blends"), "{reason}");

        // Any other feature error stays a failure, not a skip.
        let other = json!({
            "parts": [{
                "features": [{
                    "id": "f_2",
                    "status": "error",
                    "message": "Fillet failed: radius too large"
                }]
            }]
        });
        assert_eq!(unsupported_in_report(&other), None);

        // A command step that fails with an unsupported kernel error is also skipped.
        let step_unsupported = json!({
            "command": "part.import_step",
            "error": {
                "code": "rejected",
                "message": "the kernel does not support Import: not implemented"
            }
        });
        assert!(unsupported_in_step(&step_unsupported).is_some());
        let step_other = json!({
            "command": "feature.create",
            "error": {"code": "rejected", "message": "unknown feature type"}
        });
        assert_eq!(unsupported_in_step(&step_other), None);
    }

    #[test]
    fn ids_are_named_after_steps() {
        let ids = StepIds::default();
        let mut source = ids.clone();
        ids.begin(0, &json!({"command": "x", "as": "Base-Plate 1"}));
        assert_eq!(source.suffix(), "baseplate1");
        assert_eq!(source.suffix(), "baseplate1x2");
        ids.begin(3, &json!({"command": "x"}));
        assert_eq!(source.suffix(), "n4");
    }

    #[test]
    fn differences_are_listed() {
        assert_eq!(differences("a\nb\n", "a\nc\n"), vec!["- b", "+ c"]);
        assert!(differences("a\nb\n", "a\nb\n").is_empty());
        assert_eq!(differences("a\nb\n", "b\na\n").len(), 1);
    }
}
