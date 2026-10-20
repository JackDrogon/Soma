use std::ffi::CStr;

use super::{ArgumentParseSpec, CommandId};
use crate::kernel::target::{FindFlags, TargetKind};

/// Pure command metadata: spelling, argument grammar, source/target rules and queue policy.
/// Each static spec is the sole source of its metadata; execution is selected separately by [`CommandId`].
pub struct CommandSpec {
    pub id: CommandId,
    pub name: &'static CStr,
    /// One-line help text; an empty string represents an entry without a description.
    pub description: &'static CStr,
    pub alias: Option<&'static CStr>,
    pub args: ArgumentParseSpec,
    pub usage: &'static CStr,
    pub source: CommandTargetSpec,
    pub target: CommandTargetSpec,
    pub flags: CmdEntryFlags,
}

bitflags::bitflags! {
    /// What the queue and the client check about a command before running it
    /// (tmux `CMD_*` entry flags; the bit values are tmux's).
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct CmdEntryFlags: u32 {
        /// The client starts a server to run it (`CMD_STARTSERVER`).
        const START_SERVER = 0x1;
        /// A read-only client may run it (`CMD_READONLY`).
        const READ_ONLY = 0x2;
        /// It fires the `after-<name>` hook (`CMD_AFTERHOOK`).
        const AFTER_HOOK = 0x4;
        /// `-c` names the target client (`CMD_CLIENT_CFLAG`).
        const CLIENT_C_FLAG = 0x8;
        /// `-t` names the target client (`CMD_CLIENT_TFLAG`).
        const CLIENT_T_FLAG = 0x10;
        /// A target client that cannot be found is not an error (`CMD_CLIENT_CANFAIL`).
        const CLIENT_CAN_FAIL = 0x20;
    }
}

/// How a command finds its source or target state.
#[derive(Copy, Clone)]
pub struct CommandTargetSpec {
    /// The argument flag naming it; without one the state comes from the target client.
    pub flag: Option<u8>,
    pub r#type: TargetKind,
    pub flags: FindFlags,
}

impl CommandTargetSpec {
    /// No source or target flag.
    pub const NONE: Self = CommandTargetSpec {
        flag: None,
        r#type: TargetKind::Pane,
        flags: FindFlags::empty(),
    };
}
