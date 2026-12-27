//! `cargo xtask licenses <folder>`: copies the licence texts of every crate linked into the
//! shipped Windows programs, so a release carries the notices its dependencies ask for.
//! `cargo xtask licenses --check` fails on a dependency whose licence is not on the allow-list.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

use crate::check::repository_root;

/// The workspace packages whose programs a release ships.
const SHIPPED: [&str; 5] = [
    "collet-app",
    "collet-cli",
    "collet-mcp",
    "collet-pilot",
    "collet-plugin-host",
];
/// The target of a run that names none.
pub const WINDOWS: &str = "x86_64-pc-windows-msvc";
/// The script engine's WebAssembly module is built apart from the workspace and is inside the
/// programs, so its crates count too.
const GUEST_MANIFEST: &str = "crates/collet-script/guest/Cargo.toml";
const GUEST: [&str; 1] = ["collet-script-guest"];
const GUEST_TARGET: &str = "wasm32-wasip1";
/// The C library linked into the module, which is not a crate.
const WASI_LIBC: &str = "crates/collet-script/licenses/wasi-libc";

/// Licences a dependency may have. A new one is a decision: record it in
/// `THIRD_PARTY_LICENSES.md` before adding it here.
const ALLOWED: [&str; 14] = [
    "0BSD",
    "Apache-2.0",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "BSL-1.0",
    "CC0-1.0",
    "CDLA-Permissive-2.0",
    "ISC",
    "MIT",
    "MIT-0",
    "Unicode-3.0",
    "Unlicense",
    "Zlib",
    // Fonts inside egui's `epaint_default_fonts`.
    "OFL-1.1",
];

/// Crates allowed a licence that no other crate may have.
const EXCEPTIONS: [(&str, &str); 2] = [
    ("colored", "MPL-2.0"),
    ("epaint_default_fonts", "Ubuntu-font-1.0"),
];

