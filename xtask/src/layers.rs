//! Crate layering check (architecture.md section 2).
//!
//! Every workspace crate must be listed in [`LAYERS`] with the workspace crates it may depend
//! on. Anything not listed is forbidden. Adding an edge here is an architecture change: it needs
//! a reason in the pull request and, for a new upward or sideways edge, an ADR.

use std::collections::{BTreeMap, BTreeSet};

/// `(crate, allowed workspace dependencies)`.
pub const LAYERS: &[(&str, &[&str])] = &[
    ("collet-core", &[]),
    ("collet-doc", &["collet-core"]),
    ("collet-kernel-api", &["collet-core"]),
    (
        "collet-naming",
        &["collet-core", "collet-doc", "collet-kernel-api"],
    ),
    (
        "collet-drawing",
        &[
            "collet-core",
            "collet-doc",
            "collet-naming",
            "collet-kernel-api",
        ],
    ),
    (
        "collet-export",
        &["collet-core", "collet-drawing", "collet-kernel-api"],
    ),
    ("collet-sketch", &["collet-core"]),
    ("collet-packages", &[]),
    (
        "collet-mate",
        &["collet-core", "collet-kernel-api", "collet-sketch"],
    ),
    ("collet-kernel-occt", &["collet-core", "collet-kernel-api"]),
    (
        "collet-kernel-solidcore",
        &["collet-core", "collet-kernel-api"],
    ),
    (
        "collet-rebuild",
        &[
            "collet-core",
            "collet-doc",
            "collet-naming",
            "collet-sketch",
            "collet-kernel-api",
        ],
    ),
    (
        "collet-features",
        &[
            "collet-core",
            "collet-doc",
            "collet-naming",
            "collet-sketch",
            "collet-rebuild",
        ],
    ),
    (
        "collet-script",
        &[
            "collet-core",
            "collet-doc",
            "collet-naming",
            "collet-sketch",
            "collet-rebuild",
        ],
    ),
    (
        "collet-commands",
        &["collet-core", "collet-doc", "collet-sketch"],
    ),
    ("collet-vcs", &["collet-core", "collet-doc"]),
    (
        "collet-io",
        &["collet-core", "collet-doc", "collet-kernel-api"],
    ),
    ("collet-slicer", &["collet-core", "collet-io"]),
    (
        "collet-app-core",
        &[
            "collet-core",
            "collet-doc",
            "collet-naming",
            "collet-sketch",
            "collet-kernel-api",
            "collet-kernel-occt",
            "collet-kernel-solidcore",
            "collet-rebuild",
            "collet-features",
            "collet-script",
            "collet-commands",
            "collet-vcs",
            "collet-io",
            "collet-slicer",
            "collet-mate",
            "collet-drawing",
            "collet-export",
            "collet-packages",
        ],
    ),
    (
        "collet-viewport",
        &["collet-core", "collet-kernel-api", "collet-app-core"],
    ),
    (
        "collet-agent",
        &[
            "collet-core",
            "collet-doc",
            "collet-commands",
            "collet-app-core",
            // The agent's eyes (ADR-0019) draw with the window's renderer.
            "collet-kernel-api",
            "collet-viewport",
        ],
    ),
    (
        "collet-mcp",
        &["collet-core", "collet-agent", "collet-app-core"],
    ),
    (
        "collet-plugin-host",
        &[
            "collet-packages",
            "collet-core",
            "collet-doc",
            "collet-commands",
            "collet-app-core",
        ],
    ),
    (
        "collet-ui",
        &[
            "collet-core",
            "collet-sketch",
            "collet-app-core",
            "collet-viewport",
            "collet-agent",
            "collet-plugin-host",
            // Its tests write a registry's index.
            "collet-packages",
        ],
    ),
    (
        "collet-pilot",
        &["collet-app-core", "collet-agent", "collet-ui"],
    ),
    (
        "collet-cli",
        &[
            "collet-core",
            "collet-packages",
            "collet-app-core",
            "collet-agent",
            "collet-mcp",
            "collet-commands",
            "collet-doc",
            // Dev only: the drawing check over the corpus parts.
            "collet-drawing",
            "collet-kernel-api",
        ],
    ),
    (
        "collet-app",
        &[
            "collet-app-core",
            "collet-ui",
            "collet-viewport",
            "collet-agent",
            "collet-mcp",
            "collet-plugin-host",
        ],
    ),
    // xtask only reads the file-format schemas to publish them.
    ("xtask", &["collet-doc"]),
];

