//! Sharing a `.colletprt` or `.colletasm` file between calls: a server that runs one call at a
//! time must not keep the file from a window that wants to open it in between.

use super::{Session, SessionError};
use crate::lock::ProjectLock;
use crate::package;

impl Session {
    /// Lets go of a package's lock until [`Session::resume`], keeping the session and its undo
    /// history. A folder session is not touched.
    pub fn pause(&mut self) {
        if self.package.is_some() {
            self.lock = None;
        }
    }

    /// Takes a paused package's lock again. `false` if the file or its working copy changed
    /// meanwhile: drop the session, without closing it (closing removes the working copy),
    /// and open the file anew. Always `true` for a folder session.
    pub fn resume(&mut self) -> Result<bool, SessionError> {
        let Some(file) = &self.package else {
            return Ok(true);
        };
        if self.lock.is_none() {
            self.lock = Some(ProjectLock::acquire(&self.folder)?);
        }
        let bytes =
            std::fs::read(file).map_err(super::io(format!("reading `{}`", file.display())))?;
        Ok(package::in_step(&self.folder, &bytes))
    }
}
