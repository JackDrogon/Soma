use bstr::BString;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;

/// The program's short name, matching glibc's initial argv-derived value.
#[inline]
pub(crate) fn getprogname() -> BString {
    let Some(argument) = std::env::args_os().next() else {
        return BString::default();
    };
    short_program_name(&argument)
}

fn short_program_name(argument: &OsStr) -> BString {
    let bytes = argument.as_bytes();
    let name = match bytes
        .iter()
        .rposition(|&byte| byte == b'/')
    {
        Some(slash) => &bytes[slash + 1..],
        None => bytes,
    };
    BString::from(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_name_uses_bytes_after_the_last_slash() {
        let argument = OsStr::from_bytes(b"/tmp/raw-\xff");
        assert_eq!(short_program_name(argument), b"raw-\xff");
        assert_eq!(short_program_name(OsStr::from_bytes(b"tmux")), b"tmux");
        assert_eq!(short_program_name(OsStr::from_bytes(b"/")), b"");
    }
}
