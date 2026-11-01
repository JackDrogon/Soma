use std::env;
use std::os::unix::ffi::OsStrExt;

use bstr::BString;

/// The program's short name, matching glibc's initial argv-derived value.
pub fn getprogname() -> BString {
    let Some(argument) = env::args_os().next() else {
        return BString::default();
    };
    BString::from(program_basename(argument.as_bytes()))
}

/// Unlike Path::file_name, glibc keeps an empty basename after a trailing slash.
fn program_basename(argument: &[u8]) -> &[u8] {
    match argument
        .iter()
        .rposition(|&byte| byte == b'/')
    {
        Some(slash) => &argument[slash + 1..],
        None => argument,
    }
}

/// Returns a decimal signal number using tmux's fallback spelling.
pub fn sig2name(signo: i32) -> BString {
    signo
        .to_string()
        .into_bytes()
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_name_uses_bytes_after_the_last_slash() {
        assert_eq!(program_basename(b"/tmp/raw-\xff"), b"raw-\xff");
        assert_eq!(program_basename(b"tmux"), b"tmux");
        assert_eq!(program_basename(b"/"), b"");
    }

    /// Given empty and repeatedly separated argv0 bytes, when shortened, then the last separator wins.
    #[test]
    fn empty_and_repeated_separators_keep_glibc_basename_rules() {
        // Given / When / Then
        for (argument, expected) in
            [(b"".as_slice(), b"".as_slice()), (b"//raw-\xfe", b"raw-\xfe"), (b"x//", b"")]
        {
            assert_eq!(program_basename(argument), expected, "argument={argument:?}");
        }
    }
}
