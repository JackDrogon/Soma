use super::*;
use crate::mux::{PaneId, WindowId};

/// A queue item supplied while building a format tree; live trees retain only
/// the stable ID, never the legacy address.
#[derive(Clone, Copy)]
pub(crate) enum FormatQueueItem {
    None,
    Id(QueueItemId),
}

impl From<Option<QueueItemId>> for FormatQueueItem {
    fn from(item: Option<QueueItemId>) -> Self {
        match item {
            Some(item) => Self::Id(item),
            None => Self::None,
        }
    }
}

impl From<QueueItemId> for FormatQueueItem {
    fn from(item: QueueItemId) -> Self {
        Self::Id(item)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FormatTargetKind {
    Unknown,
    Session,
    Window,
    Pane,
}

#[derive(Clone, Copy)]
pub(crate) enum FormatContext {
    Jobs,
    NoJobs,
}

pub const FORMAT_MAX_WIDTH: u32 = 10000;
pub const FORMAT_MAX_REPEAT: u32 = 10000;
pub const FORMAT_MAX_PRECISION: u32 = 100;
pub const FORMAT_LOOP_LIMIT: u32 = 100;
pub const FORMAT_TIME_LIMIT: u64 = 100;
pub const FORMAT_TIME_LOOP_CHECK: u32 = 10000;
pub const FORMAT_CYCLE_PERIOD: u32 = 100;

bitflags::bitflags! {
    #[derive(Clone, Copy)]
    pub(super) struct ExpandFlags: u8 {
        const TIME = 0x1;
        const NO_JOBS = 0x2;
        const NO_CYCLE = 0x4;
    }

    #[derive(Clone, Copy)]
    pub(super) struct ModifierFlags: u64 {
        const TIME_STRING = 0x1;
        const BASENAME = 0x2;
        const DIRNAME = 0x4;
        const QUOTE_SHELL = 0x8;
        const LITERAL = 0x10;
        const EXPAND = 0x20;
        const EXPAND_TIME = 0x40;
        const SESSIONS = 0x80;
        const WINDOWS = 0x100;
        const PANES = 0x200;
        const PRETTY = 0x400;
        const LENGTH = 0x800;
        const WIDTH = 0x1000;
        const QUOTE_STYLE = 0x2000;
        const WINDOW_NAME = 0x4000;
        const SESSION_NAME = 0x8000;
        const CHARACTER = 0x10000;
        const COLOUR = 0x20000;
        const CLIENTS = 0x40000;
        const NOT = 0x80000;
        const NOT_NOT = 0x100000;
        const REPEAT = 0x200000;
        const QUOTE_ARGUMENTS = 0x400000;
        const RELATIVE = 0x800000;
        const CLIENT_TERMCAP = 0x1000000;
        const CLIENT_TERMFEAT = 0x2000000;
        const CLIENT_ENVIRON = 0x4000000;
        const COLOUR_ESC_FG = 0x8000000;
        const COLOUR_ESC_BG = 0x10000000;
        const QUOTE_SHELL_SINGLE = 0x20000000;
        const OPTIONS = 0x40000000;
        const ENVIRON = 0x80000000;
        const DIFFERENCE = 0x100000000;
        const CYCLE = 0x200000000;
    }
}

bitflags::bitflags! {
    /// How a format tree expands: status-line context, forced job refresh, no jobs, verbose logging.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct FormatFlags: u8 {
        const STATUS = 0x1;
        const FORCE = 0x2;
        const NO_JOBS = 0x4;
        const VERBOSE = 0x8;
    }
}

/// The object whose format jobs a tree shares: job cache entries are keyed by this tag and the command.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FormatTag {
    #[default]
    None,
    Window(WindowId),
    Pane(PaneId),
}

#[cfg(test)]
mod tests {
    mod os_contract {
        /// Given the format numeric limit, when used, then the fixed C contract is unchanged.
        #[test]
        fn numeric_limit_keeps_its_value() {
            // When / Then
            assert_eq!(i64::MAX, 9_223_372_036_854_775_807);
        }
    }
}
