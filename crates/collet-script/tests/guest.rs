//! The committed WebAssembly module is the one built from the guest's sources.
#![allow(clippy::unwrap_used)]

use std::path::Path;

use sha2::{Digest, Sha256};

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn the_module_was_built_from_these_sources() {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut sources = Sha256::new();
    for name in ["Cargo.toml", "Cargo.lock", "build.rs", "src/lib.rs"] {
        let text = std::fs::read(here.join("guest").join(name)).unwrap();
        sources.update(
            text.into_iter()
                .filter(|b| *b != b'\r')
                .collect::<Vec<u8>>(),
        );
    }
    let module = std::fs::read(here.join("guest.wasm")).unwrap();
    let expected = format!(
        "sources {}\nmodule {}\n",
        hex(&sources.finalize()),
        hex(&Sha256::digest(&module))
    );
    let recorded = std::fs::read_to_string(here.join("guest.sha256")).unwrap();
    assert_eq!(
        recorded.replace('\r', ""),
        expected,
        "guest.wasm is out of date: run `cargo xtask guest`"
    );
}
