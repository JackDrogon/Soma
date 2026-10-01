use std::io::{self, Write};

pub(crate) mod account;
#[cfg(test)]
pub(crate) mod alloc_failure_harness;
pub(crate) mod base64;
pub(crate) mod bytes;
pub mod compat;
pub(crate) mod ctype;
pub(crate) mod fnmatch;
pub mod libc_bindings;
pub(crate) mod libc_str;
pub mod opaque;
pub mod osdep_linux;
pub(crate) mod posix_regex;
pub(crate) mod time;
pub mod xmalloc;

/// C `isspace` in the C and UTF-8 locales tmux runs under. Unlike
/// [`u8::is_ascii_whitespace`] it includes the vertical tab.
#[inline]
pub(crate) const fn is_c_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

/// Writes raw chunks to the process standard output under one stream lock.
pub(crate) fn write_stdout(chunks: &[&[u8]]) {
    write_chunks(io::stdout().lock(), chunks);
}

/// Preserves an explicit standard-output flush point.
pub(crate) fn flush_stdout() {
    let _ = io::stdout().flush();
}

/// Writes raw chunks to the process standard error under one stream lock.
pub(crate) fn write_stderr(chunks: &[&[u8]]) {
    write_chunks(io::stderr().lock(), chunks);
}

fn write_chunks(mut output: impl Write, chunks: &[&[u8]]) {
    // The replaced C callers ignored stream errors; keep their best-effort policy.
    for chunk in chunks {
        if output
            .write_all(chunk)
            .is_err()
        {
            break;
        }
    }
}
