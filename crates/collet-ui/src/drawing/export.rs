//! Export (PDF, DXF) and Print of the drawing shown, made off the window's thread.

use std::path::{Path, PathBuf};

use collet_app_core::{Actor, PendingCheck, open_with_system};
use serde_json::{Value, json};

use crate::Model;
use crate::actions::Notice;

/// An export on its way.
pub(crate) struct Export {
    pending: PendingCheck,
    /// Open the file made, to print it.
    print: bool,
}

/// Where the PDF to print goes: a plain name in the temporary folder, so that no character
/// of the drawing's name reaches the system's opener.
pub(crate) fn print_file(name: &str) -> PathBuf {
    let plain: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .take(40)
        .collect();
    std::env::temp_dir().join(format!("collet-print-{plain}-{}.pdf", std::process::id()))
}

impl Model {
    /// True while an export or a print is being made.
    pub(crate) fn exporting(&self) -> bool {
        self.drawing.as_ref().is_some_and(|s| s.export.is_some())
    }

    /// Writes every sheet to `file`; `print` opens it afterwards.
    pub(crate) fn start_export(&mut self, file: &Path, format: &str, print: bool) {
        if self.exporting() {
            return;
        }
        let (Some(state), Some(session)) = (&mut self.drawing, &mut self.session) else {
            return;
        };
        let params = json!({"drawing": state.doc, "path": file, "format": format});
        match session.start_export(params.clone()) {
            Ok(Some(pending)) => {
                state.export = Some(Export { pending, print });
                self.notice = Some(Notice {
                    text: "Exporting…".to_owned(),
                    error: false,
                });
            }
            // A kernel made elsewhere has no thread of its own.
            Ok(None) => {
                let done = session
                    .run(Actor::User, "drawing.export", params)
                    .map_err(|e| e.to_string());
                self.exported(done, print);
            }
            Err(e) => self.exported(Err(e.to_string()), print),
        }
    }

    /// Takes in a finished export. True while one is on its way.
    pub(crate) fn follow_export(&mut self) -> bool {
        let Some(export) = self.drawing.as_mut().and_then(|s| s.export.as_mut()) else {
            return false;
        };
        let Some(answer) = export.pending.poll() else {
            return true;
        };
        let print = export.print;
        if let Some(state) = &mut self.drawing {
            state.export = None;
        }
        self.exported(answer, print);
        false
    }

    /// Says how an export went, and opens what is to be printed.
    fn exported(&mut self, done: Result<Value, String>, print: bool) {
        let what = if print { "Print" } else { "Export" };
        let done = match done {
            Ok(done) => done,
            Err(e) => {
                self.notice = Some(Notice {
                    text: format!("{what}: {e}"),
                    error: true,
                });
                return;
            }
        };
        let texts = |key: &str| -> Vec<&str> {
            let all = done[key].as_array().map(Vec::as_slice).unwrap_or_default();
            all.iter().filter_map(Value::as_str).collect()
        };
        let files = texts("files");
        let mut text = if print {
            "Opened the drawing for printing".to_owned()
        } else {
            format!("Exported {}", files.join(", "))
        };
        let warnings = texts("warnings");
        if !warnings.is_empty() {
            text = format!("{text}. {}", warnings.join("; "));
        }
        let mut error = !warnings.is_empty();
        if print
            && let Some(file) = files.first()
            && let Err(e) = open_with_system(Path::new(file))
        {
            text = format!("Print: {e}. The PDF is at {file}");
            error = true;
        }
        self.notice = Some(Notice { text, error });
    }
}
