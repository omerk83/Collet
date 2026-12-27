//! `plugin.json` and where plugins are found.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

/// The manifest file name.
pub const FILE: &str = "plugin.json";

/// One command a plugin offers.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct Command {
    /// The name the plugin is called with.
    pub id: String,
    /// What the button says.
    pub label: String,
    /// One sentence.
    #[serde(default)]
    pub description: String,
    /// A JSON Schema of the parameters (an object with `properties`); the window makes a form
    /// of it.
    #[serde(default)]
    pub params: Value,
}

/// What a plugin says about itself.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct Manifest {
    /// Lower-case letters, digits, `-` and `_`.
    pub id: String,
    /// The name shown to the person.
    pub name: String,
    /// Its version.
    pub version: String,
    /// One sentence.
    #[serde(default)]
    pub description: String,
    /// The program: a path relative to the plugin's folder, an absolute path, or a name that
    /// is looked for next to the application and then on the `PATH`.
    pub executable: String,
    /// Arguments for it.
    #[serde(default)]
    pub args: Vec<String>,
    /// What it offers.
    #[serde(default)]
    pub commands: Vec<Command>,
}

/// A plugin found on disk.
#[derive(Debug, Clone, PartialEq)]
pub struct Plugin {
    /// Its folder.
    pub dir: PathBuf,
    /// Its manifest.
    pub manifest: Manifest,
    /// The manifest file as it was read, for the trust key.
    raw: String,
}

impl Plugin {
    /// Reads `<dir>/plugin.json`.
    pub fn load(dir: &Path) -> Result<Plugin, String> {
        let file = dir.join(FILE);
        let raw = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        let manifest: Manifest =
            serde_json::from_str(&raw).map_err(|e| format!("{}: {e}", file.display()))?;
        let id = &manifest.id;
        let ok = !id.is_empty()
            && id
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_');
        if !ok {
            return Err(format!(
                "{}: the id `{id}` must be lower-case letters, digits, `-` and `_`",
                file.display()
            ));
        }
        if manifest.executable.trim().is_empty() {
            return Err(format!("{}: `executable` is empty", file.display()));
        }
        Ok(Plugin {
            dir: dir.to_owned(),
            manifest,
            raw,
        })
    }

    /// The program to start.
    pub fn program(&self) -> PathBuf {
        let name = &self.manifest.executable;
        let suffix = std::env::consts::EXE_SUFFIX;
        let given = Path::new(name);
        if given.is_absolute() {
            return given.to_owned();
        }
        let own = self.dir.join(name);
        let mut candidates = vec![own.clone(), self.dir.join(format!("{name}{suffix}"))];
        if let Some(beside) = std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(Path::to_owned))
        {
            candidates.push(beside.join(format!("{name}{suffix}")));
            // A test binary lives one folder deeper (`target/debug/deps`).
            if let Some(up) = beside.parent() {
                candidates.push(up.join(format!("{name}{suffix}")));
            }
        }
        candidates
            .into_iter()
            .find(|c| c.is_file())
            // Not found anywhere: the system gets to look on the PATH.
            .unwrap_or_else(|| PathBuf::from(name))
    }

    /// What the trust is tied to: the id, the manifest's bytes and the program that would run,
    /// so a change to any of them asks again.
    pub fn trust_key(&self) -> String {
        // The manifest, where the program is, and the program's own bytes: a copy of a trusted
        // manifest beside another program (in a project someone sent, say) is not trusted, and
        // neither is a program that was replaced.
        let program = self.program();
        let program = std::fs::canonicalize(&program).unwrap_or(program);
        let mut hasher = Sha256::new();
        hasher.update((self.raw.len() as u64).to_le_bytes());
        hasher.update(self.raw.as_bytes());
        hasher.update(program.to_string_lossy().as_bytes());
        hasher.update([0]);
        if let Ok(bytes) = std::fs::read(&program) {
            hasher.update(bytes);
        }
        let digest = hasher.finalize();
        let hex: String = digest.iter().take(16).map(|b| format!("{b:02x}")).collect();
        format!("{}:{hex}", self.manifest.id)
    }
}

/// What was found in some folders.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Discovered {
    /// The plugins, in the order of the folders, then by folder name.
    pub plugins: Vec<Plugin>,
    /// Folders with a manifest that could not be used, with the reason.
    pub problems: Vec<String>,
}

/// Looks in each of `roots` for folders that hold a `plugin.json`. A root that does not exist
/// is skipped. The first plugin with an id wins; a later one with the same id is a problem.
pub fn discover(roots: &[PathBuf]) -> Discovered {
    let mut found = Discovered::default();
    for root in roots {
        let Ok(entries) = std::fs::read_dir(root) else {
            continue;
        };
        let mut dirs: Vec<PathBuf> = entries
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.join(FILE).is_file())
            .collect();
        dirs.sort();
        // A plugin installed from a registry runs only as it was installed.
        let installed = collet_packages::installed(root);
        if let Err(e) = &installed {
            found.problems.push(e.to_string());
        }
        let installed = installed.unwrap_or_default();
        for dir in dirs {
            let name = dir.file_name().and_then(|n| n.to_str()).unwrap_or_default();
            if let Some(record) = installed.packages.get(name)
                && let Err(problem) = collet_packages::verify(root, name, record)
            {
                found.problems.push(problem.0);
                continue;
            }
            match Plugin::load(&dir) {
                Ok(plugin) => {
                    if found
                        .plugins
                        .iter()
                        .any(|p| p.manifest.id == plugin.manifest.id)
                    {
                        found.problems.push(format!(
                            "{}: another plugin already has the id `{}`",
                            dir.display(),
                            plugin.manifest.id
                        ));
                    } else {
                        found.plugins.push(plugin);
                    }
                }
                Err(e) => found.problems.push(e),
            }
        }
    }
    found
}

/// The plugins the person agreed to run, in a file of their own (or in memory only).
#[derive(Debug, Clone, Default)]
pub struct Trusted {
    file: Option<PathBuf>,
    keys: BTreeSet<String>,
}

impl Trusted {
    /// Nothing is trusted and nothing is written.
    pub fn in_memory() -> Trusted {
        Trusted::default()
    }

    /// Reads `file`; a missing or damaged file means nothing is trusted yet.
    pub fn open(file: &Path) -> Trusted {
        let keys = std::fs::read_to_string(file)
            .ok()
            .and_then(|text| serde_json::from_str::<BTreeSet<String>>(&text).ok())
            .unwrap_or_default();
        Trusted {
            file: Some(file.to_owned()),
            keys,
        }
    }

    /// True if the person agreed to run this plugin, as its manifest is now.
    pub fn allows(&self, plugin: &Plugin) -> bool {
        self.keys.contains(&plugin.trust_key())
    }

    /// Remembers the agreement. Failing to write the file is returned; the agreement holds
    /// until the window closes anyway.
    pub fn allow(&mut self, plugin: &Plugin) -> Result<(), String> {
        self.keys.insert(plugin.trust_key());
        let Some(file) = &self.file else {
            return Ok(());
        };
        if let Some(parent) = file.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let text = serde_json::to_string_pretty(&self.keys).map_err(|e| e.to_string())?;
        std::fs::write(file, text).map_err(|e| format!("{}: {e}", file.display()))
    }
}
