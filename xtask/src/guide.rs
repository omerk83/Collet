//! `docs/writing-tools.md` carries the script API and the worked examples as copies of real
//! files, so a person can attach that one file to a chat. The copies sit between
//! `<!-- generated: <path> -->` and `<!-- /generated -->`; `cargo xtask guide` rewrites them and
//! `cargo xtask guide --check` fails when one is stale (CI runs it), so the guide cannot teach
//! an API or an example the code no longer has.

use std::path::{Path, PathBuf};

const OPEN: &str = "<!-- generated: ";
const CLOSE: &str = "<!-- /generated -->";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn guide_path() -> PathBuf {
    root().join("docs").join("writing-tools.md")
}

/// The guide text with every generated block filled from the file it names (paths are relative
/// to the repository root, read through `read`).
pub fn fill(text: &str, read: &dyn Fn(&str) -> Result<String, String>) -> Result<String, String> {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find(OPEN) {
        let after = &rest[start + OPEN.len()..];
        let end_of_marker = after
            .find(" -->")
            .ok_or("an unterminated `<!-- generated:` marker")?;
        let path = after[..end_of_marker].trim();
        let body_start = &after[end_of_marker + " -->".len()..];
        let close = body_start
            .find(CLOSE)
            .ok_or_else(|| format!("`{path}`: no `{CLOSE}` after the marker"))?;
        let source = read(path)?.replace("\r\n", "\n");
        let language = match Path::new(path).extension().and_then(|e| e.to_str()) {
            Some("ts") => "ts",
            Some("json") => "json",
            _ => "",
        };
        out.push_str(&rest[..start]);
        out.push_str(&format!("{OPEN}{path} -->\n"));
        out.push_str(&format!("```{language}\n{}", source.trim_end()));
        out.push_str("\n```\n");
        out.push_str(CLOSE);
        rest = &body_start[close + CLOSE.len()..];
    }
    out.push_str(rest);
    Ok(out)
}

/// Writes or checks the guide.
pub fn run(check: bool) -> Result<(), String> {
    let path = guide_path();
    let current = std::fs::read_to_string(&path)
        .map_err(|e| format!("{}: {e}", path.display()))?
        .replace("\r\n", "\n");
    let read = |file: &str| {
        let full = root().join(file);
        std::fs::read_to_string(&full).map_err(|e| format!("{}: {e}", full.display()))
    };
    let filled = fill(&current, &read)?;
    if filled == current {
        println!("guide: ok");
        return Ok(());
    }
    if check {
        return Err("guide: docs/writing-tools.md is out of date, run `cargo xtask guide`".into());
    }
    std::fs::write(&path, filled).map_err(|e| format!("{}: {e}", path.display()))?;
    println!("guide: wrote docs/writing-tools.md");
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn read(file: &str) -> Result<String, String> {
        match file {
            "a.ts" => Ok("let a = 1;\r\n".to_owned()),
            _ => Err(format!("no {file}")),
        }
    }

    #[test]
    fn a_block_is_replaced_by_the_file() {
        let text = "before\n<!-- generated: a.ts -->\nold\n<!-- /generated -->\nafter\n";
        let filled = fill(text, &read).unwrap();
        assert_eq!(
            filled,
            "before\n<!-- generated: a.ts -->\n```ts\nlet a = 1;\n```\n<!-- /generated -->\nafter\n"
        );
        // Filling again changes nothing.
        assert_eq!(fill(&filled, &read).unwrap(), filled);
    }

    #[test]
    fn a_missing_file_or_close_is_an_error() {
        assert!(fill("<!-- generated: b.ts -->\n<!-- /generated -->", &read).is_err());
        assert!(fill("<!-- generated: a.ts -->\nno close", &read).is_err());
    }
}
