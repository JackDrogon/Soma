use crate::app::server::clients as server_clients;
pub use crate::app::server_client::{client, client_theme};
use crate::terminal::tty_keys::MouseEvent;
use std::collections::VecDeque;
use std::ffi::CStr;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::mem::MaybeUninit;
use std::os::unix::fs::OpenOptionsExt;
use std::ptr;
use std::time::Duration;

use crate::platform::opaque::OpaqueBox;
use std::os::fd::BorrowedFd;
use std::rc::Rc;

use nix::sys::termios::{
    FlushArg, InputFlags, LocalFlags, OutputFlags, SetArg, SpecialCharacterIndices, Termios,
    tcflush as nix_tcflush, tcgetattr as nix_tcgetattr, tcsetattr as nix_tcsetattr,
};
use tokio::sync::watch;
use tokio::time::Instant;

use crate::app::server_client::{
    server_client_ensure_ranges, server_client_ranges_is_empty, server_client_update_theme_colours,
};
use crate::app::server_fn::server_redraw_client;
use crate::config::options::{OptionStore, options_get_number, options_get_string};
use crate::format::{format_create_no_jobs, format_defaults, format_free};

pub use crate::mux::window::{visible_range, visible_ranges, window, window_pane};
use crate::platform::xmalloc::xstrdup;
use crate::runtime::deadline::{DeadlineDispatchOrder, DeadlineKind, DeadlineOwner, DueDeadline};
use crate::runtime::flow::{ResourceEpoch, ResourceFlowProducer, TransportProgress};
use crate::runtime::identity::ResourceId;
use crate::runtime::io::{IoTaskKind, QuiesceIntent, TaskMetadata};
pub use crate::terminal::grid::Cell;
use crate::terminal::grid::{CellAttributes, CellFlags, grid_cells_equal, grid_default_cell};
pub use crate::terminal::screen::{CursorStyle, Hyperlinks, Screen, ScreenMode, progress_bar};
use crate::terminal::style::style_add;
use crate::terminal::tty_acs::{tty_acs_get, tty_acs_needed, tty_acs_reverse_get};
use crate::terminal::tty_draw::tty_draw_line;
use crate::terminal::tty_driver::{
    RestorePlan, TtyOutputChunk, TtyOutputSender, TtyRestore, TtyTransport, set_nonblocking, tty_output_channel,
};
use crate::terminal::tty_features::tty_apply_features;
use crate::terminal::tty_keys::{tty_keys_build, tty_keys_next};
use crate::terminal::tty_term::{
    TermCapValue, TermCaps, TermFlags, tty_term_apply_overrides, tty_term_create, tty_term_flag, tty_term_has,
    tty_term_number, tty_term_string, tty_term_string_i, tty_term_string_ii, tty_term_string_iii,
    tty_term_string_s, tty_term_string_ss,
};
use crate::terminal::utf8::{Utf8Char, utf8_set};
use crate::ui::status::status_line_size;

use crate::terminal::tty_keys::KeyTrie;

use crate::app::log::LogBytes;
use crate::app::tmux::global_options;
pub use crate::platform::libc_bindings::{TIOCGWINSZ, winsize};
use crate::platform::libc_bindings::{free, ioctl, time};
use crate::terminal::colour::{
    AnsiColour, Colour, ColourPalette, ThemeColour, nearest_palette_index, palette_to_sixteen,
};
use crate::terminal::hyperlinks::hyperlinks_get;
use std::ffi::CString;

/// Handles mouse motion or release while a drag started by a command or mode is in progress.
pub type MouseDragFn = unsafe fn(*mut client, *mut MouseEvent);

#[repr(C)]
pub struct tty {
    pub client: *mut client,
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
    pub r: visible_ranges,
    pub cell: Cell,
    pub last_cell: Cell,
    pub flags: TtyFlags,
    /// Made by `tty_term_create` with `Box::into_raw`; released when the tty closes.
    pub term: *mut TermCaps,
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
    deadline_orders: Option<[DeadlineDispatchOrder; 4]>,
    pub(crate) key_expired: bool,
    pub(crate) restore_plan: Option<RestorePlan>,
    pub(crate) notify_closed: bool,
    pub(crate) pending_lock: Option<Vec<u8>>,
}

impl TtyNative {
    fn new() -> Self {
        Self {
            resource: None,
            source: None,
            lifecycle: TtyNativeLifecycle::Unregistered,
            output: None,
            output_backlog: VecDeque::new(),
            output_backlog_bytes: 0,
            cancel: None,
            progress: None,
            requested_start: false,
            requested_stop: None,
            deadline_orders: None,
            key_expired: false,
            restore_plan: None,
            notify_closed: false,
            pending_lock: None,
        }
    }

    /// Report the output this TTY owner still holds.
    ///
    /// `output_backlog_bytes` and the backlog itself must agree; a
    /// disagreement means the owner's own accounting drifted, so it is a fault
    /// rather than a number to trust. Bytes already submitted to the task are
    /// counted once through the shared write progress.
    #[cfg(any(test, soma_internal_resource_probe))]
    fn census(&self, census: &mut crate::runtime::census::ResourceCensus) {
        let backlog_bytes: usize = self
            .output_backlog
            .iter()
            .map(Vec::len)
            .sum();
        if backlog_bytes != self.output_backlog_bytes {
            census.fault("TTY backlog bytes disagree with the backlog itself");
        }
        census.add_payload(
            backlog_bytes,
            self.output_backlog
                .iter()
                .map(Vec::capacity)
                .sum(),
        );
        if let Some(progress) = &self.progress {
            census.add_unbacked_payload(progress.outstanding());
        }
        if let Some(pending) = &self.pending_lock {
            census.add_payload(pending.len(), pending.capacity());
        }
    }
}

/// Report what client TTYs own: pending input bytes and unflushed output.
/// The TTY descriptor, its registration and its tasks belong to the resource
/// table.
#[cfg(any(test, soma_internal_resource_probe))]
pub(crate) fn census(
    io: &mut crate::app::driver::IoContext<'_>,
    census: &mut crate::runtime::census::ResourceCensus,
) {
    // SAFETY: client allocations outlive the role turn taking the census.
    let clients = unsafe {
        io.model_handle()
            .with_registry(|registry| registry.client_pointers())
    };
    for client in clients {
        let tty = unsafe { &(*client).tty };
        census.add_payload(
            tty.input
                .len(),
            tty.input
                .capacity(),
        );
        tty.native
            .census(census);
    }
    census.cover(crate::runtime::census::OwnerFamily::Tty);
}

impl tty {
    pub(crate) fn new() -> Self {
        let mut value = MaybeUninit::<Self>::zeroed();
        unsafe {
            let pointer = value.as_mut_ptr();
            ptr::addr_of_mut!((*pointer).input).write(OpaqueBox::new(Vec::new()));
            ptr::addr_of_mut!((*pointer).tio).write(OpaqueBox::new(None));
            ptr::addr_of_mut!((*pointer).native).write(OpaqueBox::new(TtyNative::new()));
            ptr::addr_of_mut!((*pointer).key_trie).write(OpaqueBox::new(KeyTrie::default()));
            (*pointer).width = 80;
            (*pointer).height = 24;
            (*pointer).cursor_style = CursorStyle::Default;
            (*pointer).cursor_colour = Colour::Unset;
            (*pointer).bg = None;
            (*pointer).fg = None;
            (*pointer).mouse_last_pane = -1;
            value.assume_init()
        }
    }

    /// The terminal's last column.
    fn last_column(&self) -> Option<u32> {
        self.width
            .checked_sub(1)
    }

    /// The terminal's last row.
    fn last_row(&self) -> Option<u32> {
        self.height
            .checked_sub(1)
    }
}

fn tty_deadline_order_index(kind: DeadlineKind) -> usize {
    match kind {
        DeadlineKind::TtyKey => 0,
        DeadlineKind::TtyStart => 1,
        DeadlineKind::TtyClipboard => 2,
        DeadlineKind::TtyBlock => 3,
        _ => unreachable!("non-TTY deadline used by TTY owner"),
    }
}

/// Returns the client-owned core handle used throughout TTY restore.
///
/// # Safety
///
/// `tty` must belong to a live client. Client teardown retains the client and
/// its core handle until the tracked TTY restore has completed.
unsafe fn tty_core(tty: *mut tty) -> crate::app::core::CoreHandle {
    let terminal = &*tty;
    let client = &*terminal.client;
    client
        .core_handle
        .expect("TTY client missing core handle")
}

/// Builds the owner for the TTY's current registered resource epoch.
/// The TTY must have completed resource registration. All production arm and
/// disarm paths run after `server_client_open` installs the resource and epoch.
fn tty_deadline_owner(tty: &tty) -> DeadlineOwner {
    let native = &*tty.native;
    let resource = native
        .resource
        .expect("TTY deadline operation before resource registration");
    let source = native
        .source
        .expect("TTY deadline operation before epoch registration");
    DeadlineOwner::Tty {
        resource,
        epoch: source.epoch(),
    }
}

/// Returns one rank allocated once and retained across disarm and epoch changes.
/// The TTY client and its role-local core must still be alive, and this call
/// must not overlap another access to the role's deadline table.
fn tty_deadline_order(
    tty: &mut tty,
    core: crate::app::core::CoreHandle,
    kind: DeadlineKind,
) -> DeadlineDispatchOrder {
    let native = &mut *tty.native;
    let orders = if let Some(orders) = native.deadline_orders {
        orders
    } else {
        let orders = [(); 4].map(|()| {
            // SAFETY: this role-local TTY access does not overlap another deadline-table access.
            unsafe { core.allocate_deadline_order() }
                .unwrap_or_else(|_| crate::fatalx!("TTY deadline order allocation failed"))
        });
        native.deadline_orders = Some(orders);
        orders
    };
    orders[tty_deadline_order_index(kind)]
}

/// Removes every deadline belonging to the TTY's current epoch.
///
/// # Safety
///
/// The TTY must belong to a live client. An unregistered TTY has no owner and
/// is therefore a no-op; registered owners are removed synchronously.
unsafe fn tty_remove_deadline_owner(tty: *mut tty) {
    let terminal = &*tty;
    let native = &*terminal.native;
    let (Some(resource), Some(source)) = (native.resource, native.source) else {
        return;
    };
    tty_core(tty).remove_deadline_owner(DeadlineOwner::Tty {
        resource,
        epoch: source.epoch(),
    });
}

/// Arms or replaces one TTY deadline immediately through the client core.
///
/// # Safety
///
/// `tty` must belong to a live, resource-registered client on the role thread,
/// with no overlapping access to the core deadline table.
pub(crate) unsafe fn tty_arm_deadline(tty: *mut tty, kind: DeadlineKind, delay: std::time::Duration) {
    let core = tty_core(tty);
    let owner = tty_deadline_owner(&*tty);
    let order = tty_deadline_order(&mut *tty, core, kind);
    core.try_arm(owner, kind, order, Instant::now() + delay)
        .unwrap_or_else(|_| crate::fatalx!("TTY deadline registration failed"));
}

/// Disarms one TTY deadline without retiring the remaining owner deadlines.
///
/// # Safety
///
/// The invariants from [`tty_arm_deadline`] apply.
pub(crate) unsafe fn tty_cancel_deadline(tty: *mut tty, kind: DeadlineKind) {
    let core = tty_core(tty);
    core.disarm(tty_deadline_owner(&*tty), kind);
}

pub(crate) unsafe fn tty_handle_deadline(tty: *mut tty, due: DueDeadline) {
    match due.kind {
        DeadlineKind::TtyKey => {
            let terminal = &mut *tty;
            terminal
                .native
                .key_expired = true;
            while tty_keys_next(tty) {}
            let terminal = &mut *tty;
            terminal
                .native
                .key_expired = false;
        }
        DeadlineKind::TtyStart => tty_start_timer_expired(tty),
        // The clipboard reply did not come: stop waiting for it.
        DeadlineKind::TtyClipboard => (*tty).flags &= !TtyFlags::OSC52_QUERY,
        DeadlineKind::TtyBlock => tty_block_timer_expired(tty),
        _ => unreachable!("non-TTY deadline dispatched to TTY owner"),
    }
}
/// One drawing command on its way to every client showing a screen (tmux
/// `struct tty_ctx`): the screen state before the change, where the target
/// region sits, and the callbacks that place it on each client.
#[derive(Copy, Clone)]
pub struct tty_ctx {
    pub screen: *mut Screen,
    /// Redraws the target whole when a command cannot be applied in place.
    pub redraw: tty_ctx_redraw_cb,
    /// Whether a client is sent the command, placing the target on its terminal.
    pub set_client: tty_ctx_set_client_cb,
    /// Passed through to the callbacks: the pane, or the popup being drawn.
    pub callback_data: *mut ::core::ffi::c_void,
    pub cell: *const Cell,
    pub flags: TtyContextFlags,
    pub argument: TtyCommandArgument,
    /// Cursor and scroll region before the screen was updated: where the
    /// command applies, as the screen already holds the new values.
    pub cursor_x: u32,
    pub cursor_y: u32,
    pub scroll_upper: u32,
    pub scroll_lower: u32,
    /// Where the target region (usually a pane) starts, moved down past a
    /// status line at the top.
    pub offset_x: i32,
    pub offset_y: i32,
    /// Where the target region starts in its window, without that move.
    pub window_offset_x: i32,
    pub window_offset_y: i32,
    /// The target region's size.
    pub width: u32,
    pub height: u32,
    /// The colour used for clearing.
    pub background: Colour,
    pub defaults: Cell,
    pub style: tty_style_ctx,
    /// The part of the containing region (usually the window) the client's
    /// terminal shows.
    pub visible_x: u32,
    pub visible_y: u32,
    pub visible_width: u32,
    pub visible_height: u32,
}

bitflags::bitflags! {
    /// How a tty command is sent (tmux `TTY_CTX_*`). The bit values are tmux's.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct TtyContextFlags: u32 {
        /// The text continues a line that wrapped into this one.
        const WRAPPED = 0x1;
        /// Also send to clients whose current window does not show the pane.
        const INVISIBLE_PANES = 0x2;
        /// The window is bigger than the client's terminal.
        const WINDOW_BIGGER = 0x4;
        /// Start synchronized output for the command.
        const SYNC = 0x8;
        /// Synchronize only when the command is also marked `SYNC`.
        const OVERLAY_SYNC = 0x10;
        /// Forget the terminal's cell state around the cell.
        const CELL_INVALIDATE = 0x20;
        /// Other panes cover part of the target pane.
        const PANE_OBSCURED = 0x40;
    }
}

/// The command-specific part of a [`tty_ctx`] (the C union): which member a
/// command reads is fixed by the command.
///
/// The byte pointers borrow the caller's buffers for the one `tty_write`
/// call the context is built for.
#[derive(Clone, Copy, Debug, Default)]
pub enum TtyCommandArgument {
    /// Nothing set; read as a count this is 0, as the zeroed C union was.
    #[default]
    None,
    /// Cells or lines to insert, delete, clear, redraw or scroll.
    Count(u32),
    /// Bytes for the cells and raw string commands.
    Bytes {
        data: *const u8,
        size: usize,
    },
    /// An OSC 52 clipboard (`clip` selects which) and its new contents.
    Selection {
        clip: *const ::core::ffi::c_char,
        data: *const u8,
        size: usize,
    },
}

impl tty_ctx {
    /// Where column `x` of the target region is on the client's terminal.
    fn terminal_x(&self, x: u32) -> Option<u32> {
        u32::try_from(self.offset_x + x as i32 - self.visible_x as i32).ok()
    }

    /// Where row `y` of the target region is on the client's terminal.
    fn terminal_y(&self, y: u32) -> Option<u32> {
        u32::try_from(self.offset_y + y as i32 - self.visible_y as i32).ok()
    }
}

impl TtyCommandArgument {
    /// The count of a count command.
    #[must_use]
    pub fn count(self) -> u32 {
        match self {
            Self::None => 0,
            Self::Count(count) => count,
            Self::Bytes {
                ..
            }
            | Self::Selection {
                ..
            } => {
                unreachable!("a count command was given bytes")
            }
        }
    }

    /// The bytes of the cells or raw string command.
    ///
    /// # Safety
    /// The pointer must still borrow the buffer it was built from.
    unsafe fn bytes<'a>(self) -> &'a [u8] {
        let Self::Bytes {
            data,
            size,
        } = self
        else {
            unreachable!("a bytes command was given no bytes")
        };
        if size == 0 {
            // A null pointer may come with no bytes, which a slice cannot hold.
            return &[];
        }
        ::core::slice::from_raw_parts(data, size)
    }
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct tty_style_ctx {
    pub defaults: *const Cell,
    pub palette: *mut ColourPalette,
    pub dim: u32,
    pub hyperlinks: *mut Hyperlinks,
}
pub type tty_ctx_set_client_cb = Option<unsafe fn(*mut tty_ctx, *mut client) -> i32>;
pub type tty_ctx_redraw_cb = Option<unsafe fn(*const tty_ctx)>;
/// A tty command (`tty_cmd_*`) that [`tty_write`] sends to each client.
pub type TtyCommand = unsafe fn(*mut tty, *const tty_ctx);
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct tty_code_code(pub u32);
impl tty_code_code {
    pub const TTYC_ACSC: Self = Self(0);
    pub const TTYC_AM: Self = Self(1);
    pub const TTYC_AX: Self = Self(2);
    pub const TTYC_BCE: Self = Self(3);
    pub const TTYC_BEL: Self = Self(4);
    pub const TTYC_BIDI: Self = Self(5);
    pub const TTYC_BLINK: Self = Self(6);
    pub const TTYC_BOLD: Self = Self(7);
    pub const TTYC_CIVIS: Self = Self(8);
    pub const TTYC_CLEAR: Self = Self(9);
    pub const TTYC_CLMG: Self = Self(10);
    pub const TTYC_CMG: Self = Self(11);
    pub const TTYC_CNORM: Self = Self(12);
    pub const TTYC_COLORS: Self = Self(13);
    pub const TTYC_CR: Self = Self(14);
    pub const TTYC_CS: Self = Self(15);
    pub const TTYC_CSR: Self = Self(16);
    pub const TTYC_CUB: Self = Self(17);
    pub const TTYC_CUB1: Self = Self(18);
    pub const TTYC_CUD: Self = Self(19);
    pub const TTYC_CUD1: Self = Self(20);
    pub const TTYC_CUF: Self = Self(21);
    pub const TTYC_CUF1: Self = Self(22);
    pub const TTYC_CUP: Self = Self(23);
    pub const TTYC_CUU: Self = Self(24);
    pub const TTYC_CUU1: Self = Self(25);
    pub const TTYC_CVVIS: Self = Self(26);
    pub const TTYC_DCH: Self = Self(27);
    pub const TTYC_DCH1: Self = Self(28);
    pub const TTYC_DIM: Self = Self(29);
    pub const TTYC_DL: Self = Self(30);
    pub const TTYC_DL1: Self = Self(31);
    pub const TTYC_DSBP: Self = Self(32);
    pub const TTYC_DSEKS: Self = Self(33);
    pub const TTYC_DSFCS: Self = Self(34);
    pub const TTYC_DSMG: Self = Self(35);
    pub const TTYC_E3: Self = Self(36);
    pub const TTYC_ECH: Self = Self(37);
    pub const TTYC_ED: Self = Self(38);
    pub const TTYC_EL: Self = Self(39);
    pub const TTYC_EL1: Self = Self(40);
    pub const TTYC_ENACS: Self = Self(41);
    pub const TTYC_ENBP: Self = Self(42);
    pub const TTYC_ENEKS: Self = Self(43);
    pub const TTYC_ENFCS: Self = Self(44);
    pub const TTYC_ENMG: Self = Self(45);
    pub const TTYC_FSL: Self = Self(46);
    pub const TTYC_HLS: Self = Self(47);
    pub const TTYC_HOME: Self = Self(48);
    pub const TTYC_HPA: Self = Self(49);
    pub const TTYC_ICH: Self = Self(50);
    pub const TTYC_ICH1: Self = Self(51);
    pub const TTYC_IL: Self = Self(52);
    pub const TTYC_IL1: Self = Self(53);
    pub const TTYC_IND: Self = Self(54);
    pub const TTYC_INDN: Self = Self(55);
    pub const TTYC_INVIS: Self = Self(56);
    pub const TTYC_KCBT: Self = Self(57);
    pub const TTYC_KCUB1: Self = Self(58);
    pub const TTYC_KCUD1: Self = Self(59);
    pub const TTYC_KCUF1: Self = Self(60);
    pub const TTYC_KCUU1: Self = Self(61);
    pub const TTYC_KDC2: Self = Self(62);
    pub const TTYC_KDC3: Self = Self(63);
    pub const TTYC_KDC4: Self = Self(64);
    pub const TTYC_KDC5: Self = Self(65);
    pub const TTYC_KDC6: Self = Self(66);
    pub const TTYC_KDC7: Self = Self(67);
    pub const TTYC_KDCH1: Self = Self(68);
    pub const TTYC_KDN2: Self = Self(69);
    pub const TTYC_KDN3: Self = Self(70);
    pub const TTYC_KDN4: Self = Self(71);
    pub const TTYC_KDN5: Self = Self(72);
    pub const TTYC_KDN6: Self = Self(73);
    pub const TTYC_KDN7: Self = Self(74);
    pub const TTYC_KEND: Self = Self(75);
    pub const TTYC_KEND2: Self = Self(76);
    pub const TTYC_KEND3: Self = Self(77);
    pub const TTYC_KEND4: Self = Self(78);
    pub const TTYC_KEND5: Self = Self(79);
    pub const TTYC_KEND6: Self = Self(80);
    pub const TTYC_KEND7: Self = Self(81);
    pub const TTYC_KF1: Self = Self(82);
    pub const TTYC_KF10: Self = Self(83);
    pub const TTYC_KF11: Self = Self(84);
    pub const TTYC_KF12: Self = Self(85);
    pub const TTYC_KF13: Self = Self(86);
    pub const TTYC_KF14: Self = Self(87);
    pub const TTYC_KF15: Self = Self(88);
    pub const TTYC_KF16: Self = Self(89);
    pub const TTYC_KF17: Self = Self(90);
    pub const TTYC_KF18: Self = Self(91);
    pub const TTYC_KF19: Self = Self(92);
    pub const TTYC_KF2: Self = Self(93);
    pub const TTYC_KF20: Self = Self(94);
    pub const TTYC_KF21: Self = Self(95);
    pub const TTYC_KF22: Self = Self(96);
    pub const TTYC_KF23: Self = Self(97);
    pub const TTYC_KF24: Self = Self(98);
    pub const TTYC_KF25: Self = Self(99);
    pub const TTYC_KF26: Self = Self(100);
    pub const TTYC_KF27: Self = Self(101);
    pub const TTYC_KF28: Self = Self(102);
    pub const TTYC_KF29: Self = Self(103);
    pub const TTYC_KF3: Self = Self(104);
    pub const TTYC_KF30: Self = Self(105);
    pub const TTYC_KF31: Self = Self(106);
    pub const TTYC_KF32: Self = Self(107);
    pub const TTYC_KF33: Self = Self(108);
    pub const TTYC_KF34: Self = Self(109);
    pub const TTYC_KF35: Self = Self(110);
    pub const TTYC_KF36: Self = Self(111);
    pub const TTYC_KF37: Self = Self(112);
    pub const TTYC_KF38: Self = Self(113);
    pub const TTYC_KF39: Self = Self(114);
    pub const TTYC_KF4: Self = Self(115);
    pub const TTYC_KF40: Self = Self(116);
    pub const TTYC_KF41: Self = Self(117);
    pub const TTYC_KF42: Self = Self(118);
    pub const TTYC_KF43: Self = Self(119);
    pub const TTYC_KF44: Self = Self(120);
    pub const TTYC_KF45: Self = Self(121);
    pub const TTYC_KF46: Self = Self(122);
    pub const TTYC_KF47: Self = Self(123);
    pub const TTYC_KF48: Self = Self(124);
    pub const TTYC_KF49: Self = Self(125);
    pub const TTYC_KF5: Self = Self(126);
    pub const TTYC_KF50: Self = Self(127);
    pub const TTYC_KF51: Self = Self(128);
    pub const TTYC_KF52: Self = Self(129);
    pub const TTYC_KF53: Self = Self(130);
    pub const TTYC_KF54: Self = Self(131);
    pub const TTYC_KF55: Self = Self(132);
    pub const TTYC_KF56: Self = Self(133);
    pub const TTYC_KF57: Self = Self(134);
    pub const TTYC_KF58: Self = Self(135);
    pub const TTYC_KF59: Self = Self(136);
    pub const TTYC_KF6: Self = Self(137);
    pub const TTYC_KF60: Self = Self(138);
    pub const TTYC_KF61: Self = Self(139);
    pub const TTYC_KF62: Self = Self(140);
    pub const TTYC_KF63: Self = Self(141);
    pub const TTYC_KF7: Self = Self(142);
    pub const TTYC_KF8: Self = Self(143);
    pub const TTYC_KF9: Self = Self(144);
    pub const TTYC_KHOM2: Self = Self(145);
    pub const TTYC_KHOM3: Self = Self(146);
    pub const TTYC_KHOM4: Self = Self(147);
    pub const TTYC_KHOM5: Self = Self(148);
    pub const TTYC_KHOM6: Self = Self(149);
    pub const TTYC_KHOM7: Self = Self(150);
    pub const TTYC_KHOME: Self = Self(151);
    pub const TTYC_KIC2: Self = Self(152);
    pub const TTYC_KIC3: Self = Self(153);
    pub const TTYC_KIC4: Self = Self(154);
    pub const TTYC_KIC5: Self = Self(155);
    pub const TTYC_KIC6: Self = Self(156);
    pub const TTYC_KIC7: Self = Self(157);
    pub const TTYC_KICH1: Self = Self(158);
    pub const TTYC_KIND: Self = Self(159);
    pub const TTYC_KLFT2: Self = Self(160);
    pub const TTYC_KLFT3: Self = Self(161);
    pub const TTYC_KLFT4: Self = Self(162);
    pub const TTYC_KLFT5: Self = Self(163);
    pub const TTYC_KLFT6: Self = Self(164);
    pub const TTYC_KLFT7: Self = Self(165);
    pub const TTYC_KMOUS: Self = Self(166);
    pub const TTYC_KNP: Self = Self(167);
    pub const TTYC_KNXT2: Self = Self(168);
    pub const TTYC_KNXT3: Self = Self(169);
    pub const TTYC_KNXT4: Self = Self(170);
    pub const TTYC_KNXT5: Self = Self(171);
    pub const TTYC_KNXT6: Self = Self(172);
    pub const TTYC_KNXT7: Self = Self(173);
    pub const TTYC_KPP: Self = Self(174);
    pub const TTYC_KPRV2: Self = Self(175);
    pub const TTYC_KPRV3: Self = Self(176);
    pub const TTYC_KPRV4: Self = Self(177);
    pub const TTYC_KPRV5: Self = Self(178);
    pub const TTYC_KPRV6: Self = Self(179);
    pub const TTYC_KPRV7: Self = Self(180);
    pub const TTYC_KRI: Self = Self(181);
    pub const TTYC_KRIT2: Self = Self(182);
    pub const TTYC_KRIT3: Self = Self(183);
    pub const TTYC_KRIT4: Self = Self(184);
    pub const TTYC_KRIT5: Self = Self(185);
    pub const TTYC_KRIT6: Self = Self(186);
    pub const TTYC_KRIT7: Self = Self(187);
    pub const TTYC_KUP2: Self = Self(188);
    pub const TTYC_KUP3: Self = Self(189);
    pub const TTYC_KUP4: Self = Self(190);
    pub const TTYC_KUP5: Self = Self(191);
    pub const TTYC_KUP6: Self = Self(192);
    pub const TTYC_KUP7: Self = Self(193);
    pub const TTYC_MS: Self = Self(194);
    pub const TTYC_NOBR: Self = Self(195);
    pub const TTYC_OL: Self = Self(196);
    pub const TTYC_OP: Self = Self(197);
    pub const TTYC_RECT: Self = Self(198);
    pub const TTYC_REV: Self = Self(199);
    pub const TTYC_RGB: Self = Self(200);
    pub const TTYC_RI: Self = Self(201);
    pub const TTYC_RIN: Self = Self(202);
    pub const TTYC_RMACS: Self = Self(203);
    pub const TTYC_RMCUP: Self = Self(204);
    pub const TTYC_RMKX: Self = Self(205);
    pub const TTYC_SE: Self = Self(206);
    pub const TTYC_SETAB: Self = Self(207);
    pub const TTYC_SETAF: Self = Self(208);
    pub const TTYC_SETAL: Self = Self(209);
    pub const TTYC_SETRGBB: Self = Self(210);
    pub const TTYC_SETRGBF: Self = Self(211);
    pub const TTYC_SETULC: Self = Self(212);
    pub const TTYC_SETULC1: Self = Self(213);
    pub const TTYC_SGR0: Self = Self(214);
    pub const TTYC_SITM: Self = Self(215);
    pub const TTYC_SMACS: Self = Self(216);
    pub const TTYC_SMCUP: Self = Self(217);
    pub const TTYC_SMKX: Self = Self(218);
    pub const TTYC_SMOL: Self = Self(219);
    pub const TTYC_SMSO: Self = Self(220);
    pub const TTYC_SMUL: Self = Self(221);
    pub const TTYC_SMULX: Self = Self(222);
    pub const TTYC_SMXX: Self = Self(223);
    pub const TTYC_SPB: Self = Self(224);
    pub const TTYC_SXL: Self = Self(225);
    pub const TTYC_SS: Self = Self(226);
    pub const TTYC_SWD: Self = Self(227);
    pub const TTYC_SYNC: Self = Self(228);
    pub const TTYC_TC: Self = Self(229);
    pub const TTYC_TSL: Self = Self(230);
    pub const TTYC_U8: Self = Self(231);
    pub const TTYC_VPA: Self = Self(232);
    pub const TTYC_XT: Self = Self(233);
}
pub use crate::platform::libc_bindings::NULL;
pub const CLIENT_TERMINAL: i32 = 0x1;
pub const CLIENT_REDRAWWINDOW: i32 = 0x8;
pub const CLIENT_REDRAWSTATUS: i32 = 0x10;
pub const CLIENT_SUSPENDED: i32 = 0x40;
pub const CLIENT_REDRAWBORDERS: i32 = 0x400;
pub const CLIENT_UTF8: i32 = 0x10000;
pub const CLIENT_REDRAWSTATUSALWAYS: i32 = 0x1000000;
pub const CLIENT_REDRAWOVERLAY: i32 = 0x2000000;
pub const CLIENT_REDRAWMENU: i32 = 0x20000000;
pub const CLIENT_ALLREDRAWFLAGS: i32 = CLIENT_REDRAWWINDOW
    | CLIENT_REDRAWSTATUS
    | CLIENT_REDRAWSTATUSALWAYS
    | CLIENT_REDRAWBORDERS
    | CLIENT_REDRAWOVERLAY
    | CLIENT_REDRAWMENU;
pub const FORMAT_NOJOBS: i32 = 0x4;
pub const FORMAT_PANE: u32 = 0x80000000;
/// How long output stays discarded once a terminal has fallen behind.
const TTY_BLOCK_INTERVAL: Duration = Duration::from_micros(100_000);
/// How long to wait for replies to the terminal queries.
const TTY_QUERY_TIMEOUT: Duration = Duration::from_secs(5);
/// Seconds before the terminal queries may be repeated unforced.
const TTY_REQUEST_LIMIT: i64 = 30;

/// A copy of every byte sent to a terminal (`tmux-out-<pid>.log`), kept at
/// high log levels. Mutable global state until the server state owns it.
static mut TTY_LOG: Option<File> = None;

/// Opens the terminal output log in the current directory; a file that cannot
/// be opened leaves the log off.
pub fn tty_create_log() {
    // std opens with O_CLOEXEC, which C set with fcntl after opening.
    let file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o644)
        .open(format!("tmux-out-{}.log", std::process::id()))
        .ok();
    // SAFETY: the log is only touched on the server thread.
    unsafe { TTY_LOG = file };
}

