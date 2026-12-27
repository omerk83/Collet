//! The engineer loop (Block 6, 16-3): after the model says it is done, its work is checked,
//! and what fails is sent back to it until everything passes or it stops getting anywhere.
//!
//! The checks are the ones the document holds: every feature builds, and every requirement
//! of every part (mass, volume, body count, the print numbers) is met by the rebuild. In an
//! assembly, interference and a mate that does not hold count too
//! ([`crate::assembly::findings`]). The
//! model cannot pass by changing the question: a requirement that was there and is now gone or
//! different is itself a failed check. Print time and filament need the slicer's estimate, so
//! a requirement on them with no number is reported as not checked rather than sent back.

use std::collections::BTreeMap;

use collet_doc::{Project, Requirement};
use serde_json::Value;

use crate::assembly::Finding;

/// The most times failures are sent back in one request.
pub const MAX_ROUNDS: usize = 5;

/// What the checks found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Checks {
    /// What fails, one line each.
    pub failing: Vec<String>,
    /// Requirements with no number to judge (no slicer estimate).
    pub unchecked: Vec<String>,
}

impl Checks {
    /// The checks in a sentence, for the person.
    pub fn summary(&self) -> String {
        let mut words = if self.failing.is_empty() {
            "Every check passes.".to_owned()
        } else {
            format!("Still failing: {}.", self.failing.join("; "))
        };
        if !self.unchecked.is_empty() {
            words.push_str(&format!(" Not checked: {}.", self.unchecked.join("; ")));
        }
        words
    }
}

/// What to do after the model stopped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// Everything that can be checked passes.
    Passed(Checks),
    /// Send this back to the model.
    Retry(String),
    /// Something fails and another round is not worth it.
    GaveUp(Checks),
}

/// The loop's memory over one request.
#[derive(Debug, Clone, Default)]
pub struct Engineer {
    /// Each part's requirements as first seen, by part and requirement id.
    wanted: BTreeMap<(String, String), Requirement>,
    rounds: usize,
    last: Vec<String>,
    /// What failed before the model touched anything, where that is not its job.
    known: Vec<String>,
    /// What is wrong with the assemblies now.
    assembly: Vec<Finding>,
    /// Keys of the findings that were there before the model touched anything.
    known_findings: Vec<String>,
}

impl Engineer {
    /// For a request on `project` as it is before the model changes it.
    pub fn new(project: &Project) -> Engineer {
        let mut engineer = Engineer::default();
        engineer.note(project);
        engineer
    }

    /// Leaves out of every later check what already fails in `project`, whose rebuild report
    /// is `report` (a design concept is not asked to repair the model it starts from).
    pub fn ignore_failures_of(&mut self, project: &Project, report: &Value) {
        self.known = self.checks(project, report).failing;
    }

    /// Leaves these findings (by key) out of every check: the person's assembly was like
    /// that before the request.
    pub fn ignore_findings(&mut self, findings: Vec<Finding>) {
        self.known_findings = findings.into_iter().map(|f| f.key).collect();
    }

    /// What is wrong with the assemblies now, for the next check.
    pub fn see_assemblies(&mut self, findings: Vec<Finding>) {
        self.assembly = findings;
    }

    /// Remembers the requirements not seen before (the model writes some itself).
    fn note(&mut self, project: &Project) {
        for part in project.parts() {
            for r in &part.requirements {
                self.wanted
                    .entry((part.id.to_string(), r.id.to_string()))
                    .or_insert_with(|| r.clone());
            }
        }
    }

