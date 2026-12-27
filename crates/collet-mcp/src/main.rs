//! `collet-mcp`: an MCP server over standard input and output, so that an AI chat (Claude
//! Desktop, Claude Code, any MCP client) can read and change a Collet project.
//!
//! ```text
//! collet-mcp --project <folder or file> [--kernel occt|solidcore|mock] [--create]
//!            [--allow-edits]
//! ```
//!
//! The client starts this program and talks to it over its pipes. Standard output carries
//! protocol messages only; everything else goes to standard error. The tools are the
//! `collet-agent` tool layer: every registry command plus `rebuild`, `undo`, `redo`, `save`,
//! `feature_schema` and `mass_properties`. Each change is one undo step.
//!
//! If a Collet window has the project open, the calls run in that window (it serves them on
//! a local endpoint, `collet_agent::live`), so the person sees each change at once and saves
//! when they choose. Otherwise they run on the folder: reading only, unless the server was
//! started with `--allow-edits`, and then each change is saved at once.
//!
//! The project is a folder, a `.colletprt` or a `.colletasm` file (worked on through its
//! unpacked copy in the user's cache folder).
//!
//! The server has no network listener, and on its own it writes no file outside the
//! project's folder.

use std::path::PathBuf;
use std::process::ExitCode;

use collet_agent::live::Client;
use collet_app_core::{KernelChoice, Session, SessionError};

use crate::server::{Project, Server, Start};

mod server;

const USAGE: &str =
    "usage: collet-mcp --project <folder or file> [--kernel occt|solidcore|mock] [--create]
                  [--allow-edits]

Serves a Collet project (a folder, a .colletprt or a .colletasm file) to an MCP client over
standard input and output. --create makes an empty project there first if there is none.
While no Collet window has the project open the client can only read it; --allow-edits lets
it change the project then too, with nobody asking you first.";

struct Options {
    project: PathBuf,
    kernel: KernelChoice,
    create: bool,
    allow_edits: bool,
}

fn parse(args: &[String]) -> Result<Options, String> {
    let mut project = None;
    let mut kernel = KernelChoice::default();
    let mut create = false;
    let mut allow_edits = false;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--project" => {
                project = Some(PathBuf::from(iter.next().ok_or(USAGE)?));
            }
            "--kernel" => {
                let name = iter.next().ok_or(USAGE)?;
                kernel = KernelChoice::named(name)
                    .ok_or("--kernel: expected `occt`, `solidcore` or `mock`")?;
            }
            "--create" => create = true,
            "--allow-edits" => allow_edits = true,
            "--help" | "-h" => return Err(USAGE.to_owned()),
            _ => return Err(format!("unexpected argument `{arg}`\n\n{USAGE}")),
        }
    }
    Ok(Options {
        project: project.ok_or(USAGE)?,
        kernel,
        create,
        allow_edits,
    })
}

/// Makes the project if asked to and the folder holds none.
fn create(options: &Options) -> Result<(), String> {
    let project = &options.project;
    let name = if collet_app_core::is_package(project) {
        project.file_stem()
    } else {
        project.file_name()
    }
    .map_or("Project".to_owned(), |n| n.to_string_lossy().into_owned());
    match Session::create(&options.project, &name) {
        Ok(session) => session.close().map_err(|e| e.to_string()),
        Err(SessionError::Exists(_)) => Ok(()),
        Err(e) => Err(format!("{}: {e}", options.project.display())),
    }
}

/// Connects to the window that has the project open, or opens the folder.
fn start(options: &Options) -> Result<Start, String> {
    if options.create {
        create(options)?;
    }
    if let Some(client) = Client::connect(&options.project) {
        eprintln!(
            "collet-mcp: driving the Collet window that has {} open (at {})",
            options.project.display(),
            client.endpoint()
        );
        return Ok(Start::Window(client));
    }
    let mut session = server::open(&Project {
        folder: options.project.clone(),
        kernel: options.kernel,
        allow_edits: options.allow_edits,
    })
    .map_err(|e| format!("{}: {e}", options.project.display()))?;
    // A package is locked only during a call, so that a window can open it in between.
    session.pause();
    for warning in session.warnings() {
        eprintln!("collet-mcp: {warning}");
    }
    eprintln!(
        "collet-mcp: serving {} on the {} kernel",
        options.project.display(),
        options.kernel.name()
    );
    Ok(Start::Folder(Box::new(session)))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let options = match parse(&args) {
        Ok(options) => options,
        Err(message) => {
            eprintln!("{message}");
            return ExitCode::from(2);
        }
    };
    let server = start(&options).and_then(|start| {
        let project = Project {
            folder: options.project.clone(),
            kernel: options.kernel,
            allow_edits: options.allow_edits,
        };
        Server::new(project, start)
    });
    let server = match server {
        Ok(server) => server,
        Err(message) => {
            eprintln!("collet-mcp: {message}");
            return ExitCode::from(2);
        }
    };
    match server::serve(server) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("collet-mcp: {message}");
            ExitCode::from(1)
        }
    }
}