/// Prepares `tty` for client `c` and saves the terminal's settings. Fails
/// (-1) when the client's descriptor is not a terminal.
pub unsafe fn tty_init(tty: *mut tty, c: *mut client) -> i32 {
    let fd = BorrowedFd::borrow_raw((*c).fd);
    if !nix::unistd::isatty(fd).unwrap_or(false) {
        return -1;
    }
    (*tty).client = c;
    (*tty).cursor_style = CursorStyle::Default;
    (*tty).cursor_colour = Colour::Unset;
    (*tty).bg = None;
    (*tty).fg = None;
    (*tty).mouse_last_pane = -1;
    let Ok(termios) = nix_tcgetattr(fd) else {
        return -1;
    };
    *(*tty).tio = Some(termios);
    0
}

/// Reads the terminal's size, 80x24 when it has none, and asks the terminal
/// for its pixel size when the kernel does not know it.
pub unsafe fn tty_resize(tty: *mut tty) {
    let c = (*tty).client;
    let (width, height, xpixel, ypixel) = match terminal_size((*c).fd) {
        Some(size) => {
            // A zero size means the terminal did not say: use the defaults and
            // no pixel size.
            let (width, xpixel) = match u32::from(size.ws_col) {
                0 => (80, 0),
                width => (width, u32::from(size.ws_xpixel) / width),
            };
            let (height, ypixel) = match u32::from(size.ws_row) {
                0 => (24, 0),
                height => (height, u32::from(size.ws_ypixel) / height),
            };
            if (xpixel == 0 || ypixel == 0)
                && (*tty)
                    .flags
                    .contains(TtyFlags::OPENED)
                && !(*tty)
                    .flags
                    .contains(TtyFlags::WINSIZE_QUERY)
                && {
                    let terminal = &*tty;
                    let term = &*terminal.term;
                    term.flags
                        .contains(TermFlags::VT100_LIKE)
                }
            {
                tty_puts(tty, c"\x1B[18t\x1B[14t".as_ptr());
                (*tty).flags |= TtyFlags::WINSIZE_QUERY;
            }
            (width, height, xpixel, ypixel)
        }
        None => (80, 24, 0, 0),
    };
    crate::log_debug!("tty_resize: {} now {width}x{height} ({xpixel}x{ypixel})", LogBytes::c_str((*c).name));
    tty_set_size(tty, width, height, xpixel, ypixel);
    tty_invalidate(tty);
}

