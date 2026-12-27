//! The script packages installed in a project (task 24-1): `scripts/<package>/`, recorded in
//! `scripts/packages.lock.json`.
//!
//! A package's scripts are run only if its files are what was installed **and** the person
//! allowed this content on this computer. Until then not one line of it runs, not even to read
//! what it declares: its features are named from `package.json` and fail with the reason.

use std::path::Path;
use std::sync::Arc;

use collet_doc::{Feature, Object};
use collet_packages::{Allowed, Installed, Kind, MANIFEST, Manifest, sha256, verify};
use collet_rebuild::{FeatureError, FeatureKind, ModelingApi, Param};
use collet_script::{Limits, Script};

use super::ScriptInfo;

/// Whether an installed package's scripts run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PackageState {
    /// Unchanged and allowed.
    Ready,
    /// The person has not allowed this content to run on this computer.
    NeedsPermission,
    /// Its files are not what was installed.
    Changed(String),
}

/// One installed script package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageInfo {
    /// Its name.
    pub name: String,
    /// The installed version.
    pub version: String,
    /// Where the record says it came from. The record travels with the project, so this is a
    /// claim, not proof.
    pub source: String,
    /// The hash of its content, which is what a permission is for.
    pub digest: String,
    /// Whether it runs.
    pub state: PackageState,
}

/// A feature of a package that may not run.
struct Held {
    type_name: String,
    label: String,
    reason: String,
}

impl FeatureKind for Held {
    fn type_name(&self) -> &str {
        &self.type_name
    }

    fn label(&self) -> &str {
        &self.label
    }

    fn revision(&self) -> &str {
        &self.reason
    }

    fn params(&self) -> Vec<Param> {
        Vec::new()
    }

    fn check(&self, definition: Object) -> Result<Object, String> {
        Ok(definition)
    }

    fn build(&self, _: &Feature, _: &mut dyn ModelingApi) -> Result<(), FeatureError> {
        Err(FeatureError::invalid(self.reason.clone()))
    }
}

/// One package as it was last read.
pub(super) struct Loaded {
    pub(super) info: PackageInfo,
    pub(super) kinds: Vec<Arc<dyn FeatureKind>>,
    pub(super) scripts: Vec<ScriptInfo>,
    /// What it was read from: the package is read again when this differs.
    stamp: String,
}

/// Reads package `name` as installed under `folder` (the project's `scripts/`). `previous` is
/// kept if nothing that decides the outcome has changed.
pub(super) fn load(
    folder: &Path,
    name: &str,
    record: &Installed,
    allowed: &Allowed,
    limits: &Limits,
    previous: Option<Loaded>,
) -> (Loaded, bool) {
    let digest = record.digest();
    let state = match verify(folder, name, record) {
        Err(problem) => PackageState::Changed(problem.0),
        Ok(()) if allowed.allows(name, &digest) => PackageState::Ready,
        Ok(()) => PackageState::NeedsPermission,
    };
    let manifest_text = std::fs::read(folder.join(name).join(MANIFEST)).unwrap_or_default();
    let stamp = format!(
        "{digest} {state:?} {} {}",
        record.source,
        sha256(&manifest_text)
    );
    if let Some(previous) = previous
        && previous.stamp == stamp
    {
        return (previous, false);
    }
    let info = PackageInfo {
        name: name.to_owned(),
        version: record.version.clone(),
        source: record.source.clone(),
        digest,
        state,
    };
    let mut loaded = Loaded {
        info,
        kinds: Vec::new(),
        scripts: Vec::new(),
        stamp,
    };
    let Ok(manifest) = Manifest::parse(&manifest_text) else {
        return (loaded, true);
    };
    if manifest.kind != Kind::Scripts {
        return (loaded, true);
    }
    let reason = match &loaded.info.state {
        PackageState::Ready => None,
        PackageState::NeedsPermission => Some(format!(
            "package {name} {} has not been allowed to run on this computer; allow it first \
             (it says it came from {})",
            record.version, record.source
        )),
        PackageState::Changed(what) => Some(what.clone()),
    };
    for feature in &manifest.features {
        let type_name = format!("script/{name}/{}@{}", feature.id, feature.version);
        let file = format!("{name}/{}", feature.file);
        let outcome = match &reason {
            Some(reason) => Err(reason.clone()),
            None => run_declaration(folder, name, record, &file, &feature.file, limits).and_then(
                |script| {
                    if script.type_name() == type_name {
                        Ok(script)
                    } else {
                        Err(format!(
                            "{file} declares {}, but {MANIFEST} says {type_name}",
                            script.type_name()
                        ))
                    }
                },
            ),
        };
        let error = outcome.as_ref().err().cloned();
        loaded.kinds.push(match outcome {
            Ok(script) => Arc::new(script),
            Err(reason) => Arc::new(Held {
                type_name: type_name.clone(),
                label: feature.id.clone(),
                reason,
            }),
        });
        loaded.scripts.push(ScriptInfo {
            file,
            type_name: Some(type_name),
            error,
        });
    }
    (loaded, true)
}

/// Reads one script of an allowed package. The text that is run is the text that is checked:
/// a file that changed after [`verify`] does not get through.
fn run_declaration(
    folder: &Path,
    package: &str,
    record: &Installed,
    file: &str,
    path: &str,
    limits: &Limits,
) -> Result<Script, String> {
    let source = std::fs::read(folder.join(file)).map_err(|e| format!("{file}: {e}"))?;
    if record
        .files
        .get(path)
        .is_none_or(|hash| !hash.eq_ignore_ascii_case(&sha256(&source)))
    {
        return Err(format!(
            "package {package} was changed after it was installed ({path} differs)"
        ));
    }
    let source = String::from_utf8(source).map_err(|_| format!("{file}: not text"))?;
    Script::load(
        package,
        &format!("{}/{file}", super::FOLDER),
        &source,
        limits.clone(),
    )
    .map_err(|e| e.to_string())
}
