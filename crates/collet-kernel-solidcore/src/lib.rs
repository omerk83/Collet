//! The solidcore adapter: the experimental second kernel (ADR-0002).
//!
//! solidcore is a geometry kernel in safe Rust (a port of SMLib). It is not on crates.io, so
//! it is a git dependency pinned to one commit, and because it takes minutes to compile it
//! sits behind the `solidcore` feature. Without the feature [`open`] returns `None`.
//!
//! The adapter uses `solidcore-ops`, the layer solidcore offers to applications. That layer
//! does not report where result faces came from, so history is derived from exact geometric
//! coincidence and marked as such (see `derive.rs`); only a rigid motion has exact history.

use collet_kernel_api::KernelAdapter;

#[cfg(feature = "solidcore")]
mod adapter;
#[cfg(feature = "solidcore")]
mod derive;
#[cfg(feature = "solidcore")]
mod topo;

#[cfg(feature = "solidcore")]
pub use adapter::SolidcoreKernel;

/// True if this build contains the solidcore kernel.
pub const AVAILABLE: bool = cfg!(feature = "solidcore");

/// A new solidcore kernel, or `None` if this build has none.
pub fn open() -> Option<Box<dyn KernelAdapter>> {
    #[cfg(feature = "solidcore")]
    {
        Some(Box::new(SolidcoreKernel::new()))
    }
    #[cfg(not(feature = "solidcore"))]
    {
        None
    }
}
