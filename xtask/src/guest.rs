//! `cargo xtask guest`: builds the script engine's WebAssembly module from
//! `crates/collet-script/guest` into `crates/collet-script/guest.wasm` (ADR-0065).
//!
//! Needs `rustup target add wasm32-wasip1` and wasi-sdk, with `WASI_SDK` naming its folder.
//! The result is committed, so nobody else needs either. `guest.sha256` records the sources and
//! the module; a test in `collet-script` fails when they no longer match.

use std::fs;
use std::path::Path;
use std::process::Command;

use sha2::{Digest, Sha256};

use crate::check::repository_root;

/// What the module is built from, relative to the guest's folder.
const SOURCES: [&str; 4] = ["Cargo.toml", "Cargo.lock", "build.rs", "src/lib.rs"];
const TARGET: &str = "wasm32-wasip1";

pub fn run() -> Result<(), String> {
    let script = repository_root().join("crates/collet-script");
    let guest = script.join("guest");
    let guest = guest.canonicalize().map_err(|e| io(&guest, e))?;
    if std::env::var_os("WASI_SDK").is_none() {
        return Err("set WASI_SDK to the folder of wasi-sdk \
                    (https://github.com/WebAssembly/wasi-sdk/releases, checked with 27.0)"
            .to_owned());
    }
    // The module must not say who built it: paths are written relative.
    let home = std::env::var("CARGO_HOME")
        .ok()
        .or_else(|| {
            let user = std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE"));
            user.ok().map(|u| format!("{u}/.cargo"))
        })
        .ok_or("cannot find cargo's folder")?;
    let target = guest.join("target");
    let maps = [
        (home, "/cargo"),
        (target.display().to_string(), "/target"),
        (guest.display().to_string(), "/guest"),
    ];
    let rustflags: Vec<String> = maps
        .iter()
        .map(|(from, to)| format!("--remap-path-prefix={from}={to}"))
        .collect();
    let cflags: Vec<String> = maps
        .iter()
        .map(|(from, to)| format!("-ffile-prefix-map={from}={to}"))
        .collect();
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
    let status = Command::new(cargo)
        .current_dir(&guest)
        .args(["build", "--release", "--locked", "--target", TARGET])
        .arg("--target-dir")
        .arg(&target)
        .env("CARGO_ENCODED_RUSTFLAGS", rustflags.join("\u{1f}"))
        .env("CFLAGS_wasm32_wasip1", cflags.join(" "))
        .status()
        .map_err(|e| format!("could not run cargo: {e}"))?;
    if !status.success() {
        return Err("the guest did not build".to_owned());
    }
    let built = target.join(TARGET).join("release/collet_script_guest.wasm");
    let wasm = fs::read(&built).map_err(|e| io(&built, e))?;
    let out = script.join("guest.wasm");
    fs::write(&out, &wasm).map_err(|e| io(&out, e))?;

    let mut sources = Sha256::new();
    for name in SOURCES {
        let path = guest.join(name);
        let text = fs::read(&path).map_err(|e| io(&path, e))?;
        // The same on a checkout with Windows line endings.
        sources.update(
            text.into_iter()
                .filter(|b| *b != b'\r')
                .collect::<Vec<u8>>(),
        );
    }
    let record = format!(
        "sources {}\nmodule {}\n",
        hex(&sources.finalize()),
        hex(&Sha256::digest(&wasm))
    );
    let path = script.join("guest.sha256");
    fs::write(&path, record).map_err(|e| io(&path, e))?;
    println!("guest: {} bytes", wasm.len());
    Ok(())
}

fn io(path: &Path, e: std::io::Error) -> String {
    format!("{}: {e}", path.display())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
