//! `collet`: the desktop application.
//!
//! ```text
//! collet [<project folder>] [--kernel occt|solidcore|mock]
//! ```
//!
//! A Windows release build is a window program: no console opens beside it (see [`crash`]).

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod crash;

use std::path::PathBuf;
use std::process::ExitCode;

use collet_app_core::KernelChoice;
use collet_ui::Options;

const USAGE: &str = "usage: collet [<project folder>] [--kernel occt|solidcore|mock]";

fn options(args: &[String]) -> Result<Options, String> {
    let mut options = Options::default();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        if arg == "--kernel" {
            let name = args.next().ok_or(USAGE)?;
            let kernel = KernelChoice::named(name).ok_or(USAGE)?;
            options.kernel = Some(kernel);
        } else if arg.starts_with("--") || options.project.is_some() {
            return Err(USAGE.to_owned());
        } else {
            options.project = Some(PathBuf::from(arg));
        }
    }
    Ok(options)
}

fn main() -> ExitCode {
    crash::install_hook();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let options = options(&args).map(|mut options| {
        options.settings = collet_ui::settings::file();
        options
    });
    match options.and_then(collet_ui::run) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            crash::report(&message);
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Options, String> {
        options(&args.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>())
    }

    #[test]
    fn arguments() {
        let none = parse(&[]).expect("no arguments are fine");
        assert!(none.project.is_none() && none.kernel.is_none());
        let both = parse(&["plate", "--kernel", "mock"]).expect("parses");
        assert_eq!(both.project, Some(PathBuf::from("plate")));
        assert_eq!(both.kernel, Some(KernelChoice::Mock));
        assert!(parse(&["a", "b"]).is_err());
        assert!(parse(&["--kernel"]).is_err());
        assert!(parse(&["--kernel", "acis"]).is_err());
        assert!(parse(&["--fast"]).is_err());
    }
}
