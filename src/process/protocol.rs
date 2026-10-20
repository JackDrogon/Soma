/// Recognized private IPC message tag, retaining the numeric values of upstream `enum msgtype`.
/// Construction from a wire integer rejects unrecognized tags; this is not a control-mode message type.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct MessageType(u32);
impl MessageType {
    pub const MSG_VERSION: Self = Self(12);
    pub const MSG_IDENTIFY_FLAGS: Self = Self(100);
    pub const MSG_IDENTIFY_TERM: Self = Self(101);
    pub const MSG_IDENTIFY_TTYNAME: Self = Self(102);
    pub const MSG_IDENTIFY_STDIN: Self = Self(104);
    pub const MSG_IDENTIFY_ENVIRON: Self = Self(105);
    pub const MSG_IDENTIFY_DONE: Self = Self(106);
    pub const MSG_IDENTIFY_CLIENTPID: Self = Self(107);
    pub const MSG_IDENTIFY_CWD: Self = Self(108);
    pub const MSG_IDENTIFY_FEATURES: Self = Self(109);
    pub const MSG_IDENTIFY_STDOUT: Self = Self(110);
    pub const MSG_IDENTIFY_LONGFLAGS: Self = Self(111);
    pub const MSG_IDENTIFY_TERMINFO: Self = Self(112);
    pub const MSG_COMMAND: Self = Self(200);
    pub const MSG_DETACH: Self = Self(201);
    pub const MSG_DETACHKILL: Self = Self(202);
    pub const MSG_EXIT: Self = Self(203);
    pub const MSG_EXITED: Self = Self(204);
    pub const MSG_EXITING: Self = Self(205);
    pub const MSG_LOCK: Self = Self(206);
    pub const MSG_READY: Self = Self(207);
    pub const MSG_RESIZE: Self = Self(208);
    pub const MSG_SHELL: Self = Self(209);
    pub const MSG_SHUTDOWN: Self = Self(210);
    pub const MSG_OLDSTDERR: Self = Self(211);
    pub const MSG_OLDSTDIN: Self = Self(212);
    pub const MSG_OLDSTDOUT: Self = Self(213);
    pub const MSG_SUSPEND: Self = Self(214);
    pub const MSG_UNLOCK: Self = Self(215);
    pub const MSG_WAKEUP: Self = Self(216);
    pub const MSG_EXEC: Self = Self(217);
    pub const MSG_FLAGS: Self = Self(218);
    pub const MSG_READ_OPEN: Self = Self(300);
    pub const MSG_READ: Self = Self(301);
    pub const MSG_READ_DONE: Self = Self(302);
    pub const MSG_WRITE_OPEN: Self = Self(303);
    pub const MSG_WRITE: Self = Self(304);
    pub const MSG_WRITE_READY: Self = Self(305);
    pub const MSG_WRITE_CLOSE: Self = Self(306);
    pub const MSG_READ_CANCEL: Self = Self(307);
    pub const MSG_WRITE_DONE: Self = Self(308);
}

impl From<MessageType> for u32 {
    fn from(kind: MessageType) -> Self {
        kind.0
    }
}

impl TryFrom<u32> for MessageType {
    /// The original unrecognized wire tag, retained for the caller's protocol-error handling.
    type Error = u32;

    /// Accepts only the fixed protocol's message ranges, returning the unchanged wire value on rejection.
    fn try_from(wire: u32) -> std::result::Result<Self, Self::Error> {
        match wire {
            12 | 100..=102 | 104..=112 | 200..=218 | 300..=308 => Ok(Self(wire)),
            _ => Err(wire),
        }
    }
}

// The frozen identify-lifecycle harness (tests/e2e/check-identify-lifecycle.py) parses this exact form.
#[allow(clippy::unnecessary_cast, reason = "the read-only identify-lifecycle harness matches `<n> as`")]
pub const PROTOCOL_VERSION: u32 = 8 as u32;

#[cfg(test)]
pub(super) mod tests {
    use super::MessageType;

    mod message_types {
        use super::MessageType;

        /// Given all protocol constants, when written to a header, then each retains its fixed wire number.
        #[test]
        fn protocol_constants_keep_their_wire_numbers() {
            // Given
            let cases = [
                (MessageType::MSG_VERSION, 12),
                (MessageType::MSG_IDENTIFY_FLAGS, 100),
                (MessageType::MSG_IDENTIFY_TERM, 101),
                (MessageType::MSG_IDENTIFY_TTYNAME, 102),
                (MessageType::MSG_IDENTIFY_STDIN, 104),
                (MessageType::MSG_IDENTIFY_ENVIRON, 105),
                (MessageType::MSG_IDENTIFY_DONE, 106),
                (MessageType::MSG_IDENTIFY_CLIENTPID, 107),
                (MessageType::MSG_IDENTIFY_CWD, 108),
                (MessageType::MSG_IDENTIFY_FEATURES, 109),
                (MessageType::MSG_IDENTIFY_STDOUT, 110),
                (MessageType::MSG_IDENTIFY_LONGFLAGS, 111),
                (MessageType::MSG_IDENTIFY_TERMINFO, 112),
                (MessageType::MSG_COMMAND, 200),
                (MessageType::MSG_DETACH, 201),
                (MessageType::MSG_DETACHKILL, 202),
                (MessageType::MSG_EXIT, 203),
                (MessageType::MSG_EXITED, 204),
                (MessageType::MSG_EXITING, 205),
                (MessageType::MSG_LOCK, 206),
                (MessageType::MSG_READY, 207),
                (MessageType::MSG_RESIZE, 208),
                (MessageType::MSG_SHELL, 209),
                (MessageType::MSG_SHUTDOWN, 210),
                (MessageType::MSG_OLDSTDERR, 211),
                (MessageType::MSG_OLDSTDIN, 212),
                (MessageType::MSG_OLDSTDOUT, 213),
                (MessageType::MSG_SUSPEND, 214),
                (MessageType::MSG_UNLOCK, 215),
                (MessageType::MSG_WAKEUP, 216),
                (MessageType::MSG_EXEC, 217),
                (MessageType::MSG_FLAGS, 218),
                (MessageType::MSG_READ_OPEN, 300),
                (MessageType::MSG_READ, 301),
                (MessageType::MSG_READ_DONE, 302),
                (MessageType::MSG_WRITE_OPEN, 303),
                (MessageType::MSG_WRITE, 304),
                (MessageType::MSG_WRITE_READY, 305),
                (MessageType::MSG_WRITE_CLOSE, 306),
                (MessageType::MSG_READ_CANCEL, 307),
                (MessageType::MSG_WRITE_DONE, 308),
            ];
            // When / Then
            for (kind, wire) in cases {
                assert_eq!(u32::from(kind), wire);
                assert!(MessageType::try_from(wire) == Ok(kind), "wire type {wire}");
            }
            for wire in 0..=309 {
                let expected = cases
                    .iter()
                    .find(|(_, number)| *number == wire)
                    .map(|(kind, _)| *kind);
                assert!(MessageType::try_from(wire).ok() == expected, "wire type {wire}");
            }
            for wire in [0, 103, 113, 199, 219, 299, 309, u32::MAX] {
                assert!(MessageType::try_from(wire) == Err(wire), "unknown wire type {wire}");
            }
        }
    }

    /// Raw tags for peer transport tests, including intentionally unrecognized protocol values.
    pub(in crate::process) fn raw_message_type(wire: u32) -> MessageType {
        MessageType(wire)
    }
}
