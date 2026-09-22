//! Assembling one byte message with explicit allocation failure.
//!
//! tmux builds a user-visible message with `xvasprintf` before handing it to a
//! sink: the whole message exists first, and a failed allocation is fatal rather
//! than a half-written line. This module is the native successor of that step,
//! so it keeps the same shape:
//!
//! - one owned buffer per message, produced by [`try_build_bytes`];
//! - every growth reserves before it writes, and the first failure keeps its real
//!   [`TryReserveError`] cause;
//! - after a failure the message is abandoned, so a partial message can never reach a sink.
//!
//! It is deliberately not a `printf` engine. Raw bytes (the old `%s`, `%c`)
//! go through the byte methods, which accept non-UTF-8 and embedded NUL
//! unchanged; only literals and numbers go through `write!`, where Rust's
//! integer formatting matches C for the widths the callers actually pass.

use core::ffi::{c_char, c_int};
use std::collections::TryReserveError;
use std::ffi::{CStr, CString};
use std::fmt;

use crate::app::log::fatal;

/// Builds one complete message, or reports why its allocation failed.
///
/// `build` cannot fail on its own: failures are recorded in the writer so call
/// sites read as a plain sequence of appends.
pub(crate) fn try_build_bytes(
    build: impl FnOnce(&mut ByteWriter),
) -> Result<Vec<u8>, TryReserveError> {
    let mut writer = ByteWriter {
        message: Vec::new(),
        failure: None,
    };
    build(&mut writer);
    match writer.failure {
        Some(cause) => Err(cause),
        None => Ok(writer.message),
    }
}

/// The part of `message` that a C string exposes: everything before the first
/// NUL byte.
///
/// `xvasprintf` produced a C string, so every sink that took its result already
/// ended the message here. Sinks that keep that contract apply this rule
/// explicitly instead of relying on a later `CStr` conversion.
pub(crate) fn c_string_bytes(message: &[u8]) -> &[u8] {
    match message.iter().position(|&byte| byte == 0) {
        Some(end) => &message[..end],
        None => message,
    }
}

/// Builds one complete message as an owned NUL-terminated buffer.
///
/// This is [`try_build_bytes`] for the sinks that have not been migrated yet and
/// still take a `const char *`. The message is cut at its first NUL by
/// [`c_string_bytes`] before the terminator is appended, so the pointer handed
/// out exposes exactly the bytes `xvasprintf` used to produce. The buffer stays
/// owned by the caller, which keeps the pointer's lifetime visible at the call
/// site rather than handing another allocation to C.
pub(crate) fn try_build_c_string(
    build: impl FnOnce(&mut ByteWriter),
) -> Result<Vec<u8>, TryReserveError> {
    let message = try_build_bytes(build)?;
    let view = c_string_bytes(&message);

    let mut terminated = Vec::new();
    terminated.try_reserve_exact(view.len() + 1)?;
    terminated.extend_from_slice(view);
    terminated.push(0);
    Ok(terminated)
}

/// Builds one complete message as an owned C string, or ends the process.
///
/// Sinks that keep a message rather than borrow it inherited `xvasprintf`'s
/// policy along with its result: there is no partial message worth showing, so a
/// refused allocation is fatal under the diagnostic C reported.
///
/// # Safety
/// `build` may append through the unsafe [`ByteWriter`] methods, whose pointer
/// requirements the caller has to meet.
pub(crate) unsafe fn build_c_string_or_fatal(build: impl FnOnce(&mut ByteWriter)) -> CString {
    let message = try_build_c_string(build).unwrap_or_else(|_| fatal(c"xvasprintf".as_ptr()));
    CString::from_vec_with_nul(message)
        .expect("try_build_c_string ends the message at its first NUL")
}

/// Accumulates one message; see the module documentation for the contract.
pub(crate) struct ByteWriter {
    message: Vec<u8>,
    /// First allocation failure. Once set every later append is dropped, and
    /// [`try_build_bytes`] reports the failure instead of the partial message.
    failure: Option<TryReserveError>,
}

impl ByteWriter {
    /// Appends raw bytes. Non-UTF-8 and embedded NUL are kept as-is; deciding
    /// where the message ends belongs to the sink, not here.
    pub(crate) fn bytes(&mut self, bytes: &[u8]) {
        if self.failure.is_some() {
            return;
        }
        if let Err(cause) = self.message.try_reserve(bytes.len()) {
            self.failure = Some(cause);
            return;
        }
        self.message.extend_from_slice(bytes);
    }

    /// Appends a NUL-terminated string's bytes, the old `%s`.
    ///
    /// # Safety
    /// `value` must point at a NUL-terminated string that stays valid and
    /// unmodified for this call.
    pub(crate) unsafe fn c_str(&mut self, value: *const c_char) {
        self.bytes(CStr::from_ptr(value).to_bytes());
    }

    /// Appends at most `precision` leading bytes of a NUL-terminated string,
    /// the old `%.*s`. C reads the precision as a signed `int` and ignores a
    /// negative one, which then prints the whole string.
    ///
    /// # Safety
    /// Same requirement on `value` as [`Self::c_str`].
    pub(crate) unsafe fn c_str_precision(&mut self, value: *const c_char, precision: c_int) {
        let available = CStr::from_ptr(value).to_bytes();
        let taken = if precision < 0 {
            available.len()
        } else {
            available.len().min(precision as usize)
        };
        self.bytes(&available[..taken]);
    }

    /// Appends one byte narrowed from an integer, the old `%c`. This is C's
    /// conversion to `unsigned char`, not a Rust `char`.
    pub(crate) fn narrow_char(&mut self, value: c_int) {
        self.bytes(&[value as u8]);
    }

    /// Whether the message so far would read as an empty C string, the old
    /// `*buf == '\0'`.
    ///
    /// Builders that separate what they append only once something is already
    /// there ask this. It applies [`c_string_bytes`]' rule rather than plain
    /// emptiness, because the sink stops at the first NUL too.
    pub(crate) fn is_c_string_empty(&self) -> bool {
        matches!(self.message.first(), None | Some(0))
    }

    /// Formats literals and numbers. Raw bytes must use [`Self::bytes`],
    /// because `fmt::Arguments` can only carry UTF-8.
    ///
    /// This shadows [`fmt::Write::write_fmt`] so `write!` call sites read as
    /// appends rather than as results that must be handled one by one.
    pub(crate) fn write_fmt(&mut self, arguments: fmt::Arguments<'_>) {
        let _ = fmt::Write::write_fmt(self, arguments);
    }

    /// Records a real `try_reserve` failure so the abandon policy can be
    /// exercised without needing the machine to actually run out of memory.
    #[cfg(test)]
    pub(crate) fn fail_allocation_for_test(&mut self) {
        if let Err(cause) = self.message.try_reserve(usize::MAX) {
            self.failure = Some(cause);
        }
    }
}

impl fmt::Write for ByteWriter {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.bytes(text.as_bytes());
        // Stop `write!` from formatting the remaining arguments into a message
        // that has already been abandoned.
        match self.failure {
            Some(_) => Err(fmt::Error),
            None => Ok(()),
        }
    }
}
