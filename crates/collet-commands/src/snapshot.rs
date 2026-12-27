//! The state commands work on.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::Arc;

use collet_core::{ConfigId, DocId, FeatureId};
use collet_doc::{Document, MemFiles, Project, SaveError, configured_part, save};
use sha2::{Digest, Sha256};

/// A project plus the working state that is not part of the saved definition.
///
/// A snapshot is a value. Cloning is cheap, because parts and features are shared.
#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    /// The project.
    pub project: Project,
    /// The rollback bar of each part: the feature it sits in front of. That feature and
    /// everything after it are not built. A part without an entry is built to the end.
    pub rollback: BTreeMap<DocId, FeatureId>,
    /// The active configuration of each part (ADR-0039). A part without an entry is in
    /// Default.
    pub active: BTreeMap<DocId, ConfigId>,
}

impl Snapshot {
    /// A snapshot of `project` with every part built to the end.
    pub fn new(project: Project) -> Self {
        Self {
            project,
            rollback: BTreeMap::new(),
            active: BTreeMap::new(),
        }
    }

    /// The project with every part as its active configuration makes it: what is built,
    /// measured and drawn. Parts in Default are shared with [`Snapshot::project`].
    pub fn effective_project(&self) -> Cow<'_, Project> {
        if self.active.is_empty() {
            return Cow::Borrowed(&self.project);
        }
        let mut project = self.project.clone();
        for document in &mut project.documents {
            let Document::Part(part) = document else {
                continue;
            };
            let configuration = self
                .active
                .get(&part.id)
                .and_then(|id| part.configuration(id));
            if let Some(configuration) = configuration {
                let (made, _) = configured_part(part, &self.project.parameters, configuration);
                *part = Arc::new(made);
            }
        }
        Cow::Owned(project)
    }

    /// The canonical bytes of this snapshot: the project's files exactly as [`save`] writes
    /// them, plus one entry for the working state.
    pub fn canonical(&self) -> Result<BTreeMap<String, String>, SaveError> {
        let mut files = MemFiles::default();
        save(&self.project, &mut files)?;
        let rollback: BTreeMap<&str, &str> = self
            .rollback
            .iter()
            .map(|(part, feature)| (part.as_str(), feature.as_str()))
            .collect();
        let mut working = serde_json::json!({ "rollback": rollback });
        // Left out when every part is in Default, so digests of older journals still match.
        if !self.active.is_empty() {
            let active: BTreeMap<&str, &str> = self
                .active
                .iter()
                .map(|(part, id)| (part.as_str(), id.as_str()))
                .collect();
            working["configurations"] = serde_json::json!(active);
        }
        files
            .files
            .insert("<working-state>".to_owned(), working.to_string());
        Ok(files.files)
    }

    /// SHA-256 of the canonical bytes, in hex. Two snapshots with the same digest are the same
    /// document.
    pub fn digest(&self) -> Result<String, SaveError> {
        let mut hasher = Sha256::new();
        for (path, text) in self.canonical()? {
            // Length prefixes keep (path, text) pairs from running into each other.
            hasher.update((path.len() as u64).to_le_bytes());
            hasher.update(path.as_bytes());
            hasher.update((text.len() as u64).to_le_bytes());
            hasher.update(text.as_bytes());
        }
        Ok(hex(&hasher.finalize()))
    }
}

/// Lower-case hex.
pub(crate) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        })
}

/// SHA-256 of `text`, in hex.
pub(crate) fn sha256(text: &str) -> String {
    hex(&Sha256::digest(text.as_bytes()))
}
