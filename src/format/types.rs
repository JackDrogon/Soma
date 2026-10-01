use super::*;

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
#[repr(transparent)]
pub struct FormatTargetKind(pub u32);
impl FormatTargetKind {
    pub const FORMAT_TYPE_UNKNOWN: Self = Self(0);
    pub const FORMAT_TYPE_SESSION: Self = Self(1);
    pub const FORMAT_TYPE_WINDOW: Self = Self(2);
    pub const FORMAT_TYPE_PANE: Self = Self(3);
}

#[derive(Clone, Copy)]
pub(crate) enum FormatContext {
    Jobs,
    NoJobs,
}

pub use crate::platform::libc_bindings::{INT64_MAX, REG_EXTENDED, REG_ICASE, REG_NOSUB};
pub const FORMAT_MAX_WIDTH: i32 = 10000;
pub const FORMAT_MAX_REPEAT: i32 = 10000;
pub const FORMAT_MAX_PRECISION: i32 = 100;
pub const FORMAT_TIMESTRING: i32 = 0x1;
pub const FORMAT_BASENAME: i32 = 0x2;
pub const FORMAT_DIRNAME: i32 = 0x4;
pub const FORMAT_QUOTE_SHELL: i32 = 0x8;
pub const FORMAT_LITERAL: i32 = 0x10;
pub const FORMAT_EXPAND: i32 = 0x20;
pub const FORMAT_EXPANDTIME: i32 = 0x40;
pub const FORMAT_SESSIONS: i32 = 0x80;
pub const FORMAT_WINDOWS: i32 = 0x100;
pub const FORMAT_PANES: i32 = 0x200;
pub const FORMAT_PRETTY: i32 = 0x400;
pub const FORMAT_LENGTH: i32 = 0x800;
pub const FORMAT_WIDTH: i32 = 0x1000;
pub const FORMAT_QUOTE_STYLE: i32 = 0x2000;
pub const FORMAT_WINDOW_NAME: i32 = 0x4000;
pub const FORMAT_SESSION_NAME: i32 = 0x8000;
pub const FORMAT_CHARACTER: i32 = 0x10000;
pub const FORMAT_COLOUR: i32 = 0x20000;
pub const FORMAT_CLIENTS: i32 = 0x40000;
pub const FORMAT_NOT: i32 = 0x80000;
pub const FORMAT_NOT_NOT: i32 = 0x100000;
pub const FORMAT_REPEAT: i32 = 0x200000;
pub const FORMAT_QUOTE_ARGUMENTS: i32 = 0x400000;
pub const FORMAT_RELATIVE: i32 = 0x800000;
pub const FORMAT_CLIENT_TERMCAP: i32 = 0x1000000;
pub const FORMAT_CLIENT_TERMFEAT: i32 = 0x2000000;
pub const FORMAT_CLIENT_ENVIRON: i32 = 0x4000000;
pub const FORMAT_COLOUR_ESC_FG: i32 = 0x8000000;
pub const FORMAT_COLOUR_ESC_BG: i32 = 0x10000000;
pub const FORMAT_QUOTE_SHELL_SQ: i32 = 0x20000000;
pub const FORMAT_OPTIONS: i32 = 0x40000000;
pub const FORMAT_ENVIRON: u64 = 0x80000000;
pub const FORMAT_DIFFERENCE: u64 = 0x100000000;
pub const FORMAT_CYCLE: u64 = 0x200000000;
pub const FORMAT_LOOP_LIMIT: i32 = 100;
pub const FORMAT_TIME_LIMIT: i32 = 100;
pub const FORMAT_TIME_LOOP_CHECK: i32 = 10000;
pub const FORMAT_CYCLE_PERIOD: i32 = 100;
pub const FORMAT_EXPAND_TIME: i32 = 0x1;
pub const FORMAT_EXPAND_NOJOBS: i32 = 0x2;
pub const FORMAT_EXPAND_NOCYCLE: i32 = 0x4;

pub const PANE_MINIMUM: i32 = 1;

pub const WINDOW_PANE_NO_MODE: i32 = 0;
pub const WINDOW_ZOOMED: i32 = 0x8;
pub const WINLINK_BELL: i32 = 0x1;
pub const WINLINK_ACTIVITY: i32 = 0x2;
pub const WINLINK_SILENCE: i32 = 0x4;
pub const WINLINK_ALERTFLAGS: i32 = WINLINK_BELL | WINLINK_ACTIVITY | WINLINK_SILENCE;
pub const WINDOW_SIZE_MANUAL: i32 = 2;
pub const PANE_SCROLLBARS_ALWAYS: i32 = 2;

pub const FORMAT_STATUS: i32 = 0x1;
pub const FORMAT_FORCE: i32 = 0x2;
pub const FORMAT_NOJOBS: i32 = 0x4;
pub const FORMAT_VERBOSE: i32 = 0x8;
pub const FORMAT_NONE: i32 = 0;
pub const FORMAT_PANE: u32 = 0x80000000;
pub const FORMAT_WINDOW: u32 = 0x40000000;
pub const LAYOUT_CUSTOM_OLD_FORMAT: i32 = 0x1;