/// The kernel's idea of the terminal size on `fd`, if it has one.
unsafe fn terminal_size(fd: i32) -> Option<winsize> {
    let mut size = winsize {
        ws_row: 0,
        ws_col: 0,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    // SAFETY: TIOCGWINSZ fills in the winsize passed to it.
    (ioctl(fd, TIOCGWINSZ as ::core::ffi::c_ulong, &raw mut size) != -1).then_some(size)
}

/// Records the terminal's size in cells and the size of one cell in pixels.
pub unsafe fn tty_set_size(tty: *mut tty, width: u32, height: u32, xpixel: u32, ypixel: u32) {
    (*tty).width = width;
    (*tty).height = height;
    (*tty).xpixel = xpixel;
    (*tty).ypixel = ypixel;
}

/// The block timer: once little enough output was discarded during the
/// interval, the terminal is redrawn; otherwise the block goes on.
unsafe fn tty_block_timer_expired(tty: *mut tty) {
    let c = (*tty).client;
    crate::log_debug!("{}: {} discarded", LogBytes::c_str((*c).name), (*tty).discarded);
    (*c).flags |= CLIENT_ALLREDRAWFLAGS as u64;
    (*c).discarded += (*tty).discarded;
    // Wraps like C: the terminal reports its own size (CSI 8 t), which may be
    // anything.
    let limit = (*tty)
        .width
        .wrapping_mul((*tty).height)
        / 8
        + 1;
    if (*tty).discarded < limit as usize {
        (*tty).flags &= !TtyFlags::BLOCK;
        tty_invalidate(tty);
        return;
    }
    (*tty).discarded = 0;
    tty_arm_deadline(tty, DeadlineKind::TtyBlock, TTY_BLOCK_INTERVAL);
}

/// Starts discarding output (1) when more is pending than the terminal can
/// show eight times over; returns 0 while output may still be queued.
pub(crate) unsafe fn tty_block_maybe(tty: *mut tty) -> i32 {
    let c = (*tty).client;
    let size = tty_output_len(tty);
    if size == 0 {
        (*tty).flags &= !TtyFlags::NO_BLOCK;
    } else if (*tty)
        .flags
        .contains(TtyFlags::NO_BLOCK)
    {
        return 0;
    }
    // Wraps like C: the terminal reports its own size, so the product may
    // pass u32.
    let limit = (*tty)
        .width
        .wrapping_mul((*tty).height)
        .wrapping_mul(8)
        .wrapping_add(1);
    if size < limit as usize {
        return 0;
    }
    if (*tty)
        .flags
        .contains(TtyFlags::BLOCK)
    {
        return 1;
    }
    (*tty).flags |= TtyFlags::BLOCK;
    crate::log_debug!("{}: can't keep up, {size} discarded", LogBytes::c_str((*c).name));
    let terminal = &mut *tty;
    let native = &mut *terminal.native;
    let submitted = native
        .progress
        .as_ref()
        .map_or(0, |progress| {
            progress
                .discard_submitted()
                .bytes
        });
    let owner = native.output_backlog_bytes;
    native
        .output_backlog
        .clear();
    native.output_backlog_bytes = 0;
    (*c).discarded += submitted + owner;
    (*tty).discarded = 0;
    tty_arm_deadline(tty, DeadlineKind::TtyBlock, TTY_BLOCK_INTERVAL);
    1
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum TtyDriveOutcome {
    None,
    Suspended,
    Closed {
        notify_peer: bool,
    },
}

pub(crate) unsafe fn tty_drive(tty: *mut tty, driver: &mut crate::app::driver::RoleDriver) -> TtyDriveOutcome {
    let start_requested = {
        let terminal = &*tty;
        let native = &*terminal.native;
        native.requested_start
            && matches!(native.lifecycle, TtyNativeLifecycle::Idle | TtyNativeLifecycle::Suspended)
    };
    if start_requested {
        let resource = {
            let terminal = &*tty;
            let native = &*terminal.native;
            native.resource
        };
        let Some(resource) = resource else {
            return TtyDriveOutcome::None;
        };
        let terminal = &*tty;
        let client = &*terminal.client;
        let fd = BorrowedFd::borrow_raw(client.fd);
        if set_nonblocking(fd, true).is_err() {
            let terminal = &mut *tty;
            terminal
                .native
                .requested_stop = Some(QuiesceIntent::Close);
            return TtyDriveOutcome::None;
        }
        let (source, lease, progress, events, data) = {
            let mut io = driver.io_context();
            let lifecycle = {
                let terminal = &*tty;
                terminal
                    .native
                    .lifecycle
            };
            let source = if lifecycle == TtyNativeLifecycle::Suspended {
                tty_remove_deadline_owner(tty);
                match io
                    .resources_mut()
                    .resume(resource)
                {
                    Ok(source) => source,
                    Err(_) => return TtyDriveOutcome::None,
                }
            } else {
                match io
                    .resources()
                    .source(resource)
                {
                    Ok(source) => source,
                    Err(_) => return TtyDriveOutcome::None,
                }
            };
            let lease = match io
                .resources()
                .try_lease_pollable(resource)
            {
                Ok(lease) => lease,
                Err(_) => return TtyDriveOutcome::None,
            };
            let progress = match io
                .resources()
                .transport_progress(resource)
            {
                Ok(progress) => progress,
                Err(_) => return TtyDriveOutcome::None,
            };
            (source, lease, progress, io.tty_events(), io.data_entry())
        };
        let (output, output_receiver) = tty_output_channel();
        let (cancel, cancel_receiver) = watch::channel(false);
        let transport = TtyTransport::new(
            source,
            lease,
            output_receiver,
            events,
            cancel_receiver,
            Rc::clone(&progress),
            ResourceFlowProducer::new(source, data),
        );
        if driver
            .try_spawn_io_task(TaskMetadata::new(source, IoTaskKind::TtyActive), transport.run())
            .is_err()
        {
            return TtyDriveOutcome::None;
        }
        let terminal = &mut *tty;
        let native = &mut *terminal.native;
        native.source = Some(source);
        native.output = Some(output);
        native.cancel = Some(cancel);
        native.progress = Some(progress);
        native.lifecycle = TtyNativeLifecycle::Active;
        native.requested_start = false;
        tty_start_tty_core(tty);
        server_client_update_theme_colours((*tty).client);
    }
    tty_submit_output(tty);

    let terminal = &*tty;
    let native = &*terminal.native;
    let Some(intent) = native.requested_stop else {
        return TtyDriveOutcome::None;
    };
    let Some(resource) = native.resource else {
        return TtyDriveOutcome::None;
    };
    let lifecycle = native.lifecycle;
    if lifecycle == TtyNativeLifecycle::Active {
        let terminal = &mut *tty;
        let native = &mut *terminal.native;
        if let Some(cancel) = native
            .cancel
            .take()
        {
            cancel.send_replace(true);
        }
        native
            .output
            .take();
        let mut io = driver.io_context();
        match io
            .resources()
            .lifecycle(resource)
        {
            Ok(crate::runtime::io::ResourceLifecycle::Active) => {
                if io
                    .resources_mut()
                    .begin_quiesce(resource, intent)
                    .is_err()
                {
                    return TtyDriveOutcome::None;
                }
            }
            Ok(crate::runtime::io::ResourceLifecycle::Quiescing(current)) if current == intent => {}
            Ok(_) | Err(_) => return TtyDriveOutcome::None,
        }
        let terminal = &mut *tty;
        terminal
            .native
            .lifecycle = TtyNativeLifecycle::Quiescing {
            intent,
            restore_started: false,
        };
    } else if lifecycle == TtyNativeLifecycle::Idle {
        if driver
            .io_context()
            .resources_mut()
            .begin_quiesce(resource, intent)
            .is_err()
        {
            return TtyDriveOutcome::None;
        }
        let terminal = &mut *tty;
        terminal
            .native
            .lifecycle = TtyNativeLifecycle::Quiescing {
            intent,
            restore_started: true,
        };
    } else if lifecycle == TtyNativeLifecycle::Suspended && intent == QuiesceIntent::Close {
        if driver
            .io_context()
            .resources_mut()
            .begin_quiesce(resource, intent)
            .is_err()
        {
            return TtyDriveOutcome::None;
        }
        let terminal = &mut *tty;
        terminal
            .native
            .lifecycle = TtyNativeLifecycle::Quiescing {
            intent,
            restore_started: true,
        };
    }

    let terminal = &*tty;
    let native = &*terminal.native;
    let TtyNativeLifecycle::Quiescing {
        intent,
        restore_started,
    } = native.lifecycle
    else {
        return TtyDriveOutcome::None;
    };
    let source = native
        .source
        .expect("quiescing TTY has no epoch");
    if driver
        .io_context()
        .resources()
        .has_task(source)
    {
        return TtyDriveOutcome::None;
    }
    if !restore_started {
        let terminal = &mut *tty;
        let Some(plan) = terminal
            .native
            .restore_plan
            .take()
        else {
            return TtyDriveOutcome::None;
        };
        let (lease, data) = {
            let io = driver.io_context();
            let Ok(lease) = io
                .resources()
                .try_lease_tty_restore(resource)
            else {
                return TtyDriveOutcome::None;
            };
            (lease, io.data_entry())
        };
        let restore = TtyRestore::new(source, lease, plan, ResourceFlowProducer::new(source, data));
        if driver
            .try_spawn_io_task(TaskMetadata::new(source, IoTaskKind::TtyRestore), restore.run())
            .is_err()
        {
            return TtyDriveOutcome::None;
        }
        let terminal = &mut *tty;
        terminal
            .native
            .lifecycle = TtyNativeLifecycle::Quiescing {
            intent,
            restore_started: true,
        };
        return TtyDriveOutcome::None;
    }

    let Ok(outcome) = driver
        .io_context()
        .resources_mut()
        .finish_quiesce(resource)
    else {
        return TtyDriveOutcome::None;
    };
    let terminal = &mut *tty;
    terminal
        .native
        .requested_stop = None;
    match outcome {
        crate::runtime::io::QuiesceOutcome::Suspended => {
            let terminal = &mut *tty;
            terminal
                .native
                .lifecycle = TtyNativeLifecycle::Suspended;
            TtyDriveOutcome::Suspended
        }
        crate::runtime::io::QuiesceOutcome::Closed => {
            let terminal = &mut *tty;
            terminal
                .native
                .lifecycle = TtyNativeLifecycle::Closed;
            let client = &mut *terminal.client;
            client.fd = -1;
            let notify_peer = terminal
                .native
                .notify_closed;
            terminal
                .native
                .notify_closed = false;
            tty_finish_close(tty);
            TtyDriveOutcome::Closed {
                notify_peer,
            }
        }
        crate::runtime::io::QuiesceOutcome::HandedOff(_) => TtyDriveOutcome::None,
    }
}

pub(crate) unsafe fn tty_output_len(tty: *const tty) -> usize {
    let terminal = &*tty;
    let native = &*terminal.native;
    native.output_backlog_bytes
        + native
            .progress
            .as_ref()
            .map_or(0, |progress| progress.outstanding())
}

pub(crate) unsafe fn tty_submit_output(tty: *mut tty) {
    let terminal = &mut *tty;
    let native = &mut *terminal.native;
    let (Some(output), Some(progress)) = (
        native
            .output
            .as_ref(),
        native
            .progress
            .as_ref(),
    ) else {
        return;
    };
    loop {
        let Ok(permit) = output.try_reserve() else {
            break;
        };
        let Some(bytes) = native
            .output_backlog
            .pop_front()
        else {
            break;
        };
        let length = bytes.len();
        let Some(sequence) = progress.submit(length) else {
            native
                .output_backlog
                .push_front(bytes);
            break;
        };
        native.output_backlog_bytes -= length;
        permit.send(TtyOutputChunk {
            sequence,
            bytes,
        });
    }
}

/// Loads the client's terminal description and starts the terminal; -1 with
/// `cause` set when the description cannot be made.
pub unsafe fn tty_open(tty: *mut tty, cause: *mut *mut ::core::ffi::c_char) -> i32 {
    let c = (*tty).client;
    match tty_term_create(tty, (*c).term_name, (*c).term_caps, (*c).term_ncaps) {
        Ok(term) => (*tty).term = term,
        Err(message) => {
            (*tty).term = ptr::null_mut();
            *cause = xstrdup(message.as_ptr());
            tty_close(tty);
            return -1;
        }
    }
    (*tty).flags |= TtyFlags::OPENED;
    (*tty).flags &= !(TtyFlags::NO_CURSOR | TtyFlags::FREEZE | TtyFlags::BLOCK | TtyFlags::KEY_TIMER);
    tty_start_tty(tty);
    tty_keys_build(tty);
    0
}

/// The replies to the startup queries are no longer awaited: features the
/// terminal did not report are applied as they are.
unsafe fn tty_start_timer_expired(tty: *mut tty) {
    let terminal = &*tty;
    let client = &*terminal.client;
    crate::log_debug!("{}: start timer fired", LogBytes::c_str(client.name));
    if !(*tty)
        .flags
        .intersects(TtyFlags::HAVE_DA | TtyFlags::HAVE_DA2 | TtyFlags::HAVE_XDA)
    {
        tty_update_features(tty);
    }
    (*tty).flags |= TtyFlags::ALL_REQUESTS;
    (*tty).flags &= !(TtyFlags::WAIT_BACKGROUND | TtyFlags::WAIT_FOREGROUND);
}
unsafe fn tty_start_start_timer(tty: *mut tty) {
    let terminal = &*tty;
    let client = &*terminal.client;
    crate::log_debug!("{}: start timer started", LogBytes::c_str(client.name));
    tty_arm_deadline(tty, DeadlineKind::TtyStart, TTY_QUERY_TIMEOUT);
}

/// Asks the TTY owner to start the terminal on its next turn.
pub unsafe fn tty_start_tty(tty: *mut tty) {
    let terminal = &mut *tty;
    terminal
        .native
        .requested_start = true;
}

unsafe fn tty_start_tty_core(tty: *mut tty) {
    let c = (*tty).client;
    let Some(mut tio) = (*tty)
        .tio
        .clone()
    else {
        return;
    };
    tio.input_flags
        .remove(
            InputFlags::IXON
                | InputFlags::IXOFF
                | InputFlags::ICRNL
                | InputFlags::INLCR
                | InputFlags::IGNCR
                | InputFlags::IMAXBEL
                | InputFlags::ISTRIP,
        );
    tio.input_flags
        .insert(InputFlags::IGNBRK);
    tio.output_flags
        .remove(OutputFlags::OPOST | OutputFlags::ONLCR | OutputFlags::OCRNL | OutputFlags::ONLRET);
    tio.local_flags
        .remove(
            LocalFlags::IEXTEN
                | LocalFlags::ICANON
                | LocalFlags::ECHO
                | LocalFlags::ECHOE
                | LocalFlags::ECHONL
                | LocalFlags::ECHOCTL
                | LocalFlags::ECHOPRT
                | LocalFlags::ECHOKE
                | LocalFlags::ISIG,
        );
    tio.control_chars[SpecialCharacterIndices::VMIN as usize] = 1;
    tio.control_chars[SpecialCharacterIndices::VTIME as usize] = 0;
    let fd = BorrowedFd::borrow_raw((*c).fd);
    if nix_tcsetattr(fd, SetArg::TCSANOW, &tio).is_ok() {
        let _ = nix_tcflush(fd, FlushArg::TCOFLUSH);
    }
    if options_get_number(global_options, c"clear-on-attach".as_ptr()) != 0 {
        tty_putcode(tty, tty_code_code::TTYC_SMCUP);
        tty_putcode(tty, tty_code_code::TTYC_CLEAR);
    } else {
        // Scroll what was on the terminal off the top rather than clear it.
        if let Some(last_row) = (*tty).last_row() {
            // C narrows terminal-reported sizes at the terminfo boundary.
            // A CSI size reply may report u32::MAX rows; C increments it in u32.
            let scrolled_rows = (*tty)
                .height
                .wrapping_add(1);
            tty_putcode_ii(tty, tty_code_code::TTYC_CSR, 0, last_row as i32);
            tty_putcode_ii(tty, tty_code_code::TTYC_CUP, 0, last_row as i32);
            if tty_term_has((*tty).term, tty_code_code::TTYC_INDN) != 0 {
                tty_putcode_i(tty, tty_code_code::TTYC_INDN, scrolled_rows as i32);
            } else if tty_term_has((*tty).term, tty_code_code::TTYC_IND) != 0 {
                for _ in 0..scrolled_rows {
                    tty_putcode(tty, tty_code_code::TTYC_IND);
                }
            } else {
                tty_putcode(tty, tty_code_code::TTYC_CLEAR);
            }
        } else {
            tty_putcode(tty, tty_code_code::TTYC_CLEAR);
        }
    }
    tty_putcode(tty, tty_code_code::TTYC_SMKX);
    if tty_acs_needed(tty) {
        crate::log_debug!("{}: using capabilities for ACS", LogBytes::c_str((*c).name));
        tty_putcode(tty, tty_code_code::TTYC_ENACS);
    } else {
        crate::log_debug!("{}: using UTF-8 for ACS", LogBytes::c_str((*c).name));
    }
    tty_putcode(tty, tty_code_code::TTYC_CNORM);
    if tty_term_has((*tty).term, tty_code_code::TTYC_KMOUS) != 0 {
        tty_put_bytes(tty, b"\x1B[?1000l\x1B[?1002l\x1B[?1003l");
        tty_put_bytes(tty, b"\x1B[?1006l\x1B[?1005l");
    }
    if tty_term_has((*tty).term, tty_code_code::TTYC_ENBP) != 0 {
        tty_putcode(tty, tty_code_code::TTYC_ENBP);
    }
    let terminal = &*tty;
    let term = &*terminal.term;
    if term
        .flags
        .contains(TermFlags::VT100_LIKE)
    {
        tty_put_bytes(tty, b"\x1B[?2031h\x1B[?996n");
    }
    tty_start_start_timer(tty);
    (*tty).flags |= TtyFlags::STARTED;
    tty_invalidate(tty);
    if (*tty).cursor_colour != Colour::Unset {
        tty_force_cursor_colour(tty, Colour::Unset);
    }
    (*tty).mouse_drag_flag = 0;
    (*tty).mouse_drag_update = None;
    (*tty).mouse_drag_release = None;
}

/// Asks a started terminal for the attributes and colours it has not yet
/// reported.
pub unsafe fn tty_send_requests(tty: *mut tty) {
    if !(*tty)
        .flags
        .contains(TtyFlags::STARTED)
    {
        return;
    }
    let terminal = &*tty;
    let term = &*terminal.term;
    if term
        .flags
        .contains(TermFlags::VT100_LIKE)
    {
        if !(*tty)
            .flags
            .contains(TtyFlags::HAVE_DA)
        {
            tty_put_bytes(tty, b"\x1B[c");
        }
        if !(*tty)
            .flags
            .contains(TtyFlags::HAVE_DA2)
        {
            tty_put_bytes(tty, b"\x1B[>c");
        }
        if !(*tty)
            .flags
            .contains(TtyFlags::HAVE_XDA)
        {
            tty_put_bytes(tty, b"\x1B[>q");
        }
        if !(*tty)
            .flags
            .contains(TtyFlags::HAVE_SYNC)
        {
            tty_put_bytes(tty, b"\x1B[?2026$p");
        }
        tty_put_bytes(tty, COLOUR_QUERIES);
        (*tty).flags |= TtyFlags::WAIT_BACKGROUND | TtyFlags::WAIT_FOREGROUND;
    } else {
        (*tty).flags |= TtyFlags::ALL_REQUESTS;
    }
    (*tty).last_requests = time(ptr::null_mut());
}

/// OSC 10 and 11 queries for the terminal's foreground and background.
const COLOUR_QUERIES: &[u8] = b"\x1B]10;?\x1B\\\x1B]11;?\x1B\\";

/// Asks for the terminal's colours again, unless `force` is 0 and they were
/// asked for in the last [`TTY_REQUEST_LIMIT`] seconds.
pub unsafe fn tty_repeat_requests(tty: *mut tty, force: i32) {
    let c = (*tty).client;
    let now = time(ptr::null_mut());
    // Truncates like C: a clock stepped back gives a large count.
    let seconds = (now - (*tty).last_requests) as u32;
    if !(*tty)
        .flags
        .contains(TtyFlags::STARTED)
    {
        return;
    }
    if force == 0 && seconds <= TTY_REQUEST_LIMIT as u32 {
        crate::log_debug!("{}: not repeating requests ({seconds} seconds)", LogBytes::c_str((*c).name));
        return;
    }
    crate::log_debug!(
        "{}: {}repeating requests ({seconds} seconds)",
        LogBytes::c_str((*c).name),
        if force != 0 { "(force) " } else { "" }
    );
    (*tty).last_requests = now;
    let terminal = &*tty;
    let term = &*terminal.term;
    if term
        .flags
        .contains(TermFlags::VT100_LIKE)
    {
        tty_put_bytes(tty, COLOUR_QUERIES);
        (*tty).flags |= TtyFlags::WAIT_BACKGROUND | TtyFlags::WAIT_FOREGROUND;
    }
    tty_start_start_timer(tty);
}

unsafe fn tty_restore_plan(tty: *mut tty) -> Option<RestorePlan> {
    let saved_termios = (*tty)
        .tio
        .clone()?;
    let term = (*tty).term;
    if term.is_null() {
        return Some(RestorePlan {
            saved_termios,
            csr_format: None,
            controls: Vec::new(),
        });
    }
    let csr_format = match (*term).capability(tty_code_code::TTYC_CSR) {
        TermCapValue::String(csr) => copy_control(csr.as_ptr()),
        _ => None,
    };
    let mut controls = Vec::new();
    if tty_acs_needed(tty) {
        push_control(&mut controls, tty_term_string(term, tty_code_code::TTYC_RMACS));
    }
    push_control(&mut controls, tty_term_string(term, tty_code_code::TTYC_SGR0));
    push_control(&mut controls, tty_term_string(term, tty_code_code::TTYC_RMKX));
    if options_get_number(global_options, c"clear-on-attach".as_ptr()) != 0 {
        push_control(&mut controls, tty_term_string(term, tty_code_code::TTYC_CLEAR));
    }
    if (*tty).cursor_style != CursorStyle::Default {
        if tty_term_has(term, tty_code_code::TTYC_SE) != 0 {
            push_control(&mut controls, tty_term_string(term, tty_code_code::TTYC_SE));
        } else if tty_term_has(term, tty_code_code::TTYC_SS) != 0 {
            controls.push(tty_term_string_i(&*term, tty_code_code::TTYC_SS, 0));
        }
    }
    if (*tty).cursor_colour != Colour::Unset {
        push_control(&mut controls, tty_term_string(term, tty_code_code::TTYC_CR));
    }
    push_control(&mut controls, tty_term_string(term, tty_code_code::TTYC_CNORM));
    if tty_term_has(term, tty_code_code::TTYC_KMOUS) != 0 {
        controls.push(b"\x1b[?1000l\x1b[?1002l\x1b[?1003l".to_vec());
        controls.push(b"\x1b[?1006l\x1b[?1005l".to_vec());
    }
    if tty_term_has(term, tty_code_code::TTYC_DSBP) != 0 {
        push_control(&mut controls, tty_term_string(term, tty_code_code::TTYC_DSBP));
    }
    if (*term)
        .flags
        .contains(TermFlags::VT100_LIKE)
    {
        controls.push(b"\x1b[?7727l".to_vec());
    }
    push_control(&mut controls, tty_term_string(term, tty_code_code::TTYC_DSFCS));
    push_control(&mut controls, tty_term_string(term, tty_code_code::TTYC_DSEKS));
    if (*term)
        .flags
        .contains(TermFlags::DECSLRM)
    {
        push_control(&mut controls, tty_term_string(term, tty_code_code::TTYC_DSMG));
    }
    if options_get_number(global_options, c"clear-on-attach".as_ptr()) != 0 {
        push_control(&mut controls, tty_term_string(term, tty_code_code::TTYC_RMCUP));
    } else {
        push_control(&mut controls, tty_term_string(term, tty_code_code::TTYC_CLEAR));
    }
    if (*term)
        .flags
        .contains(TermFlags::VT100_LIKE)
    {
        controls.push(b"\x1b[?2031l".to_vec());
    }
    Some(RestorePlan {
        saved_termios,
        csr_format,
        controls,
    })
}

unsafe fn copy_control(value: *const ::core::ffi::c_char) -> Option<Vec<u8>> {
    (!value.is_null()).then(|| {
        CStr::from_ptr(value)
            .to_bytes()
            .to_vec()
    })
}

unsafe fn push_control(controls: &mut Vec<Vec<u8>>, value: *const ::core::ffi::c_char) {
    if let Some(bytes) = copy_control(value) {
        controls.push(bytes);
    }
}

unsafe fn tty_request_close(tty: *mut tty, notify_peer: bool) {
    let terminal = &*tty;
    if terminal
        .native
        .lifecycle
        == TtyNativeLifecycle::Closed
    {
        return;
    }
    if (*tty)
        .flags
        .contains(TtyFlags::STARTED)
    {
        tty_stop_tty(tty);
    } else if terminal
        .native
        .restore_plan
        .is_none()
    {
        let restore_plan = tty_restore_plan(tty);
        let terminal = &mut *tty;
        terminal
            .native
            .restore_plan = restore_plan;
    }
    let terminal = &mut *tty;
    terminal
        .native
        .requested_stop = Some(QuiesceIntent::Close);
    terminal
        .native
        .notify_closed |= notify_peer;
}

unsafe fn tty_finish_close(tty: *mut tty) {
    tty_remove_deadline_owner(tty);
    if (*tty)
        .flags
        .contains(TtyFlags::OPENED)
    {
        // SAFETY: an opened tty holds the description `tty_term_create` boxed.
        drop(Box::from_raw((*tty).term));
        (*tty).term = ptr::null_mut();
        *(*tty).key_trie = KeyTrie::default();
        (*tty).flags &= !TtyFlags::OPENED;
    }
    free(
        (*tty)
            .r
            .ranges as *mut ::core::ffi::c_void,
    );
    (*tty)
        .r
        .ranges = ptr::null_mut();
    let terminal = &mut *tty;
    terminal
        .input
        .clear();
    terminal
        .native
        .output_backlog
        .clear();
    terminal
        .native
        .output_backlog_bytes = 0;
}
/// Stops a started terminal: its timers are cancelled and the owner restores
/// the terminal on its next turn.
pub unsafe fn tty_stop_tty(tty: *mut tty) {
    if !(*tty)
        .flags
        .contains(TtyFlags::STARTED)
    {
        tty_remove_deadline_owner(tty);
        return;
    }
    (*tty).flags &= !TtyFlags::STARTED;
    (*tty).flags &= !TtyFlags::BLOCK;
    for kind in
        [DeadlineKind::TtyKey, DeadlineKind::TtyStart, DeadlineKind::TtyClipboard, DeadlineKind::TtyBlock]
    {
        tty_cancel_deadline(tty, kind);
    }
    tty_remove_deadline_owner(tty);
    let restore_plan = tty_restore_plan(tty);
    let terminal = &mut *tty;
    terminal
        .native
        .restore_plan = restore_plan;
    terminal
        .native
        .requested_stop = Some(QuiesceIntent::Suspend);
}
/// Closes the terminal and tells the client's peer once it is closed.
pub unsafe fn tty_close(tty: *mut tty) {
    tty_request_close(tty, true);
}

/// Closes the terminal of a client being freed, without telling the peer.
pub unsafe fn tty_free(tty: *mut tty) {
    tty_remove_deadline_owner(tty);
    tty_request_close(tty, false);
}

/// Applies the features the terminal reported and enables the modes they
/// allow, then redraws the client.
pub unsafe fn tty_update_features(tty: *mut tty) {
    if tty_apply_features(&mut *(*tty).term) {
        tty_term_apply_overrides(&mut *(*tty).term);
    }
    let terminal = &*tty;
    let term = &*terminal.term;
    if term
        .flags
        .contains(TermFlags::DECSLRM)
    {
        tty_putcode(tty, tty_code_code::TTYC_ENMG);
    }
    if options_get_number(global_options, c"extended-keys".as_ptr()) != 0 {
        tty_puts(tty, tty_term_string((*tty).term, tty_code_code::TTYC_ENEKS));
    }
    if options_get_number(global_options, c"focus-events".as_ptr()) != 0 {
        tty_puts(tty, tty_term_string((*tty).term, tty_code_code::TTYC_ENFCS));
    }
    let terminal = &*tty;
    let term = &*terminal.term;
    if term
        .flags
        .contains(TermFlags::VT100_LIKE)
    {
        tty_put_bytes(tty, b"\x1B[?7727h");
    }
    server_redraw_client((*tty).client);
    tty_invalidate(tty);
}

// The `tty_putcode*` family sends one expanded capability. A negative number
// or a missing string argument sends nothing, as in tmux.

pub unsafe fn tty_putcode(tty: *mut tty, code: tty_code_code) {
    tty_puts(tty, tty_term_string((*tty).term, code));
}

pub unsafe fn tty_putcode_i(tty: *mut tty, code: tty_code_code, a: i32) {
    if a < 0 {
        return;
    }
    tty_put_bytes(tty, &tty_term_string_i(&*(*tty).term, code, a));
}

pub unsafe fn tty_putcode_ii(tty: *mut tty, code: tty_code_code, a: i32, b: i32) {
    if a < 0 || b < 0 {
        return;
    }
    tty_put_bytes(tty, &tty_term_string_ii(&*(*tty).term, code, a, b));
}

pub unsafe fn tty_putcode_iii(tty: *mut tty, code: tty_code_code, a: i32, b: i32, c: i32) {
    if a < 0 || b < 0 || c < 0 {
        return;
    }
    tty_put_bytes(tty, &tty_term_string_iii(&*(*tty).term, code, a, b, c));
}

pub unsafe fn tty_putcode_s(tty: *mut tty, code: tty_code_code, a: *const ::core::ffi::c_char) {
    if !a.is_null() {
        let expanded = tty_term_string_s(&*(*tty).term, code, CStr::from_ptr(a).to_bytes());
        tty_put_bytes(tty, &expanded);
    }
}

pub unsafe fn tty_putcode_ss(
    tty: *mut tty,
    code: tty_code_code,
    a: *const ::core::ffi::c_char,
    b: *const ::core::ffi::c_char,
) {
    if !a.is_null() && !b.is_null() {
        let expanded =
            tty_term_string_ss(&*(*tty).term, code, CStr::from_ptr(a).to_bytes(), CStr::from_ptr(b).to_bytes());
        tty_put_bytes(tty, &expanded);
    }
}

/// Queues `bytes` for the terminal, or counts them as discarded while output
/// is blocked, and copies them to the output log.
unsafe fn tty_add(tty: *mut tty, bytes: &[u8]) {
    let c = (*tty).client;
    if (*tty)
        .flags
        .contains(TtyFlags::BLOCK)
    {
        (*tty).discarded += bytes.len();
        return;
    }
    let native = &mut *(*tty).native;
    if let Some(last) = native
        .output_backlog
        .back_mut()
        && last
            .try_reserve(bytes.len())
            .is_ok()
    {
        last.extend_from_slice(bytes);
    } else {
        let mut chunk = Vec::new();
        if chunk
            .try_reserve_exact(bytes.len())
            .is_err()
        {
            crate::fatalx!("out of memory");
        }
        chunk.extend_from_slice(bytes);
        native
            .output_backlog
            .push_back(chunk);
    }
    native.output_backlog_bytes += bytes.len();
    // C logged with `%.*s`, which stops at a NUL.
    crate::log_debug!(
        "{}: {}",
        LogBytes::c_str((*c).name),
        LogBytes(
            bytes
                .split(|&byte| byte == 0)
                .next()
                .unwrap_or_default()
        )
    );
    (*c).written += bytes.len();
    // SAFETY: the log is only touched on the server thread.
    if let Some(log) = (*(&raw mut TTY_LOG)).as_mut() {
        // A short or failed write is ignored, as C ignored it.
        let _ = log.write(bytes);
    }
}

/// Queues a C string for the terminal.
pub unsafe fn tty_puts(tty: *mut tty, s: *const ::core::ffi::c_char) {
    tty_put_bytes(tty, CStr::from_ptr(s).to_bytes());
}

/// Queues `bytes` for the terminal; nothing at all for none.
unsafe fn tty_put_bytes(tty: *mut tty, bytes: &[u8]) {
    if !bytes.is_empty() {
        tty_add(tty, bytes);
    }
}

/// Whether `byte` is printable and so moves the cursor.
fn is_printable(byte: u8) -> bool {
    byte >= 0x20 && byte != 0x7f
}

/// Writes one byte, drawn from the alternate character set when the current
/// cell asks for it, and moves the known cursor past a printable one.
pub unsafe fn tty_putc(tty: *mut tty, ch: u8) {
    let terminal = &*tty;
    let term = &*terminal.term;
    if term
        .flags
        .contains(TermFlags::NO_AM)
        && is_printable(ch)
        && (*tty)
            .cursor_y
            .is_some()
        && (*tty).cursor_y == (*tty).last_row()
        && (*tty)
            .cursor_x
            // A CSI size reply may put the cursor at u32::MAX.
            .is_some_and(|x| x.wrapping_add(1) >= (*tty).width)
    {
        return;
    }
    let acs = if (*tty)
        .cell
        .attributes
        .contains(CellAttributes::CHARSET)
    {
        tty_acs_get(tty, ch)
    } else {
        None
    };
    match acs {
        Some(drawn) => tty_add(tty, drawn),
        None => tty_add(tty, &[ch]),
    }
    if !is_printable(ch) {
        return;
    }
    if (*tty)
        .cursor_x
        .is_none_or(|x| x >= (*tty).width)
    {
        // The terminal wrapped before this character: it is now in column 0.
        (*tty).cursor_x = Some(1);
        if (*tty).cursor_y != Some((*tty).scroll_lower) {
            (*tty).cursor_y = Some(
                (*tty)
                    .cursor_y
                    // The outer terminal may report u32::MAX rows.
                    .map_or(0, |row| row.wrapping_add(1)),
            );
        }
        let terminal = &*tty;
        let term = &*terminal.term;
        if term
            .flags
            .contains(TermFlags::NO_AM)
        {
            tty_putcode_ii(
                tty,
                tty_code_code::TTYC_CUP,
                (*tty)
                    .cursor_y
                    .unwrap_or(0) as i32,
                1,
            );
        }
    } else {
        (*tty).cursor_x = (*tty)
            .cursor_x
            .map(|x| x + 1);
    }
}

/// Writes `len` bytes that take `width` columns and moves the known cursor.
/// Without automatic margins nothing is written past the last column.
pub unsafe fn tty_putn(tty: *mut tty, buf: *const ::core::ffi::c_void, mut len: usize, width: u32) {
    let terminal = &*tty;
    let term = &*terminal.term;
    if term
        .flags
        .contains(TermFlags::NO_AM)
        && (*tty)
            .cursor_y
            .is_some()
        && (*tty).cursor_y == (*tty).last_row()
        && (*tty)
            .cursor_x
            .is_some_and(|x| (x as u64) + len as u64 >= u64::from((*tty).width))
    {
        len = (*tty)
            .width
            .saturating_sub(
                (*tty)
                    .cursor_x
                    .unwrap_or(0),
            )
            .saturating_sub(1) as usize;
    }
    tty_add(tty, ::core::slice::from_raw_parts(buf.cast::<u8>(), len));
    let end = match (*tty).cursor_x {
        Some(x) => {
            // Wraps like C: terminal-reported dimensions are not bounded by pane sizes.
            x.wrapping_add(width)
        }
        None => {
            let Some(end) = width.checked_sub(1) else {
                return;
            };
            end
        }
    };
    if end > (*tty).width {
        let next_x = end - (*tty).width;
        if next_x > (*tty).width {
            (*tty).cursor_x = None;
            (*tty).cursor_y = None;
        } else {
            (*tty).cursor_x = Some(next_x);
            (*tty).cursor_y = Some(
                // The outer terminal may report u32::MAX rows.
                (*tty)
                    .cursor_y
                    .map_or(0, |row| row.wrapping_add(1)),
            );
        }
    } else {
        (*tty).cursor_x = Some(end);
    }
}

/// Italics, or standout for `screen` terminals, whose `sitm` means standout.
unsafe fn tty_set_italics(tty: *mut tty) {
    if tty_term_has((*tty).term, tty_code_code::TTYC_SITM) != 0 {
        let default_terminal =
            CStr::from_ptr(options_get_string(global_options, c"default-terminal".as_ptr())).to_bytes();
        if default_terminal != b"screen" && !default_terminal.starts_with(b"screen-") {
            tty_putcode(tty, tty_code_code::TTYC_SITM);
            return;
        }
    }
    tty_putcode(tty, tty_code_code::TTYC_SMSO);
}

/// Sets the terminal's title, if it can have one.
pub unsafe fn tty_set_title(tty: *mut tty, title: *const ::core::ffi::c_char) {
    tty_put_status_string(tty, tty_code_code::TTYC_TSL, title);
}

/// Sets the terminal's working directory, if it can have one.
pub unsafe fn tty_set_path(tty: *mut tty, path: *const ::core::ffi::c_char) {
    tty_put_status_string(tty, tty_code_code::TTYC_SWD, path);
}

/// Writes `value` between `start` and `fsl`, when the terminal has both.
unsafe fn tty_put_status_string(tty: *mut tty, start: tty_code_code, value: *const ::core::ffi::c_char) {
    if tty_term_has((*tty).term, start) == 0 || tty_term_has((*tty).term, tty_code_code::TTYC_FSL) == 0 {
        return;
    }
    tty_putcode(tty, start);
    tty_puts(tty, value);
    tty_putcode(tty, tty_code_code::TTYC_FSL);
}

unsafe fn tty_force_cursor_colour(tty: *mut tty, colour: Colour) {
    // Unset and the default colours have no RGB value, so they reset the
    // cursor colour.
    let rgb = tty_map_theme_colour(tty, colour).to_rgb();
    let colour = rgb.map_or(Colour::Unset, |(r, g, b)| Colour::Rgb(r, g, b));
    if colour == (*tty).cursor_colour {
        return;
    }
    if let Some((r, g, b)) = rgb {
        let spec = CString::new(format!("rgb:{r:02x}/{g:02x}/{b:02x}")).expect("a colour spec has no NUL");
        tty_putcode_s(tty, tty_code_code::TTYC_CS, spec.as_ptr());
    } else {
        tty_putcode(tty, tty_code_code::TTYC_CR);
    }
    (*tty).cursor_colour = colour;
}

/// Brings the terminal's cursor colour, visibility, style and blinking in
/// line with `mode` and screen `s` (null keeps the style the terminal has).
/// Returns `mode` with blinking as it now is.
unsafe fn tty_update_cursor(tty: *mut tty, mode: ScreenMode, s: *mut Screen) -> ScreenMode {
    let mut cursor_mode = mode;
    if !s.is_null() {
        let colour = if (*s).cursor_colour == Colour::Unset {
            (*s).default_cursor_colour
        } else {
            (*s).cursor_colour
        };
        tty_force_cursor_colour(tty, colour);
    }
    if !cursor_mode.contains(ScreenMode::CURSOR) {
        if (*tty)
            .mode
            .contains(ScreenMode::CURSOR)
        {
            tty_putcode(tty, tty_code_code::TTYC_CIVIS);
        }
        return cursor_mode;
    }

    // A screen with the default style uses its default style and, unless
    // blinking was set explicitly, its default blinking.
    let style = if s.is_null() {
        (*tty).cursor_style
    } else if (*s).cursor_style != CursorStyle::Default {
        (*s).cursor_style
    } else {
        if !cursor_mode.contains(ScreenMode::CURSOR_BLINKING_SET) {
            cursor_mode.set(
                ScreenMode::CURSOR_BLINKING,
                (*s).default_mode
                    .contains(ScreenMode::CURSOR_BLINKING),
            );
        }
        (*s).default_cursor_style
    };
    let changed = cursor_mode ^ (*tty).mode;
    if !changed.intersects(ScreenMode::CURSOR_MODES) && style == (*tty).cursor_style {
        return cursor_mode;
    }

    tty_putcode(tty, tty_code_code::TTYC_CNORM);
    let blinking = cursor_mode.contains(ScreenMode::CURSOR_BLINKING);
    // DECSCUSR shapes: each style is blinking N or steady N + 1.
    let shape = match style {
        CursorStyle::Default => {
            if (*tty).cursor_style != CursorStyle::Default {
                if tty_term_has((*tty).term, tty_code_code::TTYC_SE) != 0 {
                    tty_putcode(tty, tty_code_code::TTYC_SE);
                } else {
                    tty_putcode_i(tty, tty_code_code::TTYC_SS, 0);
                }
            }
            if cursor_mode.intersects(ScreenMode::CURSOR_BLINKING | ScreenMode::CURSOR_VERY_VISIBLE) {
                tty_putcode(tty, tty_code_code::TTYC_CVVIS);
            }
            None
        }
        CursorStyle::Block => Some(1),
        CursorStyle::Underline => Some(3),
        CursorStyle::Bar => Some(5),
    };
    if let Some(blinking_shape) = shape {
        if tty_term_has((*tty).term, tty_code_code::TTYC_SS) != 0 {
            let shape = if blinking { blinking_shape } else { blinking_shape + 1 };
            tty_putcode_i(tty, tty_code_code::TTYC_SS, shape);
        } else if blinking {
            tty_putcode(tty, tty_code_code::TTYC_CVVIS);
        }
    }
    (*tty).cursor_style = style;
    cursor_mode
}

/// Puts the terminal in `mode` for screen `s`: the cursor, then the mouse
/// reporting modes that changed.
pub unsafe fn tty_update_mode(tty: *mut tty, mut mode: ScreenMode, s: *mut Screen) {
    let c = (*tty).client;
    if (*tty)
        .flags
        .contains(TtyFlags::NO_CURSOR)
    {
        mode.remove(ScreenMode::CURSOR);
    }
    let blinking = tty_update_cursor(tty, mode, s).contains(ScreenMode::CURSOR_BLINKING);
    mode.set(ScreenMode::CURSOR_BLINKING, blinking);
    let changed = mode ^ (*tty).mode;
    if !changed.is_empty() {
        crate::log_debug!("{}: current mode {}", LogBytes::c_str((*c).name), (*tty).mode);
        crate::log_debug!("{}: setting mode {mode}", LogBytes::c_str((*c).name));
    }
    if changed.intersects(ScreenMode::ALL_MOUSE_MODES)
        && tty_term_has((*tty).term, tty_code_code::TTYC_KMOUS) != 0
    {
        tty_put_bytes(tty, b"\x1B[?1006l\x1B[?1000l\x1B[?1002l\x1B[?1003l");
        if mode.intersects(ScreenMode::ALL_MOUSE_MODES) {
            tty_put_bytes(tty, b"\x1B[?1006h");
        }
        if mode.contains(ScreenMode::MOUSE_ALL) {
            tty_put_bytes(tty, b"\x1B[?1000h\x1B[?1002h\x1B[?1003h");
        } else if mode.contains(ScreenMode::MOUSE_BUTTON) {
            tty_put_bytes(tty, b"\x1B[?1000h\x1B[?1002h");
        } else if mode.contains(ScreenMode::MOUSE_STANDARD) {
            tty_put_bytes(tty, b"\x1B[?1000h");
        }
    }
    (*tty).mode = mode;
}

/// Sends `code` with `count`, or `code1` `count` times when the terminal
/// lacks `code`.
unsafe fn tty_emulate_repeat(tty: *mut tty, code: tty_code_code, code1: tty_code_code, count: u32) {
    if tty_term_has((*tty).term, code) != 0 {
        tty_putcode_i(tty, code, count as i32);
    } else {
        for _ in 0..count {
            tty_putcode(tty, code1);
        }
    }
}

/// Writes `count` spaces, at most [`SPACES`]' length at a time.
pub unsafe fn tty_repeat_space(tty: *mut tty, count: u32) {
    const SPACES: [u8; 500] = [b' '; 500];
    let mut remaining = count as usize;
    while remaining > SPACES.len() {
        tty_putn(
            tty,
            SPACES
                .as_ptr()
                .cast(),
            SPACES.len(),
            SPACES.len() as u32,
        );
        remaining -= SPACES.len();
    }
    if remaining != 0 {
        tty_putn(
            tty,
            SPACES
                .as_ptr()
                .cast(),
            remaining,
            remaining as u32,
        );
    }
}

/// Rows the window can actually draw below the status lines.
#[inline]
fn window_rows(terminal_height: u32, status_lines: u32) -> u32 {
    terminal_height.saturating_sub(status_lines)
}

/// Whether the client's current window does not fit its terminal.
pub unsafe fn tty_window_bigger(tty: *mut tty) -> i32 {
    let c = (*tty).client;
    let client = &*c;
    let session = &*client.session;
    let current = &*session.current();
    let window = &*current.window();
    let rows = window_rows((*tty).height, status_line_size(c));
    i32::from((*tty).width < window.sx || rows < window.sy)
}

/// The part of the window the client's terminal shows, as last worked out by
/// [`tty_update_client_offset`]; true when the window is bigger than the terminal.
pub unsafe fn tty_window_offset(tty: *mut tty, ox: *mut u32, oy: *mut u32, sx: *mut u32, sy: *mut u32) -> bool {
    *ox = (*tty).offset_x;
    *oy = (*tty).offset_y;
    *sx = (*tty).offset_width;
    *sy = (*tty).offset_height;
    (*tty).window_bigger
}

/// The part of a window a terminal shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct WindowView {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

/// Works out which part of the current window the client's terminal shows,
/// and whether the window is bigger than the terminal. A window that does not
/// fit follows the client's pan position, or else the active pane's cursor.
unsafe fn tty_window_view(tty: *mut tty) -> (bool, WindowView) {
    let c = (*tty).client;
    let client = &*c;
    let session = &*client.session;
    let current = &*session.current();
    let w = current.window();
    let window = &*w;
    let pane = window.active();
    let rows = window_rows((*tty).height, status_line_size(c));
    if (*tty).width >= window.sx && rows >= window.sy {
        (*c).pan_window = NULL;
        let view = WindowView {
            x: 0,
            y: 0,
            width: window.sx,
            height: window.sy,
        };
        return (false, view);
    }
    let (width, height) = ((*tty).width, rows);

    // Step 1: the client has panned this window: keep the pan inside it.
    if (*c).pan_window == w.cast() {
        if width >= window.sx {
            (*c).pan_ox = 0;
        } else if (*c).pan_ox > window.sx - width {
            (*c).pan_ox = window.sx - width;
        }
        if height >= window.sy {
            (*c).pan_oy = 0;
        } else if (*c).pan_oy > window.sy - height {
            (*c).pan_oy = window.sy - height;
        }
        let view = WindowView {
            x: (*c).pan_ox,
            y: (*c).pan_oy,
            width,
            height,
        };
        return (true, view);
    }

    // Step 2: otherwise keep the active pane's cursor in view.
    let (mut x, mut y) = (0, 0);
    let pane = &*pane;
    let screen = &*pane.screen;
    if screen
        .mode
        .contains(ScreenMode::CURSOR)
    {
        let cursor_x = pane.xoff as u32 + screen.cursor_x;
        let cursor_y = pane.yoff as u32 + screen.cursor_y;
        if cursor_x < width {
            x = 0;
        } else if cursor_x > window.sx - width {
            x = window.sx - width;
        } else {
            x = cursor_x - width / 2;
        }
        if cursor_y < height {
            y = 0;
        } else if cursor_y > window.sy - height {
            y = window.sy - height;
        } else {
            y = cursor_y - height + 1;
        }
    }
    (*c).pan_window = NULL;
    (
        true,
        WindowView {
            x,
            y,
            width,
            height,
        },
    )
}

/// Updates the view of every client showing `w`.
pub unsafe fn tty_update_window_offset(w: *mut window) {
    let mut c = server_clients.tqh_first;
    while !c.is_null() {
        let client = &*c;
        let session_pointer = client.session;
        let current = if session_pointer.is_null() {
            ptr::null_mut()
        } else {
            let session = &*session_pointer;
            session.current()
        };
        let shows_window = !current.is_null() && (&*current).window() == w;
        if shows_window {
            tty_update_client_offset(c);
        }
        c = (*c)
            .entry
            .tqe_next;
    }
}

/// Works out the client's view of its window again, and redraws it when the
/// view moved.
pub unsafe fn tty_update_client_offset(c: *mut client) {
    if (*c).flags & CLIENT_TERMINAL as u64 == 0 {
        return;
    }
    let tty = &raw mut (*c).tty;
    let (bigger, view) = tty_window_view(tty);
    (*tty).window_bigger = bigger;
    let old = WindowView {
        x: (*tty).offset_x,
        y: (*tty).offset_y,
        width: (*tty).offset_width,
        height: (*tty).offset_height,
    };
    if view == old {
        return;
    }
    crate::log_debug!(
        "tty_update_client_offset: {} offset has changed ({},{} {}x{} -> {},{} {}x{})",
        LogBytes::c_str((*c).name),
        old.x,
        old.y,
        old.width,
        old.height,
        view.x,
        view.y,
        view.width,
        view.height
    );
    (*tty).offset_x = view.x;
    (*tty).offset_y = view.y;
    (*tty).offset_width = view.width;
    (*tty).offset_height = view.height;
    (*c).flags |= (CLIENT_REDRAWWINDOW | CLIENT_REDRAWSTATUS) as u64;
}
/// Whether `bg` or the cell's background must be drawn with spaces because
/// the terminal does not erase with the current background.
pub unsafe fn tty_fake_bce(tty: *const tty, gc: *const Cell, bg: Colour) -> i32 {
    if tty_term_flag((*tty).term, tty_code_code::TTYC_BCE) != 0 {
        return 0;
    }
    i32::from(
        !bg.is_default_or_terminal()
            || !(*gc)
                .background
                .is_default_or_terminal(),
    )
}

/// Redraws the scroll region after a command the terminal cannot apply:
/// line by line when it is small, otherwise through the redraw callback.
unsafe fn tty_redraw_region(tty: *mut tty, ctx: *const tty_ctx) {
    let terminal = &*tty;
    let client = &*terminal.client;
    let name = LogBytes::c_str(client.name);
    let large = (*ctx).scroll_lower < (*ctx).scroll_upper
        || (*ctx).scroll_lower - (*ctx).scroll_upper >= (*ctx).height / 2;
    if large
        || (*ctx)
            .flags
            .contains(TtyContextFlags::PANE_OBSCURED)
    {
        crate::log_debug!("tty_redraw_region: {name} large region redraw");
        (*ctx)
            .redraw
            .expect("tty command without redraw callback")(ctx);
        return;
    }
    crate::log_debug!(
        "tty_redraw_region: {name} small region redraw ({}-{})",
        (*ctx).scroll_upper,
        (*ctx).scroll_lower
    );
    for y in (*ctx).scroll_upper..=(*ctx).scroll_lower {
        tty_draw_pane(tty, ctx, y);
    }
}

/// Whether any of the `nx` by `ny` cells at `px`,`py` in the target region
/// show on the terminal.
unsafe fn tty_is_visible(ctx: *const tty_ctx, px: u32, py: u32, nx: u32, ny: u32) -> bool {
    if nx == 0 || ny == 0 {
        return false;
    }
    if !(*ctx)
        .flags
        .contains(TtyContextFlags::WINDOW_BIGGER)
    {
        return true;
    }
    let x = (*ctx).window_offset_x + px as i32;
    let y = (*ctx).window_offset_y + py as i32;
    let ctx = &*ctx;
    if ctx.visible_width == 0 || ctx.visible_height == 0 || x < 0 || y < 0 {
        // C treats a negative origin as an unsigned coordinate beyond the view.
        return false;
    }
    let visible_right = i64::from(ctx.visible_x) + i64::from(ctx.visible_width);
    let visible_bottom = i64::from(ctx.visible_y) + i64::from(ctx.visible_height);
    x + nx as i32 > ctx.visible_x as i32
        && i64::from(x) < visible_right
        && y + ny as i32 > ctx.visible_y as i32
        && i64::from(y) < visible_bottom
}
/// One axis of a span of the target region clipped to what the terminal shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ClippedSpan {
    /// Cells of the span left off at its start.
    skip: u32,
    /// Where what is left starts on the terminal.
    start: u32,
    length: u32,
}

/// Clips `length` cells starting at `window_start` in the window
/// (`terminal_start` once moved past a top status line) to the visible part
/// `visible_start`, `visible_length`. The caller says whether the span starts
/// inside it because tmux compares line columns signed and the rest unsigned.
fn clip_span(
    starts_visible: bool,
    window_start: i32,
    terminal_start: i32,
    length: u32,
    visible_start: u32,
    visible_length: u32,
) -> ClippedSpan {
    let visible_end = i64::from(visible_start) + i64::from(visible_length);
    let ends_visible = i64::from(window_start + length as i32) <= visible_end;
    match (starts_visible, ends_visible) {
        (true, true) => ClippedSpan {
            skip: 0,
            // Negative terminal positions are deliberately clipped at the drawing boundary.
            start: (terminal_start - visible_start as i32).max(0) as u32,
            length,
        },
        // Cut at both ends: tmux skips `visible_start` cells.
        (false, false) => ClippedSpan {
            skip: visible_start,
            start: 0,
            length: visible_length,
        },
        (false, true) => {
            let skip = u32::try_from(visible_start as i32 - terminal_start).unwrap_or(length);
            ClippedSpan {
                skip,
                start: 0,
                length: length.saturating_sub(skip),
            }
        }
        (true, false) => {
            let start = (terminal_start - visible_start as i32).max(0) as u32;
            ClippedSpan {
                skip: 0,
                start,
                length: visible_length.saturating_sub(start),
            }
        }
    }
}

/// Clips `nx` cells at `px`,`py` of the target region to the part the
/// terminal shows, returning the columns and the terminal row; `None` when
/// none of them show.
unsafe fn tty_clamp_line(ctx: *const tty_ctx, px: u32, py: u32, nx: u32) -> Option<(ClippedSpan, u32)> {
    if !tty_is_visible(ctx, px, py, nx, 1) {
        return None;
    }
    let ctx = &*ctx;
    let window_x = ctx.window_offset_x + px as i32;
    let columns = clip_span(
        window_x >= ctx.visible_x as i32,
        window_x,
        ctx.offset_x + px as i32,
        nx,
        ctx.visible_x,
        ctx.visible_width,
    );
    if columns.length > nx {
        crate::fatalx!("tty_clamp_line: x too big, {} > {nx}", columns.length);
    }
    Some((columns, ctx.terminal_y(py)?))
}

/// Clears `nx` cells at `px`,`py` on the terminal, erasing where the terminal
/// can and nothing covers the line, otherwise writing spaces.
unsafe fn tty_clear_line(tty: *mut tty, defaults: *const Cell, py: u32, px: u32, nx: u32, bg: Colour) {
    let c = (*tty).client;
    crate::log_debug!("tty_clear_line: {}, {nx} at {px},{py}", LogBytes::c_str((*c).name));
    if nx == 0 {
        return;
    }
    if (*c)
        .overlay_check
        .is_none()
        && tty_fake_bce(tty, defaults, bg) == 0
    {
        if (px >= (*tty).width || nx >= (*tty).width - px)
            && tty_term_has((*tty).term, tty_code_code::TTYC_EL) != 0
        {
            tty_cursor(tty, px, py);
            tty_putcode(tty, tty_code_code::TTYC_EL);
            return;
        }
        if px == 0 && tty_term_has((*tty).term, tty_code_code::TTYC_EL1) != 0 {
            tty_cursor(tty, nx - 1, py);
            tty_putcode(tty, tty_code_code::TTYC_EL1);
            return;
        }
        if tty_term_has((*tty).term, tty_code_code::TTYC_ECH) != 0 {
            tty_cursor(tty, px, py);
            tty_putcode_i(tty, tty_code_code::TTYC_ECH, nx as i32);
            return;
        }
    }
    for_each_range(tty_check_overlay_range(tty, px, py, nx), |range| {
        tty_cursor(tty, range.px, py);
        tty_repeat_space(tty, range.nx);
    });
}

/// Runs `draw` on each non-empty range of `ranges`, reading the list afresh
/// every time: `draw` may check overlays again, which reuses (and may grow)
/// the same list, and C carried on with whatever it then held.
unsafe fn for_each_range(ranges: *mut visible_ranges, mut draw: impl FnMut(visible_range)) {
    let mut index = 0;
    while index < (*ranges).used {
        let range = *(*ranges)
            .ranges
            .add(index as usize);
        if range.nx != 0 {
            draw(range);
        }
        index += 1;
    }
}

/// Clears `nx` cells at `px`,`py` of the target region where they show.
unsafe fn tty_clear_pane_line(tty: *mut tty, ctx: *const tty_ctx, py: u32, px: u32, nx: u32, bg: Colour) {
    let terminal = &*tty;
    let client = &*terminal.client;
    crate::log_debug!("tty_clear_pane_line: {}, {nx} at {px},{py}", LogBytes::c_str(client.name));
    let Some((columns, row)) = tty_clamp_line(ctx, px, py, nx) else {
        return;
    };
    let ranges = tty_check_overlay_range(tty, columns.start, row, columns.length);
    for_each_range(ranges, |range| {
        tty_clear_line(tty, &raw const (*ctx).defaults, row, range.px, range.nx, bg);
    });
}

/// Clips the `nx` by `ny` cells at `px`,`py` of the target region to the part
/// the terminal shows; `None` when none of them show.
unsafe fn tty_clamp_area(
    ctx: *const tty_ctx,
    px: u32,
    py: u32,
    nx: u32,
    ny: u32,
) -> Option<(ClippedSpan, ClippedSpan)> {
    if !tty_is_visible(ctx, px, py, nx, ny) {
        return None;
    }
    let ctx = &*ctx;
    let window_x = ctx.window_offset_x + px as i32;
    let window_y = ctx.window_offset_y + py as i32;
    let mut columns = clip_span(
        window_x >= ctx.visible_x as i32,
        window_x,
        ctx.offset_x + px as i32,
        nx,
        ctx.visible_x,
        ctx.visible_width,
    );
    if !ctx
        .flags
        .contains(TtyContextFlags::WINDOW_BIGGER)
        && window_x < 0
        && window_x + nx as i32 >= 0
    {
        // C's area clamp uses unsigned origins, unlike its signed line clamp.
        columns = ClippedSpan {
            skip: 0,
            // Wraps like C: a negative pane offset crosses this unsigned area-clamp boundary.
            start: (ctx.offset_x as u32)
                .wrapping_add(px)
                .wrapping_sub(ctx.visible_x),
            length: nx,
        };
    }
    if columns.length > nx {
        crate::fatalx!("tty_clamp_area: x too big, {} > {nx}", columns.length);
    }
    let rows = clip_span(
        window_y >= ctx.visible_y as i32,
        window_y,
        ctx.offset_y + py as i32,
        ny,
        ctx.visible_y,
        ctx.visible_height,
    );
    if rows.length > ny {
        crate::fatalx!("tty_clamp_area: y too big, {} > {ny}", rows.length);
    }
    Some((columns, rows))
}
/// Clears the `nx` by `ny` cells at `px`,`py` on the terminal with the
/// cheapest sequence it has, or line by line.
unsafe fn tty_clear_area(
    tty: *mut tty,
    ctx: *const tty_ctx,
    py: u32,
    mut ny: u32,
    px: u32,
    mut nx: u32,
    bg: Colour,
) {
    let c = (*tty).client;
    let defaults: *const Cell = &raw const (*ctx).defaults;
    crate::log_debug!("tty_clear_area: {}, {nx},{ny} at {px},{py}", LogBytes::c_str((*c).name));
    if nx == 0 || ny == 0 {
        return;
    }
    if px >= (*tty).width || py >= (*tty).height {
        return;
    }
    let right = px + nx.min((*tty).width - px);
    let bottom = py + ny.min((*tty).height - py);
    nx = right - px;
    ny = bottom - py;
    if (*c)
        .overlay_check
        .is_none()
        && tty_fake_bce(tty, defaults, bg) == 0
    {
        // Step 1: the rest of the terminal from row `py` down.
        if px == 0
            && right >= (*tty).width
            && bottom >= (*tty).height
            && tty_term_has((*tty).term, tty_code_code::TTYC_ED) != 0
        {
            tty_cursor(tty, 0, py);
            tty_putcode(tty, tty_code_code::TTYC_ED);
            return;
        }
        // Step 2: a rectangle filled with the background (DECFRA).
        let terminal = &*tty;
        let term = &*terminal.term;
        if term
            .flags
            .contains(TermFlags::DECFRA)
            && !bg.is_default_or_terminal()
        {
            let sequence = format!("\x1B[32;{};{};{bottom};{right}$x", py + 1, px + 1);
            tty_put_bytes(tty, sequence.as_bytes());
            return;
        }
        // Step 3: scroll the rows out of a region of full-width lines, or of
        // a region with margins.
        let full_width = px == 0 && right >= (*tty).width;
        let with_margins = nx > 2
            && term
                .flags
                .contains(TermFlags::DECSLRM);
        if ny > 2
            && (full_width || with_margins)
            && tty_term_has((*tty).term, tty_code_code::TTYC_CSR) != 0
            && tty_term_has((*tty).term, tty_code_code::TTYC_INDN) != 0
        {
            tty_region(tty, py, bottom - 1);
            if full_width {
                tty_margin_off(tty);
            } else {
                tty_margin(tty, px, right - 1);
            }
            tty_putcode_i(tty, tty_code_code::TTYC_INDN, ny as i32);
            return;
        }
    }
    let mut y = py;
    while y < bottom {
        tty_clear_line(tty, defaults, y, px, nx, bg);
        y += 1;
    }
}

/// Clears the `nx` by `ny` cells at `px`,`py` of the target region where
/// they show.
unsafe fn tty_clear_pane_area(
    tty: *mut tty,
    ctx: *const tty_ctx,
    py: u32,
    ny: u32,
    px: u32,
    nx: u32,
    bg: Colour,
) {
    if let Some((columns, rows)) = tty_clamp_area(ctx, px, py, nx, ny) {
        tty_clear_area(tty, ctx, rows.start, rows.length, columns.start, columns.length, bg);
    }
}

/// Draws line `py` of the target region where it shows.
unsafe fn tty_draw_pane(tty: *mut tty, ctx: *const tty_ctx, py: u32) {
    let screen = (*ctx).screen;
    let width = (*ctx).width;
    let style = &raw const (*ctx).style;
    let terminal = &*tty;
    let client = &*terminal.client;
    crate::log_debug!("tty_draw_pane: {} {py}", LogBytes::c_str(client.name));
    if !(*ctx)
        .flags
        .contains(TtyContextFlags::WINDOW_BIGGER)
    {
        let (Some(x), Some(y)) = ((*ctx).terminal_x(0), (*ctx).terminal_y(py)) else {
            return;
        };
        for_each_range(tty_check_overlay_range(tty, x, y, width), |range| {
            let column = range.px - x;
            tty_draw_line(tty, screen, column, py, range.nx, range.px, y, style);
        });
        return;
    }
    let Some((columns, row)) = tty_clamp_line(ctx, 0, py, width) else {
        return;
    };
    let ranges = tty_check_overlay_range(tty, columns.start, row, columns.length);
    for_each_range(ranges, |range| {
        let column = columns.skip + range.px - columns.start;
        tty_draw_line(tty, screen, column, py, range.nx, range.px, row, style);
    });
}

/// Redraws the command's count of cells at its cursor, where they show.
pub unsafe fn tty_cmd_redrawline(tty: *mut tty, ctx: *const tty_ctx) {
    let (cursor_x, cursor_y) = ((*ctx).cursor_x, (*ctx).cursor_y);
    let Some((columns, row)) = tty_clamp_line(
        ctx,
        cursor_x,
        cursor_y,
        (*ctx)
            .argument
            .count(),
    ) else {
        return;
    };
    let ranges = tty_check_overlay_range(tty, columns.start, row, columns.length);
    for_each_range(ranges, |range| {
        let column = cursor_x + columns.skip + range.px - columns.start;
        tty_draw_line(tty, (*ctx).screen, column, cursor_y, range.nx, range.px, row, &raw const (*ctx).style);
    });
}
/// The cell as the client's terminal can show it: without UTF-8, a
/// non-ASCII character becomes its ACS equivalent or one `_` per column.
pub unsafe fn tty_check_codeset(tty: *mut tty, gc: &Cell) -> Cell {
    if gc
        .character
        .len()
        == 1
        && gc
            .character
            .first_byte()
            < 0x7f
    {
        return *gc;
    }
    if gc
        .flags
        .contains(CellFlags::TAB)
    {
        return *gc;
    }
    let terminal = &*tty;
    let client = &*terminal.client;
    if client.flags & CLIENT_UTF8 as u64 != 0 {
        return *gc;
    }
    let mut cell = *gc;
    if let Some(acs) = tty_acs_reverse_get(&gc.character) {
        utf8_set(&mut cell.character, acs);
        cell.attributes
            .insert(CellAttributes::CHARSET);
        return cell;
    }
    let underscores = usize::from(
        gc.character
            .width(),
    )
    .min(Utf8Char::CAPACITY);
    cell.character
        .set_bytes(&[b'_'; Utf8Char::CAPACITY][..underscores]);
    cell
}

/// Whether no overlay covers the cell at `px`,`py` on the terminal.
unsafe fn tty_check_overlay(tty: *mut tty, px: u32, py: u32) -> bool {
    server_client_ranges_is_empty(tty_check_overlay_range(tty, px, py, 1)) == 0
}

/// The parts of `nx` cells at `px`,`py` on the terminal that no overlay
/// covers. The list is reused by the next check.
pub unsafe fn tty_check_overlay_range(tty: *mut tty, px: u32, py: u32, nx: u32) -> *mut visible_ranges {
    let c = (*tty).client;
    let Some(overlay_check) = (*c).overlay_check else {
        // Nothing covers the terminal: the whole span is one range.
        server_client_ensure_ranges(&raw mut (*tty).r, 1);
        *(*tty)
            .r
            .ranges = visible_range {
            px,
            nx,
        };
        (*tty)
            .r
            .used = 1;
        return &raw mut (*tty).r;
    };
    overlay_check(c, (*c).overlay_data, px, py, nx)
}

/// Starts a synchronized update (DECSET 2026) unless one is open or output
/// is blocked.
pub unsafe fn tty_sync_start(tty: *mut tty) {
    if (*tty)
        .flags
        .intersects(TtyFlags::BLOCK | TtyFlags::SYNCING)
    {
        return;
    }
    (*tty).flags |= TtyFlags::SYNCING;
    if tty_term_has((*tty).term, tty_code_code::TTYC_SYNC) != 0 {
        let terminal = &*tty;
        let client = &*terminal.client;
        crate::log_debug!("{} sync start", LogBytes::c_str(client.name));
        tty_putcode_i(tty, tty_code_code::TTYC_SYNC, 1);
    }
}

/// Ends the open synchronized update, unless output is blocked.
pub unsafe fn tty_sync_end(tty: *mut tty) {
    if (*tty)
        .flags
        .contains(TtyFlags::BLOCK)
        || !(*tty)
            .flags
            .contains(TtyFlags::SYNCING)
    {
        return;
    }
    (*tty).flags &= !TtyFlags::SYNCING;
    if tty_term_has((*tty).term, tty_code_code::TTYC_SYNC) != 0 {
        let terminal = &*tty;
        let client = &*terminal.client;
        crate::log_debug!("{} sync end", LogBytes::c_str(client.name));
        tty_putcode_i(tty, tty_code_code::TTYC_SYNC, 2);
    }
}

/// Whether client `c` can be sent tty commands now.
unsafe fn tty_client_ready(ctx: *const tty_ctx, c: *mut client) -> bool {
    if (*c)
        .session
        .is_null()
        || (*c)
            .tty
            .term
            .is_null()
    {
        return false;
    }
    if (*c).flags & CLIENT_SUSPENDED as u64 != 0 {
        return false;
    }
    if (*ctx)
        .flags
        .contains(TtyContextFlags::INVISIBLE_PANES)
    {
        return true;
    }
    (*c).flags & CLIENT_REDRAWWINDOW as u64 == 0
        && !(*c)
            .tty
            .flags
            .contains(TtyFlags::FREEZE)
}

/// Sends `command` to every ready client the context's `set_client`
/// callback accepts; the callback may stop the round (-1).
pub unsafe fn tty_write(command: TtyCommand, ctx: *mut tty_ctx) {
    let Some(set_client) = (*ctx).set_client else {
        return;
    };
    let mut c = server_clients.tqh_first;
    while !c.is_null() {
        if tty_client_ready(ctx, c) {
            match set_client(ctx, c) {
                -1 => break,
                0 => {}
                _ => command(&raw mut (*c).tty, ctx),
            }
        }
        c = (*c)
            .entry
            .tqe_next;
    }
}
/// Whether the target region spans the terminal's full width (tmux
/// `tty_full_width`), so whole-line terminal operations only touch it.
unsafe fn tty_full_width(tty: *const tty, ctx: *const tty_ctx) -> bool {
    (*ctx).offset_x == 0 && (*ctx).width >= (*tty).width
}

/// Inserts (`ICH`) or deletes (`DCH`) the command's count of characters at
/// its cursor where the terminal can, otherwise redraws the line.
unsafe fn tty_edit_characters(tty: *mut tty, ctx: *const tty_ctx, code: tty_code_code, code1: tty_code_code) {
    let terminal = &*tty;
    let client = &*terminal.client;
    if (*ctx)
        .flags
        .contains(TtyContextFlags::WINDOW_BIGGER)
        || !tty_full_width(tty, ctx)
        || tty_fake_bce(tty, &raw const (*ctx).defaults, (*ctx).background) != 0
        || tty_term_has((*tty).term, code) == 0 && tty_term_has((*tty).term, code1) == 0
        || client
            .overlay_check
            .is_some()
    {
        tty_draw_pane(tty, ctx, (*ctx).cursor_y);
        return;
    }
    tty_default_attributes(tty, (*ctx).background, &raw const (*ctx).style);
    tty_cursor_pane(tty, ctx, (*ctx).cursor_x, (*ctx).cursor_y);
    tty_emulate_repeat(
        tty,
        code,
        code1,
        (*ctx)
            .argument
            .count(),
    );
}

// The `tty_cmd_*` commands apply one screen change, described by the
// context, to one client's terminal; `tty_write` sends them to each client.

/// Inserts the command's count of blank characters at its cursor.
pub unsafe fn tty_cmd_insertcharacter(tty: *mut tty, ctx: *const tty_ctx) {
    tty_edit_characters(tty, ctx, tty_code_code::TTYC_ICH, tty_code_code::TTYC_ICH1);
}

/// Deletes the command's count of characters at its cursor.
pub unsafe fn tty_cmd_deletecharacter(tty: *mut tty, ctx: *const tty_ctx) {
    tty_edit_characters(tty, ctx, tty_code_code::TTYC_DCH, tty_code_code::TTYC_DCH1);
}

/// Clears the command's count of characters from its cursor.
pub unsafe fn tty_cmd_clearcharacter(tty: *mut tty, ctx: *const tty_ctx) {
    tty_default_attributes(tty, (*ctx).background, &raw const (*ctx).style);
    let (x, y) = ((*ctx).cursor_x, (*ctx).cursor_y);
    tty_clear_pane_line(
        tty,
        ctx,
        y,
        x,
        (*ctx)
            .argument
            .count(),
        (*ctx).background,
    );
}

/// Inserts (`IL`) or deletes (`DL`) the command's count of lines at its
/// cursor within the scroll region where the terminal can, otherwise redraws
/// the region. The terminal's cursor is unknown afterwards.
unsafe fn tty_edit_lines(tty: *mut tty, ctx: *const tty_ctx, code: tty_code_code, code1: tty_code_code) {
    let terminal = &*tty;
    let client = &*terminal.client;
    if (*ctx)
        .flags
        .contains(TtyContextFlags::WINDOW_BIGGER)
        || !tty_full_width(tty, ctx)
        || tty_fake_bce(tty, &raw const (*ctx).defaults, (*ctx).background) != 0
        || tty_term_has((*tty).term, tty_code_code::TTYC_CSR) == 0
        || tty_term_has((*tty).term, code1) == 0
        || (*ctx).width == 1
        || (*ctx).height == 1
        || client
            .overlay_check
            .is_some()
    {
        tty_redraw_region(tty, ctx);
        return;
    }
    tty_default_attributes(tty, (*ctx).background, &raw const (*ctx).style);
    tty_region_pane(tty, ctx, (*ctx).scroll_upper, (*ctx).scroll_lower);
    tty_margin_off(tty);
    tty_cursor_pane(tty, ctx, (*ctx).cursor_x, (*ctx).cursor_y);
    tty_emulate_repeat(
        tty,
        code,
        code1,
        (*ctx)
            .argument
            .count(),
    );
    (*tty).cursor_x = None;
    (*tty).cursor_y = None;
}

/// Inserts the command's count of blank lines at its cursor.
pub unsafe fn tty_cmd_insertline(tty: *mut tty, ctx: *const tty_ctx) {
    tty_edit_lines(tty, ctx, tty_code_code::TTYC_IL, tty_code_code::TTYC_IL1);
}

/// Deletes the command's count of lines at its cursor.
pub unsafe fn tty_cmd_deleteline(tty: *mut tty, ctx: *const tty_ctx) {
    tty_edit_lines(tty, ctx, tty_code_code::TTYC_DL, tty_code_code::TTYC_DL1);
}

/// Clears the cursor's line.
pub unsafe fn tty_cmd_clearline(tty: *mut tty, ctx: *const tty_ctx) {
    tty_default_attributes(tty, (*ctx).background, &raw const (*ctx).style);
    tty_clear_pane_line(tty, ctx, (*ctx).cursor_y, 0, (*ctx).width, (*ctx).background);
}

/// Clears from the cursor to the end of its line.
pub unsafe fn tty_cmd_clearendofline(tty: *mut tty, ctx: *const tty_ctx) {
    let nx = (*ctx).width - (*ctx).cursor_x;
    tty_default_attributes(tty, (*ctx).background, &raw const (*ctx).style);
    tty_clear_pane_line(tty, ctx, (*ctx).cursor_y, (*ctx).cursor_x, nx, (*ctx).background);
}

/// Clears from the start of the cursor's line through the cursor.
pub unsafe fn tty_cmd_clearstartofline(tty: *mut tty, ctx: *const tty_ctx) {
    tty_default_attributes(tty, (*ctx).background, &raw const (*ctx).style);
    let nx = (*ctx).cursor_x + 1;
    tty_clear_pane_line(tty, ctx, (*ctx).cursor_y, 0, nx, (*ctx).background);
}
/// Whether the terminal cannot scroll the target region itself, so a
/// scrolling command redraws it instead. Scrolling needs the region to span
/// the terminal's width or left and right margins, a scroll region, erasing
/// with the default background and more than one row and column.
unsafe fn tty_cannot_scroll(tty: *mut tty, ctx: *const tty_ctx) -> bool {
    let terminal = &*tty;
    let term = &*terminal.term;
    let client = &*terminal.client;
    (*ctx)
        .flags
        .contains(TtyContextFlags::WINDOW_BIGGER)
        || !tty_full_width(tty, ctx)
            && !term
                .flags
                .contains(TermFlags::DECSLRM)
        || tty_fake_bce(tty, &raw const (*ctx).defaults, Colour::Default) != 0
        || tty_term_has((*tty).term, tty_code_code::TTYC_CSR) == 0
        || (*ctx).width == 1
        || (*ctx).height == 1
        || client
            .overlay_check
            .is_some()
}

/// Whether the terminal has reverse index, singly (`RI`) or counted (`RIN`).
unsafe fn tty_has_reverse_index(tty: *mut tty) -> bool {
    tty_term_has((*tty).term, tty_code_code::TTYC_RI) != 0
        || tty_term_has((*tty).term, tty_code_code::TTYC_RIN) != 0
}

/// Sets the default attributes, then the terminal's scroll region and
/// margins to the target's, before the terminal scrolls it.
unsafe fn tty_prepare_scroll(tty: *mut tty, ctx: *const tty_ctx) {
    tty_default_attributes(tty, (*ctx).background, &raw const (*ctx).style);
    tty_region_pane(tty, ctx, (*ctx).scroll_upper, (*ctx).scroll_lower);
    tty_margin_pane(tty, ctx);
}

/// Scrolls the region down one line when the cursor is on its top line.
pub unsafe fn tty_cmd_reverseindex(tty: *mut tty, ctx: *const tty_ctx) {
    if (*ctx).cursor_y != (*ctx).scroll_upper {
        return;
    }
    if tty_cannot_scroll(tty, ctx) || !tty_has_reverse_index(tty) {
        tty_redraw_region(tty, ctx);
        return;
    }
    tty_prepare_scroll(tty, ctx);
    tty_cursor_pane(tty, ctx, (*ctx).cursor_x, (*ctx).scroll_upper);
    if tty_term_has((*tty).term, tty_code_code::TTYC_RI) != 0 {
        tty_putcode(tty, tty_code_code::TTYC_RI);
    } else {
        tty_putcode_i(tty, tty_code_code::TTYC_RIN, 1);
    }
}

/// Scrolls the region up one line when the cursor is on its bottom line.
pub unsafe fn tty_cmd_linefeed(tty: *mut tty, ctx: *const tty_ctx) {
    if (*ctx).cursor_y != (*ctx).scroll_lower {
        return;
    }
    if tty_cannot_scroll(tty, ctx) {
        tty_redraw_region(tty, ctx);
        return;
    }
    tty_prepare_scroll(tty, ctx);
    let x = (*ctx).offset_x + (*ctx).cursor_x as i32;
    if i64::from(x) > i64::from((*tty).scroll_right) {
        // The cursor is right of the margin, where a newline would not
        // scroll: go to the margin (or column 0 without margins) first.
        let Some(y) = (*ctx).terminal_y((*ctx).cursor_y) else {
            return;
        };
        let terminal = &*tty;
        let term = &*terminal.term;
        if term
            .flags
            .contains(TermFlags::DECSLRM)
        {
            tty_cursor(tty, (*tty).scroll_right, y);
        } else {
            tty_cursor(tty, 0, y);
        }
    } else {
        tty_cursor_pane(tty, ctx, (*ctx).cursor_x, (*ctx).cursor_y);
    }
    tty_putc(tty, b'\n');
}

/// Scrolls the region up the command's count of lines.
pub unsafe fn tty_cmd_scrollup(tty: *mut tty, ctx: *const tty_ctx) {
    if tty_cannot_scroll(tty, ctx) {
        tty_redraw_region(tty, ctx);
        return;
    }
    tty_prepare_scroll(tty, ctx);
    let count = (*ctx)
        .argument
        .count();
    if count == 1 || tty_term_has((*tty).term, tty_code_code::TTYC_INDN) == 0 {
        let terminal = &*tty;
        let term = &*terminal.term;
        if term
            .flags
            .contains(TermFlags::DECSLRM)
        {
            tty_cursor(tty, (*tty).scroll_right, (*tty).scroll_lower);
        } else {
            tty_cursor(tty, 0, (*tty).scroll_lower);
        }
        for _ in 0..count {
            tty_putc(tty, b'\n');
        }
    } else {
        let y = (*tty)
            .cursor_y
            .unwrap_or(0);
        tty_cursor(tty, 0, y);
        tty_putcode_i(tty, tty_code_code::TTYC_INDN, count as i32);
    }
}

/// Scrolls the region down the command's count of lines.
pub unsafe fn tty_cmd_scrolldown(tty: *mut tty, ctx: *const tty_ctx) {
    if tty_cannot_scroll(tty, ctx) || !tty_has_reverse_index(tty) {
        tty_redraw_region(tty, ctx);
        return;
    }
    tty_prepare_scroll(tty, ctx);
    tty_cursor_pane(tty, ctx, (*ctx).cursor_x, (*ctx).scroll_upper);
    let count = (*ctx)
        .argument
        .count();
    if tty_term_has((*tty).term, tty_code_code::TTYC_RIN) != 0 {
        tty_putcode_i(tty, tty_code_code::TTYC_RIN, count as i32);
    } else {
        for _ in 0..count {
            tty_putcode(tty, tty_code_code::TTYC_RI);
        }
    }
}

/// Resets the terminal's scroll region to the whole target and turns the
/// margins off, before the target's screen is cleared.
unsafe fn tty_prepare_screen_clear(tty: *mut tty, ctx: *const tty_ctx) {
    tty_default_attributes(tty, (*ctx).background, &raw const (*ctx).style);
    tty_region_pane(tty, ctx, 0, (*ctx).height - 1);
    tty_margin_off(tty);
}

/// Clears from the cursor to the end of the screen.
pub unsafe fn tty_cmd_clearendofscreen(tty: *mut tty, ctx: *const tty_ctx) {
    let (cursor_x, cursor_y) = ((*ctx).cursor_x, (*ctx).cursor_y);
    let (width, height, background) = ((*ctx).width, (*ctx).height, (*ctx).background);
    tty_prepare_screen_clear(tty, ctx);
    let below = height - cursor_y - 1;
    tty_clear_pane_area(tty, ctx, cursor_y + 1, below, 0, width, background);
    // Wraps like C: a pane narrowed while in the alternate screen keeps its old
    // cursor column (screen_resize_cursor does not clamp without reflow).
    let rest = width.wrapping_sub(cursor_x);
    tty_clear_pane_line(tty, ctx, cursor_y, cursor_x, rest, background);
}

/// Clears from the start of the screen through the cursor.
pub unsafe fn tty_cmd_clearstartofscreen(tty: *mut tty, ctx: *const tty_ctx) {
    let (cursor_x, cursor_y) = ((*ctx).cursor_x, (*ctx).cursor_y);
    let (width, background) = ((*ctx).width, (*ctx).background);
    tty_prepare_screen_clear(tty, ctx);
    tty_clear_pane_area(tty, ctx, 0, cursor_y, 0, width, background);
    let through_cursor = cursor_x + 1;
    tty_clear_pane_line(tty, ctx, cursor_y, 0, through_cursor, background);
}

/// Clears the whole screen.
pub unsafe fn tty_cmd_clearscreen(tty: *mut tty, ctx: *const tty_ctx) {
    tty_prepare_screen_clear(tty, ctx);
    let (width, height) = ((*ctx).width, (*ctx).height);
    tty_clear_pane_area(tty, ctx, 0, height, 0, width, (*ctx).background);
}

/// Fills the target with `E`s (DECALN), or has it redrawn when it is not all
/// on the terminal.
pub unsafe fn tty_cmd_alignmenttest(tty: *mut tty, ctx: *const tty_ctx) {
    let terminal = &*tty;
    let client = &*terminal.client;
    if (*ctx)
        .flags
        .contains(TtyContextFlags::WINDOW_BIGGER)
        || client
            .overlay_check
            .is_some()
    {
        (*ctx)
            .redraw
            .expect("tty command without redraw callback")(ctx);
        return;
    }
    tty_attributes(tty, &raw const grid_default_cell, &raw const (*ctx).style);
    tty_region_pane(tty, ctx, 0, (*ctx).height - 1);
    tty_margin_off(tty);
    for y in 0..(*ctx).height {
        tty_cursor_pane(tty, ctx, 0, y);
        for _ in 0..(*ctx).width {
            tty_putc(tty, b'E');
        }
    }
}
/// Draws the context's cell at its cursor, redrawing the line instead when a
/// wide character is partly covered.
pub unsafe fn tty_cmd_cell(tty: *mut tty, ctx: *const tty_ctx) {
    let cell = &*(*ctx).cell;
    let screen = (*ctx).screen;
    let (cursor_x, cursor_y) = ((*ctx).cursor_x, (*ctx).cursor_y);
    if !tty_is_visible(ctx, cursor_x, cursor_y, 1, 1) {
        return;
    }
    let (Some(px), Some(py)) = ((*ctx).terminal_x(cursor_x), (*ctx).terminal_y(cursor_y)) else {
        return;
    };
    let width = u32::from(
        cell.character
            .width(),
    );
    if width == 1 && !tty_check_overlay(tty, px, py) {
        return;
    }
    if width > 1 {
        let ranges = tty_check_overlay_range(tty, px, py, width);
        let mut visible = 0;
        for_each_range(ranges, |range| visible += range.nx);
        if visible < width {
            let style = &raw const (*ctx).style;
            tty_draw_line(tty, screen, (*screen).cursor_x, (*screen).cursor_y, width, px, py, style);
            return;
        }
    }

    // In the last column of the bottom line the terminal may scroll, so it
    // needs the right region.
    if (*tty)
        .last_column()
        .is_some_and(|last| px > last)
        && cursor_y == (*ctx).scroll_lower
        && tty_full_width(tty, ctx)
    {
        tty_region_pane(tty, ctx, (*ctx).scroll_upper, (*ctx).scroll_lower);
    }
    tty_margin_off(tty);
    let invalidate = (*ctx)
        .flags
        .contains(TtyContextFlags::CELL_INVALIDATE);
    if invalidate {
        tty_invalidate(tty);
    }
    tty_cursor_pane_unless_wrap(tty, ctx, cursor_x, cursor_y);
    tty_cell(tty, cell, &raw const (*ctx).style);
    if invalidate {
        tty_invalidate(tty);
    }
}

/// Writes the context's bytes, one column each with its cell's attributes, at
/// its cursor; redraws instead when they run off the part of the window the
/// terminal shows.
pub unsafe fn tty_cmd_cells(tty: *mut tty, ctx: *const tty_ctx) {
    let bytes = (*ctx)
        .argument
        .bytes();
    let (cursor_x, cursor_y) = ((*ctx).cursor_x, (*ctx).cursor_y);
    // screen_write_collect supplies at most one pane-width run of cells.
    let count = bytes.len() as u32;
    if !tty_is_visible(ctx, cursor_x, cursor_y, count, 1) {
        return;
    }
    let x = (*ctx).offset_x + cursor_x as i32;
    if (*ctx)
        .flags
        .contains(TtyContextFlags::WINDOW_BIGGER)
        && (x < (*ctx).visible_x as i32
            || i64::from(x + count as i32) > i64::from((*ctx).visible_x) + i64::from((*ctx).visible_width))
    {
        if tty_will_wrap(tty, ctx, cursor_x, cursor_y) {
            (*ctx)
                .redraw
                .expect("tty command without redraw callback")(ctx);
        } else {
            tty_draw_pane(tty, ctx, cursor_y);
        }
        return;
    }

    tty_margin_off(tty);
    tty_cursor_pane_unless_wrap(tty, ctx, cursor_x, cursor_y);
    tty_attributes(tty, (*ctx).cell, &raw const (*ctx).style);
    let (Some(px), Some(py)) = ((*ctx).terminal_x(cursor_x), (*ctx).terminal_y(cursor_y)) else {
        return;
    };
    for_each_range(tty_check_overlay_range(tty, px, py, count), |range| {
        let column = cursor_x + range.px - px;
        tty_cursor_pane_unless_wrap(tty, ctx, column, cursor_y);
        // The overlay ranges lie within the `count` columns from `px`.
        let visible = &bytes[(range.px - px) as usize..][..range.nx as usize];
        tty_putn(
            tty,
            visible
                .as_ptr()
                .cast(),
            visible.len(),
            range.nx,
        );
    });
}

/// Sets the terminal's clipboard to the command's selection.
pub unsafe fn tty_cmd_setselection(tty: *mut tty, ctx: *const tty_ctx) {
    let TtyCommandArgument::Selection {
        clip,
        data,
        size,
    } = (*ctx).argument
    else {
        unreachable!("the selection command was given no selection")
    };
    tty_set_selection(tty, clip, data.cast(), size);
}

/// Sets clipboard `clip` on the terminal (OSC 52) to `len` bytes of `buf`,
/// sent base64-encoded and never discarded.
pub unsafe fn tty_set_selection(
    tty: *mut tty,
    clip: *const ::core::ffi::c_char,
    buf: *const ::core::ffi::c_char,
    len: usize,
) {
    if !(*tty)
        .flags
        .contains(TtyFlags::STARTED)
    {
        return;
    }
    if tty_term_has((*tty).term, tty_code_code::TTYC_MS) == 0 {
        return;
    }
    // Four characters per three bytes and a NUL, which the zeroed tail keeps.
    let mut encoded = vec![0_u8; 4 * len.div_ceil(3) + 1];
    let _ =
        crate::platform::base64::b64_ntop(::core::slice::from_raw_parts(buf.cast::<u8>(), len), &mut encoded);
    (*tty).flags |= TtyFlags::NO_BLOCK;
    tty_putcode_ss(
        tty,
        tty_code_code::TTYC_MS,
        clip,
        encoded
            .as_ptr()
            .cast(),
    );
}

/// Sends the command's bytes as they are, never discarded, and forgets the
/// terminal's state since they may change it.
pub unsafe fn tty_cmd_rawstring(tty: *mut tty, ctx: *const tty_ctx) {
    (*tty).flags |= TtyFlags::NO_BLOCK;
    // Unlike the other writes this goes out even when empty.
    tty_add(
        tty,
        (*ctx)
            .argument
            .bytes(),
    );
    tty_invalidate(tty);
}

/// Starts synchronized output for a command that asks for it, or for any
/// command while an overlay is drawn.
pub unsafe fn tty_cmd_syncstart(tty: *mut tty, ctx: *const tty_ctx) {
    let flags = (*ctx).flags;
    let terminal = &*tty;
    let client = &*terminal.client;
    let wanted = if flags.contains(TtyContextFlags::OVERLAY_SYNC) {
        flags.contains(TtyContextFlags::SYNC)
    } else {
        flags.contains(TtyContextFlags::SYNC)
            || client
                .overlay_draw
                .is_some()
    };
    if wanted {
        tty_sync_start(tty);
    }
}

/// Draws one cell at the terminal's cursor with `style_ctx` (null for the
/// default style), unless an overlay covers it or it would scroll a terminal
/// without automatic margins.
pub unsafe fn tty_cell(tty: *mut tty, gc: *const Cell, style_ctx: *const tty_style_ctx) {
    let terminal = &*tty;
    let term = &*terminal.term;
    if term
        .flags
        .contains(TermFlags::NO_AM)
        && (*tty)
            .cursor_y
            .is_some()
        && (*tty).cursor_y == (*tty).last_row()
        && (*tty)
            .cursor_x
            .is_some()
        && (*tty).cursor_x == (*tty).last_column()
    {
        return;
    }
    if (*gc)
        .flags
        .contains(CellFlags::PADDING)
    {
        return;
    }
    if !tty_check_overlay(
        tty,
        (*tty)
            .cursor_x
            .unwrap_or(u32::MAX),
        (*tty)
            .cursor_y
            .unwrap_or(u32::MAX),
    ) {
        return;
    }
    let cell = tty_check_codeset(tty, &*gc);
    tty_attributes(tty, &cell, style_ctx);
    let character = &cell.character;
    if character.len() == 1 {
        if is_printable(character.first_byte()) {
            tty_putc(tty, character.first_byte());
        }
        return;
    }
    tty_putn(
        tty,
        character
            .as_ptr()
            .cast(),
        character.len(),
        u32::from(character.width()),
    );
}

/// Returns the terminal to the default cell, with SGR 0 if anything was set.
pub unsafe fn tty_reset(tty: *mut tty) {
    let cell = &raw mut (*tty).cell;
    if grid_cells_equal(cell, &raw const grid_default_cell) == 0 {
        if (*cell)
            .link
            .is_some()
        {
            tty_putcode_ss(tty, tty_code_code::TTYC_HLS, c"".as_ptr(), c"".as_ptr());
        }
        if (*cell)
            .attributes
            .contains(CellAttributes::CHARSET)
            && tty_acs_needed(tty)
        {
            tty_putcode(tty, tty_code_code::TTYC_RMACS);
        }
        tty_putcode(tty, tty_code_code::TTYC_SGR0);
        *cell = grid_default_cell;
    }
    (*tty).last_cell = grid_default_cell;
}

/// Forgets what is known about the terminal's cell, cursor, region and modes;
/// a started terminal is reset to known ones.
pub unsafe fn tty_invalidate(tty: *mut tty) {
    (*tty).cell = grid_default_cell;
    (*tty).last_cell = grid_default_cell;
    (*tty).cursor_x = None;
    (*tty).cursor_y = None;
    (*tty).scroll_upper = u32::MAX;
    (*tty).scroll_left = u32::MAX;
    (*tty).scroll_lower = u32::MAX;
    (*tty).scroll_right = u32::MAX;
    if !(*tty)
        .flags
        .contains(TtyFlags::STARTED)
    {
        (*tty).mode = ScreenMode::CURSOR;
        return;
    }
    let terminal = &*tty;
    let term = &*terminal.term;
    if term
        .flags
        .contains(TermFlags::DECSLRM)
    {
        tty_putcode(tty, tty_code_code::TTYC_ENMG);
    }
    tty_putcode(tty, tty_code_code::TTYC_SGR0);
    (*tty).mode = ScreenMode::ALL_MODES;
    tty_update_mode(tty, ScreenMode::CURSOR, ptr::null_mut());
    tty_cursor(tty, 0, 0);
    tty_region_off(tty);
    tty_margin_off(tty);
}

/// Sets the scroll region to the whole terminal.
pub unsafe fn tty_region_off(tty: *mut tty) {
    if let Some(last_row) = (*tty).last_row() {
        tty_region(tty, 0, last_row);
    }
}

/// Sets the scroll region to rows `upper` to `lower` of the target region.
unsafe fn tty_region_pane(tty: *mut tty, ctx: *const tty_ctx, upper: u32, lower: u32) {
    if let (Some(upper), Some(lower)) = ((*ctx).terminal_y(upper), (*ctx).terminal_y(lower)) {
        tty_region(tty, upper, lower);
    }
}

/// Sets the scroll region to rows `upper` to `lower`; the cursor is unknown
/// afterwards.
unsafe fn tty_region(tty: *mut tty, upper: u32, lower: u32) {
    if (*tty).scroll_lower == lower && (*tty).scroll_upper == upper {
        return;
    }
    if tty_term_has((*tty).term, tty_code_code::TTYC_CSR) == 0 {
        return;
    }
    (*tty).scroll_upper = upper;
    (*tty).scroll_lower = lower;
    // Some terminals wrap a cursor past the last column when the region is
    // set, so move it back first.
    if (*tty)
        .cursor_x
        .is_none_or(|x| x >= (*tty).width)
    {
        let y = (*tty)
            .cursor_y
            .unwrap_or(0);
        tty_cursor(tty, 0, y);
    }
    tty_putcode_ii(tty, tty_code_code::TTYC_CSR, upper as i32, lower as i32);
    (*tty).cursor_x = None;
    (*tty).cursor_y = None;
}

/// Sets the margins to the whole terminal.
pub unsafe fn tty_margin_off(tty: *mut tty) {
    if let Some(last_column) = (*tty).last_column() {
        tty_margin(tty, 0, last_column);
    }
}

/// Sets the margins to the target region's columns that the terminal shows.
unsafe fn tty_margin_pane(tty: *mut tty, ctx: *const tty_ctx) {
    let (left, right) = pane_margin_bounds(&*ctx);
    tty_margin(tty, left, right);
}

/// The margins of a pane after clipping its signed offset to the visible window.
fn pane_margin_bounds(ctx: &tty_ctx) -> (u32, u32) {
    let offset = ctx.offset_x - ctx.visible_x as i32;
    let left = offset;
    let right = offset + ctx.width as i32 - 1;
    let widest = ctx.visible_width as i32;
    let clamp = |column: i32| {
        column
            .max(0)
            .min(widest) as u32
    };
    (clamp(left), clamp(right))
}

/// Sets the left and right margins when the terminal has them; the cursor is
/// unknown afterwards.
unsafe fn tty_margin(tty: *mut tty, left: u32, right: u32) {
    let terminal = &*tty;
    let term = &*terminal.term;
    if !term
        .flags
        .contains(TermFlags::DECSLRM)
    {
        return;
    }
    if (*tty).scroll_left == left && (*tty).scroll_right == right {
        return;
    }
    tty_putcode_ii(tty, tty_code_code::TTYC_CSR, (*tty).scroll_upper as i32, (*tty).scroll_lower as i32);
    (*tty).scroll_left = left;
    (*tty).scroll_right = right;
    if left == 0 && Some(right) == (*tty).last_column() {
        tty_putcode(tty, tty_code_code::TTYC_CLMG);
    } else {
        tty_putcode_ii(tty, tty_code_code::TTYC_CMG, left as i32, right as i32);
    }
    (*tty).cursor_x = None;
    (*tty).cursor_y = None;
}

/// Whether writing at `cx`,`cy` of the target will land where the terminal
/// already is: the text continues a wrapped line and the terminal's cursor
/// sits past the end of the line above, so it wraps there by itself.
unsafe fn tty_will_wrap(tty: *mut tty, ctx: *const tty_ctx, cx: u32, cy: u32) -> bool {
    let terminal = &*tty;
    let term = &*terminal.term;
    (*ctx)
        .flags
        .contains(TtyContextFlags::WRAPPED)
        && tty_full_width(tty, ctx)
        && !term.flags.contains(TermFlags::NO_AM)
        && (*ctx).offset_x + cx as i32 == 0
        && i64::from((*ctx).offset_y + cy as i32)
            == i64::from((*tty)
                .cursor_y
                .map_or(0, |row| row + 1))
        // C also treats its unknown-column sentinel as past the right edge.
        && (*tty)
            .cursor_x
            .is_none_or(|x| x >= (*tty).width)
        && (*tty).cursor_y != Some((*tty).scroll_lower)
}

/// Moves to `cx`,`cy` of the target, unless the terminal will wrap there.
unsafe fn tty_cursor_pane_unless_wrap(tty: *mut tty, ctx: *const tty_ctx, cx: u32, cy: u32) {
    if !tty_will_wrap(tty, ctx, cx, cy) {
        tty_cursor_pane(tty, ctx, cx, cy);
        return;
    }
    crate::log_debug!("tty_cursor_pane_unless_wrap: will wrap at {:?},{:?}", (*tty).cursor_x, (*tty).cursor_y);
}

/// Moves to `cx`,`cy` of the target region.
unsafe fn tty_cursor_pane(tty: *mut tty, ctx: *const tty_ctx, cx: u32, cy: u32) {
    if let (Some(x), Some(y)) = ((*ctx).terminal_x(cx), (*ctx).terminal_y(cy)) {
        tty_cursor(tty, x, y);
    }
}
/// Moves the terminal's cursor to `cx`,`cy` with the shortest sequence the
/// terminal has; a column past the last one is pulled back to it.
pub unsafe fn tty_cursor(tty: *mut tty, mut cx: u32, cy: u32) {
    if (*tty)
        .flags
        .contains(TtyFlags::BLOCK)
    {
        return;
    }
    let (this_x, this_y) = ((*tty).cursor_x, (*tty).cursor_y);
    // Already in the automatic margin space and wanted there: do not move.
    if Some(cx) == this_x && Some(cy) == this_y && cx == (*tty).width {
        return;
    }
    let Some(last_column) = (*tty).last_column() else {
        return;
    };
    if cx > last_column {
        crate::log_debug!("tty_cursor: x too big {cx} > {last_column}");
        cx = last_column;
    }
    if Some(cx) == this_x && Some(cy) == this_y {
        return;
    }
    // Relative moves need a known column inside the line; otherwise move absolutely.
    // The row may still be unknown: C keeps it as UINT_MAX and compares it anyway, so
    // `tty_putn` from an unknown cursor (column known, row not) can still take a
    // relative path whose "next row" is row 0. Keep that quirk.
    let relative_row = this_y.unwrap_or(UNKNOWN_ROW);
    if !matches!(this_x, Some(x) if x <= last_column && tty_cursor_relative(tty, x, relative_row, cx, cy)) {
        tty_putcode_ii(tty, tty_code_code::TTYC_CUP, cy as i32, cx as i32);
    }
    (*tty).cursor_x = Some(cx);
    (*tty).cursor_y = Some(cy);
}

/// How C stores an outer-terminal row it does not know. Only `tty_cursor`'s
/// relative-move choice still sees it, because C compares that value as a row.
const UNKNOWN_ROW: u32 = u32::MAX;

/// Moves the cursor from `this_x`,`this_y` (inside the line) to `cx`,`cy` with
/// a short relative sequence; false when there is none and an absolute move
/// is needed. `this_y` is [`UNKNOWN_ROW`] when the row is not known.
unsafe fn tty_cursor_relative(tty: *mut tty, this_x: u32, this_y: u32, cx: u32, cy: u32) -> bool {
    let term = (*tty).term;
    let has = |code| tty_term_has(term, code) != 0;
    let margins = (*term)
        .flags
        .contains(TermFlags::DECSLRM);
    // Carriage return goes to column 0 unless a left margin is set.
    let return_reaches_edge = !margins || (*tty).scroll_left == 0;
    // An unknown row (UINT_MAX) advances to row 0, as in C.
    let next_row = this_y.wrapping_add(1);

    if cx == 0 && cy == 0 && has(tty_code_code::TTYC_HOME) {
        tty_putcode(tty, tty_code_code::TTYC_HOME);
        return true;
    }
    if cx == 0 && cy == next_row && this_y != (*tty).scroll_lower && return_reaches_edge {
        tty_putc(tty, b'\r');
        tty_putc(tty, b'\n');
        return true;
    }

    if cy == this_y {
        // Step 1: the column alone moves.
        if cx == 0 && return_reaches_edge {
            tty_putc(tty, b'\r');
            return true;
        }
        if this_x > 0 && cx == this_x - 1 && has(tty_code_code::TTYC_CUB1) {
            tty_putcode(tty, tty_code_code::TTYC_CUB1);
            return true;
        }
        if cx == this_x + 1 && has(tty_code_code::TTYC_CUF1) {
            tty_putcode(tty, tty_code_code::TTYC_CUF1);
            return true;
        }
        // C narrows the signed difference before choosing a terminfo capability.
        let left = this_x.wrapping_sub(cx) as i32;
        // HPA when the move is longer than the column itself, else CUB/CUF.
        if left.unsigned_abs() > cx && has(tty_code_code::TTYC_HPA) {
            tty_putcode_i(tty, tty_code_code::TTYC_HPA, cx as i32);
            return true;
        }
        if left > 0 && has(tty_code_code::TTYC_CUB) && !margins {
            if left == 2 && has(tty_code_code::TTYC_CUB1) {
                tty_putcode(tty, tty_code_code::TTYC_CUB1);
                tty_putcode(tty, tty_code_code::TTYC_CUB1);
            } else {
                tty_putcode_i(tty, tty_code_code::TTYC_CUB, left);
            }
            return true;
        }
        if left < 0 && has(tty_code_code::TTYC_CUF) && !margins {
            // A terminal reply may put the column at the signed boundary.
            tty_putcode_i(tty, tty_code_code::TTYC_CUF, left.wrapping_neg());
            return true;
        }
    } else if cx == this_x {
        // Step 2: the row alone moves.
        if this_y != (*tty).scroll_upper && this_y > 0 && cy == this_y - 1 && has(tty_code_code::TTYC_CUU1) {
            tty_putcode(tty, tty_code_code::TTYC_CUU1);
            return true;
        }
        if this_y != (*tty).scroll_lower && cy == next_row && has(tty_code_code::TTYC_CUD1) {
            tty_putcode(tty, tty_code_code::TTYC_CUD1);
            return true;
        }
        // C narrows the signed distance; the target comparison is unsigned in C.
        let up = this_y.wrapping_sub(cy) as i32;
        let target = i64::from(cy) - i64::from(up);
        // VPA when the move is longer than the row itself or would cross the
        // scroll region, else CUU/CUD.
        if up.unsigned_abs() > cy
            || up < 0 && target > i64::from((*tty).scroll_lower)
            || up > 0 && target >= 0 && target < i64::from((*tty).scroll_upper)
        {
            if has(tty_code_code::TTYC_VPA) {
                tty_putcode_i(tty, tty_code_code::TTYC_VPA, cy as i32);
                return true;
            }
        } else if up > 0 && has(tty_code_code::TTYC_CUU) {
            tty_putcode_i(tty, tty_code_code::TTYC_CUU, up);
            return true;
        } else if up < 0 && has(tty_code_code::TTYC_CUD) {
            // A terminal reply may put the row at the signed boundary.
            tty_putcode_i(tty, tty_code_code::TTYC_CUD, up.wrapping_neg());
            return true;
        }
    }
    false
}
/// Switches the terminal to the cell's hyperlink (OSC 8), when it differs
/// and the screen's links `hl` are known.
unsafe fn tty_hyperlink(tty: *mut tty, gc: *const Cell, hl: *mut Hyperlinks) {
    if (*gc).link
        == (*tty)
            .cell
            .link
    {
        return;
    }
    (*tty)
        .cell
        .link = (*gc).link;
    if hl.is_null() {
        return;
    }
    match (*gc)
        .link
        .and_then(|link| hyperlinks_get(hl, link))
    {
        None => tty_putcode_ss(tty, tty_code_code::TTYC_HLS, c"".as_ptr(), c"".as_ptr()),
        Some(hyperlink) => tty_putcode_ss(
            tty,
            tty_code_code::TTYC_HLS,
            hyperlink
                .external_id()
                .as_ptr(),
            hyperlink
                .uri()
                .as_ptr(),
        ),
    }
}

/// The colour a default `colour` dims from: the terminal's own foreground or
/// background once it reported them, else black or white by the client's
/// theme. Other colours are returned as they are.
unsafe fn tty_dim_default_colour(tty: *mut tty, colour: Colour, foreground: bool) -> Colour {
    if !colour.is_default_or_terminal() {
        return colour;
    }
    let reported = if foreground { (*tty).fg } else { (*tty).bg };
    if let Some(reported) = reported {
        return reported;
    }
    let (light, dark) = (Colour::Basic(AnsiColour::White), Colour::Basic(AnsiColour::Black));
    let terminal = &*tty;
    let client = &*terminal.client;
    let theme = client.theme;
    if theme.0 == client_theme::THEME_DARK.0 {
        return if foreground { light } else { dark };
    }
    if theme.0 == client_theme::THEME_LIGHT.0 {
        return if foreground { dark } else { light };
    }
    colour
}

/// Brings the terminal's attributes and colours in line with the cell drawn
/// with `style_ctx` (null for the default style).
pub unsafe fn tty_attributes(tty: *mut tty, gc: *const Cell, style_ctx: *const tty_style_ctx) {
    let default_style = tty_style_ctx {
        defaults: &raw const grid_default_cell,
        palette: ptr::null_mut(),
        dim: 0,
        hyperlinks: ptr::null_mut(),
    };
    let style_ctx = if style_ctx.is_null() {
        &raw const default_style
    } else {
        style_ctx
    };
    let style = &*style_ctx;
    let defaults = &*style.defaults;
    let tc: *mut Cell = &raw mut (*tty).cell;
    let palette = style.palette;
    let mut gc2 = *gc;
    if !(*gc)
        .flags
        .contains(CellFlags::NO_PALETTE)
    {
        if gc2.foreground == Colour::Default {
            gc2.foreground = defaults.foreground;
        }
        if gc2.background == Colour::Default {
            gc2.background = defaults.background;
        }
        if let Some(palette) = palette.as_ref() {
            if let Some(colour) = palette.get(gc2.foreground) {
                gc2.foreground = colour;
            }
            if let Some(colour) = palette.get(gc2.background) {
                gc2.background = colour;
            }
        }
    }
    gc2.foreground = tty_map_theme_colour(tty, gc2.foreground);
    gc2.background = tty_map_theme_colour(tty, gc2.background);
    gc2.underline_colour = tty_map_theme_colour(tty, gc2.underline_colour);
    if style.dim != 0 {
        gc2.foreground = tty_dim_default_colour(tty, gc2.foreground, true);
        gc2.background = tty_dim_default_colour(tty, gc2.background, false);
        gc2.foreground = gc2
            .foreground
            .dimmed(style.dim);
        gc2.background = gc2
            .background
            .dimmed(style.dim);
    }
    if gc2.attributes
        == (*tty)
            .last_cell
            .attributes
        && gc2.foreground
            == (*tty)
                .last_cell
                .foreground
        && gc2.background
            == (*tty)
                .last_cell
                .background
        && gc2.underline_colour
            == (*tty)
                .last_cell
                .underline_colour
        && gc2.link
            == (*tty)
                .last_cell
                .link
    {
        return;
    }
    // Without setab, reverse video stands in for a background colour.
    if tty_term_has((*tty).term, tty_code_code::TTYC_SETAB) == 0 {
        if gc2
            .attributes
            .contains(CellAttributes::REVERSE)
        {
            if gc2.foreground != Colour::Basic(AnsiColour::White)
                && !gc2
                    .foreground
                    .is_default_or_terminal()
            {
                gc2.attributes
                    .remove(CellAttributes::REVERSE);
            }
        } else if gc2.background != Colour::Basic(AnsiColour::Black)
            && !gc2
                .background
                .is_default_or_terminal()
        {
            gc2.attributes
                .insert(CellAttributes::REVERSE);
        }
    }
    let capabilities = ColourCapabilities::of(tty);
    let theme_colours = tty_theme_colours(tty);
    select_foreground(&mut gc2, palette.as_ref(), theme_colours, &capabilities);
    select_background(&mut gc2, palette.as_ref(), theme_colours, &capabilities);
    select_underline(&mut gc2, palette.as_ref(), theme_colours, &capabilities);
    // tmux resets for an underline colour of 0 (black) as well as for removed attributes.
    if !(*tc)
        .attributes
        .difference(gc2.attributes)
        .is_empty()
        || (*tc).underline_colour != gc2.underline_colour
            && gc2.underline_colour == Colour::Basic(AnsiColour::Black)
    {
        tty_reset(tty);
    }
    write_colours(&mut TtyColourWriter(&mut *tty), &gc2, &capabilities);
    let added = gc2
        .attributes
        .difference((*tc).attributes);
    (*tc).attributes = gc2.attributes;
    if added.contains(CellAttributes::BRIGHT) {
        tty_putcode(tty, tty_code_code::TTYC_BOLD);
    }
    if added.contains(CellAttributes::DIM) {
        tty_putcode(tty, tty_code_code::TTYC_DIM);
    }
    if added.contains(CellAttributes::ITALICS) {
        tty_set_italics(tty);
    }
    if added.intersects(CellAttributes::ALL_UNDERSCORES) {
        if added.contains(CellAttributes::UNDERSCORE) {
            tty_putcode(tty, tty_code_code::TTYC_SMUL);
        } else if added.contains(CellAttributes::DOUBLE_UNDERSCORE) {
            tty_putcode_i(tty, tty_code_code::TTYC_SMULX, 2);
        } else if added.contains(CellAttributes::CURLY_UNDERSCORE) {
            tty_putcode_i(tty, tty_code_code::TTYC_SMULX, 3);
        } else if added.contains(CellAttributes::DOTTED_UNDERSCORE) {
            tty_putcode_i(tty, tty_code_code::TTYC_SMULX, 4);
        } else if added.contains(CellAttributes::DASHED_UNDERSCORE) {
            tty_putcode_i(tty, tty_code_code::TTYC_SMULX, 5);
        }
    }
    if added.contains(CellAttributes::BLINK) {
        tty_putcode(tty, tty_code_code::TTYC_BLINK);
    }
    if added.contains(CellAttributes::REVERSE) {
        if tty_term_has((*tty).term, tty_code_code::TTYC_REV) != 0 {
            tty_putcode(tty, tty_code_code::TTYC_REV);
        } else if tty_term_has((*tty).term, tty_code_code::TTYC_SMSO) != 0 {
            tty_putcode(tty, tty_code_code::TTYC_SMSO);
        }
    }
    if added.contains(CellAttributes::HIDDEN) {
        tty_putcode(tty, tty_code_code::TTYC_INVIS);
    }
    if added.contains(CellAttributes::STRIKETHROUGH) {
        tty_putcode(tty, tty_code_code::TTYC_SMXX);
    }
    if added.contains(CellAttributes::OVERLINE) {
        tty_putcode(tty, tty_code_code::TTYC_SMOL);
    }
    if added.contains(CellAttributes::CHARSET) && tty_acs_needed(tty) {
        tty_putcode(tty, tty_code_code::TTYC_SMACS);
    }
    tty_hyperlink(tty, gc, style.hyperlinks);
    (*tty).last_cell = gc2;
}
/// The outer terminal's colour support, read once per cell so that choosing
/// and writing colours below are plain functions of it.
#[derive(Clone, Copy, Debug)]
struct ColourCapabilities {
    /// Colours the terminal shows: 256 with `TermFlags::COLOURS_256`, else its `colors`.
    count: u32,
    /// `TermFlags::COLOURS_256`: bright colours go out as aixterm SGR 90-97 and 100-107.
    has_256_colours: bool,
    /// `TermFlags::RGB_COLOURS`: RGB colours need no downgrade.
    has_rgb_colours: bool,
    /// `nobr`: bold does not brighten the basic colours.
    bold_is_not_bright: bool,
    setaf: bool,
    setab: bool,
    setrgbf: bool,
    setrgbb: bool,
    /// `Setulc1`: underline colours by palette index.
    setulc1: bool,
    /// `Setulc`: underline colours by packed RGB value.
    setulc: bool,
    /// `setal` together with `RGB`: the other packed RGB underline form.
    setal_rgb: bool,
    /// `AX`: SGR 39 and 49 restore one default colour without a full reset.
    ax: bool,
}

impl ColourCapabilities {
    /// # Safety
    /// `tty` points at a live tty with a terminal description.
    unsafe fn of(tty: *const tty) -> Self {
        let term = (*tty).term;
        let has = |code| tty_term_has(term, code) != 0;
        let has_256_colours = (*term)
            .flags
            .contains(TermFlags::COLOURS_256);
        ColourCapabilities {
            count: if has_256_colours {
                256
            } else {
                tty_term_number(term, tty_code_code::TTYC_COLORS) as u32
            },
            has_256_colours,
            has_rgb_colours: (*term)
                .flags
                .contains(TermFlags::RGB_COLOURS),
            bold_is_not_bright: has(tty_code_code::TTYC_NOBR),
            setaf: has(tty_code_code::TTYC_SETAF),
            setab: has(tty_code_code::TTYC_SETAB),
            setrgbf: has(tty_code_code::TTYC_SETRGBF),
            setrgbb: has(tty_code_code::TTYC_SETRGBB),
            setulc1: has(tty_code_code::TTYC_SETULC1),
            setulc: has(tty_code_code::TTYC_SETULC),
            setal_rgb: has(tty_code_code::TTYC_SETAL) && has(tty_code_code::TTYC_RGB),
            ax: tty_term_flag(term, tty_code_code::TTYC_AX) != 0,
        }
    }
}

/// The client's resolved theme colours, if the tty has a client.
///
/// # Safety
/// `tty` is null or points at a live tty whose client is null or live.
unsafe fn tty_theme_colours(tty: *const tty) -> Option<[Colour; ThemeColour::COUNT]> {
    if tty.is_null() {
        return None;
    }
    let terminal = &*tty;
    if terminal
        .client
        .is_null()
    {
        return None;
    }
    let client = &*terminal.client;
    Some(client.theme_colours)
}

/// A theme colour resolved through the client's theme; the default colour
/// without a client (`tty_map_theme_colour`). Other colours pass through.
fn resolve_theme_colour(colour: Colour, theme_colours: Option<[Colour; ThemeColour::COUNT]>) -> Colour {
    // tmux's -1 carries the theme flag with an index past the theme table, so
    // it becomes the default colour here, after any palette substitution.
    if colour == Colour::Unset {
        return Colour::Default;
    }
    let Colour::Theme(theme) = colour else {
        return colour;
    };
    match theme_colours.map(|colours| colours[theme.index()]) {
        Some(Colour::Theme(_)) | None => Colour::Default,
        Some(resolved) => resolved,
    }
}

/// The closest of the sixteen basic and bright colours to a palette entry, as
/// its ANSI colour and whether it is the bright variant.
fn palette_to_basic(index: u8) -> (AnsiColour, bool) {
    let sixteen = palette_to_sixteen(index);
    (AnsiColour::ALL[usize::from(sixteen & 7)], sixteen >= 8)
}

/// Fits a cell's foreground to the pane palette, the client theme and the
/// terminal's colour depth (`tty_check_fg`); may set `BRIGHT` to stand in for a
/// bright colour.
fn select_foreground(
    cell: &mut Cell,
    palette: Option<&ColourPalette>,
    theme_colours: Option<[Colour; ThemeColour::COUNT]>,
    capabilities: &ColourCapabilities,
) {
    // Step 1: palette override. Where bold brightens, a bold basic colour is
    // looked up as its bright twin, but stays basic if that has no entry.
    if !cell
        .flags
        .contains(CellFlags::NO_PALETTE)
    {
        let lookup = match cell.foreground {
            Colour::Basic(ansi)
                if cell
                    .attributes
                    .contains(CellAttributes::BRIGHT)
                    && !capabilities.bold_is_not_bright =>
            {
                Colour::Bright(ansi)
            }
            other => other,
        };
        if let Some(colour) = palette.and_then(|palette| palette.get(lookup)) {
            cell.foreground = colour;
        }
    }
    cell.foreground = resolve_theme_colour(cell.foreground, theme_colours);

    // Step 2: downgrade to the terminal's depth, RGB -> 256 -> 16 -> 8.
    if let Colour::Rgb(red, green, blue) = cell.foreground {
        if capabilities.has_rgb_colours {
            return;
        }
        cell.foreground = Colour::Palette(nearest_palette_index(red, green, blue));
    }
    match cell.foreground {
        Colour::Palette(index) if capabilities.count < 256 => {
            cell.foreground = match palette_to_basic(index) {
                (ansi, false) => Colour::Basic(ansi),
                (ansi, true) if capabilities.count >= 16 => Colour::Bright(ansi),
                // Black on black or white on white is unreadable, so flip the foreground.
                (AnsiColour::Black, true) if cell.background == Colour::Basic(AnsiColour::Black) => {
                    Colour::Basic(AnsiColour::White)
                }
                (AnsiColour::White, true) if cell.background == Colour::Basic(AnsiColour::White) => {
                    Colour::Basic(AnsiColour::Black)
                }
                (ansi, true) => Colour::Basic(ansi),
            };
        }
        Colour::Bright(ansi) if capabilities.count < 16 => {
            cell.foreground = Colour::Basic(ansi);
            cell.attributes
                .insert(CellAttributes::BRIGHT);
        }
        _ => {}
    }
}

/// Fits a cell's background as [`select_foreground`] does, without the bold
/// substitutions (`tty_check_bg`).
fn select_background(
    cell: &mut Cell,
    palette: Option<&ColourPalette>,
    theme_colours: Option<[Colour; ThemeColour::COUNT]>,
    capabilities: &ColourCapabilities,
) {
    // Step 1: palette override and theme.
    if !cell
        .flags
        .contains(CellFlags::NO_PALETTE)
        && let Some(colour) = palette.and_then(|palette| palette.get(cell.background))
    {
        cell.background = colour;
    }
    cell.background = resolve_theme_colour(cell.background, theme_colours);

    // Step 2: downgrade to the terminal's depth.
    if let Colour::Rgb(red, green, blue) = cell.background {
        if capabilities.has_rgb_colours {
            return;
        }
        cell.background = Colour::Palette(nearest_palette_index(red, green, blue));
    }
    match cell.background {
        Colour::Palette(index) if capabilities.count < 256 => {
            cell.background = match palette_to_basic(index) {
                (ansi, true) if capabilities.count >= 16 => Colour::Bright(ansi),
                (ansi, _) => Colour::Basic(ansi),
            };
        }
        Colour::Bright(ansi) if capabilities.count < 16 => cell.background = Colour::Basic(ansi),
        _ => {}
    }
}

/// Fits a cell's underline colour (`tty_check_us`): without `Setulc1` only RGB
/// forms exist, so every other fixed colour becomes its RGB value.
fn select_underline(
    cell: &mut Cell,
    palette: Option<&ColourPalette>,
    theme_colours: Option<[Colour; ThemeColour::COUNT]>,
    capabilities: &ColourCapabilities,
) {
    if !cell
        .flags
        .contains(CellFlags::NO_PALETTE)
        && let Some(colour) = palette.and_then(|palette| palette.get(cell.underline_colour))
    {
        cell.underline_colour = colour;
    }
    cell.underline_colour = resolve_theme_colour(cell.underline_colour, theme_colours);
    if !capabilities.setulc1 {
        cell.underline_colour = cell
            .underline_colour
            .to_rgb()
            .map_or(Colour::Default, |(red, green, blue)| Colour::Rgb(red, green, blue));
    }
}

/// Where chosen colours go: the tty, or a recorder in tests.
trait ColourWriter {
    /// The colours the terminal is set to now (`tty->cell`).
    fn current(&mut self) -> &mut Cell;
    /// `tty_reset`: back to the default cell, with SGR 0 if anything was set.
    fn reset(&mut self);
    /// A literal `ESC [ parameter m`.
    fn sgr(&mut self, parameter: u32);
    fn code(&mut self, code: tty_code_code);
    fn code_number(&mut self, code: tty_code_code, number: i32);
    fn code_rgb(&mut self, code: tty_code_code, red: u8, green: u8, blue: u8);
}

/// Colour output to a live tty, borrowed for the duration of one cell's output.
struct TtyColourWriter<'a>(&'a mut tty);

