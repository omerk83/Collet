//! Errors of the window application. A Windows release build has no console, so a failure is
//! written to `crash.log` beside the settings and shown in a message box.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

/// The log is started again past this size.
const LIMIT: u64 = 1 << 20;

/// True where nothing printed can be seen.
const SILENT: bool = cfg!(all(windows, not(debug_assertions)));

fn log_file() -> Option<PathBuf> {
    collet_ui::settings::file().map(|settings| settings.with_file_name("crash.log"))
}

fn append(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let full = fs::metadata(path).is_ok_and(|m| m.len() > LIMIT);
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(!full)
        .write(true)
        .truncate(full)
        .open(path)?;
    writeln!(file, "Collet {}: {text}", env!("CARGO_PKG_VERSION"))
}

/// Records `message` and, where there is no console, shows it.
pub fn report(message: &str) {
    eprintln!("{message}");
    if !SILENT {
        return;
    }
    let mut shown = message.to_owned();
    if let Some(path) = log_file()
        && append(&path, message).is_ok()
    {
        shown = format!("{message}\n\nThis was written to {}", path.display());
    }
    collet_ui::show_error(&shown);
}

/// Records every panic, and shows one that ends the program.
pub fn install_hook() {
    if !SILENT {
        return;
    }
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        before(info);
        let text = info.to_string();
        if std::thread::current().name() == Some("main") {
            // On its own thread: a message box here would run the broken window's events.
            let shown = std::thread::spawn(move || {
                report(&format!("Collet has to close. {text}"));
            });
            // Nothing to do if showing it failed too.
            let _ = shown.join();
        } else if let Some(path) = log_file() {
            // A worker's panic does not end the program.
            let _ = append(&path, &text);
        }
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_log_grows_and_starts_again_when_full() {
        let folder = std::env::temp_dir().join(format!("collet-crash-{}", std::process::id()));
        let path = folder.join("crash.log");
        append(&path, "one").expect("writes");
        append(&path, "two").expect("writes");
        let text = fs::read_to_string(&path).expect("reads");
        assert!(text.contains("one") && text.contains("two"));
        fs::write(&path, vec![b'x'; LIMIT as usize + 1]).expect("fills");
        append(&path, "three").expect("writes");
        let text = fs::read_to_string(&path).expect("reads");
        assert!(text.contains("three") && !text.contains('x'));
        fs::remove_dir_all(folder).expect("removes");
    }
}
