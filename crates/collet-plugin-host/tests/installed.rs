//! A plugin installed from a registry is found only as it was installed (task 24-1).
#![allow(clippy::unwrap_used)]

use std::path::Path;

use collet_packages::{Kind, Location, install, write_index};
use collet_plugin_host::discover;

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

#[test]
fn a_changed_packaged_plugin_is_refused() {
    let dir = std::env::temp_dir().join(format!("collet-packaged-plugin-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let registry = dir.join("registry");
    let package = registry.join("packages/bom/1.0.0");
    write(
        &package.join("package.json"),
        r#"{"name":"bom","version":"1.0.0","kind":"plugin","license":"MIT"}"#,
    );
    write(
        &package.join("plugin.json"),
        r#"{"id":"bom","name":"BOM","version":"1.0.0","executable":"run.sh"}"#,
    );
    write(&package.join("run.sh"), "#!/bin/sh\n");
    write_index(&registry).unwrap();
    let plugins = dir.join("plugins");
    std::fs::create_dir_all(&plugins).unwrap();
    let from = Location::Folder(registry);
    install(&plugins, &from, "bom", None, Kind::Plugin).unwrap();

    let found = discover(std::slice::from_ref(&plugins));
    assert_eq!(found.plugins.len(), 1, "{:?}", found.problems);

    write(&plugins.join("bom/run.sh"), "#!/bin/sh\necho changed\n");
    let found = discover(std::slice::from_ref(&plugins));
    assert!(found.plugins.is_empty());
    assert!(
        found.problems[0].contains("changed"),
        "{:?}",
        found.problems
    );
    let _ = std::fs::remove_dir_all(&dir);
}
