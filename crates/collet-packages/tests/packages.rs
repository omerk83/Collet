//! The proof of task 24-1: install, update and remove a package; a changed one is refused.
#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use collet_packages::{Error, Kind, Location, install, installed, remove, verify, write_index};

struct Dirs {
    registry: PathBuf,
    root: PathBuf,
}

fn dirs(name: &str) -> Dirs {
    let base = std::env::temp_dir().join(format!("collet-packages-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let dirs = Dirs {
        registry: base.join("registry"),
        root: base.join("scripts"),
    };
    std::fs::create_dir_all(dirs.registry.join("packages")).unwrap();
    std::fs::create_dir_all(&dirs.root).unwrap();
    dirs
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn publish(registry: &Path, version: &str, script: &str) {
    let folder = registry.join("packages/pins").join(version);
    write(
        &folder.join("package.json"),
        &format!(
            r#"{{"name":"pins","version":"{version}","kind":"scripts","license":"Apache-2.0",
               "features":[{{"file":"pin.ts","id":"pin","version":"1"}}]}}"#
        ),
    );
    write(&folder.join("pin.ts"), script);
    write_index(registry).unwrap();
}

#[test]
fn install_update_and_remove() {
    let d = dirs("cycle");
    publish(&d.registry, "1.0.0", "// one");
    let registry = Location::Folder(d.registry.clone());
    let first = install(&d.root, &registry, "pins", None, Kind::Scripts).unwrap();
    assert_eq!(first.version, "1.0.0");
    assert_eq!(
        std::fs::read_to_string(d.root.join("pins/pin.ts")).unwrap(),
        "// one"
    );
    verify(&d.root, "pins", &first).unwrap();

    publish(&d.registry, "1.1.0", "// two");
    let second = install(&d.root, &registry, "pins", None, Kind::Scripts).unwrap();
    assert_eq!(second.version, "1.1.0");
    assert_ne!(second.digest(), first.digest());
    verify(&d.root, "pins", &second).unwrap();
    assert_eq!(installed(&d.root).unwrap().packages["pins"], second);
    // Going back is asked for by number.
    let back = install(&d.root, &registry, "pins", Some("1.0.0"), Kind::Scripts).unwrap();
    assert_eq!(back.digest(), first.digest());

    remove(&d.root, "pins").unwrap();
    assert!(!d.root.join("pins").exists());
    assert!(installed(&d.root).unwrap().packages.is_empty());
    assert!(remove(&d.root, "pins").is_err());
}

#[test]
fn a_changed_download_is_refused_and_nothing_is_touched() {
    let d = dirs("download");
    publish(&d.registry, "1.0.0", "// one");
    let registry = Location::Folder(d.registry.clone());
    // The file changes after the index was written.
    write(&d.registry.join("packages/pins/1.0.0/pin.ts"), "// evil");
    let error = install(&d.root, &registry, "pins", None, Kind::Scripts).unwrap_err();
    assert!(matches!(error, Error::Changed(_)), "{error}");
    assert_eq!(std::fs::read_dir(&d.root).unwrap().count(), 0);
}

#[test]
fn a_version_that_changes_in_the_registry_is_refused() {
    let d = dirs("version");
    publish(&d.registry, "1.0.0", "// one");
    let registry = Location::Folder(d.registry.clone());
    install(&d.root, &registry, "pins", None, Kind::Scripts).unwrap();
    // The publisher's own tool refuses it, and so does the install when the index is edited.
    write(&d.registry.join("packages/pins/1.0.0/pin.ts"), "// other");
    assert!(matches!(write_index(&d.registry), Err(Error::Changed(_))));
    std::fs::remove_file(d.registry.join("index.json")).unwrap();
    write_index(&d.registry).unwrap();
    let error = install(&d.root, &registry, "pins", None, Kind::Scripts).unwrap_err();
    assert!(matches!(error, Error::Changed(_)), "{error}");
    assert_eq!(
        std::fs::read_to_string(d.root.join("pins/pin.ts")).unwrap(),
        "// one"
    );
}

#[test]
fn a_changed_installed_package_is_noticed() {
    let d = dirs("installed");
    publish(&d.registry, "1.0.0", "// one");
    let registry = Location::Folder(d.registry.clone());
    let record = install(&d.root, &registry, "pins", None, Kind::Scripts).unwrap();
    for change in ["pin.ts", "more.ts"] {
        write(&d.root.join("pins").join(change), "// edited");
        let problem = verify(&d.root, "pins", &record).unwrap_err();
        assert!(problem.0.contains("was changed"), "{}", problem.0);
        install(&d.root, &registry, "pins", None, Kind::Scripts).unwrap();
        verify(&d.root, "pins", &record).unwrap();
    }
    std::fs::remove_file(d.root.join("pins/pin.ts")).unwrap();
    assert!(verify(&d.root, "pins", &record).is_err());
}

#[test]
fn what_is_not_ours_is_left_alone() {
    let d = dirs("foreign");
    publish(&d.registry, "1.0.0", "// one");
    let registry = Location::Folder(d.registry.clone());
    write(&d.root.join("pins/mine.ts"), "// mine");
    assert!(install(&d.root, &registry, "pins", None, Kind::Scripts).is_err());
    assert!(remove(&d.root, "pins").is_err());
    assert!(d.root.join("pins/mine.ts").exists());
    assert!(install(&d.root, &registry, "none", None, Kind::Scripts).is_err());
    assert!(Location::parse("http://example.com/registry").is_err());
    assert!(Location::parse("").is_err());
}

#[test]
fn a_record_that_points_elsewhere_is_refused() {
    let d = dirs("record");
    write(
        &d.root.join("packages.lock.json"),
        r#"{"format":1,"packages":{"..":{"version":"1.0.0","kind":"scripts","source":"x","files":{}}}}"#,
    );
    assert!(installed(&d.root).is_err());
    assert!(remove(&d.root, "..").is_err());
}
