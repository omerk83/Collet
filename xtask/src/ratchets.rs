//! Ratchets: recorded counts that may only go down.
//!
//! `corpus/ratchet.json` (written by `collet-cli corpus --record`) holds, per kernel and
//! naming case, how many names are unverified and how many references are lost (invariant
//! N6). `collet-cli corpus` holds a run to that file; this check holds the file to its own
//! past: against another commit, no count of a case whose script is unchanged may be higher.
//!
//! `bench/agent/score.json` (written by `collet-cli bench --record`) is the opposite kind: the
//! agent benchmark's score of the recorded replays, which may only go up.

use std::collections::BTreeMap;
use std::process::Command;

use serde_json::Value;

/// The file, from the repository root.
pub const FILE: &str = "corpus/ratchet.json";

type Counts = BTreeMap<(String, String), (String, BTreeMap<String, u64>)>;

/// `(kernel, case) -> (script digest, counts)`.
fn read(text: &str) -> Result<Counts, String> {
    let json: Value = serde_json::from_str(text).map_err(|e| format!("{FILE}: {e}"))?;
    let mut out = Counts::new();
    for (kernel, cases) in json.as_object().into_iter().flatten() {
        for (case, entry) in cases.as_object().into_iter().flatten() {
            let edits = entry["edits"].as_str().unwrap_or_default().to_owned();
            let counts = entry
                .as_object()
                .into_iter()
                .flatten()
                .filter_map(|(k, v)| Some((k.clone(), v.as_u64()?)))
                .collect();
            out.insert((kernel.clone(), case.clone()), (edits, counts));
        }
    }
    Ok(out)
}

/// The counts that are higher in `new` than in `old` for the same script.
pub fn rises(old: &str, new: &str) -> Result<Vec<String>, String> {
    let (old, new) = (read(old)?, read(new)?);
    let mut found = Vec::new();
    for ((kernel, case), (edits, before)) in &old {
        let Some((now_edits, now)) = new.get(&(kernel.clone(), case.clone())) else {
            continue;
        };
        if now_edits != edits {
            continue;
        }
        for (what, limit) in before {
            let count = now.get(what).copied().unwrap_or(0);
            if count > *limit {
                found.push(format!("{kernel}/{case}: {what} {limit} -> {count}"));
            }
        }
    }
    Ok(found)
}

/// The agent benchmark's stored score.
pub const BENCH_FILE: &str = "bench/agent/score.json";

/// The scores that are lower in `new` than in `old`: the total and each task present in both.
pub fn falls(old: &str, new: &str) -> Result<Vec<String>, String> {
    let read = |text: &str| -> Result<(u64, BTreeMap<String, u64>), String> {
        let json: Value = serde_json::from_str(text).map_err(|e| format!("{BENCH_FILE}: {e}"))?;
        let tasks = json["replay"]["tasks"]
            .as_object()
            .into_iter()
            .flatten()
            .filter_map(|(k, v)| Some((k.clone(), v.as_u64()?)))
            .collect();
        Ok((json["replay"]["total"].as_u64().unwrap_or(0), tasks))
    };
    let ((old_total, old_tasks), (new_total, new_tasks)) = (read(old)?, read(new)?);
    let mut found = Vec::new();
    if new_total < old_total {
        found.push(format!("total {old_total} -> {new_total}"));
    }
    for (id, before) in old_tasks {
        if let Some(now) = new_tasks.get(&id)
            && *now < before
        {
            found.push(format!("{id}: {before} -> {now}"));
        }
    }
    Ok(found)
}

/// `file` at git revision `against`: `None` if it did not exist there.
fn at(against: &str, file: &str) -> Result<Option<String>, String> {
    let out = Command::new("git")
        .args(["show", &format!("{against}:{file}")])
        .output()
        .map_err(|e| format!("could not run git: {e}"))?;
    Ok(out
        .status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned()))
}

/// Compares the files in the working tree with the files at git revision `against`.
pub fn run(against: &str) -> Result<(), String> {
    let known = Command::new("git")
        .args([
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("{against}^{{commit}}"),
        ])
        .output()
        .map_err(|e| format!("could not run git: {e}"))?;
    if !known.status.success() {
        return Err(format!(
            "ratchets: there is no commit `{against}` here to compare with"
        ));
    }
    let mut problems = Vec::new();
    let new = std::fs::read_to_string(FILE).map_err(|e| format!("{FILE}: {e}"))?;
    match at(against, FILE)? {
        None => println!("ratchets: ok ({FILE} is new since {against})"),
        Some(old) => {
            let rises = rises(&old, &new)?;
            if !rises.is_empty() {
                problems.push(format!(
                    "ratchets: {FILE} went up since {against} (invariant N6: it only goes down)\n  {}",
                    rises.join("\n  ")
                ));
            }
        }
    }
    let new = std::fs::read_to_string(BENCH_FILE).map_err(|e| format!("{BENCH_FILE}: {e}"))?;
    match at(against, BENCH_FILE)? {
        None => println!("ratchets: ok ({BENCH_FILE} is new since {against})"),
        Some(old) => {
            let falls = falls(&old, &new)?;
            if !falls.is_empty() {
                problems.push(format!(
                    "ratchets: {BENCH_FILE} went down since {against} (the benchmark score only goes up)\n  {}",
                    falls.join("\n  ")
                ));
            }
        }
    }
    if problems.is_empty() {
        println!("ratchets: ok (against {against})");
        Ok(())
    } else {
        Err(problems.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::{falls, rises};

    const OLD: &str = r#"{"occt": {"plate": {"edits": "a", "lost": 0, "unverified": 2}},
        "solidcore": {"plate": {"edits": "a", "lost": 0, "unverified": 100}}}"#;

    #[test]
    fn only_down() {
        assert_eq!(rises(OLD, OLD), Ok(vec![]));
        let lower = OLD.replace("100", "40");
        assert_eq!(rises(OLD, &lower), Ok(vec![]));
        let higher = OLD.replace("\"unverified\": 2", "\"unverified\": 3");
        assert_eq!(
            rises(OLD, &higher),
            Ok(vec!["occt/plate: unverified 2 -> 3".to_owned()])
        );
        // A changed script and a new case start over; a removed case is not a rise.
        let changed = higher.replace(
            "\"edits\": \"a\", \"lost\": 0, \"unverified\": 3",
            "\"edits\": \"b\", \"lost\": 9, \"unverified\": 3",
        );
        assert_eq!(rises(OLD, &changed), Ok(vec![]));
        assert_eq!(rises("{}", OLD), Ok(vec![]));
        assert_eq!(rises(OLD, "{}"), Ok(vec![]));
        assert!(rises(OLD, "not json").is_err());
    }

    #[test]
    fn only_up() {
        let old = r#"{"replay": {"total": 900, "tasks": {"a": 1000, "b": 800}}}"#;
        assert_eq!(falls(old, old), Ok(vec![]));
        let lower = r#"{"replay": {"total": 700, "tasks": {"a": 1000, "b": 400, "c": 0}}}"#;
        assert_eq!(
            falls(old, lower),
            Ok(vec![
                "total 900 -> 700".to_owned(),
                "b: 800 -> 400".to_owned()
            ])
        );
        let higher = r#"{"replay": {"total": 1000, "tasks": {"a": 1000, "b": 1000}}}"#;
        assert_eq!(falls(old, higher), Ok(vec![]));
        assert!(falls(old, "nope").is_err());
    }
}