/// Writes the licence texts and `INDEX.txt` into `out`.
pub fn run(out: &Path, target: &str) -> Result<(), String> {
    let io = |path: &Path, e: std::io::Error| format!("{}: {e}", path.display());
    fs::create_dir_all(out).map_err(|e| io(out, e))?;

    let mut index = BTreeMap::new();
    let mut without = BTreeSet::new();
    let programs = metadata(&["--filter-platform", target])?;
    let module = metadata(&[
        "--manifest-path",
        GUEST_MANIFEST,
        "--filter-platform",
        GUEST_TARGET,
    ])?;
    for (meta, roots) in [(&programs, &SHIPPED[..]), (&module, &GUEST[..])] {
        let ids = linked(meta, roots)?;
        for package in meta["packages"].as_array().ok_or("no packages")? {
            // A package without a source is one of ours.
            if !ids.contains(text(package, "id")) || package["source"].is_null() {
                continue;
            }
            let name = format!("{}-{}", text(package, "name"), text(package, "version"));
            let root = Path::new(text(package, "manifest_path"))
                .parent()
                .ok_or("manifest without a folder")?;
            let mut files = Vec::new();
            find(root, 3, &mut files).map_err(|e| io(root, e))?;
            if files.is_empty() {
                without.insert(name.clone());
            } else {
                copy(&files, root, &out.join(&name))?;
            }
            let authors: Vec<&str> = package["authors"]
                .as_array()
                .map(|a| a.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            let note = if files.is_empty() {
                "  (no licence file in the crate; see the standard text)"
            } else {
                ""
            };
            index.insert(
                name,
                format!("{}  {}{note}", text(package, "license"), authors.join(", ")),
            );
        }
    }

    let libc = repository_root().join(WASI_LIBC);
    let mut files = Vec::new();
    find(&libc, 0, &mut files).map_err(|e| io(&libc, e))?;
    copy(&files, &libc, &out.join("wasi-libc"))?;
    index.insert(
        "wasi-libc".to_owned(),
        "Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT, with BSD-2-Clause and MIT parts  \
         (in the script engine's module)"
            .to_owned(),
    );

    let apache = repository_root().join("LICENSE");
    fs::copy(&apache, out.join("Apache-2.0.txt")).map_err(|e| io(&apache, e))?;
    let mit = out.join("MIT.txt");
    fs::write(&mit, MIT).map_err(|e| io(&mit, e))?;
    let mut listing = String::from(
        "Third-party Rust crates linked into Collet: name-version, licence, authors.\n\
         Each folder holds the licence files that crate publishes. Apache-2.0.txt and MIT.txt\n\
         are the standard texts for crates that publish none.\n\n",
    );
    for (name, line) in &index {
        listing.push_str(&format!("{name}  {line}\n"));
    }
    let path = out.join("INDEX.txt");
    fs::write(&path, listing).map_err(|e| io(&path, e))?;
    println!(
        "licenses: {} entries, {} without a licence file",
        index.len(),
        without.len()
    );
    Ok(())
}

/// Checks every dependency in both lock files, on any platform and feature, against the
/// allow-list.
pub fn check() -> Result<(), String> {
    let workspace = metadata(&["--all-features"])?;
    let module = metadata(&["--manifest-path", GUEST_MANIFEST])?;
    let mut seen = BTreeSet::new();
    let mut refused = Vec::new();
    for meta in [&workspace, &module] {
        for package in meta["packages"].as_array().ok_or("no packages")? {
            if package["source"].is_null() || !seen.insert(text(package, "id")) {
                continue;
            }
            let name = text(package, "name");
            let licence = text(package, "license");
            let allowed = |id: &str| ALLOWED.contains(&id) || EXCEPTIONS.contains(&(name, id));
            if !permitted(licence, &allowed) {
                refused.push(format!(
                    "  {name} {}: {}",
                    text(package, "version"),
                    if licence.is_empty() {
                        "no licence expression"
                    } else {
                        licence
                    }
                ));
            }
        }
    }
    if !refused.is_empty() {
        return Err(format!(
            "licences not on the allow-list (xtask/src/licenses.rs):\n{}",
            refused.join("\n")
        ));
    }
    println!("licenses: ok ({} dependencies)", seen.len());
    Ok(())
}

/// `cargo metadata` of the workspace, or of the manifest `args` name.
fn metadata(args: &[&str]) -> Result<Value, String> {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
    let output = Command::new(cargo)
        .current_dir(repository_root())
        .args(["metadata", "--format-version", "1", "--locked"])
        .args(args)
        .output()
        .map_err(|e| format!("could not run cargo metadata: {e}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned());
    }
    serde_json::from_slice(&output.stdout).map_err(|e| format!("bad cargo metadata: {e}"))
}

/// Copies `files`, found under `root`, into `folder`.
fn copy(files: &[PathBuf], root: &Path, folder: &Path) -> Result<(), String> {
    let io = |path: &Path, e: std::io::Error| format!("{}: {e}", path.display());
    fs::create_dir_all(folder).map_err(|e| io(folder, e))?;
    for file in files {
        let relative = file.strip_prefix(root).unwrap_or(file);
        let flat = relative.to_string_lossy().replace(['/', '\\'], "_");
        fs::copy(file, folder.join(flat)).map_err(|e| io(file, e))?;
    }
    Ok(())
}

/// Whether an SPDX expression can be met with allowed licences: one side of an `OR` (or of the
/// old `/`), both sides of an `AND`. The only `WITH` exception accepted is LLVM's.
fn permitted(expression: &str, allowed: &dyn Fn(&str) -> bool) -> bool {
    let spaced = expression
        .replace('(', " ( ")
        .replace(')', " ) ")
        .replace('/', " OR ");
    let tokens: Vec<&str> = spaced.split_whitespace().collect();
    let mut at = 0;
    any_of(&tokens, &mut at, allowed) == Some(true) && at == tokens.len()
}

fn any_of(tokens: &[&str], at: &mut usize, allowed: &dyn Fn(&str) -> bool) -> Option<bool> {
    let mut result = all_of(tokens, at, allowed)?;
    while tokens.get(*at) == Some(&"OR") {
        *at += 1;
        result |= all_of(tokens, at, allowed)?;
    }
    Some(result)
}

fn all_of(tokens: &[&str], at: &mut usize, allowed: &dyn Fn(&str) -> bool) -> Option<bool> {
    let mut result = one(tokens, at, allowed)?;
    while tokens.get(*at) == Some(&"AND") {
        *at += 1;
        result &= one(tokens, at, allowed)?;
    }
    Some(result)
}

fn one(tokens: &[&str], at: &mut usize, allowed: &dyn Fn(&str) -> bool) -> Option<bool> {
    let token = *tokens.get(*at)?;
    *at += 1;
    if token == "(" {
        let inner = any_of(tokens, at, allowed)?;
        let closed = tokens.get(*at) == Some(&")");
        *at += 1;
        return closed.then_some(inner);
    }
    let mut result = allowed(token);
    if tokens.get(*at) == Some(&"WITH") {
        result &= tokens.get(*at + 1) == Some(&"LLVM-exception");
        *at += 2;
    }
    Some(result)
}

/// The ids of every package reachable from `roots` (packages of ours) through normal
/// dependencies.
fn linked<'a>(meta: &'a Value, roots: &[&str]) -> Result<BTreeSet<&'a str>, String> {
    let packages = meta["packages"].as_array().ok_or("no packages")?;
    let nodes: BTreeMap<&str, &Value> = meta["resolve"]["nodes"]
        .as_array()
        .ok_or("no dependency graph")?
        .iter()
        .map(|n| (text(n, "id"), n))
        .collect();
    let mut queue: Vec<&str> = packages
        .iter()
        .filter(|p| p["source"].is_null() && roots.contains(&text(p, "name")))
        .map(|p| text(p, "id"))
        .collect();
    let mut seen = BTreeSet::new();
    while let Some(id) = queue.pop() {
        if !seen.insert(id) {
            continue;
        }
        let deps = nodes.get(id).and_then(|n| n["deps"].as_array());
        for dep in deps.into_iter().flatten() {
            let normal = dep["dep_kinds"]
                .as_array()
                .is_some_and(|k| k.iter().any(|k| k["kind"].is_null()));
            if normal {
                queue.push(text(dep, "pkg"));
            }
        }
    }
    Ok(seen)
}

