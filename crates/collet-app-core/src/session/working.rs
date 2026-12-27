//! The part of the working state that is kept with a saved project: which configuration of
//! each part is active, so that a project reopens as it was saved (ADR-0039). It lives in
//! `.collet-meta/`, outside the document, and travels in a `.colletprt` file.

use std::collections::BTreeMap;
use std::path::Path;

use collet_commands::Snapshot;
use collet_core::{ConfigId, DocId};
use serde::{Deserialize, Serialize};

use super::{SessionError, io};
use crate::package;

const FILE: &str = ".collet-meta/state.json";

#[derive(Default, Serialize, Deserialize)]
struct State {
    /// The active configuration of each part that is not in Default.
    #[serde(default)]
    configurations: BTreeMap<DocId, ConfigId>,
}

/// Writes the state of `document` into the project in `folder`; no file when there is none.
pub(super) fn write(folder: &Path, document: &Snapshot) -> Result<(), SessionError> {
    let path = folder.join(FILE);
    let failed = || format!("writing `{}`", path.display());
    if document.active.is_empty() {
        return match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(io(failed())(e)),
            _ => Ok(()),
        };
    }
    let state = State {
        configurations: document.active.clone(),
    };
    let mut text =
        serde_json::to_string_pretty(&state).map_err(|e| io(failed())(std::io::Error::other(e)))?;
    text.push('\n');
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(io(failed()))?;
    }
    package::write_atomic(&path, text.as_bytes())
        .map_err(|e| io(failed())(std::io::Error::other(e)))
}

/// Puts the saved state of the project in `folder` onto `document`. What no longer exists,
/// and a file that cannot be read, are ignored: the part is then in Default.
pub(super) fn read(folder: &Path, document: &mut Snapshot) {
    let Some(state) = std::fs::read_to_string(folder.join(FILE))
        .ok()
        .and_then(|text| serde_json::from_str::<State>(&text).ok())
    else {
        return;
    };
    for (part, configuration) in state.configurations {
        let exists = document
            .project
            .part(&part)
            .is_some_and(|p| p.configuration(&configuration).is_some());
        if exists {
            document.active.insert(part, configuration);
        }
    }
}