impl ColourWriter for TtyColourWriter<'_> {
    fn current(&mut self) -> &mut Cell {
        &mut self
            .0
            .cell
    }

    fn reset(&mut self) {
        // SAFETY: the writer borrows a live tty, so its terminal and client are live.
        unsafe { tty_reset(self.0) }
    }

    fn sgr(&mut self, parameter: u32) {
        let sequence = CString::new(format!("\x1b[{parameter}m")).expect("SGR has no NUL");
        // SAFETY: as in `reset`; the string outlives the call.
        unsafe { tty_puts(self.0, sequence.as_ptr()) }
    }

    fn code(&mut self, code: tty_code_code) {
        // SAFETY: as in `reset`.
        unsafe { tty_putcode(self.0, code) }
    }

    fn code_number(&mut self, code: tty_code_code, number: i32) {
        // SAFETY: as in `reset`.
        unsafe { tty_putcode_i(self.0, code, number) }
    }

    fn code_rgb(&mut self, code: tty_code_code, red: u8, green: u8, blue: u8) {
        // SAFETY: as in `reset`.
        unsafe { tty_putcode_iii(self.0, code, red.into(), green.into(), blue.into()) }
    }
}

/// Moves the terminal from its current colours to `cell`'s, which the
/// `select_*` functions have already fitted to `capabilities` (`tty_colours`).
fn write_colours(writer: &mut impl ColourWriter, cell: &Cell, capabilities: &ColourCapabilities) {
    let current = *writer.current();
    if (cell.foreground, cell.background, cell.underline_colour)
        == (current.foreground, current.background, current.underline_colour)
    {
        return;
    }

    // Step 1: default colours. Without `AX` only a full reset restores them.
    if cell
        .foreground
        .is_default_or_terminal()
        || cell
            .background
            .is_default_or_terminal()
    {
        if !capabilities.ax {
            writer.reset();
        } else {
            if cell
                .foreground
                .is_default_or_terminal()
                && !writer
                    .current()
                    .foreground
                    .is_default_or_terminal()
            {
                writer.sgr(39);
                writer
                    .current()
                    .foreground = cell.foreground;
            }
            if cell
                .background
                .is_default_or_terminal()
                && !writer
                    .current()
                    .background
                    .is_default_or_terminal()
            {
                writer.sgr(49);
                writer
                    .current()
                    .background = cell.background;
            }
        }
    }

    // Step 2: every other colour that still differs.
    if !cell
        .foreground
        .is_default_or_terminal()
        && cell.foreground
            != writer
                .current()
                .foreground
    {
        write_foreground(writer, cell.foreground, capabilities);
    }
    if !cell
        .background
        .is_default_or_terminal()
        && cell.background
            != writer
                .current()
                .background
    {
        write_background(writer, cell.background, capabilities);
    }
    if cell.underline_colour
        != writer
            .current()
            .underline_colour
    {
        write_underline(writer, cell.underline_colour, capabilities);
    }
}

