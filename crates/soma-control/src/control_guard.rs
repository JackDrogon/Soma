use super::control_replies::ControlLine;

/// The public command-response delimiters from `control_write_guard()`.
///
/// Each line is `%begin`, `%end` or `%error`, followed by epoch seconds,
/// command number and flags. The same identity belongs on both delimiters;
/// the flags field is exactly 1 for control-origin commands and 0 otherwise.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlGuard {
    /// Opens a command output block, which may contain no output lines.
    Begin,
    /// Closes the matching block after successful command execution.
    End,
    /// Closes the matching block after a parse or command failure.
    Error,
}

impl ControlGuard {
    /// Encodes one delimiter without its newline; the caller supplies the
    /// command's shared time, number and origin for matching begin/close lines.
    pub(super) fn line(self, time: i64, number: u32, from_control: bool) -> ControlLine {
        ControlLine::new(|line| {
            line.bytes(b"%");
            line.bytes(match self {
                Self::Begin => b"begin",
                Self::End => b"end",
                Self::Error => b"error",
            });
            write!(line, " {time} {number} {}", u8::from(from_control));
        })
    }
}

#[cfg(test)]
mod tests {
    use super::ControlGuard;

    #[test]
    fn guard_lines_spell_the_command_identity_the_way_the_protocol_does() {
        assert_eq!(
            ControlGuard::Begin
                .line(1_700_000_000, 3, true)
                .as_bytes(),
            b"%begin 1700000000 3 1"
        );
        assert_eq!(
            ControlGuard::End
                .line(0, 0, false)
                .as_bytes(),
            b"%end 0 0 0"
        );
        assert_eq!(
            ControlGuard::Error
                .line(-1, 4_294_967_295, true)
                .as_bytes(),
            b"%error -1 4294967295 1"
        );
    }
}
