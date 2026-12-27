//! Where a tool call from a chat or from the agent may read and write files.
//!
//! A part name, a comment in a STEP file or a web page can talk a model into anything, so
//! the paths in a tool call are checked before it runs. A file must have the ending of what
//! the tool reads or writes, which keeps a "export to `~/.bashrc`" from ever being a file
//! export. Unless the person was shown the call and said yes, what a tool writes must also
//! stay inside the project's folder.

use std::path::{Component, Path, PathBuf};

use collet_app_core::Session;
use serde_json::Value;

/// A tool that writes where its arguments say, with the endings its file may have. No
/// endings: it names a folder.
const WRITES: &[(&str, &str, &[&str])] = &[
    ("assembly_bom", "path", &["csv"]),
    ("assembly_export_step", "path", &["step", "stp"]),
    ("assembly_pack", "folder", &[]),
    ("drawing_export", "path", &["pdf", "dxf"]),
    ("part_export", "path", &["stl", "3mf", "glb"]),
    ("part_export_flat", "path", &["dxf"]),
    ("part_export_step", "path", &["step", "stp"]),
];

/// A tool that reads another Collet file and links it into the model: the key of its path,
/// which may be inside `model`. A chat may link only files in the project's folder, unless the
/// person was shown the call and said yes.
const READS: &[(&str, &[&str])] = &[
    ("component_insert", &["/path", "/file"]),
    ("component_replace", &["/path", "/file"]),
    ("drawing_create", &["/model/path", "/model/file"]),
    ("drawing_set", &["/model/path", "/model/file"]),
    ("view_add", &["/model/path", "/model/file"]),
    ("view_add_standard", &["/model/path", "/model/file"]),
];

/// The full path a call links, if it lies outside the project's folder.
pub fn outside_read(session: &Session, tool: &str, arguments: &Value) -> Option<PathBuf> {
    let (_, keys) = READS.iter().find(|(name, _)| *name == tool)?;
    let home = home(session);
    keys.iter()
        .filter_map(|key| arguments.pointer(key)?.as_str())
        .find_map(|path| {
            let full = home.join(path);
            // A network path is judged by its text alone: looking at it signs in to it.
            let network = path.starts_with("\\\\") || path.starts_with("//");
            let inside = !network && {
                let real = resolved(&full);
                [home.as_path(), session.folder()]
                    .iter()
                    .any(|base| real.starts_with(resolved(base)))
            };
            (!inside).then_some(full)
        })
}

/// The folder the person knows the project by: the project folder, or the folder that
/// holds the project file.
fn home(session: &Session) -> PathBuf {
    let path = session.path();
    if path.is_dir() {
        path.to_owned()
    } else {
        path.parent().unwrap_or_else(|| Path::new(".")).to_owned()
    }
}

/// `path` with `.` and `..` taken out and the part that exists followed through links.
fn resolved(path: &Path) -> PathBuf {
    let mut plain = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                plain.pop();
            }
            other => plain.push(other),
        }
    }
    let mut existing = plain.as_path();
    let mut rest = Vec::new();
    loop {
        if let Ok(real) = existing.canonicalize() {
            return rest.iter().rev().fold(real, |p, name| p.join(name));
        }
        // A link that leads nowhere would still be written through.
        if existing.is_symlink() {
            return PathBuf::new();
        }
        match (existing.parent(), existing.file_name()) {
            (Some(parent), Some(name)) => {
                rest.push(name.to_owned());
                existing = parent;
            }
            _ => return plain,
        }
    }
}

/// What the call writes, if it writes a file or folder.
fn target(tool: &str, arguments: &Value) -> Option<(&'static [&'static str], String)> {
    let (_, key, endings) = WRITES.iter().find(|(name, _, _)| *name == tool)?;
    let path = arguments.get(*key)?.as_str()?;
    Some((endings, path.to_owned()))
}

/// The full path a call writes to, and whether that is outside the project's folder.
pub fn write_target(session: &Session, tool: &str, arguments: &Value) -> Option<(PathBuf, bool)> {
    let (_, path) = target(tool, arguments)?;
    let home = home(session);
    let full = home.join(path);
    let real = resolved(&full);
    let inside = [home.as_path(), session.folder()]
        .iter()
        .any(|base| real.starts_with(resolved(base)));
    Some((full, !inside))
}

/// Why the call may not run, if it may not. `outside` says that the person has seen the
/// call and allowed it, so it may write outside the project's folder.
pub(crate) fn refusal(
    session: &Session,
    tool: &str,
    arguments: &Value,
    outside: bool,
) -> Option<String> {
    let has = |path: &str, endings: &[&str]| {
        Path::new(path)
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| endings.iter().any(|w| e.eq_ignore_ascii_case(w)))
    };
    if tool == "part_import_step"
        && let Some(path) = arguments.get("path").and_then(Value::as_str)
        && !has(path, &["step", "stp"])
    {
        return Some("`path` must name a STEP file (.step or .stp)".to_owned());
    }
    if !outside && let Some(full) = outside_read(session, tool, arguments) {
        return Some(format!(
            "`{}` is outside the project's folder. Give a path inside it, or ask the person \
             to insert it from Collet's window",
            full.display()
        ));
    }
    let (endings, path) = target(tool, arguments)?;
    if !endings.is_empty() && !has(&path, endings) {
        return Some(format!(
            "`{path}` does not end in .{}; a chat writes only files of the kind it exports",
            endings.join(" or .")
        ));
    }
    let (full, is_outside) = write_target(session, tool, arguments)?;
    (is_outside && !outside).then(|| {
        format!(
            "`{}` is outside the project's folder. Give a path inside it, or ask the person \
             to export from Collet's window",
            full.display()
        )
    })
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    #[test]
    fn writes_stay_in_the_project_and_keep_their_endings() {
        let dir = std::env::temp_dir().join(format!("collet-paths-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let project = dir.join("p");
        let session = Session::create(&project, "p").expect("project");
        let no = |tool: &str, path: &str, outside: bool| {
            refusal(&session, tool, &json!({"path": path}), outside).is_some()
        };
        assert!(!no("part_export", "out/a.stl", false));
        assert!(no("part_export", "../a.stl", false));
        assert!(no("part_export", "/tmp/elsewhere/a.stl", false));
        assert!(!no("part_export", "/tmp/elsewhere/a.stl", true));
        assert!(no("part_export", "/tmp/elsewhere/.bashrc", true));
        assert!(no("part_import_step", "/etc/passwd", true));
        let links = |tool: &str, arguments: Value, outside: bool| {
            refusal(&session, tool, &arguments, outside).is_some()
        };
        for path in [
            "../other/a.colletprt",
            "/tmp/elsewhere/a.colletprt",
            "\\\\host\\a",
        ] {
            let insert = json!({"path": path});
            let draw = json!({"model": {"path": path}});
            assert!(links("component_insert", insert.clone(), false), "{path}");
            assert!(links("drawing_create", draw, false), "{path}");
            assert!(!links("component_insert", insert, true), "{path}");
        }
        assert!(!links(
            "component_insert",
            json!({"path": "sub/a.colletprt"}),
            false
        ));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&dir, project.join("link")).expect("link");
            assert!(no("part_export", "link/a.stl", false));
            std::os::unix::fs::symlink(dir.join("none.stl"), project.join("d.stl")).expect("link");
            assert!(no("part_export", "d.stl", false));
        }
        drop(session);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
