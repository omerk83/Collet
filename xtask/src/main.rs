//! Repository checks. Run with `cargo xtask <command>`.

mod check;
mod guest;
mod guide;
mod layers;
mod licenses;
mod links;
mod ratchets;
mod schemas;
mod site;

use std::process::{Command, ExitCode};

fn main() -> ExitCode {
    let cmd = std::env::args().nth(1).unwrap_or_default();
    if cmd == "check" {
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
        let me = std::env::current_exe().map(|p| p.display().to_string());
        return match me {
            Ok(me) if check::run(&check::steps(&cargo, &me)) => ExitCode::SUCCESS,
            Ok(_) => ExitCode::FAILURE,
            Err(e) => {
                eprintln!("could not find the xtask binary: {e}");
                ExitCode::FAILURE
            }
        };
    }
    let result = match cmd.as_str() {
        "layers" => check_layers(),
        "links" => check_links(),
        "guide" => guide::run(std::env::args().nth(2).as_deref() == Some("--check")),
        "licenses" => match std::env::args().nth(2) {
            Some(flag) if flag == "--check" => licenses::check(),
            Some(out) => licenses::run(
                std::path::Path::new(&out),
                &std::env::args()
                    .nth(3)
                    .unwrap_or_else(|| licenses::WINDOWS.to_owned()),
            ),
            None => Err("usage: cargo xtask licenses <folder> [<target>] | --check".to_owned()),
        },
        "guest" => guest::run(),
        "site" => site::run(),
        "schemas" => schemas::run(std::env::args().nth(2).as_deref() == Some("--check")),
        "ratchets" => ratchets::run(std::env::args().nth(2).as_deref().unwrap_or("HEAD")),
        _ => Err(
            "usage: cargo xtask check | layers | links | guide [--check] | schemas [--check] | ratchets [<commit>] | licenses <folder> [<target>]|--check | guest | site"
                .to_owned(),
        ),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("{msg}");
            ExitCode::FAILURE
        }
    }
}

fn check_layers() -> Result<(), String> {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
    let out = Command::new(cargo)
        .args(["metadata", "--format-version", "1", "--no-deps"])
        .output()
        .map_err(|e| format!("could not run cargo metadata: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).into_owned());
    }
    let meta: serde_json::Value =
        serde_json::from_slice(&out.stdout).map_err(|e| format!("bad cargo metadata: {e}"))?;
    let edges = layers::edges_from_metadata(&meta)?;
    let bad = layers::violations(&edges);
    if bad.is_empty() {
        println!("layers: ok ({} crates)", edges.len());
        Ok(())
    } else {
        Err(format!(
            "layers: {} violation(s)\n  {}",
            bad.len(),
            bad.join("\n  ")
        ))
    }
}

fn check_links() -> Result<(), String> {
    let docs = check::repository_root().join("docs");
    let bad = links::broken(&docs)?;
    if bad.is_empty() {
        println!("links: ok (every link under docs/ resolves)");
        Ok(())
    } else {
        Err(format!(
            "links: {} broken\n  {}",
            bad.len(),
            bad.join("\n  ")
        ))
    }
}
