//! Publishes the JSON Schemas of the file format into `schemas/`.
//!
//! `cargo xtask schemas` rewrites them; `cargo xtask schemas --check` fails if a committed
//! schema differs from what the code produces, so a format change cannot go unnoticed.

use std::path::{Path, PathBuf};

fn folder() -> PathBuf {
    // xtask lives one level below the repository root.
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("schemas")
}

/// Writes or checks the schema files.
pub fn run(check: bool) -> Result<(), String> {
    let folder = folder();
    let mut stale = Vec::new();
    for (name, schema) in collet_doc::schemas() {
        let path = folder.join(format!("{name}.schema.json"));
        let mut text = serde_json::to_string_pretty(&schema).map_err(|e| e.to_string())?;
        text.push('\n');
        let current = std::fs::read_to_string(&path)
            .unwrap_or_default()
            .replace("\r\n", "\n");
        if current == text {
            continue;
        }
        if check {
            stale.push(format!("schemas/{name}.schema.json"));
        } else {
            std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
            std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
            println!("schemas: wrote schemas/{name}.schema.json");
        }
    }
    if stale.is_empty() {
        println!("schemas: ok");
        Ok(())
    } else {
        Err(format!(
            "schemas: out of date, run `cargo xtask schemas`\n  {}",
            stale.join("\n  ")
        ))
    }
}
