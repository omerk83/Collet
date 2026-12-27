//! The one door to C++. Everything unsafe in Collet is in this file.
#![allow(unsafe_code)]

use std::ffi::{CStr, c_char, c_int};
use std::sync::atomic::AtomicBool;

#[repr(C)]
struct CkOut {
    nums: *mut f64,
    n_nums: usize,
    bytes: *mut c_char,
    n_bytes: usize,
    error: *mut c_char,
}

#[repr(C)]
struct CkKernel {
    _opaque: [u8; 0],
}

unsafe extern "C" {
    fn ck_new() -> *mut CkKernel;
    fn ck_free(kernel: *mut CkKernel);
    fn ck_call(
        kernel: *mut CkKernel,
        op: c_int,
        nums: *const f64,
        n_nums: usize,
        bytes: *const c_char,
        n_bytes: usize,
        cancel: usize,
        out: *mut CkOut,
    ) -> c_int;
    fn ck_out_free(out: *mut CkOut);
}

/// What a call answered.
#[derive(Debug, Default)]
pub(crate) struct Reply {
    pub nums: Vec<f64>,
    pub bytes: Vec<u8>,
}

/// Why a call failed: the shim's status code (1 invalid input, 2 failed, 3 stale handle,
/// 4 cancelled) and its message.
#[derive(Debug)]
pub(crate) struct Refusal {
    pub code: i32,
    pub message: String,
}

/// One shim kernel with its table of bodies.
pub(crate) struct Shim {
    kernel: *mut CkKernel,
    /// Address of an [`AtomicBool`] the next calls watch, or 0. Only the byte is shared
    /// with the shim, and only for the duration of a call.
    cancel: usize,
}

// SAFETY: the shim keeps all its state in the `ck_kernel` it was given and uses no
// thread-local or global mutable state of its own; a `Shim` is used by one thread at a time
// because every call takes `&mut self` or `&self` on a type that is not `Sync`.
unsafe impl Send for Shim {}

impl Shim {
    pub fn new() -> Option<Shim> {
        // SAFETY: `ck_new` takes nothing and returns an owned pointer or null.
        let kernel = unsafe { ck_new() };
        (!kernel.is_null()).then_some(Shim { kernel, cancel: 0 })
    }

    /// Watches `flag` from the next call. The flag stays alive until this is called with
    /// `None`. Another thread may set the flag; it must not touch the shim.
    pub fn set_cancel(&mut self, flag: Option<&AtomicBool>) {
        self.cancel = flag
            .map(|flag| std::ptr::from_ref(flag) as usize)
            .unwrap_or(0);
    }

    /// Runs operation `op` (numbered as in `dispatch` in shim.cpp).
    pub fn call(&self, op: i32, nums: &[f64], bytes: &[u8]) -> Result<Reply, Refusal> {
        let mut out = CkOut {
            nums: std::ptr::null_mut(),
            n_nums: 0,
            bytes: std::ptr::null_mut(),
            n_bytes: 0,
            error: std::ptr::null_mut(),
        };
        // SAFETY: `kernel` is live until drop; the input slices are valid for their lengths
        // for the duration of the call and the shim does not keep them; `out` is a valid
        // place for the shim to fill, and on return its pointers are either null or
        // allocations of the stated lengths that `ck_out_free` releases. The shim catches
        // every C++ exception, so nothing unwinds across the boundary.
        unsafe {
            let code = ck_call(
                self.kernel,
                op,
                nums.as_ptr(),
                nums.len(),
                bytes.as_ptr().cast(),
                bytes.len(),
                self.cancel,
                &mut out,
            );
            let result = if code == 0 {
                let mut reply = Reply::default();
                if !out.nums.is_null() {
                    reply.nums = std::slice::from_raw_parts(out.nums, out.n_nums).to_vec();
                }
                if !out.bytes.is_null() {
                    reply.bytes =
                        std::slice::from_raw_parts(out.bytes.cast::<u8>(), out.n_bytes).to_vec();
                }
                Ok(reply)
            } else {
                let message = if out.error.is_null() {
                    "the kernel gave no reason".to_owned()
                } else {
                    CStr::from_ptr(out.error).to_string_lossy().into_owned()
                };
                Err(Refusal { code, message })
            };
            ck_out_free(&mut out);
            result
        }
    }
}

impl Drop for Shim {
    fn drop(&mut self) {
        // SAFETY: `kernel` came from `ck_new` and is freed exactly once.
        unsafe { ck_free(self.kernel) }
    }
}
