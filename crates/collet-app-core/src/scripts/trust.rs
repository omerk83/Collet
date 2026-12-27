//! Which of a project's own script files may run on this computer.
//!
//! A project that arrives from someone else can carry scripts, and nothing in a file says where
//! it was written. So a script runs only if Collet has seen this very text here before: Collet
//! wrote it, or the person said yes to it. A person who edits their scripts in another program
//! can allow a file's later edits too, for this project at this place: in the window only
//! until the project is closed, because from then on anyone who can write the file could run
//! what they like; with `collet-cli`, until the record is removed.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use collet_packages::{Allowed, sha256};

/// How long a yes covers what a file holds after it was given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaterEdits {
    /// Not at all: the next change asks again.
    Ask,
    /// While the project stays open.
    WhileOpen,
    /// For good, for this file of this project.
    Always,
}

/// A script text that was allowed, by its hash.
const TEXT: &str = "script";
/// A file whose later edits were allowed, by the hash of the project's path and its name.
const EDITS: &str = "script-edits";

/// A script file that waits for the person's yes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldScript {
    /// The file's name inside the scripts folder.
    pub file: String,
    /// The hash of the text that waits.
    pub digest: String,
}

/// The answers that hold for one project's scripts.
pub(super) struct Trust {
    /// The project: its folder, or its `.colletprt` file.
    project: PathBuf,
    /// Set for a project that the program's own tools made, such as a test corpus.
    all: bool,
    /// Keys allowed in this session, also when there is nowhere to remember them.
    session: BTreeSet<String>,
}

impl Trust {
    pub(super) fn new(project: &Path) -> Trust {
        Trust {
            project: project.to_owned(),
            all: false,
            session: BTreeSet::new(),
        }
    }

    pub(super) fn set_project(&mut self, project: &Path) {
        project.clone_into(&mut self.project);
    }

    pub(super) fn allow_all(&mut self) {
        self.all = true;
    }

    /// The record to check files against, read once for a whole folder.
    pub(super) fn read(&self, config: Option<&Path>) -> Allowed {
        Allowed::open(config)
    }

    /// Whether `source`, the text of `file`, may run.
    pub(super) fn allows(&self, record: &Allowed, file: &str, source: &str) -> bool {
        let text = sha256(source.as_bytes());
        let edits = self.edits(file);
        self.all
            || [(TEXT, text), (EDITS, edits)].iter().any(|(kind, key)| {
                record.allows(kind, key) || self.session.contains(&format!("{kind}:{key}"))
            })
    }

    /// Remembers a yes for `source`, and as `later` says for what `file` holds afterwards.
    pub(super) fn allow(
        &mut self,
        config: Option<&Path>,
        file: &str,
        source: &str,
        later: LaterEdits,
    ) -> Result<(), String> {
        let mut record = Allowed::open(config);
        let mut keys = vec![(TEXT, sha256(source.as_bytes()))];
        match later {
            LaterEdits::Ask => {}
            LaterEdits::WhileOpen => {
                self.session.insert(format!("{EDITS}:{}", self.edits(file)));
            }
            LaterEdits::Always => keys.push((EDITS, self.edits(file))),
        }
        for (kind, key) in keys {
            self.session.insert(format!("{kind}:{key}"));
            record.allow(kind, &key).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    fn edits(&self, file: &str) -> String {
        let project = self.project.canonicalize();
        let project = project.as_deref().unwrap_or(&self.project);
        sha256(format!("{}\n{file}", project.display()).as_bytes())
    }
}

/// What a script that waits says of itself.
pub(super) fn reason(file: &str) -> String {
    format!(
        "`{}/{file}` has not been allowed to run on this computer: Collet did not write it \
         here. Allow it first (the question in the window, or `collet-cli scripts allow`)",
        super::FOLDER
    )
}
