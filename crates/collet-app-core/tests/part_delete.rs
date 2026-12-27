//! Saving after `part.delete` removes that part's folder and leaves the other part's files.

use std::path::{Path, PathBuf};

use collet_app_core::{KernelChoice, Session};
use collet_commands::Actor;
use serde_json::json;

fn temp(name: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("collet-delete-part-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp folder");
    dir
}

/// Every file under `dir`, relative path and bytes.
fn files(dir: &Path) -> Vec<(String, Vec<u8>)> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<(String, Vec<u8>)>) {
        for entry in std::fs::read_dir(dir).expect("readable").flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(root, &path, out);
            } else {
                let relative = path
                    .strip_prefix(root)
                    .expect("inside")
                    .to_string_lossy()
                    .replace('\\', "/");
                out.push((relative, std::fs::read(&path).expect("bytes")));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

#[test]
fn saving_a_delete_removes_that_parts_folder() {
    let dir = temp("two");
    let mut session = Session::create(&dir, "Two").expect("creates");
    session.use_kernel(KernelChoice::Mock).expect("mock kernel");
    let keep = session
        .run(Actor::Cli, "part.create", json!({"name": "Keep"}))
        .expect("keep");
    let drop = session
        .run(Actor::Cli, "part.create", json!({"name": "Drop"}))
        .expect("drop");
    session
        .run(
            Actor::Cli,
            "feature.create",
            json!({
                "part": keep["id"].clone(),
                "type": "builtin/sketch",
                "definition": {"plane": {"datum": "XY"}}
            }),
        )
        .expect("sketch");
    session.save().expect("saves both");

    let keep_path = keep["path"].as_str().expect("path");
    let drop_path = drop["path"].as_str().expect("path");
    let before = files(&dir.join(keep_path));
    assert!(!before.is_empty(), "the kept part has files");
    let stray = dir.join("notes");
    std::fs::create_dir_all(&stray).expect("notes");
    std::fs::write(stray.join("readme.txt"), b"leave me").expect("note");

    session
        .run(
            Actor::Cli,
            "part.delete",
            json!({"part": drop["id"].clone()}),
        )
        .expect("deletes");
    let report = session.save().expect("saves the delete");
    assert!(
        report.removed.iter().any(|path| path == drop_path),
        "the report names the removed folder: {report:?}"
    );
    assert!(
        !dir.join(drop_path).exists(),
        "the deleted part's folder is gone"
    );
    assert_eq!(
        std::fs::read(stray.join("readme.txt")).expect("note"),
        b"leave me",
        "a folder that was never a part stays"
    );
    session.close().expect("closes");

    let reopened = Session::open(&dir).expect("reopens");
    let parts: Vec<&str> = reopened
        .bus()
        .committed()
        .project
        .parts()
        .map(|part| part.name.as_str())
        .collect();
    assert_eq!(parts, ["Keep"]);
    assert!(!dir.join(drop_path).exists());
    assert_eq!(files(&dir.join(keep_path)), before);
    std::fs::remove_dir_all(&dir).expect("cleanup");
}
