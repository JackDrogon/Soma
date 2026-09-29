use super::*;

/// Handles mouse motion or release while a drag started by a command or mode is in progress.
pub type MouseDragFn = unsafe fn(*mut Client, *mut MouseEvent);

#[repr(C)]
pub struct Tty {
    pub(super) model: Option<CoreHandle>,
    pub(super) client_key: Option<ClientKey>,
    pub last_requests: i64,
    /// The outer terminal's size in cells.
    pub width: u32,
    pub height: u32,
    pub xpixel: u32,
    pub ypixel: u32,
    /// Where the outer terminal's cursor is known to be; `None` when unknown.
    pub cursor_x: Option<u32>,
    pub cursor_y: Option<u32>,
    /// The cursor style and colour last sent to the outer terminal.
    pub cursor_style: CursorStyle,
    /// [`Colour::Unset`] when the terminal's own cursor colour is in effect,
    /// otherwise the RGB colour last set.
    pub cursor_colour: Colour,
    /// The window is bigger than the terminal, so only the offset area below is drawn.
    pub window_bigger: bool,
    pub offset_x: u32,
    pub offset_y: u32,
    pub offset_width: u32,
    pub offset_height: u32,
    /// The modes the outer terminal was last put in.
    pub mode: ScreenMode,
    /// The outer terminal's own foreground and background, once it reports them.
    pub fg: Option<Colour>,
    pub bg: Option<Colour>,
    /// The scroll region last set on the outer terminal.
    pub scroll_lower: u32,
    pub scroll_upper: u32,
    pub scroll_left: u32,
    pub scroll_right: u32,
    pub discarded: usize,
    // Native fields stay behind OpaqueBox: `tty` is embedded in `client`, which
    // generated extern declarations still reference by pointer.
    pub tio: OpaqueBox<Option<Termios>>,
    pub r: VisibleRanges,
    pub cell: Cell,
    pub last_cell: Cell,
    pub flags: TtyFlags,
    /// Present while the tty is open; dropping it also removes its registry entry.
    pub term: Option<Box<TermCaps>>,
    pub mouse_last_x: u32,
    pub mouse_last_y: u32,
    pub mouse_last_b: u32,
    pub mouse_drag_flag: i32,
    pub mouse_drag_x: u32,
    pub mouse_drag_y: u32,
    /// A drag started on a pane scrollbar slider and is scrolling the pane.
    pub mouse_scrolling: bool,
    pub mouse_slider_mpos: i32,
    pub mouse_last_pane: i32,
    pub mouse_drag_update: Option<MouseDragFn>,
    pub mouse_drag_release: Option<MouseDragFn>,
    /// Built by `tty_keys_build` when the tty opens; emptied when it closes.
    pub key_trie: OpaqueBox<KeyTrie>,
    pub input: OpaqueBox<Vec<u8>>,
    pub native: OpaqueBox<TtyNative>,
}

bitflags::bitflags! {
    /// A client terminal's state (tmux `TTY_*`). The bit values are tmux's.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct TtyFlags: u32 {
        /// Keep the cursor hidden whatever the screen asks for.
        const NO_CURSOR = 0x1;
        /// Do not redraw: something (a message, a menu) holds the terminal.
        const FREEZE = 0x2;
        /// A partial key sequence is waiting for its escape timer.
        const KEY_TIMER = 0x4;
        /// Output that must not be discarded (a clipboard set, a raw string)
        /// is queued: skip the blocking check until the backlog drains.
        const NO_BLOCK = 0x8;
        const STARTED = 0x10;
        const OPENED = 0x20;
        /// An OSC 52 clipboard query is waiting for its reply.
        const OSC52_QUERY = 0x40;
        /// Too much output is pending: discard until the terminal catches up.
        const BLOCK = 0x80;
        /// The primary device attributes (DA) reply has arrived.
        const HAVE_DA = 0x100;
        /// The extended device attributes (XDA) reply has arrived.
        const HAVE_XDA = 0x200;
        /// A synchronized update is open on the terminal.
        const SYNCING = 0x400;
        /// The secondary device attributes (DA2) reply has arrived.
        const HAVE_DA2 = 0x800;
        /// A window size query is waiting for its reply.
        const WINSIZE_QUERY = 0x1000;
        /// Waiting for the terminal's foreground colour report.
        const WAIT_FOREGROUND = 0x2000;
        /// Waiting for the terminal's background colour report.
        const WAIT_BACKGROUND = 0x4000;
        /// The terminal is inside a bracketed paste.
        const BRACKET_PASTE = 0x8000;
        /// The synchronized output mode (DECRQM 2026) reply has arrived.
        const HAVE_SYNC = 0x10000;
        /// Every reply to the startup requests has arrived.
        const ALL_REQUESTS = Self::HAVE_DA.bits()
            | Self::HAVE_DA2.bits()
            | Self::HAVE_XDA.bits()
            | Self::HAVE_SYNC.bits();
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum TtyNativeLifecycle {
    Unregistered,
    Idle,
    Active,
    Quiescing {
        intent: QuiesceIntent,
        restore_started: bool,
    },
    Suspended,
    Closed,
}

pub(crate) struct TtyNative {
    pub(crate) resource: Option<ResourceId>,
    pub(crate) source: Option<ResourceEpoch>,
    pub(crate) lifecycle: TtyNativeLifecycle,
    pub(crate) output: Option<TtyOutputSender>,
    pub(crate) output_backlog: VecDeque<Vec<u8>>,
    pub(crate) output_backlog_bytes: usize,
    pub(crate) cancel: Option<watch::Sender<bool>>,
    pub(crate) progress: Option<Rc<TransportProgress>>,
    pub(crate) requested_start: bool,
    pub(crate) requested_stop: Option<QuiesceIntent>,
    pub(super) deadline_orders: Option<[DeadlineDispatchOrder; 4]>,
    pub(crate) key_expired: bool,
    pub(crate) restore_plan: Option<RestorePlan>,
    pub(crate) notify_closed: bool,
    pub(crate) pending_lock: Option<Vec<u8>>,
}