/// Checks `edges` (crate -> its workspace dependencies) against [`LAYERS`].
/// Returns one message per violation, sorted.
pub fn violations(edges: &BTreeMap<String, BTreeSet<String>>) -> Vec<String> {
    let allowed: BTreeMap<&str, BTreeSet<&str>> = LAYERS
        .iter()
        .map(|(k, v)| (*k, v.iter().copied().collect()))
        .collect();
    let mut out = Vec::new();
    for (krate, deps) in edges {
        let Some(ok) = allowed.get(krate.as_str()) else {
            out.push(format!(
                "crate `{krate}` is not listed in xtask/src/layers.rs"
            ));
            continue;
        };
        for dep in deps {
            if !ok.contains(dep.as_str()) {
                out.push(format!("forbidden dependency: `{krate}` -> `{dep}`"));
            }
        }
    }
    out
}

/// Extracts workspace-internal dependency edges from `cargo metadata --no-deps` output.
/// Dev-dependencies count too: a test that needs a forbidden crate belongs in a higher crate.
pub fn edges_from_metadata(
    meta: &serde_json::Value,
) -> Result<BTreeMap<String, BTreeSet<String>>, String> {
    let packages = meta
        .get("packages")
        .and_then(|p| p.as_array())
        .ok_or("metadata has no `packages`")?;
    let names: BTreeSet<String> = packages
        .iter()
        .filter_map(|p| p.get("name").and_then(|n| n.as_str()).map(str::to_owned))
        .collect();
    let mut edges = BTreeMap::new();
    for p in packages {
        let name = p
            .get("name")
            .and_then(|n| n.as_str())
            .ok_or("package without a name")?;
        let deps = p
            .get("dependencies")
            .and_then(|d| d.as_array())
            .map(|d| {
                d.iter()
                    .filter_map(|d| d.get("name").and_then(|n| n.as_str()))
                    .filter(|d| names.contains(*d))
                    .map(str::to_owned)
                    .collect::<BTreeSet<_>>()
            })
            .unwrap_or_default();
        edges.insert(name.to_owned(), deps);
    }
    Ok(edges)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edges(list: &[(&str, &[&str])]) -> BTreeMap<String, BTreeSet<String>> {
        list.iter()
            .map(|(k, v)| ((*k).to_owned(), v.iter().map(|s| (*s).to_owned()).collect()))
            .collect()
    }

    #[test]
    fn allowed_edges_pass() {
        let e = edges(&[("collet-core", &[]), ("collet-doc", &["collet-core"])]);
        assert!(violations(&e).is_empty());
    }

    #[test]
    fn upward_edge_fails() {
        let e = edges(&[("collet-doc", &["collet-ui"])]);
        assert_eq!(
            violations(&e),
            vec!["forbidden dependency: `collet-doc` -> `collet-ui`"]
        );
    }

    #[test]
    fn document_must_not_see_the_kernel() {
        let e = edges(&[
            ("collet-doc", &["collet-kernel-api"]),
            ("collet-features", &["collet-kernel-occt"]),
        ]);
        assert_eq!(violations(&e).len(), 2);
    }

    #[test]
    fn unlisted_crate_fails() {
        let e = edges(&[("cad-surprise", &[])]);
        assert_eq!(violations(&e).len(), 1);
    }

    #[test]
    fn the_table_is_acyclic_and_closed() {
        let names: BTreeSet<&str> = LAYERS.iter().map(|(k, _)| *k).collect();
        assert_eq!(names.len(), LAYERS.len(), "duplicate crate in LAYERS");
        // Each crate may only depend on crates listed before it, which makes cycles impossible.
        let mut seen = BTreeSet::new();
        for (k, deps) in LAYERS {
            for d in *deps {
                assert!(
                    seen.contains(d),
                    "`{k}` depends on `{d}`, which is not listed before it"
                );
            }
            seen.insert(*k);
        }
    }

    #[test]
    fn reads_cargo_metadata() {
        let meta = serde_json::json!({"packages": [
            {"name": "collet-core", "dependencies": [{"name": "serde"}]},
            {"name": "collet-doc", "dependencies": [{"name": "collet-core"}, {"name": "serde"}]},
        ]});
        let e = edges_from_metadata(&meta).expect("valid metadata");
        assert_eq!(
            e["collet-doc"].iter().collect::<Vec<_>>(),
            vec!["collet-core"]
        );
        assert!(e["collet-core"].is_empty());
    }
}
