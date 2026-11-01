//! The message catalogue: one type per message, named after the upstream message, with only the directions production
//! uses (an `encode` where something sends it, a `decode` where something validates it). The four groups follow
//! upstream: connection setup, command and shell, the other calls, and file transfer.

pub mod command;
pub mod file;
pub mod identify;
pub mod lifecycle;

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::command::{Command, ShellRequest};
    use super::file::{
        ReadCancel, ReadData, ReadDone, ReadOpen, WriteClose, WriteData, WriteDone, WriteOpen, WriteReady,
    };
    use super::identify::{
        IdentifyClientPid, IdentifyCwd, IdentifyDone, IdentifyEnviron, IdentifyFeatures, IdentifyFlags,
        IdentifyLongFlags, IdentifyStdin, IdentifyStdout, IdentifyTerm, IdentifyTermInfo, IdentifyTtyName,
    };
    use super::lifecycle::{
        Detach, Exec, Exit, Exited, Exiting, Flags, Lock, Ready, Resize, Shutdown, Suspend, Unlock, Version,
        Wakeup,
    };
    use crate::message_type::MessageType;
    use crate::outgoing::Outgoing;

    enum Entry {
        Sent(Outgoing),
        Received(fn(&[u8]) -> bool),
        NumberOnly,
    }

    /// Every recognized wire number needs a payload type, except the three pre-version-8 stream numbers.
    #[test]
    fn accepted_message_types_have_payload_entries() {
        use Entry::{NumberOnly, Received, Sent};

        // Given
        let entries: [(MessageType, Entry); 41] = [
            (MessageType::MSG_VERSION, Sent(Version.encode())),
            (MessageType::MSG_IDENTIFY_FLAGS, Received(|p| IdentifyFlags::decode(p).is_ok())),
            (
                MessageType::MSG_IDENTIFY_TERM,
                Sent(
                    IdentifyTerm {
                        term: b"x",
                    }
                    .encode(),
                ),
            ),
            (
                MessageType::MSG_IDENTIFY_TTYNAME,
                Sent(
                    IdentifyTtyName {
                        name: b"/dev/pts/1",
                    }
                    .encode(),
                ),
            ),
            (MessageType::MSG_IDENTIFY_STDIN, Sent(IdentifyStdin.encode())),
            (
                MessageType::MSG_IDENTIFY_ENVIRON,
                Sent(
                    IdentifyEnviron {
                        entry: b"X=y",
                    }
                    .encode(),
                ),
            ),
            (MessageType::MSG_IDENTIFY_DONE, Sent(IdentifyDone.encode())),
            (
                MessageType::MSG_IDENTIFY_CLIENTPID,
                Sent(
                    IdentifyClientPid {
                        pid: 7,
                    }
                    .encode(),
                ),
            ),
            (
                MessageType::MSG_IDENTIFY_CWD,
                Sent(
                    IdentifyCwd {
                        cwd: b"/",
                    }
                    .encode(),
                ),
            ),
            (
                MessageType::MSG_IDENTIFY_FEATURES,
                Sent(
                    IdentifyFeatures {
                        features: 1,
                    }
                    .encode(),
                ),
            ),
            (MessageType::MSG_IDENTIFY_STDOUT, Sent(IdentifyStdout.encode())),
            (
                MessageType::MSG_IDENTIFY_LONGFLAGS,
                Sent(
                    IdentifyLongFlags {
                        flags: 1,
                    }
                    .encode(),
                ),
            ),
            (
                MessageType::MSG_IDENTIFY_TERMINFO,
                Sent(
                    IdentifyTermInfo {
                        capability: b"clear=x",
                    }
                    .encode(),
                ),
            ),
            (MessageType::MSG_COMMAND, Sent(Command::encode(&[b"x"]).unwrap())),
            (
                MessageType::MSG_DETACH,
                Sent(
                    Detach {
                        kill: false,
                        session: b"s",
                    }
                    .encode(),
                ),
            ),
            (
                MessageType::MSG_DETACHKILL,
                Sent(
                    Detach {
                        kill: true,
                        session: b"s",
                    }
                    .encode(),
                ),
            ),
            (
                MessageType::MSG_EXIT,
                Sent(
                    Exit {
                        status: 1,
                        message: None,
                    }
                    .encode(),
                ),
            ),
            (MessageType::MSG_EXITED, Sent(Exited.encode())),
            (MessageType::MSG_EXITING, Sent(Exiting.encode())),
            (
                MessageType::MSG_LOCK,
                Sent(
                    Lock {
                        command: b"vlock",
                    }
                    .encode(),
                ),
            ),
            (MessageType::MSG_READY, Sent(Ready.encode())),
            (MessageType::MSG_RESIZE, Sent(Resize.encode())),
            (MessageType::MSG_SHELL, Sent(ShellRequest.encode())),
            (MessageType::MSG_SHUTDOWN, Sent(Shutdown.encode())),
            (MessageType::MSG_OLDSTDERR, NumberOnly),
            (MessageType::MSG_OLDSTDIN, NumberOnly),
            (MessageType::MSG_OLDSTDOUT, NumberOnly),
            (MessageType::MSG_SUSPEND, Sent(Suspend.encode())),
            (MessageType::MSG_UNLOCK, Sent(Unlock.encode())),
            (MessageType::MSG_WAKEUP, Sent(Wakeup.encode())),
            (
                MessageType::MSG_EXEC,
                Sent(
                    Exec {
                        command: b"x",
                        shell: b"sh",
                    }
                    .encode(),
                ),
            ),
            (
                MessageType::MSG_FLAGS,
                Sent(
                    Flags {
                        flags: 1,
                    }
                    .encode(),
                ),
            ),
            (
                MessageType::MSG_READ_OPEN,
                Sent(
                    ReadOpen {
                        stream: 7,
                        fd: -1,
                        path: Some(b"x"),
                    }
                    .encode(),
                ),
            ),
            (
                MessageType::MSG_READ,
                Sent(
                    ReadData {
                        stream: 7,
                        data: b"x",
                    }
                    .encode(),
                ),
            ),
            (
                MessageType::MSG_READ_DONE,
                Sent(
                    ReadDone {
                        stream: 7,
                        error: 0,
                    }
                    .encode(),
                ),
            ),
            (
                MessageType::MSG_WRITE_OPEN,
                Sent(
                    WriteOpen {
                        stream: 7,
                        fd: -1,
                        flags: 0,
                        path: Some(b"x"),
                    }
                    .encode(),
                ),
            ),
            (
                MessageType::MSG_WRITE,
                Sent(
                    WriteData {
                        stream: 7,
                        data: b"x",
                    }
                    .encode(),
                ),
            ),
            (
                MessageType::MSG_WRITE_READY,
                Sent(
                    WriteReady {
                        stream: 7,
                        error: 0,
                    }
                    .encode(),
                ),
            ),
            (
                MessageType::MSG_WRITE_CLOSE,
                Sent(
                    WriteClose {
                        stream: 7,
                    }
                    .encode(),
                ),
            ),
            (
                MessageType::MSG_READ_CANCEL,
                Sent(
                    ReadCancel {
                        stream: 7,
                    }
                    .encode(),
                ),
            ),
            (
                MessageType::MSG_WRITE_DONE,
                Sent(
                    WriteDone {
                        stream: 7,
                        error: 0,
                    }
                    .encode(),
                ),
            ),
        ];

        // When / Then
        let mut numbers = BTreeSet::new();
        for (kind, entry) in entries {
            assert!(numbers.insert(u32::from(kind)), "duplicate catalogue entry: {kind:?}");
            match entry {
                Sent(message) => assert_eq!(message.message_type(), kind),
                Received(decode) => assert!(decode(&0_i32.to_ne_bytes()), "receive-only payload: {kind:?}"),
                NumberOnly => assert!(matches!(
                    kind,
                    MessageType::MSG_OLDSTDERR | MessageType::MSG_OLDSTDIN | MessageType::MSG_OLDSTDOUT
                )),
            }
        }
        let accepted: BTreeSet<_> = (0..=309)
            .filter(|&number| MessageType::try_from(number).is_ok())
            .collect();
        assert_eq!(numbers, accepted, "recognized wire numbers and payload catalogue differ");
    }
}
