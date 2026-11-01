#![allow(unsafe_code, reason = "audited OS boundary; every unsafe block carries `// SAFETY:`")]

use std::ffi::CString;

use nix::libc;
use soma_text::c_string::c_string_bytes;

/// Runs bytes through libc's shell and signal handling, stopping at the first NUL.
/// Returns the raw wait status, or -1 if libc cannot start or wait for the shell.
pub fn system(command: &[u8]) -> i32 {
    let command = CString::new(c_string_bytes(command)).expect("the command was cut at its first NUL");
    // SAFETY: the pointer refers to a live CString. system retains libc's SIGCHLD blocking
    // and INT/QUIT handling while waiting, unlike a Rust Command replacement.
    unsafe { libc::system(command.as_ptr()) }
}

#[cfg(test)]
mod tests {
    use super::system;

    /// Shell wait statuses and first-NUL truncation remain at the libc boundary.
    #[test]
    fn commands_preserve_wait_status_and_stop_at_the_first_nul() {
        for (command, status) in [(b"exit 23".as_slice(), 23 << 8), (b"exit 7\0; exit 99", 7 << 8), (b"", 0)] {
            assert_eq!(system(command), status, "command {command:?}");
        }
    }
}
