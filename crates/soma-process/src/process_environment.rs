//! Parent-side snapshot of the current process environment, borrowed across fork and exec.

use std::env;
use std::os::unix::ffi::OsStringExt;

use super::child_envp::ChildEnvp;
use super::exec_string::ExecString;
use super::prepared_environment::PreparedEnvironment;

/// Owns a stable snapshot of the current process environment, prepared before fork.
/// Every pointer addresses a frozen NUL-terminated entry;
/// the pointer table ends with null, including when the environment is empty.
pub struct ProcessEnvironment {
    environment: PreparedEnvironment,
}

impl ProcessEnvironment {
    /// Reads the current process environment without changing it, preserving raw OS bytes.
    /// Builds pointers only after the complete entry storage has been allocated, so the
    /// snapshot can be moved without relocating any strings used by exec.
    pub fn capture() -> Self {
        let mut strings = Vec::new();
        for (name, value) in env::vars_os() {
            strings.push(ExecString::variable(&name.into_vec(), &value.into_vec()));
        }
        Self {
            environment: PreparedEnvironment::new(strings),
        }
    }

    /// Borrows the frozen snapshot without allocating; this owner must outlive exec.
    pub fn child_view(&self) -> ChildEnvp<'_> {
        self.environment
            .child_view()
    }
}
