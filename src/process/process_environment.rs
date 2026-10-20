//! Parent-side snapshot of the current process environment, borrowed across fork and exec.

use core::ffi::c_char;
use std::os::unix::ffi::OsStringExt;
use std::ptr;

use super::ChildEnvp;

/// Owns a stable snapshot of the current process environment, prepared before fork.
/// Every pointer addresses an entry in the frozen NUL-terminated byte buffer;
/// the pointer table ends with null, including when the environment is empty.
pub struct ProcessEnvironment {
    bytes: Vec<u8>,
    pointers: Vec<*const c_char>,
}

impl ProcessEnvironment {
    /// Reads the current process environment without changing it, preserving raw OS bytes.
    /// Builds pointers only after the complete byte buffer has been allocated, so the
    /// snapshot can be moved without relocating any strings used by exec.
    pub fn capture() -> Self {
        let mut bytes = Vec::new();
        let mut offsets = Vec::new();
        for (name, value) in std::env::vars_os() {
            offsets.push(bytes.len());
            bytes.extend_from_slice(&name.into_vec());
            bytes.push(b'=');
            bytes.extend_from_slice(&value.into_vec());
            bytes.push(0);
        }
        let mut pointers = offsets
            .into_iter()
            .map(|offset| {
                bytes[offset..]
                    .as_ptr()
                    .cast()
            })
            .collect::<Vec<_>>();
        pointers.push(ptr::null());
        Self {
            bytes,
            pointers,
        }
    }

    /// Borrows the frozen snapshot without allocating; this owner must outlive exec.
    pub fn child_view(&self) -> ChildEnvp<'_> {
        ChildEnvp::borrowed(&self.bytes, &self.pointers)
    }
}
