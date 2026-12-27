//! Scripted feature types in the window (R7-2).
//!
//! The window has no script editor: a script is a `.ts` file in the project's `scripts/`
//! folder, opened in Visual Studio Code or the system's editor. The window looks at the
//! folder twice a second and, when a file changed, loads it again and builds the part again.

use std::path::Path;
use std::time::{Duration, Instant};

use crate::Model;
use crate::actions::Notice;

/// How the window follows the scripts folder.
pub struct ScriptWatch {
    last: Option<Instant>,
    /// How often the folder is looked at. Tests set it to zero.
    pub every: Duration,
    /// Opens a script for editing. Tests replace it.
    pub opener: fn(&Path) -> Result<(), String>,
}

impl Default for ScriptWatch {
    fn default() -> Self {
        ScriptWatch {
            last: None,
            every: Duration::from_millis(500),
            opener: collet_app_core::scripts::open_in_editor,
        }
    }
}

impl Model {
    /// Looks at the scripts folder (at most as often as [`ScriptWatch::every`]). If a script
    /// changed, loads it, builds again and says in the status line which script does not
    /// load. Returns true if the model was built again.
    pub fn watch_scripts(&mut self) -> bool {
        let now = Instant::now();
        if self
            .script_watch
            .last
            .is_some_and(|last| now.duration_since(last) < self.script_watch.every)
        {
            return false;
        }
        self.script_watch.last = Some(now);
        let Some(session) = self.session.as_mut() else {
            return false;
        };
        if !session.reload_scripts() {
            return false;
        }
        let broken = session
            .scripts()
            .into_iter()
            .find_map(|info| info.error)
            .map(|error| Notice {
                text: error,
                error: true,
            });
        self.show_document();
        self.revision += 1;
        if broken.is_some() {
            self.notice = broken;
        }
        true
    }

    /// Opens the script that declares `type_name` in an outside editor.
    pub fn open_script(&mut self, type_name: &str) {
        let Some(path) = self
            .session
            .as_ref()
            .and_then(|session| session.script_path_of(type_name))
        else {
            self.notice = Some(Notice {
                text: "The script of this feature is not in the project's scripts folder."
                    .to_owned(),
                error: true,
            });
            return;
        };
        self.notice = Some(match (self.script_watch.opener)(&path) {
            Ok(()) => Notice {
                text: format!("Opened {} in the editor", path.display()),
                error: false,
            },
            Err(text) => Notice { text, error: true },
        });
    }
}
