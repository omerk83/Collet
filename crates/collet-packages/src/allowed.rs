//! What the person allowed to run on this computer, and where the user's settings are.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::{Error, io};

/// The file in the user's configuration folder.
pub const ALLOWED_FILE: &str = "allowed-packages.json";

/// The user's configuration folder: `%APPDATA%\Collet` on Windows,
/// `~/Library/Application Support/Collet` on macOS, `$XDG_CONFIG_HOME/collet` or
/// `~/.config/collet` elsewhere. `COLLET_CONFIG` moves it (tests, portable installs).
pub fn config_folder() -> Option<PathBuf> {
    let var = |name: &str| {
        std::env::var_os(name)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    if let Some(folder) = var("COLLET_CONFIG") {
        return Some(folder);
    }
    if cfg!(target_os = "windows") {
        Some(var("APPDATA")?.join("Collet"))
    } else if cfg!(target_os = "macos") {
        Some(var("HOME")?.join("Library/Application Support/Collet"))
    } else {
        Some(
            var("XDG_CONFIG_HOME")
                .or_else(|| Some(var("HOME")?.join(".config")))?
                .join("collet"),
        )
    }
}

/// The registry the person set: `package_registry` in `settings.json`.
pub fn registry_setting(config: &Path) -> Option<String> {
    let text = std::fs::read(config.join("settings.json")).ok()?;
    let value: serde_json::Value = serde_json::from_slice(&text).ok()?;
    value["package_registry"].as_str().map(str::to_owned)
}

/// The packages the person agreed to run, by name and the hash of their content. It is kept
/// with the user's settings, never in a project: a project that arrives with a package asks on
/// each computer, and a package that changes asks again.
#[derive(Debug, Clone, Default)]
pub struct Allowed {
    file: Option<PathBuf>,
    keys: BTreeSet<String>,
}

impl Allowed {
    /// Reads the record in `config`. Without a folder, nothing is allowed or remembered.
    pub fn open(config: Option<&Path>) -> Allowed {
        let file = config.map(|c| c.join(ALLOWED_FILE));
        let keys = file
            .as_ref()
            .and_then(|f| std::fs::read(f).ok())
            .and_then(|text| serde_json::from_slice(&text).ok())
            .unwrap_or_default();
        Allowed { file, keys }
    }

    /// Whether this content of this package may run.
    pub fn allows(&self, name: &str, digest: &str) -> bool {
        self.keys.contains(&format!("{name}:{digest}"))
    }

    /// Remembers the person's yes.
    pub fn allow(&mut self, name: &str, digest: &str) -> Result<(), Error> {
        self.keys.insert(format!("{name}:{digest}"));
        let Some(file) = &self.file else {
            return Ok(());
        };
        if let Some(parent) = file.parent() {
            std::fs::create_dir_all(parent).map_err(io(parent))?;
        }
        let text =
            serde_json::to_string_pretty(&self.keys).map_err(|e| Error::Invalid(e.to_string()))?;
        std::fs::write(file, text).map_err(io(file))
    }
}
