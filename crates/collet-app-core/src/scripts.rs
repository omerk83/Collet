//! The scripts of a project (R7-2).
//!
//! Every `scripts/<name>.ts` in the project's folder declares one feature type, named
//! `script/project/<id>@<version>`. The files are read from disk, not stored in the document:
//! they are edited in an outside editor, and a change shows up at the next
//! [`Scripts::reload`]. A script that does not load keeps the type it last had (so features
//! made with it stay in the tree) and reports its error, naming file and line, as the
//! status of every feature of that type; a script that never loaded is listed under
//! [`Scripts::infos`] only.
//!
//! Folders under `scripts/` are installed packages ([`packages`]); a folder that no record
//! names is ignored.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use collet_doc::Object;
use collet_packages::{Allowed, Kind, Location, config_folder, registry_setting};
use collet_rebuild::{FeatureError, FeatureKind, FeatureSet, ModelingApi, Param};
use collet_script::{Limits, Script};

mod packages;
mod trust;

/// One package a registry offers, at its newest version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Available {
    /// Its name.
    pub name: String,
    /// The newest version.
    pub version: String,
    /// True for a plugin, false for scripts.
    pub plugin: bool,
    /// What the index says about it.
    pub description: String,
}

/// What the registry at `registry` (a folder or an `https://` address) offers. This reads over
/// the network for an address: call it away from the window's thread.
pub fn registry_packages(registry: &str) -> Result<Vec<Available>, String> {
    let location = Location::parse(registry).map_err(|e| e.to_string())?;
    let index = location.read_index().map_err(|e| e.to_string())?;
    let mut names: Vec<&str> = index.packages.iter().map(|e| e.name.as_str()).collect();
    names.sort_unstable();
    names.dedup();
    Ok(names
        .into_iter()
        .filter_map(|name| index.find(name, None))
        .map(|e| Available {
            name: e.name.clone(),
            version: e.version.clone(),
            plugin: e.kind == Kind::Plugin,
            description: e.description.clone(),
        })
        .collect())
}

pub use packages::{PackageInfo, PackageState};
pub use trust::{HeldScript, LaterEdits};

/// The folder inside a project that holds its scripts.
pub const FOLDER: &str = "scripts";
/// The package part of a script's type name: `script/project/<id>@<version>`.
pub const PACKAGE: &str = "project";

/// What one script file came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptInfo {
    /// The file's name inside the scripts folder, such as `hex-nut.ts`.
    pub file: String,
    /// The feature type it declares, if it has loaded (now or before).
    pub type_name: Option<String>,
    /// Why it does not load now; the text names the file and line.
    pub error: Option<String>,
}

/// A feature type shared by the places that need to know the current set: the rebuild's
/// engine, the preview worker and the command catalog.
#[derive(Clone)]
pub struct SharedKinds(Arc<RwLock<Arc<FeatureSet>>>);

impl SharedKinds {
    /// Starts with `kinds`.
    pub fn new(kinds: Arc<FeatureSet>) -> Self {
        SharedKinds(Arc::new(RwLock::new(kinds)))
    }

    /// The set as it stands.
    pub fn get(&self) -> Arc<FeatureSet> {
        self.0
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Replaces the set.
    pub fn set(&self, kinds: Arc<FeatureSet>) {
        *self
            .0
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = kinds;
    }
}

/// A script that stopped loading: its last good type with the error as its build result.
struct Broken {
    last: Arc<Script>,
    error: String,
}

impl FeatureKind for Broken {
    fn type_name(&self) -> &str {
        self.last.type_name()
    }

    fn label(&self) -> &str {
        self.last.label()
    }

    fn revision(&self) -> &str {
        &self.error
    }

    fn params(&self) -> Vec<Param> {
        self.last.params()
    }

    fn check(&self, definition: Object) -> Result<Object, String> {
        self.last.check(definition)
    }

