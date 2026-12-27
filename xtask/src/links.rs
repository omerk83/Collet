//! Links in the Markdown under a folder resolve: relative paths name a file that exists, and
//! `#anchors` name a heading of the file they point into (GitHub's slugs).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// Every Markdown file under `root`, sorted.
fn markdown_files(root: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(root)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            markdown_files(&path, out)?;
        } else if path.extension().is_some_and(|e| e == "md") {
            out.push(path);
        }
    }
    Ok(())
}

/// The anchor GitHub gives a heading: lowercase, punctuation dropped, spaces to hyphens.
pub fn slug(heading: &str) -> String {
    heading
        .trim()
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == ' ' || *c == '-' || *c == '_')
        .map(|c| if c == ' ' { '-' } else { c })
        .collect()
}

/// The anchors of the headings in a Markdown text (outside code fences).
pub fn anchors(text: &str) -> BTreeSet<String> {
    let mut fenced = false;
    let mut out = BTreeSet::new();
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
        } else if !fenced && line.starts_with('#') {
            out.insert(slug(line.trim_start_matches('#')));
        }
    }
    out
}

/// The link targets in a Markdown text (`](target)`), outside code fences.
pub fn targets(text: &str) -> Vec<String> {
    let mut fenced = false;
    let mut out = Vec::new();
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
            continue;
        }
        if fenced {
            continue;
        }
        let mut rest = line;
        while let Some(at) = rest.find("](") {
            rest = &rest[at + 2..];
            let Some(end) = rest.find(')') else { break };
            let target = rest[..end].split_whitespace().next().unwrap_or_default();
            if !target.is_empty() {
                out.push(target.to_owned());
            }
            rest = &rest[end..];
        }
    }
    out
}

/// Every broken link under `root`, as `file: link (reason)`. Web links are not checked.
pub fn broken(root: &Path) -> Result<Vec<String>, String> {
    let mut files = Vec::new();
    markdown_files(root, &mut files).map_err(|e| format!("{}: {e}", root.display()))?;
    let mut problems = Vec::new();
    for file in &files {
        let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
        let folder = file.parent().unwrap_or(root);
        for target in targets(&text) {
            if target.contains("://") || target.starts_with("mailto:") {
                continue;
            }
            let (path, anchor) = match target.split_once('#') {
                Some((path, anchor)) => (path, Some(anchor)),
                None => (target.as_str(), None),
            };
            let (dest, dest_text) = if path.is_empty() {
                (file.clone(), Some(text.clone()))
            } else {
                let dest = folder.join(path);
                if !dest.exists() {
                    problems.push(format!("{}: {target} (no such file)", file.display()));
                    continue;
                }
                (dest.clone(), std::fs::read_to_string(&dest).ok())
            };
            if let (Some(anchor), Some(dest_text)) = (anchor, dest_text)
                && !anchor.is_empty()
                && !anchors(&dest_text).contains(anchor)
            {
                problems.push(format!(
                    "{}: {target} (no heading `{anchor}` in {})",
                    file.display(),
                    dest.display()
                ));
            }
        }
    }
    Ok(problems)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs_follow_github() {
        assert_eq!(slug(" 4. Next steps"), "4-next-steps");
        assert_eq!(
            slug(" 3. Critical decisions, why, and the invariants"),
            "3-critical-decisions-why-and-the-invariants"
        );
    }

    #[test]
    fn targets_skip_code_fences() {
        let text = "see [a](a.md) and\n```\n[no](no.md)\n```\n[b](b.md#x)";
        assert_eq!(targets(text), ["a.md", "b.md#x"]);
    }

    #[test]
    fn a_planted_broken_link_is_reported() {
        let dir = std::env::temp_dir().join(format!("xtask-links-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub")).expect("test fixture");
        std::fs::write(
            dir.join("a.md"),
            "# Title\n[ok](sub/b.md#here) [bad](sub/missing.md) [anchor](#nope)\n",
        )
        .expect("test fixture");
        std::fs::write(dir.join("sub/b.md"), "## Here\n").expect("test fixture");
        let problems = broken(&dir).expect("test fixture");
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(problems.len(), 2, "{problems:#?}");
        assert!(problems[0].contains("missing.md (no such file)"));
        assert!(problems[1].contains("#nope"));
    }

    /// Every link under `docs/` resolves.
    #[test]
    fn docs_links_resolve() {
        let docs = super::super::check::repository_root().join("docs");
        let problems = broken(&docs).expect("test fixture");
        assert!(
            problems.is_empty(),
            "broken links:\n  {}",
            problems.join("\n  ")
        );
    }
}
