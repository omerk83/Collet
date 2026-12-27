//! The OpenCASCADE adapter.
//!
//! This is the only crate that contains C++ or sees an OCCT type (architecture.md section 7).
//! The C++ is one file, `shim/shim.cpp`, with one entry point; everything crosses the
//! boundary as flat arrays of numbers. OCCT is linked dynamically.
//!
//! The crate builds with or without OCCT: set `OCCT_ROOT` to an OCCT 8 installation to get
//! the kernel (see `build.rs` and docs/building.md). Without it [`open`] returns `None`.

use collet_kernel_api::KernelAdapter;

#[cfg(occt)]
mod adapter;
#[cfg(occt)]
mod ffi;
#[cfg(occt)]
mod wire;

#[cfg(occt)]
pub use adapter::OcctKernel;

/// True if this build contains the OpenCASCADE kernel.
pub const AVAILABLE: bool = cfg!(occt);

/// A new OpenCASCADE kernel, or `None` if this build has none.
pub fn open() -> Option<Box<dyn KernelAdapter>> {
    #[cfg(occt)]
    {
        OcctKernel::new().map(|k| Box::new(k) as Box<dyn KernelAdapter>)
    }
    #[cfg(not(occt))]
    {
        None
    }
}