    fn build(
        &self,
        _feature: &collet_doc::Feature,
        _api: &mut dyn ModelingApi,
    ) -> Result<(), FeatureError> {
        Err(FeatureError::invalid(self.error.clone()))
    }
}

struct Entry {
    source: String,
    /// The last version of the file that loaded.
    good: Option<Arc<Script>>,
    load_error: Option<String>,
    clash_error: Option<String>,
    /// The text waits for the person's yes and was not run; its hash.
    held: Option<String>,
}

impl Entry {
    fn error(&self) -> Option<&str> {
        self.load_error.as_deref().or(self.clash_error.as_deref())
    }
}

/// The scripts of one project folder.
pub struct Scripts {
    folder: PathBuf,
    limits: Limits,
    entries: BTreeMap<String, Entry>,
    packages: BTreeMap<String, packages::Loaded>,
    /// The user's configuration folder: what was allowed, and the registry setting.
    config: Option<PathBuf>,
    /// Why the record of installed packages cannot be read, if it cannot.
    record_error: Option<String>,
    trust: trust::Trust,
}

impl Scripts {
    /// The scripts of the project in `project_folder`. Nothing is read until [`reload`].
    ///
    /// [`reload`]: Scripts::reload
    pub fn new(project_folder: &Path) -> Self {
        Scripts {
            folder: project_folder.join(FOLDER),
            limits: Limits::default(),
            entries: BTreeMap::new(),
            packages: BTreeMap::new(),
            config: config_folder(),
            record_error: None,
            trust: trust::Trust::new(project_folder),
        }
    }

    /// Uses `config` as the user's configuration folder, for tests and portable installs.
    pub fn set_config_folder(&mut self, config: Option<PathBuf>) {
        self.config = config;
        self.packages.clear();
        self.entries.clear();
    }

    /// Follows the project to `folder` after Save As.
    pub(crate) fn relocate(&mut self, folder: &Path, project: &Path) {
        self.folder = folder.join(FOLDER);
        self.trust.set_project(project);
    }

    /// Names the project as the person knows it, for answers that hold for its later edits.
    pub fn set_project(&mut self, project: &Path) {
        self.trust.set_project(project);
    }

    /// Runs every script of this project without asking, for this session only. For projects
    /// that come with the program, such as its test corpus, and for tests.
    pub fn trust_all(&mut self) {
        self.trust.allow_all();
    }

    /// The script files that wait for the person's yes.
    pub fn held(&self) -> Vec<HeldScript> {
        self.entries
            .iter()
            .filter_map(|(file, entry)| {
                entry.held.as_ref().map(|digest| HeldScript {
                    file: file.clone(),
                    digest: digest.clone(),
                })
            })
            .collect()
    }

    /// The person's yes to the text of `file` with hash `digest`, which is what they were
    /// shown; `later` says whether it covers what the file holds afterwards.
    pub fn allow_script(
        &mut self,
        file: &str,
        digest: &str,
        later: LaterEdits,
    ) -> Result<(), String> {
        self.reload();
        let source = match self.entries.get(file) {
            Some(entry) if collet_packages::sha256(entry.source.as_bytes()) == digest => {
                entry.source.clone()
            }
            _ => return Err(format!("`{file}` changed; look at it again")),
        };
        self.trust
            .allow(self.config.as_deref(), file, &source, later)?;
        self.reload();
        Ok(())
    }

    /// The scripts folder (it need not exist).
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// The path of script `file`.
    pub fn path(&self, file: &str) -> PathBuf {
        self.folder.join(file)
    }

