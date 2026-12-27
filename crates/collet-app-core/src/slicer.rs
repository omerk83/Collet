//! `print.send_to_slicer` and the opening of OrcaSlicer (ADR-0012).
//!
//! The command writes the part's STEP (or 3MF) to a fixed path next to the project and leaves the
//! document alone. Opening the slicer is the window's job ([`open`]): the command stays free
//! of processes so scripts, the agent and tests can run it anywhere.

use std::path::Path;

use collet_commands::CommandError;
use collet_commands::builtin::export::{ExportedBody, SendParams, SendResult, SlicerFile};
use collet_io::Body;
use serde_json::Value;

use crate::export::{checked_part, tessellation, visible_bodies};
use crate::session::Session;

/// The id of the command this module runs.
pub const COMMAND: &str = "print.send_to_slicer";

/// Runs `print.send_to_slicer` on the working copy of `session`.
pub fn run(session: &mut Session, params: Value) -> Result<Value, CommandError> {
    let params: SendParams = serde_json::from_value(if params.is_null() {
        Value::Object(Default::default())
    } else {
        params
    })
    .map_err(|e| CommandError::InvalidParams(e.to_string()))?;
    let format = params.format.unwrap_or_default();
    let (part_name, bytes, bodies) = match format {
        SlicerFile::ThreeMf => {
            let tolerance = tessellation(params.tolerance)?;
            let (part_name, named) = visible_bodies(session, params.part.as_ref(), &tolerance)?;
            let bodies: Vec<Body<'_>> = named
                .iter()
                .map(|(name, mesh)| Body { name, mesh })
                .collect();
            let bytes = collet_io::write_3mf(&part_name, &bodies)
                .map_err(|e| CommandError::Rejected(e.to_string()))?;
            let listed = named
                .iter()
                .map(|(name, mesh)| ExportedBody {
                    name: name.clone(),
                    triangles: mesh.triangles.len(),
                })
                .collect();
            (part_name, bytes, listed)
        }
        SlicerFile::Step => {
            let (part_id, part_name) = checked_part(session, params.part.as_ref())?;
            let snapshot = session.bus().working().clone();
            let bytes = session
                .modeler()
                .export_step(&snapshot, &part_id)
                .map_err(CommandError::Rejected)?;
            (part_name, bytes, Vec::new())
        }
    };

    // Next to the project folder or the `.colletprt` file.
    let base = if session.path().is_dir() {
        session.path().to_owned()
    } else {
        session
            .path()
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .to_owned()
    };
    let target = collet_slicer::slicer_path_with(&base, &part_name, format.extension());
    let replaced = target.exists();
    if let Some(folder) = target.parent() {
        std::fs::create_dir_all(folder)
            .map_err(|e| CommandError::Rejected(format!("creating `{}`: {e}", folder.display())))?;
    }
    crate::package::write_atomic(&target, &bytes)
        .map_err(|e| CommandError::Rejected(format!("writing `{}`: {e}", target.display())))?;
    let result = SendResult {
        path: target.display().to_string(),
        format,
        replaced,
        bodies,
        bytes: bytes.len() as u64,
    };
    serde_json::to_value(&result).map_err(|e| CommandError::Rejected(e.to_string()))
}

/// What opening the slicer did, as words for the person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opened {
    /// The sentence to show.
    pub message: String,
    /// True if OrcaSlicer could not be found or started (an error, not a success).
    pub failed: bool,
}

/// After the file at `path` is written: starts OrcaSlicer with it, or, if this was a re-send
/// and OrcaSlicer is open, says how to reload. Looks for OrcaSlicer on this computer.
pub fn open(path: &Path, replaced: bool) -> Opened {
    let installs = collet_slicer::detect(&collet_slicer::Search::from_system());
    open_with(&installs, path, replaced, collet_slicer::is_running())
}

/// [`open`] with the installs and the running state given (tests).
pub fn open_with(
    installs: &[collet_slicer::SlicerInstall],
    path: &Path,
    replaced: bool,
    running: bool,
) -> Opened {
    let file = path.display();
    let Some(install) = installs.first() else {
        return Opened {
            message: format!(
                "{} Wrote {file}; open it in your slicer yourself.",
                collet_slicer::SlicerError::NotFound
            ),
            failed: true,
        };
    };
    match collet_slicer::step(replaced, running) {
        collet_slicer::Step::ReloadInSlicer => Opened {
            message: collet_slicer::RELOAD_HINT.to_owned(),
            failed: false,
        },
        collet_slicer::Step::Launch => match collet_slicer::launch(install, path) {
            Ok(()) => Opened {
                message: format!("Sent {file} to OrcaSlicer."),
                failed: false,
            },
            Err(e) => Opened {
                message: format!("{e}. The file is at {file}."),
                failed: true,
            },
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_a_slicer_the_file_is_still_named() {
        let opened = open_with(&[], Path::new("/p/a.3mf"), false, false);
        assert!(opened.failed);
        assert!(opened.message.contains("/p/a.3mf"));
    }

    #[test]
    fn a_resend_into_an_open_slicer_gives_the_reload_hint() {
        let install = collet_slicer::SlicerInstall {
            launcher: collet_slicer::Launcher::Flatpak,
            location: "x".into(),
        };
        let opened = open_with(&[install], Path::new("/p/a.3mf"), true, true);
        assert!(!opened.failed);
        assert!(opened.message.contains("Reload from disk"));
    }
}
