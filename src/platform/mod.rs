#[cfg(test)]
pub(crate) mod alloc_failure_harness;
pub(crate) mod base64;
pub(crate) mod bytes;
pub mod compat;
pub(crate) mod cstr_key;
pub mod libc_bindings;
pub mod opaque;
pub mod osdep_linux;
pub mod xmalloc;

/// C `isspace` in the C and UTF-8 locales tmux runs under. Unlike
/// [`u8::is_ascii_whitespace`] it includes the vertical tab.
#[inline]
pub(crate) const fn is_c_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}