    /// Reads the folder again. Returns true if a script was added, removed or changed since
    /// the last call; the caller then takes [`Scripts::kinds`] again.
    pub fn reload(&mut self) -> bool {
        let mut now: BTreeMap<String, String> = BTreeMap::new();
        if let Ok(list) = std::fs::read_dir(&self.folder) {
            for item in list.flatten() {
                let name = item.file_name().to_string_lossy().into_owned();
                if !valid_name(&name) {
                    continue;
                }
                // A file that cannot be read now (an editor is replacing it) counts as
                // unchanged rather than as removed.
                let source = match std::fs::read_to_string(item.path()) {
                    Ok(text) => text,
                    Err(_) => match self.entries.get(&name) {
                        Some(old) => old.source.clone(),
                        None => continue,
                    },
                };
                now.insert(name, source);
            }
        }
        let mut changed = false;
        self.entries.retain(|name, _| {
            let keep = now.contains_key(name);
            changed |= !keep;
            keep
        });
        let record = self.trust.read(self.config.as_deref());
        for (name, source) in now {
            let same = self.entries.get(&name).filter(|e| e.source == source);
            // A text that loaded stays loaded; one that waits is looked at again.
            if same.is_some_and(|e| e.held.is_none()) {
                continue;
            }
            let allowed = self.trust.allows(&record, &name, &source);
            if same.is_some() && !allowed {
                continue;
            }
            changed = true;
            let good = self.entries.remove(&name).and_then(|e| e.good);
            if !allowed {
                // What loaded before stays the feature type, failing with the reason.
                let entry = Entry {
                    held: Some(collet_packages::sha256(source.as_bytes())),
                    load_error: Some(trust::reason(&name)),
                    source,
                    good,
                    clash_error: None,
                };
                self.entries.insert(name, entry);
                continue;
            }
            let file = format!("{FOLDER}/{name}");
            let entry = match Script::load(PACKAGE, &file, &source, self.limits.clone()) {
                Ok(script) => Entry {
                    source,
                    good: Some(Arc::new(script)),
                    load_error: None,
                    clash_error: None,
                    held: None,
                },
                Err(error) => Entry {
                    source,
                    good,
                    load_error: Some(error.to_string()),
                    clash_error: None,
                    held: None,
                },
            };
            self.entries.insert(name, entry);
        }
        if changed {
            self.mark_clashes();
        }
        self.reload_packages() || changed
    }

    /// Reads the installed packages again. Returns true if any came, went or changed.
    fn reload_packages(&mut self) -> bool {
        let (records, error) = match collet_packages::installed(&self.folder) {
            Ok(lock) => (lock.packages, None),
            Err(e) => (BTreeMap::new(), Some(e.to_string())),
        };
        let mut changed = self.record_error != error;
        self.record_error = error;
        let allowed = Allowed::open(self.config.as_deref());
        let mut now = BTreeMap::new();
        for (name, record) in records.iter().filter(|(_, r)| r.kind == Kind::Scripts) {
            let previous = self.packages.remove(name);
            let (loaded, differs) =
                packages::load(&self.folder, name, record, &allowed, &self.limits, previous);
            changed |= differs;
            now.insert(name.clone(), loaded);
        }
        changed |= !self.packages.is_empty();
        self.packages = now;
        changed
    }

    /// The installed script packages, by name.
    pub fn packages(&self) -> Vec<PackageInfo> {
        self.packages.values().map(|p| p.info.clone()).collect()
    }

    /// The registry the person set, unless `given` names another.
    pub fn registry(&self, given: Option<&str>) -> Result<Location, String> {
        let set = || self.config.as_deref().and_then(registry_setting);
        let text = given.map(str::to_owned).or_else(set).unwrap_or_default();
        Location::parse(&text).map_err(|e| e.to_string())
    }

    /// The download and unpacking of one package, to run on a thread of its own. Scripts go
    /// into the project, a plugin into the person's `plugins/` folder. Call
    /// [`Scripts::reload`] once it is done.
    pub fn install_job(
        &self,
        registry: Option<&str>,
        name: &str,
        version: Option<&str>,
        plugin: bool,
    ) -> Result<impl FnOnce() -> Result<(), String> + Send + use<>, String> {
        let location = self.registry(registry)?;
        let (root, kind) = if plugin {
            let config = self.config.as_deref();
            let config = config.ok_or("there is no configuration folder for plugins")?;
            (config.join("plugins"), Kind::Plugin)
        } else {
            (self.folder.clone(), Kind::Scripts)
        };
        let (name, version) = (name.to_owned(), version.map(str::to_owned));
        Ok(move || {
            std::fs::create_dir_all(&root)
                .map_err(|e| format!("making `{}`: {e}", root.display()))?;
            collet_packages::install(&root, &location, &name, version.as_deref(), kind)
                .map(drop)
                .map_err(|e| e.to_string())
        })
    }

    /// Installs or updates a script package from `registry`. It does not run until
    /// [`Scripts::allow_package`].
    pub fn install_package(
        &mut self,
        registry: Option<&str>,
        name: &str,
        version: Option<&str>,
    ) -> Result<PackageInfo, String> {
        self.install_job(registry, name, version, false)?()?;
        self.reload();
        self.package(name)
    }

