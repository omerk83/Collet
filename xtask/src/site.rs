//! The documentation site: the manual and the tutorials, built with mdBook into
//! `target/site/`. Only the pages listed here are staged, so nothing else under `docs/` can
//! end up in it. It builds files on this computer and publishes nothing.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::check::repository_root;
use crate::links::targets;

/// Folders of `docs/` that go into the site whole.
const FOLDERS: [&str; 2] = ["manual", "tutorials"];
/// Single files of `docs/` that the manual links to.
const REFERENCE: [(&str, &str); 4] = [
    ("Building from source", "building.md"),
    ("The MCP server", "mcp.md"),
    ("Writing tools", "writing-tools.md"),
    ("Local models", "local-models.md"),
];

pub fn run() -> Result<(), String> {
    let root = repository_root();
    let docs = root.join("docs");
    let staged = root.join("target/site-src");
    let out = root.join("target/site");
    if staged.exists() {
        fs::remove_dir_all(&staged).map_err(|e| format!("{}: {e}", staged.display()))?;
    }
    let src = staged.join("src");

    let mut files: Vec<PathBuf> = REFERENCE.iter().map(|(_, f)| PathBuf::from(f)).collect();
    for folder in FOLDERS {
        walk(&docs, Path::new(folder), &mut files)?;
    }
    for file in &files {
        let to = src.join(file);
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        let from = docs.join(file);
        if file.extension().is_some_and(|e| e == "md") {
            let text = read(&from)?;
            write(&to, &without_outside_links(&text, file, &files))?;
        } else {
            fs::copy(&from, &to).map_err(|e| format!("{}: {e}", from.display()))?;
        }
    }

    write(&src.join("SUMMARY.md"), &summary(&docs)?)?;
    write(
        &src.join("index.md"),
        "# Collet\n\nParametric CAD with a built-in AI agent.\n\n\
         - [Tutorials](tutorials/README.md): learn it by making things\n\
         - [User manual](manual/README.md): every feature\n\
         - [Sample gallery](tutorials/gallery.md)\n",
    )?;
    write(
        &staged.join("book.toml"),
        "[book]\ntitle = \"Collet\"\nlanguage = \"en\"\nsrc = \"src\"\n",
    )?;

    let status = Command::new("mdbook")
        .arg("build")
        .arg(&staged)
        .arg("--dest-dir")
        .arg(&out)
        .status()
        .map_err(|e| format!("could not run mdbook ({e}); `cargo install mdbook --locked`"))?;
    if !status.success() {
        return Err("mdbook failed".to_owned());
    }
    println!("site: {}", out.join("index.html").display());
    Ok(())
}

fn read(path: &Path) -> Result<String, String> {
    fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

/// Every file under `docs/<folder>`, as paths relative to `docs/`.
fn walk(docs: &Path, folder: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    let at = docs.join(folder);
    let entries = fs::read_dir(&at).map_err(|e| format!("{}: {e}", at.display()))?;
    for entry in entries.filter_map(Result::ok) {
        let path = folder.join(entry.file_name());
        if entry.path().is_dir() {
            walk(docs, &path, out)?;
        } else {
            out.push(path);
        }
    }
    out.sort();
    Ok(())
}

/// `relative` (a link target) as seen from `from`, both relative to `docs/`. `None` if it
/// leaves `docs/`.
fn resolve(from: &Path, relative: &str) -> Option<PathBuf> {
    let mut path = from.parent()?.to_path_buf();
    for part in relative.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if !path.pop() {
                    return None;
                }
            }
            name => path.push(name),
        }
    }
    Some(path)
}

/// Turns links to pages that are not in the site into their plain text.
fn without_outside_links(text: &str, from: &Path, staged: &[PathBuf]) -> String {
    let mut out = text.to_owned();
    for target in targets(text) {
        let file = target.split('#').next().unwrap_or_default();
        let kept = file.is_empty()
            || file.contains("://")
            || resolve(from, file).is_some_and(|p| staged.contains(&p));
        if !kept {
            out = unlink(&out, &target);
        }
    }
    out
}

/// Replaces each `[words](target)` with `words`.
fn unlink(text: &str, target: &str) -> String {
    let mut out = text.to_owned();
    let end = format!("]({target})");
    while let Some(close) = out.find(&end) {
        let Some(open) = out[..close].rfind('[') else {
            break;
        };
        let words = out[open + 1..close].to_owned();
        out.replace_range(open..close + end.len(), &words);
    }
    out
}

/// The table of contents: the order is that of the lists in the two `README.md` files.
fn summary(docs: &Path) -> Result<String, String> {
    let mut out = String::from("# Summary\n\n[Collet](index.md)\n");
    for (title, folder) in [("Tutorials", "tutorials"), ("Manual", "manual")] {
        let index = read(&docs.join(folder).join("README.md"))?;
        out.push_str(&format!(
            "\n# {title}\n\n- [Contents]({folder}/README.md)\n"
        ));
        for (name, file) in listed(&index) {
            out.push_str(&format!("- [{name}]({folder}/{file})\n"));
        }
    }
    out.push_str("\n# Reference\n\n");
    for (name, file) in REFERENCE {
        out.push_str(&format!("- [{name}]({file})\n"));
    }
    Ok(out)
}

/// The `1. [Name](file.md)` lines of a contents page.
fn listed(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|line| {
            let (number, rest) = line.split_once(". [")?;
            number.parse::<u32>().ok()?;
            let (name, rest) = rest.split_once("](")?;
            let (file, _) = rest.split_once(')')?;
            Some((name.to_owned(), file.to_owned()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_that_leave_the_site_become_text() {
        let staged = [PathBuf::from("mcp.md"), PathBuf::from("manual/a.md")];
        let text =
            "See [the server](../mcp.md) and [the plan](../plan/x.md#y), [web](https://x.y).";
        assert_eq!(
            without_outside_links(text, Path::new("manual/a.md"), &staged),
            "See [the server](../mcp.md) and the plan, [web](https://x.y)."
        );
    }

    #[test]
    fn contents_come_from_the_numbered_list() {
        let text =
            "## Chapters\n\n1. [One](one.md): x\n2. [Two](two.md) (after 0.2.0)\n- [no](n.md)\n";
        assert_eq!(
            listed(text),
            [
                ("One".to_owned(), "one.md".to_owned()),
                ("Two".to_owned(), "two.md".to_owned())
            ]
        );
    }
}
