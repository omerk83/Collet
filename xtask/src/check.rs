//! `cargo xtask check`: every check CI runs, in one command, quietly.
//!
//! Each step runs with its output captured. A passing step prints nothing; a failing step
//! prints its name and its output. The last line is a summary. The exit code is non-zero if
//! any step failed.

use std::path::{Path, PathBuf};
use std::process::Command;

/// One check: a program and its arguments, run in `dir` (or the current directory).
#[derive(Debug, Clone)]
pub struct Step {
    pub name: &'static str,
    pub program: String,
    pub args: Vec<String>,
    pub dir: Option<PathBuf>,
}

/// What a step did.
#[derive(Debug)]
pub struct Outcome {
    pub name: &'static str,
    pub ok: bool,
    pub output: String,
}

/// The steps CI runs, in CI's order. `xtask` runs itself for the repository checks, so the
/// same code answers both.
pub fn steps(cargo: &str, xtask: &str) -> Vec<Step> {
    let cargo_step = |name, args: &[&str]| Step {
        name,
        program: cargo.to_owned(),
        args: args.iter().map(|a| (*a).to_owned()).collect(),
        dir: None,
    };
    let own = |name, args: &[&str]| Step {
        name,
        program: xtask.to_owned(),
        args: args.iter().map(|a| (*a).to_owned()).collect(),
        dir: None,
    };
    vec![
        cargo_step("format", &["fmt", "--all", "--check"]),
        cargo_step(
            "clippy",
            &[
                "clippy",
                "--workspace",
                "--all-targets",
                "-q",
                "--",
                "-D",
                "warnings",
            ],
        ),
        cargo_step("test", &["test", "--workspace", "-q"]),
        own("layers", &["layers"]),
        own("links", &["links"]),
        own("licenses", &["licenses", "--check"]),
        own("guide", &["guide", "--check"]),
        own("schemas", &["schemas", "--check"]),
        own("ratchets", &["ratchets", "HEAD~1"]),
    ]
}

/// Runs one step and captures its output.
pub fn run_step(step: &Step) -> Outcome {
    let mut command = Command::new(&step.program);
    command.args(&step.args);
    if let Some(dir) = &step.dir {
        command.current_dir(dir);
    }
    match command.output() {
        Ok(out) => {
            let mut output = String::from_utf8_lossy(&out.stdout).into_owned();
            output.push_str(&String::from_utf8_lossy(&out.stderr));
            Outcome {
                name: step.name,
                ok: out.status.success(),
                output,
            }
        }
        Err(e) => Outcome {
            name: step.name,
            ok: false,
            output: format!("could not run {}: {e}", step.program),
        },
    }
}

/// The text to show for the outcomes, and whether all passed. Passing steps add nothing but
/// the summary line.
pub fn report(outcomes: &[Outcome]) -> (String, bool) {
    let mut text = String::new();
    let failed: Vec<&str> = outcomes.iter().filter(|o| !o.ok).map(|o| o.name).collect();
    for outcome in outcomes.iter().filter(|o| !o.ok) {
        text.push_str(&format!(
            "--- {} failed\n{}\n",
            outcome.name,
            outcome.output.trim_end()
        ));
    }
    if failed.is_empty() {
        text.push_str(&format!("check: all {} steps passed\n", outcomes.len()));
    } else {
        text.push_str(&format!(
            "check: {} of {} steps failed: {}\n",
            failed.len(),
            outcomes.len(),
            failed.join(", ")
        ));
    }
    (text, failed.is_empty())
}

/// Runs the steps in order and prints the report. Returns whether all passed.
pub fn run(steps: &[Step]) -> bool {
    let outcomes: Vec<Outcome> = steps.iter().map(run_step).collect();
    let (text, ok) = report(&outcomes);
    print!("{text}");
    ok
}

/// The repository root: the parent of this crate's folder.
pub fn repository_root() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/.."))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A clippy warning in a crate of its own, which the check must report as a failure.
    #[test]
    fn a_planted_clippy_warning_fails_the_lint_step() {
        let dir = std::env::temp_dir().join(format!("xtask-planted-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).expect("test fixture");
        std::fs::write(
            dir.join("Cargo.toml"),
            "[package]\nname = \"planted\"\nversion = \"0.0.0\"\nedition = \"2024\"\n",
        )
        .expect("test fixture");
        std::fs::write(
            dir.join("src/lib.rs"),
            "pub fn size(v: &Vec<u8>) -> usize {\n    v.len()\n}\n",
        )
        .expect("test fixture");
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
        let lint = Step {
            name: "clippy",
            program: cargo,
            args: ["clippy", "-q", "--", "-D", "warnings"]
                .map(str::to_owned)
                .to_vec(),
            dir: Some(dir.clone()),
        };
        let outcome = run_step(&lint);
        let (text, ok) = report(&[outcome]);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(!ok, "the planted warning must fail the step:\n{text}");
        assert!(text.contains("--- clippy failed"), "{text}");
        assert!(text.contains("1 of 1 steps failed: clippy"), "{text}");
    }

    #[test]
    fn passing_steps_print_only_the_summary() {
        let passed = Outcome {
            name: "layers",
            ok: true,
            output: "layers: ok (20 crates)\n".to_owned(),
        };
        let (text, ok) = report(&[passed]);
        assert!(ok);
        assert_eq!(text, "check: all 1 steps passed\n");
    }

    #[test]
    fn the_steps_are_ci_in_ci_order() {
        let names: Vec<&str> = steps("cargo", "xtask").iter().map(|s| s.name).collect();
        assert_eq!(
            names,
            [
                "format", "clippy", "test", "layers", "links", "licenses", "guide", "schemas",
                "ratchets"
            ]
        );
    }
}
