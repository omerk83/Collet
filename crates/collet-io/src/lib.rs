//! Writing meshes to files other programs read: STL (binary and ASCII), 3MF and binary glTF.
//!
//! Everything here works on plain meshes and body names. Nothing here knows about the
//! document or the kernel; the application session meshes the bodies and hands them over.
//! The writers are deterministic: the same bodies give the same bytes, so sending a part to a
//! slicer twice produces the same file.

mod gltf;
mod stl;
mod threemf;

pub use gltf::{GltfBody, Look, write_glb};
pub use stl::{parse_stl, write_stl_ascii, write_stl_binary};
pub use threemf::write_3mf;

use collet_kernel_api::{Mesh, P3};

/// One body to write: its name and its mesh.
#[derive(Debug, Clone, Copy)]
pub struct Body<'a> {
    /// The name a person sees in the Solid Bodies folder. Any text.
    pub name: &'a str,
    /// The body's mesh, triangles counter-clockwise seen from outside.
    pub mesh: &'a Mesh,
}

/// Why a file could not be written or read.
#[derive(Debug, thiserror::Error)]
pub enum IoError {
    /// There is nothing to write.
    #[error("there is no body to export")]
    Empty,
    /// A mesh refers to a vertex it does not have.
    #[error("the mesh of `{0}` names a vertex that does not exist")]
    BadMesh(String),
    /// The file would pass the format's 4 GB limit.
    #[error("the model is too large for a glTF file")]
    TooLarge,
    /// The zip container could not be built.
    #[error("building the 3MF container: {0}")]
    Zip(String),
    /// A file could not be read back.
    #[error("{0}")]
    Parse(String),
}

/// The corners of every triangle of `mesh`, in order.
pub(crate) fn triangles(name: &str, mesh: &Mesh) -> Result<Vec<[P3; 3]>, IoError> {
    mesh.triangles
        .iter()
        .map(|t| {
            let p = |i: u32| {
                mesh.positions
                    .get(i as usize)
                    .copied()
                    .ok_or_else(|| IoError::BadMesh(name.to_owned()))
            };
            Ok([p(t[0])?, p(t[1])?, p(t[2])?])
        })
        .collect()
}