/// Sets a foreground that is neither default nor a theme colour (`tty_colours_fg`).
fn write_foreground(writer: &mut impl ColourWriter, fg: Colour, capabilities: &ColourCapabilities) {
    // tmux compares the C encodings here, and against the current background:
    // a current foreground of 90 or more (bright, palette or RGB) with a current
    // background of at most 97 (not palette or RGB) resets unless `fg` is bright.
    let current = *writer.current();
    let current_fg_high = !matches!(current.foreground, Colour::Basic(_) | Colour::Default | Colour::Terminal);
    let current_bg_low =
        matches!(current.background, Colour::Basic(_) | Colour::Default | Colour::Terminal | Colour::Bright(_));
    if current_fg_high && current_bg_low && !matches!(fg, Colour::Bright(_)) {
        writer.reset();
    }

    match fg {
        Colour::Palette(_) | Colour::Rgb(..) => write_extended_colour(writer, fg, false, capabilities),
        Colour::Bright(ansi) if capabilities.has_256_colours => {
            writer.sgr(90 + u32::from(ansi.index()));
        }
        Colour::Bright(ansi) => writer.code_number(tty_code_code::TTYC_SETAF, (8 + ansi.index()).into()),
        Colour::Basic(ansi) => writer.code_number(
            tty_code_code::TTYC_SETAF,
            ansi.index()
                .into(),
        ),
        Colour::Default | Colour::Terminal | Colour::Theme(_) | Colour::Unset => {
            unreachable!("default, theme and unset colours are handled before output")
        }
    }
    writer
        .current()
        .foreground = fg;
}

