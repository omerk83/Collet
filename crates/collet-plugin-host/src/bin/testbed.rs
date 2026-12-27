//! A plugin that misbehaves on purpose, for the host's tests. The first argument says how:
//! `ok`, `crash`, `hang`, `hang_start`, `garbage`, `exit_start`, `crash_late`.

use std::io::{BufRead, Write};
use std::time::Duration;

use collet_plugin_host::sdk::serve;
use serde_json::json;

fn main() {
    let mode = std::env::args().nth(1).unwrap_or_else(|| "ok".to_owned());
    match mode.as_str() {
        // Never answers `initialize`.
        "hang_start" => std::thread::sleep(Duration::from_secs(600)),
        "exit_start" => {
            eprintln!("cannot start: missing library");
            std::process::exit(4);
        }
        "late_words" => {
            std::thread::sleep(Duration::from_millis(150));
            eprintln!("last words");
            return;
        }
        _ => {}
    }
    serve("Testbed", |command, params, link| {
        match (mode.as_str(), command) {
            ("crash", _) => {
                eprintln!("about to fail");
                std::process::exit(3);
            }
            // Ends before what it said has all been written: a second process keeps the
            // error output open and writes to it a moment later.
            ("crash_late", _) => {
                let again = std::env::current_exe().and_then(|program| {
                    std::process::Command::new(program)
                        .arg("late_words")
                        .stdin(std::process::Stdio::null())
                        .stdout(std::process::Stdio::null())
                        .spawn()
                });
                if let Err(e) = again {
                    eprintln!("cannot start again: {e}");
                }
                std::process::exit(3);
            }
            ("hang", _) => {
                std::thread::sleep(Duration::from_secs(600));
                Ok(json!(null))
            }
            ("garbage", _) => {
                let mut out = std::io::stdout().lock();
                let _ = writeln!(out, "this is not json");
                let _ = out.flush();
                drop(out);
                // Keep reading so the host decides, not a broken pipe.
                let _ = std::io::stdin().lock().lines().next();
                Ok(json!(null))
            }
            (_, "echo") => Ok(params.clone()),
            (_, "propose") => {
                link.propose(
                    "Plugin test",
                    vec![("part.create".to_owned(), json!({"name": "From plugin"}))],
                )?;
                Ok(json!({"proposed": true}))
            }
            (_, "model") => link.model(),
            (_, other) => Err(format!("unknown command `{other}`")),
        }
    });
}