    /// Removes an installed package.
    pub fn remove_package(&mut self, name: &str) -> Result<(), String> {
        collet_packages::remove(&self.folder, name).map_err(|e| e.to_string())?;
        self.reload();
        Ok(())
    }

    /// The person's yes to running this content of `name` on this computer. `digest` is what
    /// they were shown, so that a package that changed meanwhile is not allowed unseen.
    pub fn allow_package(&mut self, name: &str, digest: &str) -> Result<PackageInfo, String> {
        self.reload();
        let info = self.package(name)?;
        if info.digest != digest {
            return Err(format!("package {name} changed; look at it again"));
        }
        if let PackageState::Changed(what) = &info.state {
            return Err(what.clone());
        }
        if self.config.is_none() {
            return Err("there is no configuration folder to remember the answer in".to_owned());
        }
        Allowed::open(self.config.as_deref())
            .allow(name, digest)
            .map_err(|e| e.to_string())?;
        self.reload();
        self.package(name)
    }

    fn package(&self, name: &str) -> Result<PackageInfo, String> {
        self.packages
            .get(name)
            .map(|p| p.info.clone())
            .ok_or_else(|| {
                self.record_error
                    .clone()
                    .unwrap_or_else(|| format!("{name} is not installed"))
            })
    }

    /// Marks every pair (or larger group) of loaded scripts that declare the same feature type
    /// name with a clash error on each entry, and clears the clash when only one remains.
    fn mark_clashes(&mut self) {
        let mut by_type: BTreeMap<String, (String, Vec<String>)> = BTreeMap::new();
        for (name, entry) in &self.entries {
            if entry.load_error.is_none()
                && let Some(script) = &entry.good
            {
                let type_name = script.type_name().to_owned();
                let id = script.definition().id.clone();
                by_type
                    .entry(type_name)
                    .or_insert_with(|| (id, Vec::new()))
                    .1
                    .push(name.clone());
            }
        }
        for entry in self.entries.values_mut() {
            entry.clash_error = None;
        }
        for (id, files) in by_type.into_values() {
            if files.len() < 2 {
                continue;
            }
            let paths: Vec<String> = files.iter().map(|f| format!("{FOLDER}/{f}")).collect();
            let message = match paths.as_slice() {
                [a, b] => format!("{a} and {b} both declare id '{id}'; rename one"),
                [head @ .., last] => {
                    format!(
                        "{} and {last} all declare id '{id}'; rename one",
                        head.join(", ")
                    )
                }
                _ => unreachable!(),
            };
            for file in files {
                if let Some(entry) = self.entries.get_mut(&file) {
                    entry.clash_error = Some(message.clone());
                }
            }
        }
    }

    /// The built-in feature types and the scripts' types.
    pub fn kinds(&self) -> Arc<FeatureSet> {
        let mut set = crate::library::with_library(collet_features::builtin());
        for entry in self.entries.values() {
            match (&entry.good, entry.error()) {
                (Some(script), None) => set = set.with(script.clone()),
                (Some(script), Some(error)) => {
                    set = set.with(Arc::new(Broken {
                        last: script.clone(),
                        error: error.to_owned(),
                    }));
                }
                (None, _) => {}
            }
        }
        for kind in self.packages.values().flat_map(|p| &p.kinds) {
            set = set.with(kind.clone());
        }
        Arc::new(set)
    }

    /// One row per script file, by name.
    pub fn infos(&self) -> Vec<ScriptInfo> {
        self.entries
            .iter()
            .map(|(file, entry)| ScriptInfo {
                file: file.clone(),
                type_name: entry.good.as_ref().map(|s| s.type_name().to_owned()),
                error: entry.error().map(str::to_owned),
            })
            .chain(self.packages.values().flat_map(|p| p.scripts.clone()))
            .collect()
    }