/// Sets a background that is neither default nor a theme colour (`tty_colours_bg`).
fn write_background(writer: &mut impl ColourWriter, bg: Colour, capabilities: &ColourCapabilities) {
    match bg {
        Colour::Palette(_) | Colour::Rgb(..) => write_extended_colour(writer, bg, true, capabilities),
        Colour::Bright(ansi) if capabilities.has_256_colours => {
            writer.sgr(100 + u32::from(ansi.index()));
        }
        Colour::Bright(ansi) => writer.code_number(tty_code_code::TTYC_SETAB, (8 + ansi.index()).into()),
        Colour::Basic(ansi) => writer.code_number(
            tty_code_code::TTYC_SETAB,
            ansi.index()
                .into(),
        ),
        Colour::Default | Colour::Terminal | Colour::Theme(_) | Colour::Unset => {
            unreachable!("default, theme and unset colours are handled before output")
        }
    }
    writer
        .current()
        .background = bg;
}

/// Sets the underline colour (`tty_colours_us`).
fn write_underline(writer: &mut impl ColourWriter, us: Colour, capabilities: &ColourCapabilities) {
    match us {
        Colour::Default | Colour::Terminal => writer.code(tty_code_code::TTYC_OL),
        Colour::Rgb(red, green, blue) => {
            let packed = i32::from(red) << 16 | i32::from(green) << 8 | i32::from(blue);
            if capabilities.setulc {
                writer.code_number(tty_code_code::TTYC_SETULC, packed);
            } else if capabilities.setal_rgb {
                writer.code_number(tty_code_code::TTYC_SETAL, packed);
            }
        }
        _ => {
            // By palette index, where the bright colours are entries 8-15. As in
            // tmux, the terminal is not then recorded as having this colour.
            let index = match us {
                Colour::Basic(ansi) => ansi.index(),
                Colour::Bright(ansi) => 8 + ansi.index(),
                Colour::Palette(index) => index,
                _ => unreachable!("theme and unset colours are resolved before output"),
            };
            writer.code_number(tty_code_code::TTYC_SETULC1, index.into());
            return;
        }
    }
    writer
        .current()
        .underline_colour = us;
}

