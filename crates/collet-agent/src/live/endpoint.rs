//! Where a window serves a project.

use std::path::{Path, PathBuf};

/// The local endpoint for one project folder: a socket file on Unix, a pipe name on Windows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    /// The socket's path, or the pipe's name (`\\.\pipe\collet-…`).
    pub path: PathBuf,
}

impl std::fmt::Display for Endpoint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.path.display().fmt(f)
    }
}

/// The endpoint for the project in `folder`, for the user running this program.
///
/// The name is a hash of the user's name and the folder's canonical path, so the window and
/// `collet-mcp` find the same endpoint from the same folder however it was written (relative,
/// with `..`, through a link), and two users never share one.
pub fn endpoint(folder: &Path) -> Endpoint {
    let canonical = std::fs::canonicalize(folder).unwrap_or_else(|_| folder.to_owned());
    let mut key = user().into_bytes();
    key.push(0);
    key.extend_from_slice(canonical.to_string_lossy().as_bytes());
    let name = format!("{:016x}", fnv1a(&key));
    Endpoint { path: place(&name) }
}

#[cfg(windows)]
fn place(name: &str) -> PathBuf {
    PathBuf::from(format!(r"\\.\pipe\collet-{name}"))
}

#[cfg(unix)]
fn place(name: &str) -> PathBuf {
    socket_dir().join(format!("{name}.sock"))
}

/// The directory of the sockets: the user's runtime directory (private by definition), or a
/// directory of the user's own in the temporary directory.
#[cfg(unix)]
pub(crate) fn socket_dir() -> PathBuf {
    match std::env::var_os("XDG_RUNTIME_DIR") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir).join("collet"),
        _ => std::env::temp_dir().join(format!("collet-{}", user())),
    }
}

/// The name of the user running this program, as the environment says it.
fn user() -> String {
    ["USER", "USERNAME", "LOGNAME"]
        .iter()
        .find_map(|key| std::env::var(key).ok().filter(|v| !v.is_empty()))
        .unwrap_or_else(|| "user".to_owned())
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect()
}

/// FNV-1a, 64 bits: fixed for good, unlike the standard library's hasher, so that two builds
/// of Collet agree on the name.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_follows_the_folder_not_its_spelling() {
        let folder = std::env::temp_dir();
        let roundabout = folder.join("x").join("..");
        std::fs::create_dir_all(folder.join("x")).expect("makes");
        assert_eq!(endpoint(&folder), endpoint(&roundabout));
        assert_ne!(endpoint(&folder), endpoint(&folder.join("x")));
    }

    #[test]
    fn fnv_is_the_published_function() {
        // Test vectors of FNV-1a 64.
        assert_eq!(fnv1a(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a(b"a"), 0xaf63_dc4c_8601_ec8c);
    }
}