/// Licence files in `folder`, looking `depth` folders down (vendored C sources keep theirs
/// below the crate's root).
fn find(folder: &Path, depth: u32, found: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            // libgit2's mingw headers for HTTPS, which Collet builds without.
            if depth > 0 && entry.file_name() != "winhttp" {
                find(&path, depth - 1, found)?;
            }
        } else if is_licence(&entry.file_name().to_string_lossy()) || is_font_notice(&path) {
            found.push(path);
        }
    }
    Ok(())
}

fn is_licence(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    let source = [".RS", ".C", ".H", ".TOML", ".JSON", ".SH", ".PY"];
    !source.iter().any(|s| upper.ends_with(s))
        && [
            "LICENSE",
            "LICENCE",
            "COPYING",
            "COPYRIGHT",
            "NOTICE",
            "UNLICENSE",
            "OFL",
            "UFL",
        ]
        .iter()
        .any(|start| upper.starts_with(start))
}

/// The text files beside bundled fonts are their licences, whatever they are called.
fn is_font_notice(path: &Path) -> bool {
    path.extension().is_some_and(|e| e == "txt")
        && path
            .parent()
            .and_then(Path::file_name)
            .is_some_and(|folder| folder == "fonts")
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

const MIT: &str = "MIT License

Copyright (c) the authors named for each crate in INDEX.txt

Permission is hereby granted, free of charge, to any person obtaining a copy of this software
and associated documentation files (the \"Software\"), to deal in the Software without
restriction, including without limitation the rights to use, copy, modify, merge, publish,
distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the
Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or
substantial portions of the Software.

THE SOFTWARE IS PROVIDED \"AS IS\", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING
BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND
NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM,
DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
";

#[cfg(test)]
mod tests {
    use super::{is_licence, permitted};

    #[test]
    fn licence_expressions() {
        let allowed = |id: &str| id == "MIT" || id == "Apache-2.0";
        for yes in [
            "MIT",
            "MIT/Apache-2.0",
            "GPL-2.0-only OR Apache-2.0",
            "Apache-2.0 WITH LLVM-exception",
            "(MIT OR GPL-3.0) AND Apache-2.0",
        ] {
            assert!(permitted(yes, &allowed), "{yes}");
        }
        for no in [
            "",
            "GPL-3.0",
            "MIT AND GPL-3.0",
            "(MIT OR Apache-2.0) AND AGPL-3.0",
            "Apache-2.0 WITH Classpath-exception-2.0",
            "(MIT",
        ] {
            assert!(!permitted(no, &allowed), "{no}");
        }
    }

    #[test]
    fn licence_file_names() {
        for yes in [
            "LICENSE",
            "LICENSE-MIT",
            "licence.txt",
            "COPYING",
            "NOTICE.md",
        ] {
            assert!(is_licence(yes), "{yes}");
        }
        for no in ["license.rs", "lib.rs", "README.md", "copying.c"] {
            assert!(!is_licence(no), "{no}");
        }
    }
}