/// Sets a palette or RGB colour with terminfo (`tty_try_colour`). As in tmux, a
/// palette foreground falls back to `setab` when there is no `setaf`.
fn write_extended_colour(
    writer: &mut impl ColourWriter,
    colour: Colour,
    background: bool,
    capabilities: &ColourCapabilities,
) {
    match colour {
        Colour::Palette(index) if !background && capabilities.setaf => {
            writer.code_number(tty_code_code::TTYC_SETAF, index.into());
        }
        Colour::Palette(index) if capabilities.setab => {
            writer.code_number(tty_code_code::TTYC_SETAB, index.into());
        }
        Colour::Rgb(red, green, blue) if !background && capabilities.setrgbf => {
            writer.code_rgb(tty_code_code::TTYC_SETRGBF, red, green, blue);
        }
        Colour::Rgb(red, green, blue) if capabilities.setrgbb => {
            writer.code_rgb(tty_code_code::TTYC_SETRGBB, red, green, blue);
        }
        _ => {}
    }
}
/// [`resolve_theme_colour`] with the tty's client.
///
/// # Safety
/// As for [`tty_theme_colours`].
unsafe fn tty_map_theme_colour(tty: *mut tty, colour: Colour) -> Colour {
    resolve_theme_colour(colour, tty_theme_colours(tty))
}
/// The default cell with the pane palette's default colours.
unsafe fn tty_window_default_style(wp: *mut window_pane) -> Cell {
    Cell {
        foreground: (*wp)
            .palette
            .foreground,
        background: (*wp)
            .palette
            .background,
        ..grid_default_cell
    }
}

/// Recomputes the pane's cached `window-style` and `window-active-style`.
unsafe fn tty_style_changed(wp: *mut window_pane) {
    let options: *mut OptionStore = (*wp).options;
    crate::log_debug!(
        "%{}: style changed",
        (*wp)
            .id
            .get()
    );
    (*wp)
        .flags
        .remove(crate::mux::window::PaneFlags::STYLECHANGED);
    let ft = format_create_no_jobs(
        ptr::null_mut(),
        ptr::null_mut(),
        (FORMAT_PANE
            | (*wp)
                .id
                .get()) as i32,
        FORMAT_NOJOBS,
    );
    format_defaults(ft, ptr::null_mut(), ptr::null_mut(), ptr::null_mut(), wp);
    (*wp).cached_active_gc = tty_window_default_style(wp);
    let active_style = style_add(&raw mut (*wp).cached_active_gc, options, c"window-active-style".as_ptr(), ft);
    (*wp).cached_active_dim = active_style.dim;
    (*wp).cached_gc = tty_window_default_style(wp);
    let style = style_add(&raw mut (*wp).cached_gc, options, c"window-style".as_ptr(), ft);
    (*wp).cached_dim = style.dim;
    format_free(ft);
}

/// Fills `gc` with the pane's default colours from its window style (the
/// active style for the active pane where it sets one), and `dim` (unless
/// null) with how much the style dims.
pub unsafe fn tty_default_colours(gc: *mut Cell, wp: *mut window_pane, dim: *mut u32) {
    if (*wp)
        .flags
        .contains(crate::mux::window::PaneFlags::STYLECHANGED)
    {
        tty_style_changed(wp);
    }
    let pane = &*wp;
    let window = &*pane.window();
    let active = wp == window.active();
    let cell = &mut *gc;
    *cell = grid_default_cell;
    cell.foreground = if active
        && pane
            .cached_active_gc
            .foreground
            != Colour::Default
    {
        pane.cached_active_gc
            .foreground
    } else {
        pane.cached_gc
            .foreground
    };
    cell.background = if active
        && pane
            .cached_active_gc
            .background
            != Colour::Default
    {
        pane.cached_active_gc
            .background
    } else {
        pane.cached_gc
            .background
    };
    if !dim.is_null() {
        *dim = if active {
            pane.cached_active_dim
        } else {
            pane.cached_dim
        };
    }
}

/// Sets the default attributes with background `bg`.
pub unsafe fn tty_default_attributes(tty: *mut tty, bg: Colour, style_ctx: *const tty_style_ctx) {
    let cell = Cell {
        background: bg,
        ..grid_default_cell
    };
    tty_attributes(tty, &cell, style_ctx);
}

/// Asks the terminal for its clipboard (OSC 52), unless a query is waiting.
pub unsafe fn tty_clipboard_query(tty: *mut tty) {
    if (*tty)
        .flags
        .contains(TtyFlags::STARTED)
        && !(*tty)
            .flags
            .contains(TtyFlags::OSC52_QUERY)
    {
        tty_putcode_ss(tty, tty_code_code::TTYC_MS, c"".as_ptr(), c"?".as_ptr());
        (*tty).flags |= TtyFlags::OSC52_QUERY;
        tty_arm_deadline(tty, DeadlineKind::TtyClipboard, TTY_QUERY_TIMEOUT);
    }
}

