//! `collet-cli packages`: install, update, remove and allow script and plugin packages, and
//! write a registry's index (task 24-1).

use std::path::Path;

use collet_app_core::scripts::LaterEdits;
use collet_app_core::{PackageInfo, PackageState, Session};
use collet_packages::{
    INDEX, Index, Kind, Location, config_folder, installed, registry_setting, write_index,
};
use serde_json::{Value, json};

use crate::{Args, Outcome, USAGE, fail, ok};

/// Runs `packages <what> [<name>]`.
pub(crate) fn run(words: &[&str], args: &Args) -> Outcome {
    if !args.only(&["project", "registry", "version", "plugin", "yes"]) {
        return fail(USAGE);
    }
    let outcome = match words {
        ["index", folder] => write_index(Path::new(folder))
            .map(|index| json!({"packages": listed(&index)}))
            .map_err(|e| e.to_string()),
        ["available"] => available(args.value("registry")),
        ["list"] if args.flag("plugin") => plugins().and_then(|root| {
            let lock = installed(&root).map_err(|e| e.to_string())?;
            Ok(json!(lock.packages))
        }),
        ["list"] => in_project(args, |session| {
            Ok(Value::Array(session.packages().iter().map(shown).collect()))
        }),
        ["install" | "update", name] if args.flag("plugin") => plugins().and_then(|root| {
            let registry = registry(args.value("registry"))?;
            std::fs::create_dir_all(&root).map_err(|e| format!("{}: {e}", root.display()))?;
            collet_packages::install(&root, &registry, name, args.value("version"), Kind::Plugin)
                .map(|p| json!({"installed": name, "version": p.version}))
                .map_err(|e| e.to_string())
        }),
        ["install" | "update", name] => in_project(args, |session| {
            session
                .install_package(args.value("registry"), name, args.value("version"))
                .map(|p| shown(&p))
        }),
        ["remove", name] if args.flag("plugin") => plugins().and_then(|root| {
            collet_packages::remove(&root, name)
                .map(|()| json!({"removed": name}))
                .map_err(|e| e.to_string())
        }),
        ["remove", name] => in_project(args, |session| {
            session
                .remove_package(name)
                .map(|()| json!({"removed": name}))
        }),
        ["allow", name] => in_project(args, |session| {
            let package = session
                .packages()
                .into_iter()
                .find(|p| p.name == *name)
                .ok_or_else(|| format!("{name} is not installed"))?;
            if !args.flag("yes") {
                return Ok(json!({
                    "package": shown(&package),
                    "warning": WARNING,
                    "allowed": false,
                }));
            }
            session
                .allow_package(name, &package.digest)
                .map(|p| shown(&p))
        }),
        _ => return fail(USAGE),
    };
    match outcome {
        Ok(value) => ok(&value),
        Err(e) => fail(e),
    }
}

/// Runs `scripts <what> [<file>]`: the project's own script files.
pub(crate) fn scripts(words: &[&str], args: &Args) -> Outcome {
    if !args.only(&["project", "yes", "later-edits"]) {
        return fail(USAGE);
    }
    let outcome = match words {
        ["list"] => in_project(args, |session| {
            let waits: Vec<String> = session.held_scripts().into_iter().map(|h| h.file).collect();
            Ok(Value::Array(
                session
                    .scripts()
                    .into_iter()
                    .map(|s| {
                        let waits = waits.contains(&s.file);
                        json!({"file": s.file, "waits": waits, "error": s.error})
                    })
                    .collect(),
            ))
        }),
        ["allow", file] => in_project(args, |session| {
            let held = session
                .held_scripts()
                .into_iter()
                .find(|h| h.file == *file)
                .ok_or_else(|| format!("{file} does not wait for permission"))?;
            if !args.flag("yes") {
                return Ok(json!({
                    "file": file,
                    "warning": WARNING,
                    "allowed": false,
                }));
            }
            session
                .allow_script(
                    file,
                    &held.digest,
                    if args.flag("later-edits") {
                        LaterEdits::Always
                    } else {
                        LaterEdits::Ask
                    },
                )
                .map(|()| json!({"file": file, "allowed": true}))
        }),
        _ => return fail(USAGE),
    };
    match outcome {
        Ok(value) => ok(&value),
        Err(e) => fail(e),
    }
}

/// What the person is told before a package's scripts may run.
const WARNING: &str = "A project's or package's scripts run when features made with them are rebuilt. They \
                       are sandboxed (no files, no network), but they decide what your model \
                       is. Allow only a source you trust: run again with --yes.";

fn shown(package: &PackageInfo) -> Value {
    let (state, detail) = match &package.state {
        PackageState::Ready => ("ready", None),
        PackageState::NeedsPermission => ("needs-permission", None),
        PackageState::Changed(what) => ("changed", Some(what.clone())),
    };
    json!({
        "name": package.name,
        "version": package.version,
        "source": package.source,
        "state": state,
        "detail": detail,
    })
}

fn listed(index: &Index) -> Value {
    index
        .packages
        .iter()
        .map(|e| {
            json!({
                "name": e.name,
                "version": e.version,
                "kind": e.kind,
                "description": e.description,
            })
        })
        .collect()
}

fn registry(given: Option<&str>) -> Result<Location, String> {
    let set = || config_folder().as_deref().and_then(registry_setting);
    let text = given.map(str::to_owned).or_else(set).unwrap_or_default();
    Location::parse(&text).map_err(|e| e.to_string())
}

fn available(given: Option<&str>) -> Result<Value, String> {
    let bytes = registry(given)?
        .read_index()
        .map_err(|e| format!("{INDEX}: {e}"))?;
    Ok(listed(&bytes))
}

/// The user's plugin folder.
fn plugins() -> Result<std::path::PathBuf, String> {
    config_folder()
        .map(|c| c.join("plugins"))
        .ok_or_else(|| "there is no configuration folder".to_owned())
}

/// Runs `work` on the project, which no other program may have open, and saves nothing: the
/// package files are written as they are installed.
fn in_project(
    args: &Args,
    work: impl FnOnce(&mut Session) -> Result<Value, String>,
) -> Result<Value, String> {
    let project = args.value("project").ok_or(USAGE)?;
    let mut session = Session::open_exclusive(Path::new(project)).map_err(|e| e.to_string())?;
    let result = work(&mut session);
    let closed = session.close().map_err(|e| e.to_string());
    result.and_then(|value| closed.map(|()| value))
}
