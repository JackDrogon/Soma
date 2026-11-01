use std::ffi::OsStr;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::Path;
use std::{env, fs};

use bstr::{BString, ByteSlice};
use rustix::fs::{Access, access};
use rustix::process;
use soma_kernel::environment::environment::Environment;
use soma_text::c_string::c_string_bytes;

use crate::account;
use crate::bytes::error_text;
use crate::log::log_bytes::LogBytes;

/// Port of `getshell()`: tries executable non-tmux shells from SHELL, then NSS, then `/bin/sh`.
/// Environment and account paths retain raw bytes; the fallback is not checked again.
pub fn get_shell() -> BString {
    if let Some(shell) = env::var_os("SHELL") {
        let shell = shell.into_vec();
        if checkshell(&shell) {
            return shell.into();
        }
    }

    if let Some(shell) = account::user_shell(process::getuid().as_raw())
        && checkshell(&shell)
    {
        return shell;
    }
    b"/bin/sh"
        .as_slice()
        .into()
}

/// Whether `shell` is an executable absolute path other than this program.
pub fn checkshell(shell: &[u8]) -> bool {
    let shell = c_string_bytes(shell);
    let path = Path::new(OsStr::from_bytes(shell));
    shell.starts_with(b"/") && !areshell(shell) && access(path, Access::EXEC_OK).is_ok()
}

/// Port of `areshell()`: rejects the running program's basename, ignoring its login-shell `-` prefix.
/// Missing process arguments cannot match; no filesystem identity comparison is made.
fn areshell(shell: &[u8]) -> bool {
    let name = basename(shell);
    let Some(progname) = env::args_os().next() else {
        return false;
    };
    let progname = progname.into_vec();
    let progname = basename(&progname);
    let progname = match progname.strip_prefix(b"-") {
        Some(progname) => progname,
        None => progname,
    };
    name == progname
}

/// Borrows bytes after the final slash; a trailing slash yields an empty name without path normalization.
pub fn basename(path: &[u8]) -> &[u8] {
    match path
        .iter()
        .rposition(|byte| *byte == b'/')
    {
        Some(slash) => &path[slash + 1..],
        None => path,
    }
}

/// Port of `expand_path()`: expands only a leading `~/` or `$NAME` prefix up to the first slash.
/// Missing home or variable yields `None`; cleared variables become `(null)`, and other bytes stay literal.
fn expand_path(path: &[u8], home: Option<&[u8]>, environment: &Environment) -> Option<BString> {
    if let Some(suffix) = path.strip_prefix(b"~/") {
        let mut expanded = home?.to_vec();
        expanded.push(b'/');
        expanded.extend_from_slice(suffix);
        return Some(expanded.into());
    }
    if path.first() != Some(&b'$') {
        return Some(path.into());
    }

    let slash = match path.find_byte(b'/') {
        Some(slash) => slash,
        None => path.len(),
    };
    let value = environment.find(&path[1..slash])?;
    let mut expanded = match value.value() {
        Some(value) => value.to_vec(),
        None => b"(null)".to_vec(),
    };
    expanded.extend_from_slice(&path[slash..]);
    Some(expanded.into())
}

/// Port of `expand_paths()`: expands a colon-separated list and keeps the first occurrence of each path.
/// Optional canonicalization performs filesystem I/O; failed expansions, resolution errors and duplicates
/// are debug-logged and skipped while surviving raw-byte paths retain input order.
pub fn expand_paths(
    list: &[u8],
    home: Option<&[u8]>,
    environment: &Environment,
    canonicalize: bool,
) -> Vec<BString> {
    let mut paths = Vec::new();
    for candidate in list.split(|byte| *byte == b':') {
        let Some(expanded) = expand_path(candidate, home, environment) else {
            crate::log_debug!("expand_paths: invalid path: {}", LogBytes::new(candidate));
            continue;
        };
        let path = if canonicalize {
            let path = Path::new(OsStr::from_bytes(&expanded));
            let resolved = match fs::canonicalize(path) {
                Ok(resolved) => resolved,
                Err(error) => {
                    crate::log_debug!(
                        "expand_paths: realpath(\"{}\") failed: {}",
                        LogBytes::new(&expanded),
                        error_text(&error)
                    );
                    continue;
                }
            };
            BString::from(
                resolved
                    .into_os_string()
                    .into_vec(),
            )
        } else {
            expanded
        };
        if paths.contains(&path) {
            crate::log_debug!("expand_paths: duplicate path: {}", LogBytes::new(&path));
        } else {
            paths.push(path);
        }
    }
    paths
}

/// Returns the shell basename, except that a trailing slash keeps the full path.
pub fn shell_argv0_name(shell: &[u8]) -> &[u8] {
    let shell = c_string_bytes(shell);
    let Some(slash) = shell
        .iter()
        .rposition(|&byte| byte == b'/')
    else {
        return shell;
    };
    if slash + 1 == shell.len() {
        shell
    } else {
        &shell[slash + 1..]
    }
}

/// Port of `shell_argv0()`: builds the shell's `argv[0]`, prefixed with `-` for a login shell.
pub fn shell_argv0(shell: &[u8], is_login: bool) -> BString {
    let name = shell_argv0_name(shell);
    let mut argv0 = Vec::with_capacity(name.len() + usize::from(is_login));
    if is_login {
        argv0.push(b'-');
    }
    argv0.extend_from_slice(name);
    argv0.into()
}

#[cfg(test)]
mod tests {
    use super::{checkshell, shell_argv0, shell_argv0_name};

    #[test]
    fn shell_byte_helpers_keep_c_string_boundaries() {
        assert_eq!(shell_argv0_name(b""), b"");
        assert_eq!(shell_argv0_name(b"/bin/sh"), b"sh");
        assert_eq!(shell_argv0_name(b"/bin/"), b"/bin/");
        assert_eq!(shell_argv0_name(b"/bin/\xff"), b"\xff");
        assert_eq!(shell_argv0_name(b"/bin/sh\0ignored"), b"sh");
        assert_eq!(&shell_argv0(b"/bin/sh", false)[..], b"sh");
        assert_eq!(&shell_argv0(b"/bin/sh\0ignored", true)[..], b"-sh");
    }

    #[test]
    fn shell_check_preserves_byte_inputs() {
        assert!(!checkshell(b""));
        assert!(!checkshell(b"bin/sh"));
        assert!(!checkshell(b"/definitely/missing/\xff"));
        assert_eq!(checkshell(b"/bin/sh\0ignored"), checkshell(b"/bin/sh"));
    }
}