/// Shows the progress bar on terminals that have one (`Spb`).
pub unsafe fn tty_set_progress_bar(tty: *mut tty, pb: *mut progress_bar) {
    if tty_term_has((*tty).term, tty_code_code::TTYC_SPB) != 0 {
        tty_putcode_ii(
            tty,
            tty_code_code::TTYC_SPB,
            (*pb)
                .state
                .0 as i32,
            (*pb).progress,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::core::CoreState;
    use crate::runtime::identity::IoEpoch;

    struct Fixture {
        core: Box<CoreState>,
        _client: Box<MaybeUninit<client>>,
        tty: Box<tty>,
    }

    impl Fixture {
        unsafe fn new() -> Self {
            let core = Box::new(CoreState::new());
            let handle = core.handle();
            let mut client = Box::<MaybeUninit<client>>::new(MaybeUninit::zeroed());
            let client_ptr = client.as_mut_ptr();
            ptr::addr_of_mut!((*client_ptr).core_handle).write(Some(handle));
            ptr::addr_of_mut!((*client_ptr).name).write(c"tty-deadline-test".as_ptr());
            ptr::addr_of_mut!((*client_ptr).flags).write(0);
            ptr::addr_of_mut!((*client_ptr).discarded).write(0);

            let mut tty = Box::new(super::tty::new());
            tty.client = client_ptr;
            let resource = ResourceId::new(1, 1).expect("test resource identity is nonzero");
            tty.native
                .resource = Some(resource);
            tty.native
                .source = Some(ResourceEpoch::new(resource, IoEpoch::INITIAL));

            Self {
                core,
                _client: client,
                tty,
            }
        }

        fn handle(&self) -> crate::app::core::CoreHandle {
            self.core
                .handle()
        }

        fn owner(&self) -> DeadlineOwner {
            DeadlineOwner::Tty {
                resource: self
                    .tty
                    .native
                    .resource
                    .expect("test TTY has no resource"),
                epoch: self
                    .tty
                    .native
                    .source
                    .expect("test TTY has no source")
                    .epoch(),
            }
        }

        fn tty_ptr(&mut self) -> *mut tty {
            &raw mut *self.tty
        }
    }

    #[test]
    fn callback_rearm_and_cancel_are_immediate() {
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let mut fixture = unsafe { Fixture::new() };
        let owner = fixture.owner();
        let handle = fixture.handle();

        unsafe {
            tty_arm_deadline(fixture.tty_ptr(), DeadlineKind::TtyBlock, std::time::Duration::from_secs(1));
            assert!(handle.is_armed(owner, DeadlineKind::TtyBlock));
            assert!(handle.disarm(owner, DeadlineKind::TtyBlock));

            let revision = handle
                .try_arm(owner, DeadlineKind::TtyBlock, DeadlineDispatchOrder::new(99).unwrap(), Instant::now())
                .unwrap();
            assert!(handle.disarm(owner, DeadlineKind::TtyBlock));
            fixture
                .tty
                .discarded = 300;
            tty_handle_deadline(
                fixture.tty_ptr(),
                DueDeadline {
                    owner,
                    kind: DeadlineKind::TtyBlock,
                    revision,
                },
            );
            assert!(handle.is_armed(owner, DeadlineKind::TtyBlock));

            tty_cancel_deadline(fixture.tty_ptr(), DeadlineKind::TtyBlock);
            assert!(!handle.is_armed(owner, DeadlineKind::TtyBlock));
        }
    }

    #[test]
    fn stop_resume_and_free_retire_each_epoch_owner() {
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let mut fixture = unsafe { Fixture::new() };
        let first_owner = fixture.owner();
        let handle = fixture.handle();

        unsafe {
            fixture
                .tty
                .flags |= TtyFlags::STARTED;
            tty_arm_deadline(fixture.tty_ptr(), DeadlineKind::TtyKey, std::time::Duration::from_secs(1));
            tty_arm_deadline(fixture.tty_ptr(), DeadlineKind::TtyClipboard, std::time::Duration::from_secs(1));
            tty_stop_tty(fixture.tty_ptr());
            assert!(!handle.is_armed(first_owner, DeadlineKind::TtyKey));
            assert!(!handle.is_armed(first_owner, DeadlineKind::TtyClipboard));

            let resource = fixture
                .tty
                .native
                .resource
                .unwrap();
            fixture
                .tty
                .native
                .source = Some(ResourceEpoch::new(
                resource,
                IoEpoch::INITIAL
                    .checked_next()
                    .unwrap(),
            ));
            let resumed_owner = fixture.owner();
            tty_arm_deadline(fixture.tty_ptr(), DeadlineKind::TtyKey, std::time::Duration::from_secs(1));
            assert!(handle.is_armed(resumed_owner, DeadlineKind::TtyKey));
            assert!(!handle.is_armed(first_owner, DeadlineKind::TtyKey));

            tty_free(fixture.tty_ptr());
            assert!(!handle.is_armed(resumed_owner, DeadlineKind::TtyKey));
        }
    }

    #[test]
    #[should_panic(expected = "TTY deadline operation before resource registration")]
    fn arm_before_resource_registration_is_not_silently_discarded() {
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let mut fixture = unsafe { Fixture::new() };
        fixture
            .tty
            .native
            .resource = None;

        unsafe {
            tty_arm_deadline(fixture.tty_ptr(), DeadlineKind::TtyKey, std::time::Duration::from_secs(1));
        }
    }

    #[test]
    fn unknown_cursor_uses_absolute_position_and_zero_width_has_no_last_column() {
        use crate::app::server::tests::message::global_options_guard;
        use crate::config::options::{options_create, options_default, options_free, options_search};
        use crate::environment::{environ_create, environ_free};

        let _guard = global_options_guard();
        unsafe {
            global_options = options_create(None);
            for name in [c"terminal-overrides", c"terminal-features"] {
                options_default(global_options, options_search(name.as_ptr()));
            }
            let mut fixture = Fixture::new();
            let tty = fixture.tty_ptr();
            let terminal = &mut *tty;
            let client = &mut *terminal.client;
            client.environ = environ_create();
            let caps = [
                c"clear=\x1B[H\x1B[2J"
                    .as_ptr()
                    .cast_mut(),
                c"cup=\x1B[%i%p1%d;%p2%dH"
                    .as_ptr()
                    .cast_mut(),
            ];
            (*tty).term = tty_term_create(
                tty,
                c"test"
                    .as_ptr()
                    .cast_mut(),
                caps.as_ptr()
                    .cast_mut(),
                2,
            )
            .expect("test terminal has clear and cup");
            (*tty).cursor_x = None;
            (*tty).cursor_y = None;
            tty_cursor(tty, 3, 4);
            let terminal = &*tty;
            let output = terminal
                .native
                .output_backlog
                .iter()
                .flatten()
                .copied()
                .collect::<Vec<_>>();
            assert_eq!(output, b"\x1B[5;4H");
            assert_eq!(((*tty).cursor_x, (*tty).cursor_y), (Some(3), Some(4)));

            // A known column with an unknown row still moves relatively, as C's
            // UINT_MAX row does: row 0 is "the next line", so C writes CR LF.
            let terminal = &mut *tty;
            terminal
                .native
                .output_backlog
                .clear();
            (*tty).cursor_x = Some(3);
            (*tty).cursor_y = None;
            (*tty).scroll_lower = 23;
            tty_cursor(tty, 0, 0);
            let terminal = &*tty;
            let output = terminal
                .native
                .output_backlog
                .iter()
                .flatten()
                .copied()
                .collect::<Vec<_>>();
            assert_eq!(output, b"\r\n");
            assert_eq!(((*tty).cursor_x, (*tty).cursor_y), (Some(0), Some(0)));

            (*tty).width = 0;
            assert_eq!((*tty).last_column(), None);
            assert_eq!((*tty).last_row(), Some(23));
            let terminal = &mut *tty;
            terminal
                .native
                .output_backlog
                .clear();
            tty_cursor(tty, 0, 0);
            let terminal = &*tty;
            assert!(
                terminal
                    .native
                    .output_backlog
                    .is_empty()
            );

            drop(Box::from_raw((*tty).term));
            let terminal = &*tty;
            let client = &*terminal.client;
            environ_free(client.environ);
            options_free(global_options);
            global_options = ptr::null_mut();
        }
    }

    #[test]
    fn status_lines_cannot_create_rows_beyond_terminal_height() {
        assert_eq!(window_rows(4, 5), 0);
        assert_eq!(window_rows(4, 4), 0);
        assert_eq!(window_rows(4, 2), 2);
    }

    /// Clipping target regions to the part of the window a terminal shows.
    mod clamp {
        use super::*;

        fn context(bigger: bool) -> tty_ctx {
            tty_ctx {
                screen: ptr::null_mut(),
                redraw: None,
                set_client: None,
                callback_data: ptr::null_mut(),
                cell: ptr::null(),
                flags: if bigger {
                    TtyContextFlags::WINDOW_BIGGER
                } else {
                    TtyContextFlags::empty()
                },
                argument: TtyCommandArgument::None,
                cursor_x: 0,
                cursor_y: 0,
                scroll_upper: 0,
                scroll_lower: 0,
                offset_x: 0,
                offset_y: 0,
                window_offset_x: 0,
                window_offset_y: 0,
                width: 0,
                height: 0,
                background: Colour::Default,
                defaults: Cell::ZEROED,
                style: tty_style_ctx {
                    defaults: ptr::null(),
                    palette: ptr::null_mut(),
                    dim: 0,
                    hyperlinks: ptr::null_mut(),
                },
                visible_x: 0,
                visible_y: 0,
                visible_width: 0,
                visible_height: 0,
            }
        }

        /// A bigger window whose columns 10-29 and rows 0-23 show, with the
        /// target region at column `x`.
        fn panned(x: i32) -> tty_ctx {
            let mut ctx = context(true);
            (ctx.window_offset_x, ctx.offset_x) = (x, x);
            (ctx.visible_x, ctx.visible_width) = (10, 20);
            ctx.visible_height = 24;
            ctx
        }

        fn line(ctx: &tty_ctx, px: u32, py: u32, nx: u32) -> Option<[u32; 4]> {
            unsafe { tty_clamp_line(ctx, px, py, nx) }
                .map(|(columns, row)| [columns.skip, columns.start, columns.length, row])
        }

        /// Representative cases, pinned from the C-shaped clamps the rewrite
        /// replaced, which it matched over 90,000 mixes of offsets, positions,
        /// lengths and visible parts before they were deleted.
        #[test]
        fn pinned_clipping() {
            // [skip, start on the terminal, length, row]
            let mut whole = context(false);
            whole.visible_width = 80;
            assert_eq!(line(&whole, 3, 2, 5), Some([0, 3, 5, 2]), "all visible");
            assert_eq!(line(&panned(25), 0, 1, 10), Some([0, 15, 5, 1]), "cut at the end");
            assert_eq!(line(&panned(5), 0, 1, 10), Some([5, 0, 5, 1]), "cut at the start");
            // tmux skips the visible start, not the cells before it.
            assert_eq!(line(&panned(5), 0, 1, 40), Some([10, 0, 20, 1]), "cut at both ends");
            assert_eq!(line(&panned(40), 0, 1, 5), None, "right of what shows");

            // A negative offset: lines compare columns signed, areas unsigned.
            let mut floating = context(false);
            (floating.window_offset_x, floating.offset_x) = (-3, -3);
            (floating.visible_width, floating.visible_height) = (80, 24);
            assert_eq!(line(&floating, 0, 0, 10), Some([3, 0, 7, 0]));
            let (columns, rows) = unsafe { tty_clamp_area(&floating, 0, 0, 10, 2) }.unwrap();
            assert_eq!((columns.start, columns.length), ((-3_i32) as u32, 10));
            assert_eq!((rows.skip, rows.start, rows.length), (0, 0, 2));

            floating.flags = TtyContextFlags::WINDOW_BIGGER;
            assert_eq!(line(&floating, 0, 0, 10), None, "C's unsigned visibility rejects a negative origin");
            assert!(unsafe { tty_clamp_area(&floating, 0, 0, 10, 2) }.is_none());
        }

        #[test]
        fn empty_spans_and_views_draw_nothing() {
            let mut ctx = panned(10);
            assert_eq!(line(&ctx, 0, 0, 0), None);
            assert!(unsafe { tty_clamp_area(&ctx, 0, 0, 10, 0) }.is_none());
            ctx.visible_width = 0;
            assert_eq!(line(&ctx, 0, 0, 10), None);
            assert!(unsafe { tty_clamp_area(&ctx, 0, 0, 10, 2) }.is_none());
        }

        #[test]
        fn pane_margins_keep_signed_offsets_and_c_narrowing() {
            let mut ctx = context(true);
            ctx.offset_x = -3;
            ctx.visible_width = 20;
            ctx.width = 10;
            assert_eq!(pane_margin_bounds(&ctx), (0, 6));

            ctx.offset_x = 30;
            assert_eq!(pane_margin_bounds(&ctx), (20, 20));
        }
    }

    /// Colour selection and output, checked without a terminal: the recorder
    /// stands in for the tty, so the capability names and their arguments are
    /// compared rather than the terminfo-expanded bytes.
    mod colours {
        use super::*;

        /// One thing written to the terminal.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        enum Output {
            Reset,
            Sgr(u32),
            Code(u32),
            Number(u32, i32),
            Rgb(u32, u8, u8, u8),
        }

        struct Recorder {
            cell: Cell,
            outputs: Vec<Output>,
        }

        impl ColourWriter for Recorder {
            fn current(&mut self) -> &mut Cell {
                &mut self.cell
            }
            fn reset(&mut self) {
                self.outputs
                    .push(Output::Reset);
                self.cell = default_cell();
            }
            fn sgr(&mut self, parameter: u32) {
                self.outputs
                    .push(Output::Sgr(parameter));
            }
            fn code(&mut self, code: tty_code_code) {
                self.outputs
                    .push(Output::Code(code.0));
            }
            fn code_number(&mut self, code: tty_code_code, number: i32) {
                self.outputs
                    .push(Output::Number(code.0, number));
            }
            fn code_rgb(&mut self, code: tty_code_code, red: u8, green: u8, blue: u8) {
                self.outputs
                    .push(Output::Rgb(code.0, red, green, blue));
            }
        }

        const FULL: ColourCapabilities = ColourCapabilities {
            count: 256,
            has_256_colours: true,
            has_rgb_colours: true,
            bold_is_not_bright: false,
            setaf: true,
            setab: true,
            setrgbf: true,
            setrgbb: true,
            setulc1: true,
            setulc: true,
            setal_rgb: true,
            ax: true,
        };

        /// The terminal kinds tmux distinguishes, plus odd capability mixes.
        fn capability_sets() -> Vec<ColourCapabilities> {
            vec![
                FULL,
                ColourCapabilities {
                    has_rgb_colours: false,
                    setrgbf: false,
                    ..FULL
                },
                // `colors#256` without the 256 feature flag.
                ColourCapabilities {
                    has_256_colours: false,
                    setulc1: false,
                    ..FULL
                },
                ColourCapabilities {
                    count: 88,
                    has_256_colours: false,
                    has_rgb_colours: false,
                    setulc: false,
                    ..FULL
                },
                ColourCapabilities {
                    count: 16,
                    has_256_colours: false,
                    has_rgb_colours: false,
                    setulc1: false,
                    setulc: false,
                    ax: false,
                    ..FULL
                },
                ColourCapabilities {
                    count: 16,
                    has_256_colours: false,
                    has_rgb_colours: true,
                    setaf: false,
                    setrgbf: false,
                    ..FULL
                },
                ColourCapabilities {
                    count: 8,
                    has_256_colours: false,
                    has_rgb_colours: false,
                    bold_is_not_bright: true,
                    setulc1: false,
                    setulc: false,
                    setal_rgb: false,
                    ax: false,
                    ..FULL
                },
                ColourCapabilities {
                    count: 0,
                    has_256_colours: false,
                    has_rgb_colours: false,
                    bold_is_not_bright: false,
                    setaf: false,
                    setab: false,
                    setrgbf: false,
                    setrgbb: false,
                    setulc1: false,
                    setulc: false,
                    setal_rgb: false,
                    ax: false,
                },
            ]
        }

        /// Every colour encoding: all palette entries, the named colours, the
        /// theme colours, unset and sample RGB values (including exact cube entries).
        fn sample_colours() -> Vec<Colour> {
            let mut colours = vec![Colour::Default, Colour::Terminal, Colour::Unset];
            colours.extend(AnsiColour::ALL.map(Colour::Basic));
            colours.extend(AnsiColour::ALL.map(Colour::Bright));
            colours.extend((0..=255).map(Colour::Palette));
            colours.extend(ThemeColour::ALL.map(Colour::Theme));
            colours.extend(
                [
                    (0, 0, 0),
                    (0xff, 0xff, 0xff),
                    (0x5f, 0x87, 0xaf),
                    (0x80, 0x80, 0x80),
                    (0x12, 0x34, 0x56),
                    (0xee, 0x10, 0x10),
                ]
                .map(|(red, green, blue)| Colour::Rgb(red, green, blue)),
            );
            colours
        }

        fn sample_palette() -> ColourPalette {
            let mut palette = ColourPalette::default();
            for (index, colour) in [
                (1, Colour::Rgb(0xff, 0, 0x80)),
                (4, Colour::Palette(200)),
                (9, Colour::Bright(AnsiColour::Cyan)),
                (15, Colour::Theme(ThemeColour::Red)),
                (100, Colour::Basic(AnsiColour::Black)),
                (231, Colour::Default),
            ] {
                palette.set(index, Some(colour));
            }
            palette
        }

        fn sample_theme_colours() -> [Colour; ThemeColour::COUNT] {
            let mut colours = [Colour::Default; ThemeColour::COUNT];
            colours[ThemeColour::Black.index()] = Colour::Rgb(0x0d, 0x0d, 0x0d);
            colours[ThemeColour::White.index()] = Colour::Basic(AnsiColour::White);
            colours[ThemeColour::Green.index()] = Colour::Palette(154);
            colours[ThemeColour::Red.index()] = Colour::Bright(AnsiColour::Red);
            // Never stored by the client, but must not resolve to itself.
            colours[ThemeColour::Blue.index()] = Colour::Theme(ThemeColour::Cyan);
            colours
        }

        fn default_cell() -> Cell {
            unsafe { grid_default_cell }
        }

        fn cell(fg: Colour, bg: Colour, us: Colour) -> Cell {
            Cell {
                foreground: fg,
                background: bg,
                underline_colour: us,
                ..default_cell()
            }
        }

        /// The terminal states output starts from.
        fn current_cells() -> Vec<Cell> {
            vec![
                default_cell(),
                cell(Colour::Bright(AnsiColour::Red), Colour::Basic(AnsiColour::Blue), Colour::Default),
                cell(Colour::Palette(100), Colour::Default, Colour::Rgb(1, 2, 3)),
                cell(Colour::Rgb(9, 8, 7), Colour::Rgb(1, 1, 1), Colour::Palette(3)),
                cell(
                    Colour::Basic(AnsiColour::Green),
                    Colour::Bright(AnsiColour::White),
                    Colour::Basic(AnsiColour::Black),
                ),
                cell(Colour::Default, Colour::Palette(20), Colour::Default),
                cell(Colour::Palette(100), Colour::Bright(AnsiColour::Yellow), Colour::Default),
            ]
        }

        /// Selection and output for one cell, as `tty_attributes` runs them.
        fn run(
            input: Cell,
            current: Cell,
            palette: Option<&ColourPalette>,
            theme_colours: Option<[Colour; ThemeColour::COUNT]>,
            capabilities: &ColourCapabilities,
        ) -> (Cell, Recorder) {
            let mut selected = input;
            select_foreground(&mut selected, palette, theme_colours, capabilities);
            select_background(&mut selected, palette, theme_colours, capabilities);
            select_underline(&mut selected, palette, theme_colours, capabilities);
            let mut recorder = Recorder {
                cell: current,
                outputs: Vec::new(),
            };
            write_colours(&mut recorder, &selected, capabilities);
            (selected, recorder)
        }

        /// Representative choices, pinned from the integer implementation the
        /// rewrite replaced, which it matched for every colour, capability set,
        /// palette/theme/NO_PALETTE/BRIGHT mix and starting state before that
        /// implementation was deleted (evidence `b1-t3b`).
        #[test]
        fn pinned_colour_choices() {
            use Output::{Number, Reset, Rgb, Sgr};
            const SETAF: u32 = tty_code_code::TTYC_SETAF.0;
            const SETAB: u32 = tty_code_code::TTYC_SETAB.0;
            let caps = capability_sets();
            let (full, no_rgb, sixteen, eight) = (caps[0], caps[1], caps[4], caps[6]);
            let no_setaf = ColourCapabilities {
                setaf: false,
                ..FULL
            };
            let no_setulc1 = ColourCapabilities {
                setulc1: false,
                ..FULL
            };
            let (black, white, red) = (AnsiColour::Black, AnsiColour::White, AnsiColour::Red);
            let default = default_cell();
            let palette = sample_palette();
            let bold = |mut cell: Cell| {
                cell.attributes = CellAttributes::BRIGHT;
                cell
            };
            let fg = |colour| cell(colour, Colour::Default, Colour::Default);

            #[rustfmt::skip]
            let cases: Vec<(&str, ColourCapabilities, Cell, Cell, bool, (Colour, Colour, Colour), Vec<Output>)> = vec![
                ("basic", full, fg(Colour::Basic(red)), default, false,
                 (Colour::Basic(red), Colour::Default, Colour::Default), vec![Number(SETAF, 1)]),
                ("bright as aixterm SGR", full, fg(Colour::Bright(red)), default, false,
                 (Colour::Bright(red), Colour::Default, Colour::Default), vec![Sgr(91)]),
                // Without AX, a default background always costs a reset first.
                ("bright by setaf 8-15", sixteen, fg(Colour::Bright(red)), default, false,
                 (Colour::Bright(red), Colour::Default, Colour::Default),
                 vec![Reset, Number(SETAF, 9)]),
                ("bright as bold on 8 colours", eight, fg(Colour::Bright(red)), default, false,
                 (Colour::Basic(red), Colour::Default, Colour::Default),
                 vec![Reset, Number(SETAF, 1)]),
                ("palette to bright", sixteen, fg(Colour::Palette(196)), default, false,
                 (Colour::Bright(red), Colour::Default, Colour::Default),
                 vec![Reset, Number(SETAF, 9)]),
                ("black on black flips", eight,
                 cell(Colour::Palette(8), Colour::Basic(black), Colour::Default), default, false,
                 (Colour::Basic(white), Colour::Basic(black), Colour::Default),
                 vec![Number(SETAF, 7), Number(SETAB, 0)]),
                ("rgb", full, fg(Colour::Rgb(0x12, 0x34, 0x56)), default, false,
                 (Colour::Rgb(0x12, 0x34, 0x56), Colour::Default, Colour::Default),
                 vec![Rgb(tty_code_code::TTYC_SETRGBF.0, 0x12, 0x34, 0x56)]),
                ("rgb to palette", no_rgb, fg(Colour::Rgb(0x5f, 0x87, 0xaf)), default, false,
                 (Colour::Palette(67), Colour::Default, Colour::Default), vec![Number(SETAF, 67)]),
                ("palette foreground by setab", no_setaf, fg(Colour::Palette(200)), default, false,
                 (Colour::Palette(200), Colour::Default, Colour::Default), vec![Number(SETAB, 200)]),
                ("default by SGR 39", full,
                 cell(Colour::Default, Colour::Basic(AnsiColour::Blue), Colour::Default),
                 cell(Colour::Bright(red), Colour::Basic(AnsiColour::Blue), Colour::Default), false,
                 (Colour::Default, Colour::Basic(AnsiColour::Blue), Colour::Default), vec![Sgr(39)]),
                ("default by reset", eight,
                 cell(Colour::Default, Colour::Basic(AnsiColour::Blue), Colour::Default),
                 cell(Colour::Bright(red), Colour::Basic(AnsiColour::Blue), Colour::Default), false,
                 (Colour::Default, Colour::Basic(AnsiColour::Blue), Colour::Default),
                 vec![Reset, Number(SETAB, 4)]),
                ("high foreground over low background resets", full,
                 cell(Colour::Basic(red), Colour::Bright(AnsiColour::Yellow), Colour::Default),
                 cell(Colour::Palette(100), Colour::Bright(AnsiColour::Yellow), Colour::Default), false,
                 (Colour::Basic(red), Colour::Bright(AnsiColour::Yellow), Colour::Default),
                 vec![Reset, Number(SETAF, 1), Sgr(103)]),
                ("underline by index", full, cell(Colour::Default, Colour::Default, Colour::Palette(5)),
                 default, false, (Colour::Default, Colour::Default, Colour::Palette(5)),
                 vec![Number(tty_code_code::TTYC_SETULC1.0, 5)]),
                ("underline as RGB", no_setulc1,
                 cell(Colour::Default, Colour::Default, Colour::Bright(red)), default, false,
                 (Colour::Default, Colour::Default, Colour::Rgb(0xff, 0, 0)),
                 vec![Number(tty_code_code::TTYC_SETULC.0, 0xff0000)]),
                ("underline off", full, default,
                 cell(Colour::Default, Colour::Default, Colour::Rgb(1, 2, 3)), false,
                 (Colour::Default, Colour::Default, Colour::Default),
                 vec![Output::Code(tty_code_code::TTYC_OL.0)]),
                ("bold looks up the bright entry", full, bold(fg(Colour::Basic(red))), default, true,
                 (Colour::Bright(AnsiColour::Cyan), Colour::Default, Colour::Default), vec![Sgr(96)]),
            ];

            for (name, capabilities, input, current, with_palette, selected, outputs) in cases {
                let palette = with_palette.then_some(&palette);
                let (cell, recorder) = run(input, current, palette, None, &capabilities);
                assert_eq!((cell.foreground, cell.background, cell.underline_colour), selected, "{name}");
                assert_eq!(recorder.outputs, outputs, "{name}");
            }

            // An unused palette entry keeps the basic colour; NO_PALETTE skips it.
            let nobr = ColourCapabilities {
                bold_is_not_bright: true,
                ..FULL
            };
            let (cell, _) = run(bold(fg(Colour::Basic(red))), default, Some(&palette), None, &nobr);
            assert_eq!(cell.foreground, Colour::Rgb(0xff, 0, 0x80));
            let mut unpaletted = bold(fg(Colour::Basic(red)));
            unpaletted.flags = CellFlags::NO_PALETTE;
            let (cell, _) = run(unpaletted, default, Some(&palette), None, &full);
            assert_eq!(cell.foreground, Colour::Basic(red));

            // Theme colours resolve through the client, or to default without one.
            let theme = fg(Colour::Theme(ThemeColour::Green));
            let (cell, recorder) = run(theme, default, None, Some(sample_theme_colours()), &full);
            assert_eq!((cell.foreground, recorder.outputs), (Colour::Palette(154), vec![Number(SETAF, 154)]));
            let (cell, recorder) = run(theme, default, None, None, &full);
            assert_eq!((cell.foreground, recorder.outputs), (Colour::Default, vec![]));
            let blue = fg(Colour::Theme(ThemeColour::Blue));
            let (cell, _) = run(blue, default, None, Some(sample_theme_colours()), &full);
            assert_eq!(cell.foreground, Colour::Default, "a theme colour never resolves to another");
        }

        /// Every colour through every capability set: selection leaves nothing
        /// the terminal cannot show, and output never meets an unresolved colour.
        #[test]
        fn every_colour_fits_every_terminal() {
            let palette = sample_palette();
            let themes = sample_theme_colours();
            for capabilities in capability_sets() {
                for colour in sample_colours() {
                    for current in current_cells() {
                        for input in [
                            cell(colour, Colour::Default, Colour::Default),
                            cell(Colour::Default, colour, Colour::Default),
                            cell(Colour::Default, Colour::Default, colour),
                        ] {
                            let (selected, _) = run(input, current, Some(&palette), Some(themes), &capabilities);
                            let case = || format!("{colour:?} with {capabilities:?}");
                            for chosen in [selected.foreground, selected.background, selected.underline_colour] {
                                assert!(!matches!(chosen, Colour::Theme(_) | Colour::Unset), "{}", case());
                            }
                            for chosen in [selected.foreground, selected.background] {
                                let fits = match chosen {
                                    Colour::Rgb(..) => capabilities.has_rgb_colours,
                                    Colour::Palette(_) => capabilities.count >= 256,
                                    Colour::Bright(_) => capabilities.count >= 16,
                                    _ => true,
                                };
                                assert!(fits, "{chosen:?}: {}", case());
                            }
                        }
                    }
                }
            }
        }

        /// tmux draws its -1 exactly as the default colour (8) and records 8 as
        /// the terminal's colour, in every position and on every terminal.
        #[test]
        fn unset_draws_and_caches_as_default() {
            let palette = sample_palette();
            let themes = sample_theme_colours();
            for capabilities in capability_sets() {
                for current in current_cells() {
                    for position in 0..3 {
                        let with = |colour: Colour| {
                            let mut colours = [Colour::Default; 3];
                            colours[position] = colour;
                            let input = cell(colours[0], colours[1], colours[2]);
                            run(input, current, Some(&palette), Some(themes), &capabilities)
                        };
                        let colours = |cell: &Cell| (cell.foreground, cell.background, cell.underline_colour);
                        let (unset_selected, unset_output) = with(Colour::Unset);
                        let (default_selected, default_output) = with(Colour::Default);
                        let case =
                            format!("position {position} from {:?} with {capabilities:?}", colours(&current));
                        assert_eq!(colours(&unset_selected), colours(&default_selected), "{case}");
                        assert_eq!(unset_output.outputs, default_output.outputs, "{case}");
                        assert_eq!(colours(&unset_output.cell), colours(&default_output.cell), "{case}");
                    }
                }
            }
        }
    }
}