    /// The checks of `project`, whose rebuild report is `report`.
    pub fn checks(&mut self, project: &Project, report: &Value) -> Checks {
        self.note(project);
        let mut checks = Checks::default();
        for ((part_id, id), wanted) in &self.wanted {
            let now = project
                .parts()
                .filter(|p| p.id.to_string() == *part_id)
                .flat_map(|p| &p.requirements)
                .find(|r| r.id.to_string() == *id);
            let same = now.is_some_and(|r| {
                r.kind == wanted.kind && r.limit == wanted.limit && r.density == wanted.density
            });
            if !same {
                checks.failing.push(format!(
                    "the requirement \"{}\" ({} {}) was removed or changed: put it back",
                    wanted.name, wanted.kind, wanted.limit
                ));
            }
        }
        let empty = Vec::new();
        for part in report["parts"].as_array().unwrap_or(&empty) {
            let name = part["name"].as_str().unwrap_or("?");
            let mut broken = false;
            for f in part["features"].as_array().unwrap_or(&empty) {
                if f["status"] == "error" {
                    broken = true;
                    checks.failing.push(format!(
                        "{name}: feature \"{}\" does not build: {}",
                        f["name"].as_str().unwrap_or("?"),
                        f["message"].as_str().unwrap_or("no message")
                    ));
                }
            }
            for r in part["requirements"].as_array().unwrap_or(&empty) {
                if r["passed"] == true {
                    continue;
                }
                let title = r["name"].as_str().unwrap_or("?");
                let kind = r["kind"].as_str().unwrap_or("?");
                let line = format!("{name}: \"{title}\" ({kind} {})", r["limit"]);
                match r["measured"].as_f64() {
                    Some(m) => checks.failing.push(format!("{line}, measured {m:.3}")),
                    None if matches!(kind, "print_time_below" | "filament_below") => {
                        checks.unchecked.push(line);
                    }
                    // A broken feature already says why there is no number.
                    None if broken => {}
                    None => checks.failing.push(format!("{line}, not measured")),
                }
            }
        }
        checks.failing.retain(|f| !self.known.contains(f));
        checks.failing.extend(
            self.assembly
                .iter()
                .filter(|f| !self.known_findings.contains(&f.key))
                .map(|f| f.line.clone()),
        );
        checks
    }

    /// Judges the model's work. Gives up after [`MAX_ROUNDS`], or when a round changed
    /// nothing about what fails.
    pub fn judge(&mut self, project: &Project, report: &Value) -> Verdict {
        let checks = self.checks(project, report);
        if checks.failing.is_empty() {
            return Verdict::Passed(checks);
        }
        if self.rounds >= MAX_ROUNDS || checks.failing == self.last {
            return Verdict::GaveUp(checks);
        }
        self.rounds += 1;
        self.last.clone_from(&checks.failing);
        let overlap = if self.assembly.iter().any(|f| f.key.starts_with("overlap ")) {
            " Keep an overlap only if the person asked for it, such as a press fit, and say so."
        } else {
            ""
        };
        Verdict::Retry(format!(
            "The work was checked and is not done yet:\n- {}\nChange the design (parameters, \
             features, mates or positions) until every check passes, then call `rebuild`. Do not edit or delete a \
             requirement to make it pass.{overlap}",
            checks.failing.join("\n- ")
        ))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn report(measured: Value, passed: bool) -> Value {
        json!({"parts": [{"name": "Plate", "features": [], "requirements": [
            {"name": "Light", "kind": "mass_below", "limit": 20.0,
             "measured": measured, "passed": passed}]}]})
    }

    #[test]
    fn a_failure_goes_back_until_it_passes() {
        let mut engineer = Engineer::default();
        let project = Project::new("p");
        let Verdict::Retry(words) = engineer.judge(&project, &report(json!(25.0), false)) else {
            panic!("retries");
        };
        assert!(words.contains("measured 25.000"), "{words}");
        assert_eq!(
            engineer.judge(&project, &report(json!(19.0), true)),
            Verdict::Passed(Checks::default())
        );
    }

    #[test]
    fn no_progress_and_too_many_rounds_give_up() {
        let project = Project::new("p");
        let mut same = Engineer::default();
        same.judge(&project, &report(json!(25.0), false));
        assert!(matches!(
            same.judge(&project, &report(json!(25.0), false)),
            Verdict::GaveUp(_)
        ));
        let mut slow = Engineer::default();
        for n in 0..MAX_ROUNDS {
            let verdict = slow.judge(&project, &report(json!(100 - n), false));
            assert!(matches!(verdict, Verdict::Retry(_)), "round {n}");
        }
        assert!(matches!(
            slow.judge(&project, &report(json!(50.0), false)),
            Verdict::GaveUp(_)
        ));
    }

    #[test]
    fn a_print_time_with_no_slicer_is_not_checked() {
        let report = json!({"parts": [{"name": "Plate", "features": [], "requirements": [
            {"name": "Quick", "kind": "print_time_below", "limit": 60.0,
             "measured": null, "passed": false}]}]});
        let verdict = Engineer::default().judge(&Project::new("p"), &report);
        let Verdict::Passed(checks) = verdict else {
            panic!("{verdict:?}");
        };
        assert!(checks.summary().contains("Not checked"));
    }
}
