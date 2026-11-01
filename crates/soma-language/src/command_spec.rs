use soma_kernel::target::{FindFlags, TargetKind};

use super::argument_parse_spec::ArgumentParseSpec;
use super::command_id::CommandId;

/// Pure command metadata: spelling, argument grammar, source/target rules and queue policy.
/// Each static spec is the sole source of its metadata; execution is selected separately by [`CommandId`].
pub struct CommandSpec {
    /// Catalogue identity used to select execution independently of command spelling.
    pub id: CommandId,
    /// Canonical command spelling used for lookup and printed command lists.
    pub name: &'static str,
    /// One-line help text; an empty string represents an entry without a description.
    pub description: &'static str,
    /// Optional built-in shorthand accepted alongside the canonical command name.
    pub alias: Option<&'static str>,
    /// Accepted flags, positional argument counts and positional value kinds.
    pub args: ArgumentParseSpec,
    /// Argument synopsis appended to the command name in usage diagnostics.
    pub usage: &'static str,
    /// Source-state lookup performed by the queue before invoking the handler.
    pub source: CommandTargetSpec,
    /// Destination-state lookup performed by the queue before invoking the handler.
    pub target: CommandTargetSpec,
    /// Server-start, read-only, client-target and after-hook policies for this command.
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
    /// Model level to resolve: session, window or pane.
    pub r#type: TargetKind,
    /// Lookup modifiers controlling defaults, matching and permitted missing targets.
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
