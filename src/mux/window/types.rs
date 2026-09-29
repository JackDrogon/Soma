use super::*;

#[derive(Default)]
pub struct VisibleRanges {
    pub ranges: Vec<VisibleRange>,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct VisibleRange {
    pub px: u32,
    pub nx: u32,
}

bitflags::bitflags! {
    /// Pane state bits matching the fixed tmux pane flags.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    #[repr(transparent)]
    pub struct PaneFlags: i32 {
        const REDRAW = 0x1;
        const DROP = 0x2;
        const FOCUSED = 0x4;
        const VISITED = 0x8;
        const ZOOMED = 0x10;
        const NEWSTATUS = 0x20;
        const INPUTOFF = 0x40;
        const CHANGED = 0x80;
        const EXITED = 0x100;
        const STATUSREADY = 0x200;
        const STATUSDRAWN = 0x400;
        const EMPTY = 0x800;
        const STYLECHANGED = 0x1000;
        const THEMECHANGED = 0x2000;
        const UNSEENCHANGES = 0x4000;
        const REDRAWSCROLLBAR = 0x8000;
        const DESTROYED = 0x10000;
        const CMDRUNNING = 0x20000;
        const ACTIVITY = 0x40000;
        const CLOSEONCLICK = 0x80000;
        const CAPTUREALLKEYS = 0x100000;
        const FLOATOVERZOOM = 0x200000;
        const CLOSEONCANCEL = 0x400000;
    }
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct PaneBufferOffset {
    pub used: usize,
}

/// A pane size transition waiting to be applied to the PTY.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PaneResize {
    width: u32,
    height: u32,
    old_width: u32,
    old_height: u32,
}

impl PaneResize {
    #[inline]
    pub(super) fn new(width: u32, height: u32, old_width: u32, old_height: u32) -> Self {
        Self {
            width,
            height,
            old_width,
            old_height,
        }
    }

    /// Returns the new pane size.
    #[inline]
    pub(crate) fn size(self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Returns the pane size before this transition.
    #[inline]
    pub(crate) fn old_size(self) -> (u32, u32) {
        (self.old_width, self.old_height)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct PaneBorderLines(pub u32);

impl PaneBorderLines {
    pub const PANE_LINES_SINGLE: Self = Self(0);
    pub const PANE_LINES_DOUBLE: Self = Self(1);
    pub const PANE_LINES_HEAVY: Self = Self(2);
    pub const PANE_LINES_SIMPLE: Self = Self(3);
    pub const PANE_LINES_NUMBER: Self = Self(4);
    pub const PANE_LINES_SPACES: Self = Self(5);
    pub const PANE_LINES_NONE: Self = Self(6);
    pub const PANE_LINES_ROUNDED: Self = Self(7);
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct PaneInputRequest {
    pub(crate) item: QueueItemId,
    pub wp: u32,
    pub file: Option<ClientFileKey>,
}

pub use crate::platform::libc_bindings::NULL;

pub const DEFAULT_XPIXEL: i32 = 16;
pub const DEFAULT_YPIXEL: i32 = 32;
pub const WINDOW_PANE_NO_MODE: i32 = 0;
pub const WINDOW_PANE_COPY_MODE: i32 = 1;
pub const WINDOW_PANE_VIEW_MODE: i32 = 2;
pub const WINDOW_MODE_HIDE_PANE_STATUS: i32 = 0x1;
pub const WINDOW_MODE_NO_STACK: i32 = 0x2;
pub const WINDOW_MODE_HIDE_SCROLLBARS: i32 = 0x8;
pub const WINDOW_BELL: i32 = 0x1;
pub const WINDOW_ACTIVITY: i32 = 0x2;
pub const WINDOW_SILENCE: i32 = 0x4;
pub const WINDOW_ZOOMED: i32 = 0x8;
pub const WINDOW_WASZOOMED: i32 = 0x10;
pub const WINDOW_ALERTFLAGS: i32 = WINDOW_BELL | WINDOW_ACTIVITY | WINDOW_SILENCE;
pub const WINLINK_BELL: i32 = 0x1;
pub const WINLINK_ACTIVITY: i32 = 0x2;
pub const WINLINK_SILENCE: i32 = 0x4;
pub const WINLINK_ALERTFLAGS: i32 = WINLINK_BELL | WINLINK_ACTIVITY | WINLINK_SILENCE;
pub const WINLINK_VISITED: i32 = 0x8;
pub const PANE_STATUS_OFF: i32 = 0;
pub const PANE_STATUS_TOP: i32 = 1;
pub const PANE_STATUS_BOTTOM: i32 = 2;
pub const PANE_STATUS_TOP_FLOATING: i32 = 3;
pub const PANE_STATUS_BOTTOM_FLOATING: i32 = 4;
pub const PANE_SCROLLBARS_MODAL: i32 = 1;
pub const PANE_SCROLLBARS_ALWAYS: i32 = 2;
pub const PANE_SCROLLBARS_AUTOHIDE: i32 = 3;
pub const PANE_SCROLLBARS_LEFT: i32 = 1;
pub const LAYOUT_CELL_FLOATING: i32 = 0x1;
pub const MOUSE_MASK_BUTTONS: i32 = 195;
pub const MOUSE_MASK_DRAG: i32 = 32;
pub const MOUSE_BUTTON_1: i32 = 0;
pub const SPAWN_BEFORE: i32 = 0x8;
pub const SPAWN_FULLSIZE: i32 = 0x20;
pub const SPAWN_FLOATING: i32 = 0x100;