    /// The file that declares feature type `type_name`.
    pub fn file_of(&self, type_name: &str) -> Option<String> {
        if let Some(script) = self
            .packages
            .values()
            .flat_map(|p| &p.scripts)
            .find(|s| s.type_name.as_deref() == Some(type_name))
        {
            return Some(script.file.clone());
        }
        self.entries.iter().find_map(|(file, entry)| {
            if entry.clash_error.is_some() {
                return None;
            }
            let good = entry.good.as_ref()?;
            (good.type_name() == type_name).then(|| file.clone())
        })
    }

    /// Writes script `file` (a name such as `hex-nut.ts`) with `source`, replacing the file
    /// by a rename so that an editor or the reload never sees half of it. Not an undo step:
    /// scripts are files, not document content.
    pub fn write(&mut self, file: &str, source: &str) -> Result<(), String> {
        if !valid_name(file) {
            return Err(format!(
                "`{file}` is not a script name: use lower-case letters, digits and dashes, \
                 ending in .ts"
            ));
        }
        // Written by Collet on this computer: it runs without a question.
        self.trust
            .allow(self.config.as_deref(), file, source, LaterEdits::Ask)?;
        std::fs::create_dir_all(&self.folder)
            .map_err(|e| format!("making `{}`: {e}", self.folder.display()))?;
        let target = self.path(file);
        let temp = self.folder.join(format!(".{file}.tmp"));
        std::fs::write(&temp, source).map_err(|e| format!("writing `{}`: {e}", temp.display()))?;
        std::fs::rename(&temp, &target).map_err(|e| {
            let _ = std::fs::remove_file(&temp);
            format!("writing `{}`: {e}", target.display())
        })
    }
}

/// `[a-z0-9-]+.ts`: no folders, no dots in front, nothing a file system treats specially.
pub fn valid_name(name: &str) -> bool {
    let Some(stem) = name.strip_suffix(".ts") else {
        return false;
    };
    !stem.is_empty()
        && stem.len() <= 64
        && stem
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// The program and arguments that open `path` for editing: Visual Studio Code if `code` can
/// be found on the path, else the system's own opener.
pub fn editor_command(path: &Path, has_code: bool) -> (String, Vec<String>) {
    let file = path.display().to_string();
    if has_code {
        return ("code".to_owned(), vec![file]);
    }
    if cfg!(windows) {
        (
            "cmd".to_owned(),
            vec!["/C".into(), "start".into(), String::new(), file],
        )
    } else if cfg!(target_os = "macos") {
        ("open".to_owned(), vec![file])
    } else {
        ("xdg-open".to_owned(), vec![file])
    }
}

/// Opens `path` with whatever the system opens such a file with, and returns at once.
pub fn open_with_system(path: &Path) -> Result<(), String> {
    spawn(editor_command(path, false))
}

/// Opens `path` in an outside editor ([`editor_command`]) and returns at once.
pub fn open_in_editor(path: &Path) -> Result<(), String> {
    spawn(editor_command(path, which_code()))
}

fn spawn((program, args): (String, Vec<String>)) -> Result<(), String> {
    collet_core::process::hide_console(&mut std::process::Command::new(&program))
        .args(&args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("could not start `{program}`: {e}"))
}

fn which_code() -> bool {
    let Some(path) = std::env::var_os("PATH") else {
        return false;
    };
    let names: &[&str] = if cfg!(windows) {
        &["code.cmd", "code.exe"]
    } else {
        &["code"]
    };
    std::env::split_paths(&path).any(|dir| names.iter().any(|n| dir.join(n).is_file()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_names_are_plain() {
        for good in ["a.ts", "hex-nut.ts", "m3.ts"] {
            assert!(valid_name(good), "{good}");
        }
        for bad in [
            ".ts",
            "A.ts",
            "a b.ts",
            "a/b.ts",
            "..ts",
            "a.js",
            "a",
            "a_b.ts",
            ".a.ts.tmp",
        ] {
            assert!(!valid_name(bad), "{bad}");
        }
    }

    #[test]
    fn the_editor_is_code_when_it_can_be_found() {
        let (program, args) = editor_command(Path::new("/p/scripts/a.ts"), true);
        assert_eq!(program, "code");
        assert_eq!(args, ["/p/scripts/a.ts"]);
        let (program, _) = editor_command(Path::new("/p/scripts/a.ts"), false);
        assert_ne!(program, "code");
    }
}
