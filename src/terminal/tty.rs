use crate::app::server::clients as server_clients;
pub use crate::app::server_client::{client, client_theme, mouse_event};
use std::collections::VecDeque;
use std::ffi::CStr;
use std::mem::MaybeUninit;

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
use crate::format::{format_create_no_jobs, format_defaults, format_free};
pub use crate::mux::session::{options, session};
pub use crate::mux::window::{
    colour_palette, visible_range, visible_ranges, window, window_pane, winlink,
};
use crate::platform::libc_bindings::__b64_ntop;
use crate::runtime::deadline::{DeadlineDispatchOrder, DeadlineKind, DeadlineOwner, DueDeadline};
use crate::runtime::flow::{ResourceEpoch, ResourceFlowProducer, TransportProgress};
use crate::runtime::identity::ResourceId;
use crate::runtime::io::{IoTaskKind, QuiesceIntent, TaskMetadata};
pub use crate::terminal::grid::{grid_cell, utf8_data};
use crate::terminal::grid::{grid_cells_equal, grid_default_cell};
use crate::terminal::screen::screen_mode_to_string;
pub use crate::terminal::screen::{hyperlinks, progress_bar, screen, screen_cursor_style};
use crate::terminal::style::style_add;
pub use crate::terminal::style::{format_tree, style};
use crate::terminal::tty_acs::{tty_acs_get, tty_acs_needed, tty_acs_reverse_get};
use crate::terminal::tty_draw::tty_draw_line;
use crate::terminal::tty_driver::{
    RestorePlan, TtyOutputChunk, TtyOutputSender, TtyRestore, TtyTransport, set_nonblocking,
    tty_output_channel,
};
use crate::terminal::tty_features::tty_apply_features;
use crate::terminal::tty_keys::{tty_keys_build, tty_keys_free, tty_keys_next};
use crate::terminal::tty_term::{
    tty_term_apply_overrides, tty_term_create, tty_term_flag, tty_term_free, tty_term_has,
    tty_term_number, tty_term_string, tty_term_string_i, tty_term_string_ii, tty_term_string_iii,
    tty_term_string_s, tty_term_string_ss,
};
use crate::ui::status::status_line_size;

pub use crate::command::cmd_queue::cmdq_item;
pub use crate::terminal::tty_keys::tty_key;
pub use crate::terminal::tty_term::tty_code;
use crate::terminal::tty_term::tty_code_type;

unsafe extern "C" {
    unsafe fn xmalloc(_: size_t) -> *mut ::core::ffi::c_void;
    unsafe fn xsnprintf(
        _: *mut ::core::ffi::c_char,
        _: size_t,
        _: *const ::core::ffi::c_char,
        ...
    ) -> ::core::ffi::c_int;
    static mut global_options: *mut options;
    unsafe fn setblocking(_: ::core::ffi::c_int, _: ::core::ffi::c_int);
    unsafe fn options_get_string(
        _: *mut options,
        _: *const ::core::ffi::c_char,
    ) -> *const ::core::ffi::c_char;
    unsafe fn options_get_number(
        _: *mut options,
        _: *const ::core::ffi::c_char,
    ) -> ::core::ffi::c_longlong;
    unsafe fn colour_find_rgb(_: u_char, _: u_char, _: u_char) -> ::core::ffi::c_int;
    unsafe fn colour_split_rgb(
        _: ::core::ffi::c_int,
        _: *mut u_char,
        _: *mut u_char,
        _: *mut u_char,
    );
    unsafe fn colour_force_rgb(_: ::core::ffi::c_int) -> ::core::ffi::c_int;
    unsafe fn colour_dim(_: ::core::ffi::c_int, _: u_int) -> ::core::ffi::c_int;
    unsafe fn colour_256to16(_: ::core::ffi::c_int) -> ::core::ffi::c_int;
    unsafe fn colour_palette_get(
        _: *mut colour_palette,
        _: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    unsafe fn utf8_set(_: *mut utf8_data, _: u_char);
    unsafe fn log_get_level() -> ::core::ffi::c_int;
    unsafe fn log_debug(_: *const ::core::ffi::c_char, ...);
    unsafe fn fatal(_: *const ::core::ffi::c_char, ...) -> !;
    unsafe fn fatalx(_: *const ::core::ffi::c_char, ...) -> !;
    unsafe fn hyperlinks_get(
        _: *mut hyperlinks,
        _: u_int,
        _: *mut *const ::core::ffi::c_char,
        _: *mut *const ::core::ffi::c_char,
        _: *mut *const ::core::ffi::c_char,
    ) -> ::core::ffi::c_int;
}
pub use crate::platform::libc_bindings::{
    F_SETFD, FD_CLOEXEC, O_CREAT, O_TRUNC, O_WRONLY, TIOCGWINSZ, UINT_MAX, size_t, time_t, u_char,
    u_int, u_short, uint64_t, winsize,
};
use crate::platform::libc_bindings::{
    abs, fcntl, free, getpid, ioctl, isatty, memcpy, memset, open, strcmp, strlen, strncmp, time,
    write,
};
#[repr(C)]
pub struct tty {
    pub client: *mut client,
    pub last_requests: time_t,
    pub sx: u_int,
    pub sy: u_int,
    pub xpixel: u_int,
    pub ypixel: u_int,
    pub cx: u_int,
    pub cy: u_int,
    pub cstyle: screen_cursor_style,
    pub ccolour: ::core::ffi::c_int,
    pub oflag: ::core::ffi::c_int,
    pub oox: u_int,
    pub ooy: u_int,
    pub osx: u_int,
    pub osy: u_int,
    pub mode: ::core::ffi::c_int,
    pub fg: ::core::ffi::c_int,
    pub bg: ::core::ffi::c_int,
    pub rlower: u_int,
    pub rupper: u_int,
    pub rleft: u_int,
    pub rright: u_int,
    pub discarded: size_t,
    // Native fields stay behind OpaqueBox: `tty` is embedded in `client`, which
    // generated extern declarations still reference by pointer.
    pub tio: OpaqueBox<Option<Termios>>,
    pub r: visible_ranges,
    pub cell: grid_cell,
    pub last_cell: grid_cell,
    pub flags: ::core::ffi::c_int,
    pub term: *mut tty_term,
    pub mouse_last_x: u_int,
    pub mouse_last_y: u_int,
    pub mouse_last_b: u_int,
    pub mouse_drag_flag: ::core::ffi::c_int,
    pub mouse_drag_x: u_int,
    pub mouse_drag_y: u_int,
    pub mouse_scrolling_flag: ::core::ffi::c_int,
    pub mouse_slider_mpos: ::core::ffi::c_int,
    pub mouse_last_pane: ::core::ffi::c_int,
    pub mouse_drag_update: Option<unsafe extern "C" fn(*mut client, *mut mouse_event) -> ()>,
    pub mouse_drag_release: Option<unsafe extern "C" fn(*mut client, *mut mouse_event) -> ()>,
    pub key_tree: *mut tty_key,
    pub input: OpaqueBox<Vec<u8>>,
    pub native: OpaqueBox<TtyNative>,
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
        let backlog_bytes: usize = self.output_backlog.iter().map(Vec::len).sum();
        if backlog_bytes != self.output_backlog_bytes {
            census.fault("TTY backlog bytes disagree with the backlog itself");
        }
        census.add_payload(
            backlog_bytes,
            self.output_backlog.iter().map(Vec::capacity).sum(),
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
        census.add_payload(tty.input.len(), tty.input.capacity());
        tty.native.census(census);
    }
    census.cover(crate::runtime::census::OwnerFamily::Tty);
}

impl tty {
    pub(crate) fn new() -> Self {
        let mut value = MaybeUninit::<Self>::zeroed();
        unsafe {
            let pointer = value.as_mut_ptr();
            std::ptr::addr_of_mut!((*pointer).input).write(OpaqueBox::new(Vec::new()));
            std::ptr::addr_of_mut!((*pointer).tio).write(OpaqueBox::new(None));
            std::ptr::addr_of_mut!((*pointer).native).write(OpaqueBox::new(TtyNative::new()));
            (*pointer).sx = 80;
            (*pointer).sy = 24;
            (*pointer).cstyle = screen_cursor_style::SCREEN_CURSOR_DEFAULT;
            (*pointer).ccolour = -1;
            (*pointer).bg = -1;
            (*pointer).fg = -1;
            (*pointer).mouse_last_pane = -1;
            value.assume_init()
        }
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
    (*(*tty).client)
        .core_handle
        .expect("TTY client missing core handle")
}

/// Builds the owner for the TTY's current registered resource epoch.
///
/// # Safety
///
/// The TTY must have completed resource registration. All production arm and
/// disarm paths run after `server_client_open` installs the resource and epoch.
unsafe fn tty_deadline_owner(tty: *mut tty) -> DeadlineOwner {
    let resource = (*(*tty).native)
        .resource
        .expect("TTY deadline operation before resource registration");
    let source = (*(*tty).native)
        .source
        .expect("TTY deadline operation before epoch registration");
    DeadlineOwner::Tty {
        resource,
        epoch: source.epoch(),
    }
}

/// Returns one rank allocated once and retained across disarm and epoch changes.
///
/// # Safety
///
/// The TTY client and its role-local core must still be alive, and this call
/// must not overlap another access to the role's deadline table.
unsafe fn tty_deadline_order(
    tty: *mut tty,
    core: crate::app::core::CoreHandle,
    kind: DeadlineKind,
) -> DeadlineDispatchOrder {
    let orders = if let Some(orders) = (*(*tty).native).deadline_orders {
        orders
    } else {
        let orders = [(); 4].map(|()| {
            core.allocate_deadline_order().unwrap_or_else(|_| {
                fatal(b"TTY deadline order allocation failed\0".as_ptr().cast())
            })
        });
        (*(*tty).native).deadline_orders = Some(orders);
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
    let (Some(resource), Some(source)) = ((*(*tty).native).resource, (*(*tty).native).source)
    else {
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
pub(crate) unsafe fn tty_arm_deadline(
    tty: *mut tty,
    kind: DeadlineKind,
    delay: std::time::Duration,
) {
    let core = tty_core(tty);
    let owner = tty_deadline_owner(tty);
    let order = tty_deadline_order(tty, core, kind);
    core.try_arm(owner, kind, order, Instant::now() + delay)
        .unwrap_or_else(|_| fatal(b"TTY deadline registration failed\0".as_ptr().cast()));
}

/// Disarms one TTY deadline without retiring the remaining owner deadlines.
///
/// # Safety
///
/// The invariants from [`tty_arm_deadline`] apply.
pub(crate) unsafe fn tty_cancel_deadline(tty: *mut tty, kind: DeadlineKind) {
    let core = tty_core(tty);
    core.disarm(tty_deadline_owner(tty), kind);
}

pub(crate) unsafe fn tty_handle_deadline(tty: *mut tty, due: DueDeadline) {
    match due.kind {
        DeadlineKind::TtyKey => {
            (*(*tty).native).key_expired = true;
            while tty_keys_next(tty) != 0 {}
            (*(*tty).native).key_expired = false;
        }
        DeadlineKind::TtyStart => tty_start_timer_callback(0, 0, tty.cast()),
        DeadlineKind::TtyClipboard => tty_clipboard_query_callback(0, 0, tty.cast()),
        DeadlineKind::TtyBlock => tty_timer_callback(0, 0, tty.cast()),
        _ => unreachable!("non-TTY deadline dispatched to TTY owner"),
    }
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct tty_term {
    pub name: *mut ::core::ffi::c_char,
    pub tty: *mut tty,
    pub applied_features: ::core::ffi::c_int,
    pub acs: [[::core::ffi::c_char; 2]; 256],
    pub codes: *mut tty_code,
    pub flags: ::core::ffi::c_int,
    pub entry: C2Rust_Unnamed_34,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_34 {
    pub le_next: *mut tty_term,
    pub le_prev: *mut *mut tty_term,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct tty_ctx {
    pub s: *mut screen,
    pub redraw_cb: tty_ctx_redraw_cb,
    pub set_client_cb: tty_ctx_set_client_cb,
    pub arg: *mut ::core::ffi::c_void,
    pub cell: *const grid_cell,
    pub flags: ::core::ffi::c_int,
    pub c2rust_unnamed: C2Rust_Unnamed_35,
    pub ocx: u_int,
    pub ocy: u_int,
    pub orupper: u_int,
    pub orlower: u_int,
    pub xoff: ::core::ffi::c_int,
    pub yoff: ::core::ffi::c_int,
    pub rxoff: ::core::ffi::c_int,
    pub ryoff: ::core::ffi::c_int,
    pub sx: u_int,
    pub sy: u_int,
    pub bg: u_int,
    pub defaults: grid_cell,
    pub style_ctx: tty_style_ctx,
    pub wox: u_int,
    pub woy: u_int,
    pub wsx: u_int,
    pub wsy: u_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct tty_style_ctx {
    pub defaults: *const grid_cell,
    pub palette: *mut colour_palette,
    pub dim: u_int,
    pub hyperlinks: *mut hyperlinks,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub union C2Rust_Unnamed_35 {
    pub n: u_int,
    pub data: C2Rust_Unnamed_37,
    pub sel: C2Rust_Unnamed_36,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_36 {
    pub clip: *const ::core::ffi::c_char,
    pub data: *const ::core::ffi::c_char,
    pub size: size_t,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_37 {
    pub data: *const ::core::ffi::c_char,
    pub size: size_t,
}
pub type tty_ctx_set_client_cb =
    Option<unsafe extern "C" fn(*mut tty_ctx, *mut client) -> ::core::ffi::c_int>;
pub type tty_ctx_redraw_cb = Option<unsafe extern "C" fn(*const tty_ctx) -> ()>;
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct tty_code_code(pub ::core::ffi::c_uint);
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
pub const EV_READ: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const EV_WRITE: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const EV_PERSIST: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const MODE_CURSOR: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const MODE_MOUSE_STANDARD: ::core::ffi::c_int = 0x20 as ::core::ffi::c_int;
pub const MODE_MOUSE_BUTTON: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const MODE_CURSOR_BLINKING: ::core::ffi::c_int = 0x80 as ::core::ffi::c_int;
pub const MODE_MOUSE_ALL: ::core::ffi::c_int = 0x1000 as ::core::ffi::c_int;
pub const MODE_CURSOR_VERY_VISIBLE: ::core::ffi::c_int = 0x10000 as ::core::ffi::c_int;
pub const MODE_CURSOR_BLINKING_SET: ::core::ffi::c_int = 0x20000 as ::core::ffi::c_int;
pub const ALL_MODES: ::core::ffi::c_int = 0xffffff as ::core::ffi::c_int;
pub const ALL_MOUSE_MODES: ::core::ffi::c_int =
    MODE_MOUSE_STANDARD | MODE_MOUSE_BUTTON | MODE_MOUSE_ALL;
pub const CURSOR_MODES: ::core::ffi::c_int =
    MODE_CURSOR | MODE_CURSOR_BLINKING | MODE_CURSOR_VERY_VISIBLE;
pub const UTF8_SIZE: ::core::ffi::c_int = 32 as ::core::ffi::c_int;
pub const COLOUR_FLAG_256: ::core::ffi::c_int = 0x1000000 as ::core::ffi::c_int;
pub const COLOUR_FLAG_RGB: ::core::ffi::c_int = 0x2000000 as ::core::ffi::c_int;
pub const COLOUR_FLAG_THEME: ::core::ffi::c_int = 0x4000000 as ::core::ffi::c_int;
pub const COLOUR_THEME_COUNT: ::core::ffi::c_int = 10 as ::core::ffi::c_int;
pub const GRID_ATTR_BRIGHT: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const GRID_ATTR_DIM: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const GRID_ATTR_UNDERSCORE: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const GRID_ATTR_BLINK: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const GRID_ATTR_REVERSE: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const GRID_ATTR_HIDDEN: ::core::ffi::c_int = 0x20 as ::core::ffi::c_int;
pub const GRID_ATTR_ITALICS: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const GRID_ATTR_CHARSET: ::core::ffi::c_int = 0x80 as ::core::ffi::c_int;
pub const GRID_ATTR_STRIKETHROUGH: ::core::ffi::c_int = 0x100 as ::core::ffi::c_int;
pub const GRID_ATTR_UNDERSCORE_2: ::core::ffi::c_int = 0x200 as ::core::ffi::c_int;
pub const GRID_ATTR_UNDERSCORE_3: ::core::ffi::c_int = 0x400 as ::core::ffi::c_int;
pub const GRID_ATTR_UNDERSCORE_4: ::core::ffi::c_int = 0x800 as ::core::ffi::c_int;
pub const GRID_ATTR_UNDERSCORE_5: ::core::ffi::c_int = 0x1000 as ::core::ffi::c_int;
pub const GRID_ATTR_OVERLINE: ::core::ffi::c_int = 0x2000 as ::core::ffi::c_int;
pub const GRID_ATTR_ALL_UNDERSCORE: ::core::ffi::c_int = GRID_ATTR_UNDERSCORE
    | GRID_ATTR_UNDERSCORE_2
    | GRID_ATTR_UNDERSCORE_3
    | GRID_ATTR_UNDERSCORE_4
    | GRID_ATTR_UNDERSCORE_5;
pub const GRID_FLAG_PADDING: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const GRID_FLAG_NOPALETTE: ::core::ffi::c_int = 0x20 as ::core::ffi::c_int;
pub const GRID_FLAG_TAB: ::core::ffi::c_int = 0x80 as ::core::ffi::c_int;
pub const PANE_STYLECHANGED: ::core::ffi::c_int = 0x1000 as ::core::ffi::c_int;
pub const TERM_256COLOURS: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const TERM_NOAM: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const TERM_DECSLRM: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const TERM_DECFRA: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const TERM_RGBCOLOURS: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const TERM_VT100LIKE: ::core::ffi::c_int = 0x20 as ::core::ffi::c_int;
pub const TTY_NOCURSOR: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const TTY_FREEZE: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const TTY_TIMER: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const TTY_NOBLOCK: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const TTY_STARTED: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const TTY_OPENED: ::core::ffi::c_int = 0x20 as ::core::ffi::c_int;
pub const TTY_OSC52QUERY: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const TTY_BLOCK: ::core::ffi::c_int = 0x80 as ::core::ffi::c_int;
pub const TTY_HAVEDA: ::core::ffi::c_int = 0x100 as ::core::ffi::c_int;
pub const TTY_HAVEXDA: ::core::ffi::c_int = 0x200 as ::core::ffi::c_int;
pub const TTY_SYNCING: ::core::ffi::c_int = 0x400 as ::core::ffi::c_int;
pub const TTY_HAVEDA2: ::core::ffi::c_int = 0x800 as ::core::ffi::c_int;
pub const TTY_WINSIZEQUERY: ::core::ffi::c_int = 0x1000 as ::core::ffi::c_int;
pub const TTY_WAITFG: ::core::ffi::c_int = 0x2000 as ::core::ffi::c_int;
pub const TTY_WAITBG: ::core::ffi::c_int = 0x4000 as ::core::ffi::c_int;
pub const TTY_HAVESYNC: ::core::ffi::c_int = 0x10000 as ::core::ffi::c_int;
pub const TTY_ALL_REQUEST_FLAGS: ::core::ffi::c_int =
    TTY_HAVEDA | TTY_HAVEDA2 | TTY_HAVEXDA | TTY_HAVESYNC;
pub const TTY_CTX_WRAPPED: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const TTY_CTX_INVISIBLE_PANES: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const TTY_CTX_WINDOW_BIGGER: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const TTY_CTX_SYNC: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const TTY_CTX_OVERLAY_SYNC: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const TTY_CTX_CELL_INVALIDATE: ::core::ffi::c_int = 0x20 as ::core::ffi::c_int;
pub const TTY_CTX_PANE_OBSCURED: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const CLIENT_TERMINAL: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const CLIENT_REDRAWWINDOW: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const CLIENT_REDRAWSTATUS: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const CLIENT_SUSPENDED: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const CLIENT_REDRAWBORDERS: ::core::ffi::c_int = 0x400 as ::core::ffi::c_int;
pub const CLIENT_UTF8: ::core::ffi::c_int = 0x10000 as ::core::ffi::c_int;
pub const CLIENT_REDRAWSTATUSALWAYS: ::core::ffi::c_int = 0x1000000 as ::core::ffi::c_int;
pub const CLIENT_REDRAWOVERLAY: ::core::ffi::c_int = 0x2000000 as ::core::ffi::c_int;
pub const CLIENT_REDRAWMENU: ::core::ffi::c_int = 0x20000000 as ::core::ffi::c_int;
pub const CLIENT_ALLREDRAWFLAGS: ::core::ffi::c_int = CLIENT_REDRAWWINDOW
    | CLIENT_REDRAWSTATUS
    | CLIENT_REDRAWSTATUSALWAYS
    | CLIENT_REDRAWBORDERS
    | CLIENT_REDRAWOVERLAY
    | CLIENT_REDRAWMENU;
pub const FORMAT_NOJOBS: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const FORMAT_PANE: ::core::ffi::c_uint = 0x80000000 as ::core::ffi::c_uint;
static mut tty_log_fd: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
pub const TTY_BLOCK_INTERVAL: ::core::ffi::c_int = 100000 as ::core::ffi::c_int;
pub const TTY_QUERY_TIMEOUT: ::core::ffi::c_int = 5 as ::core::ffi::c_int;
pub const TTY_REQUEST_LIMIT: ::core::ffi::c_int = 30 as ::core::ffi::c_int;
static mut tty_default_style_ctx: tty_style_ctx = tty_style_ctx {
    defaults: &raw const grid_default_cell,
    palette: ::core::ptr::null_mut::<colour_palette>(),
    dim: 0 as u_int,
    hyperlinks: ::core::ptr::null_mut::<hyperlinks>(),
};
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_create_log() {
    let mut name: [::core::ffi::c_char; 64] = [0; 64];
    xsnprintf(
        &raw mut name as *mut ::core::ffi::c_char,
        ::core::mem::size_of::<[::core::ffi::c_char; 64]>(),
        b"tmux-out-%ld.log\0".as_ptr() as *const ::core::ffi::c_char,
        getpid() as ::core::ffi::c_long,
    );
    tty_log_fd = open(
        &raw mut name as *mut ::core::ffi::c_char,
        O_WRONLY | O_CREAT | O_TRUNC,
        0o644 as ::core::ffi::c_int,
    );
    if tty_log_fd != -1 as ::core::ffi::c_int
        && fcntl(tty_log_fd, F_SETFD, FD_CLOEXEC) == -1 as ::core::ffi::c_int
    {
        fatal(b"fcntl failed\0".as_ptr() as *const ::core::ffi::c_char);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_init(mut tty: *mut tty, mut c: *mut client) -> ::core::ffi::c_int {
    if isatty((*c).fd) == 0 {
        return -1 as ::core::ffi::c_int;
    }
    (*tty).client = c as *mut client;
    (*tty).cstyle = screen_cursor_style::SCREEN_CURSOR_DEFAULT;
    (*tty).ccolour = -1 as ::core::ffi::c_int;
    (*tty).bg = -1 as ::core::ffi::c_int;
    (*tty).fg = (*tty).bg;
    (*tty).mouse_last_pane = -1 as ::core::ffi::c_int;
    let fd = BorrowedFd::borrow_raw((*c).fd);
    let Ok(termios) = nix_tcgetattr(fd) else {
        return -1 as ::core::ffi::c_int;
    };
    *(*tty).tio = Some(termios);
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_resize(mut tty: *mut tty) {
    let mut c: *mut client = (*tty).client;
    let mut ws: winsize = winsize {
        ws_row: 0,
        ws_col: 0,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    let mut sx: u_int = 0;
    let mut sy: u_int = 0;
    let mut xpixel: u_int = 0;
    let mut ypixel: u_int = 0;
    if ioctl((*c).fd, TIOCGWINSZ as ::core::ffi::c_ulong, &raw mut ws) != -1 as ::core::ffi::c_int {
        sx = ws.ws_col as u_int;
        if sx == 0 as u_int {
            sx = 80 as u_int;
            xpixel = 0 as u_int;
        } else {
            xpixel = (ws.ws_xpixel as u_int).wrapping_div(sx);
        }
        sy = ws.ws_row as u_int;
        if sy == 0 as u_int {
            sy = 24 as u_int;
            ypixel = 0 as u_int;
        } else {
            ypixel = (ws.ws_ypixel as u_int).wrapping_div(sy);
        }
        if (xpixel == 0 as u_int || ypixel == 0 as u_int)
            && (*tty).flags & TTY_OPENED != 0
            && (*tty).flags & TTY_WINSIZEQUERY == 0
            && (*(*tty).term).flags & TERM_VT100LIKE != 0
        {
            tty_puts(
                tty,
                b"\x1B[18t\x1B[14t\0".as_ptr() as *const ::core::ffi::c_char,
            );
            (*tty).flags |= TTY_WINSIZEQUERY;
        }
    } else {
        sx = 80 as u_int;
        sy = 24 as u_int;
        xpixel = 0 as u_int;
        ypixel = 0 as u_int;
    }
    log_debug(
        b"%s: %s now %ux%u (%ux%u)\0".as_ptr() as *const ::core::ffi::c_char,
        b"tty_resize\0".as_ptr() as *const ::core::ffi::c_char,
        (*c).name,
        sx,
        sy,
        xpixel,
        ypixel,
    );
    tty_set_size(tty, sx, sy, xpixel, ypixel);
    tty_invalidate(tty);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_set_size(
    mut tty: *mut tty,
    mut sx: u_int,
    mut sy: u_int,
    mut xpixel: u_int,
    mut ypixel: u_int,
) {
    (*tty).sx = sx;
    (*tty).sy = sy;
    (*tty).xpixel = xpixel;
    (*tty).ypixel = ypixel;
}
unsafe extern "C" fn tty_timer_callback(
    _fd: ::core::ffi::c_int,
    _events: ::core::ffi::c_short,
    mut data: *mut ::core::ffi::c_void,
) {
    let mut tty: *mut tty = data as *mut tty;
    let mut c: *mut client = (*tty).client;
    log_debug(
        b"%s: %zu discarded\0".as_ptr() as *const ::core::ffi::c_char,
        (*c).name,
        (*tty).discarded,
    );
    (*c).flags |= CLIENT_ALLREDRAWFLAGS as uint64_t;
    (*c).discarded = (*c).discarded.wrapping_add((*tty).discarded);
    if (*tty).discarded
        < (1 as u_int).wrapping_add((*tty).sx.wrapping_mul((*tty).sy).wrapping_div(8 as u_int))
            as size_t
    {
        (*tty).flags &= !TTY_BLOCK;
        tty_invalidate(tty);
        return;
    }
    (*tty).discarded = 0 as size_t;
    tty_arm_deadline(
        tty,
        DeadlineKind::TtyBlock,
        std::time::Duration::from_micros(TTY_BLOCK_INTERVAL as u64),
    );
}
pub(crate) unsafe fn tty_block_maybe(mut tty: *mut tty) -> ::core::ffi::c_int {
    let mut c: *mut client = (*tty).client;
    let size = tty_output_len(tty);
    if size == 0 as size_t {
        (*tty).flags &= !TTY_NOBLOCK;
    } else if (*tty).flags & TTY_NOBLOCK != 0 {
        return 0 as ::core::ffi::c_int;
    }
    if size
        < (1 as u_int).wrapping_add((*tty).sx.wrapping_mul((*tty).sy).wrapping_mul(8 as u_int))
            as size_t
    {
        return 0 as ::core::ffi::c_int;
    }
    if (*tty).flags & TTY_BLOCK != 0 {
        return 1 as ::core::ffi::c_int;
    }
    (*tty).flags |= TTY_BLOCK;
    log_debug(
        b"%s: can't keep up, %zu discarded\0".as_ptr() as *const ::core::ffi::c_char,
        (*c).name,
        size,
    );
    let submitted = (*(*tty).native)
        .progress
        .as_ref()
        .map_or(0, |progress| progress.discard_submitted().bytes);
    let owner = (*(*tty).native).output_backlog_bytes;
    (*(*tty).native).output_backlog.clear();
    (*(*tty).native).output_backlog_bytes = 0;
    (*c).discarded = (*c).discarded.wrapping_add(submitted + owner);
    (*tty).discarded = 0 as size_t;
    tty_arm_deadline(
        tty,
        DeadlineKind::TtyBlock,
        std::time::Duration::from_micros(TTY_BLOCK_INTERVAL as u64),
    );
    return 1 as ::core::ffi::c_int;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum TtyDriveOutcome {
    None,
    Suspended,
    Closed { notify_peer: bool },
}

pub(crate) unsafe fn tty_drive(
    tty: *mut tty,
    driver: &mut crate::app::driver::RoleDriver,
) -> TtyDriveOutcome {
    if (*(*tty).native).requested_start
        && matches!(
            (*(*tty).native).lifecycle,
            TtyNativeLifecycle::Idle | TtyNativeLifecycle::Suspended
        )
    {
        let Some(resource) = (*(*tty).native).resource else {
            return TtyDriveOutcome::None;
        };
        let fd = BorrowedFd::borrow_raw((*(*tty).client).fd);
        if set_nonblocking(fd, true).is_err() {
            (*(*tty).native).requested_stop = Some(QuiesceIntent::Close);
            return TtyDriveOutcome::None;
        }
        let (source, lease, progress, events, data) = {
            let mut io = driver.io_context();
            let source = if (*(*tty).native).lifecycle == TtyNativeLifecycle::Suspended {
                tty_remove_deadline_owner(tty);
                match io.resources_mut().resume(resource) {
                    Ok(source) => source,
                    Err(_) => return TtyDriveOutcome::None,
                }
            } else {
                match io.resources().source(resource) {
                    Ok(source) => source,
                    Err(_) => return TtyDriveOutcome::None,
                }
            };
            let lease = match io.resources().try_lease_pollable(resource) {
                Ok(lease) => lease,
                Err(_) => return TtyDriveOutcome::None,
            };
            let progress = match io.resources().transport_progress(resource) {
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
            .try_spawn_io_task(
                TaskMetadata::new(source, IoTaskKind::TtyActive),
                transport.run(),
            )
            .is_err()
        {
            return TtyDriveOutcome::None;
        }
        (*(*tty).native).source = Some(source);
        (*(*tty).native).output = Some(output);
        (*(*tty).native).cancel = Some(cancel);
        (*(*tty).native).progress = Some(progress);
        (*(*tty).native).lifecycle = TtyNativeLifecycle::Active;
        (*(*tty).native).requested_start = false;
        tty_start_tty_core(tty);
        server_client_update_theme_colours((*tty).client);
    }
    tty_submit_output(tty);

    let Some(intent) = (*(*tty).native).requested_stop else {
        return TtyDriveOutcome::None;
    };
    let Some(resource) = (*(*tty).native).resource else {
        return TtyDriveOutcome::None;
    };
    if (*(*tty).native).lifecycle == TtyNativeLifecycle::Active {
        if let Some(cancel) = (*(*tty).native).cancel.take() {
            cancel.send_replace(true);
        }
        (*(*tty).native).output.take();
        let mut io = driver.io_context();
        match io.resources().lifecycle(resource) {
            Ok(crate::runtime::io::ResourceLifecycle::Active) => {
                if io.resources_mut().begin_quiesce(resource, intent).is_err() {
                    return TtyDriveOutcome::None;
                }
            }
            Ok(crate::runtime::io::ResourceLifecycle::Quiescing(current)) if current == intent => {}
            Ok(_) | Err(_) => return TtyDriveOutcome::None,
        }
        (*(*tty).native).lifecycle = TtyNativeLifecycle::Quiescing {
            intent,
            restore_started: false,
        };
    } else if (*(*tty).native).lifecycle == TtyNativeLifecycle::Idle {
        if driver
            .io_context()
            .resources_mut()
            .begin_quiesce(resource, intent)
            .is_err()
        {
            return TtyDriveOutcome::None;
        }
        (*(*tty).native).lifecycle = TtyNativeLifecycle::Quiescing {
            intent,
            restore_started: true,
        };
    } else if (*(*tty).native).lifecycle == TtyNativeLifecycle::Suspended
        && intent == QuiesceIntent::Close
    {
        if driver
            .io_context()
            .resources_mut()
            .begin_quiesce(resource, intent)
            .is_err()
        {
            return TtyDriveOutcome::None;
        }
        (*(*tty).native).lifecycle = TtyNativeLifecycle::Quiescing {
            intent,
            restore_started: true,
        };
    }

    let TtyNativeLifecycle::Quiescing {
        intent,
        restore_started,
    } = (*(*tty).native).lifecycle
    else {
        return TtyDriveOutcome::None;
    };
    let source = (*(*tty).native).source.expect("quiescing TTY has no epoch");
    if driver.io_context().resources().has_task(source) {
        return TtyDriveOutcome::None;
    }
    if !restore_started {
        let Some(plan) = (*(*tty).native).restore_plan.take() else {
            return TtyDriveOutcome::None;
        };
        let (lease, data) = {
            let io = driver.io_context();
            let Ok(lease) = io.resources().try_lease_tty_restore(resource) else {
                return TtyDriveOutcome::None;
            };
            (lease, io.data_entry())
        };
        let restore = TtyRestore::new(source, lease, plan, ResourceFlowProducer::new(source, data));
        if driver
            .try_spawn_io_task(
                TaskMetadata::new(source, IoTaskKind::TtyRestore),
                restore.run(),
            )
            .is_err()
        {
            return TtyDriveOutcome::None;
        }
        (*(*tty).native).lifecycle = TtyNativeLifecycle::Quiescing {
            intent,
            restore_started: true,
        };
        return TtyDriveOutcome::None;
    }

    let Ok(outcome) = driver.io_context().resources_mut().finish_quiesce(resource) else {
        return TtyDriveOutcome::None;
    };
    (*(*tty).native).requested_stop = None;
    match outcome {
        crate::runtime::io::QuiesceOutcome::Suspended => {
            (*(*tty).native).lifecycle = TtyNativeLifecycle::Suspended;
            TtyDriveOutcome::Suspended
        }
        crate::runtime::io::QuiesceOutcome::Closed => {
            (*(*tty).native).lifecycle = TtyNativeLifecycle::Closed;
            (*(*tty).client).fd = -1;
            let notify_peer = (*(*tty).native).notify_closed;
            (*(*tty).native).notify_closed = false;
            tty_finish_close(tty);
            TtyDriveOutcome::Closed { notify_peer }
        }
        crate::runtime::io::QuiesceOutcome::HandedOff(_) => TtyDriveOutcome::None,
    }
}

pub(crate) unsafe fn tty_output_len(tty: *const tty) -> usize {
    (*(*tty).native).output_backlog_bytes
        + (*(*tty).native)
            .progress
            .as_ref()
            .map_or(0, |progress| progress.outstanding())
}

pub(crate) unsafe fn tty_submit_output(tty: *mut tty) {
    let (Some(output), Some(progress)) = (
        (*(*tty).native).output.as_ref(),
        (*(*tty).native).progress.as_ref(),
    ) else {
        return;
    };
    loop {
        let Ok(permit) = output.try_reserve() else {
            break;
        };
        let Some(bytes) = (*(*tty).native).output_backlog.pop_front() else {
            break;
        };
        let length = bytes.len();
        let Some(sequence) = progress.submit(length) else {
            (*(*tty).native).output_backlog.push_front(bytes);
            break;
        };
        (*(*tty).native).output_backlog_bytes -= length;
        permit.send(TtyOutputChunk { sequence, bytes });
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_open(
    mut tty: *mut tty,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut c: *mut client = (*tty).client;
    (*tty).term = tty_term_create(tty, (*c).term_name, (*c).term_caps, (*c).term_ncaps, cause);
    if (*tty).term.is_null() {
        tty_close(tty);
        return -1 as ::core::ffi::c_int;
    }
    (*tty).flags |= TTY_OPENED;
    (*tty).flags &= !(TTY_NOCURSOR | TTY_FREEZE | TTY_BLOCK | TTY_TIMER);
    tty_start_tty(tty);
    tty_keys_build(tty);
    return 0 as ::core::ffi::c_int;
}
unsafe extern "C" fn tty_start_timer_callback(
    _fd: ::core::ffi::c_int,
    _events: ::core::ffi::c_short,
    mut data: *mut ::core::ffi::c_void,
) {
    let mut tty: *mut tty = data as *mut tty;
    let mut c: *mut client = (*tty).client;
    log_debug(
        b"%s: start timer fired\0".as_ptr() as *const ::core::ffi::c_char,
        (*c).name,
    );
    if (*tty).flags & (TTY_HAVEDA | TTY_HAVEDA2 | TTY_HAVEXDA) == 0 as ::core::ffi::c_int {
        tty_update_features(tty);
    }
    (*tty).flags |= TTY_ALL_REQUEST_FLAGS;
    (*tty).flags &= !(TTY_WAITBG | TTY_WAITFG);
}
unsafe extern "C" fn tty_start_start_timer(mut tty: *mut tty) {
    let mut c: *mut client = (*tty).client;
    log_debug(
        b"%s: start timer started\0".as_ptr() as *const ::core::ffi::c_char,
        (*c).name,
    );
    tty_arm_deadline(
        tty,
        DeadlineKind::TtyStart,
        std::time::Duration::from_secs(TTY_QUERY_TIMEOUT as u64),
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_start_tty(mut tty: *mut tty) {
    (*(*tty).native).requested_start = true;
}

unsafe fn tty_start_tty_core(mut tty: *mut tty) {
    let mut c: *mut client = (*tty).client;
    let Some(mut tio) = (*tty).tio.clone() else {
        return;
    };
    let mut i: u_int = 0;
    tio.input_flags.remove(
        InputFlags::IXON
            | InputFlags::IXOFF
            | InputFlags::ICRNL
            | InputFlags::INLCR
            | InputFlags::IGNCR
            | InputFlags::IMAXBEL
            | InputFlags::ISTRIP,
    );
    tio.input_flags.insert(InputFlags::IGNBRK);
    tio.output_flags
        .remove(OutputFlags::OPOST | OutputFlags::ONLCR | OutputFlags::OCRNL | OutputFlags::ONLRET);
    tio.local_flags.remove(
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
    if options_get_number(
        global_options,
        b"clear-on-attach\0".as_ptr() as *const ::core::ffi::c_char,
    ) != 0
    {
        tty_putcode(tty, tty_code_code::TTYC_SMCUP);
        tty_putcode(tty, tty_code_code::TTYC_CLEAR);
    } else {
        tty_putcode_ii(
            tty,
            tty_code_code::TTYC_CSR,
            0 as ::core::ffi::c_int,
            (*tty).sy.wrapping_sub(1 as u_int) as ::core::ffi::c_int,
        );
        tty_putcode_ii(
            tty,
            tty_code_code::TTYC_CUP,
            0 as ::core::ffi::c_int,
            (*tty).sy.wrapping_sub(1 as u_int) as ::core::ffi::c_int,
        );
        if tty_term_has((*tty).term, tty_code_code::TTYC_INDN) != 0 {
            tty_putcode_i(
                tty,
                tty_code_code::TTYC_INDN,
                (*tty).sy.wrapping_add(1 as u_int) as ::core::ffi::c_int,
            );
        } else if tty_term_has((*tty).term, tty_code_code::TTYC_IND) != 0 {
            i = 0 as u_int;
            while i < (*tty).sy.wrapping_add(1 as u_int) {
                tty_putcode(tty, tty_code_code::TTYC_IND);
                i = i.wrapping_add(1);
            }
        } else {
            tty_putcode(tty, tty_code_code::TTYC_CLEAR);
        }
    }
    tty_putcode(tty, tty_code_code::TTYC_SMKX);
    if tty_acs_needed(tty) != 0 {
        log_debug(
            b"%s: using capabilities for ACS\0".as_ptr() as *const ::core::ffi::c_char,
            (*c).name,
        );
        tty_putcode(tty, tty_code_code::TTYC_ENACS);
    } else {
        log_debug(
            b"%s: using UTF-8 for ACS\0".as_ptr() as *const ::core::ffi::c_char,
            (*c).name,
        );
    }
    tty_putcode(tty, tty_code_code::TTYC_CNORM);
    if tty_term_has((*tty).term, tty_code_code::TTYC_KMOUS) != 0 {
        tty_puts(
            tty,
            b"\x1B[?1000l\x1B[?1002l\x1B[?1003l\0".as_ptr() as *const ::core::ffi::c_char,
        );
        tty_puts(
            tty,
            b"\x1B[?1006l\x1B[?1005l\0".as_ptr() as *const ::core::ffi::c_char,
        );
    }
    if tty_term_has((*tty).term, tty_code_code::TTYC_ENBP) != 0 {
        tty_putcode(tty, tty_code_code::TTYC_ENBP);
    }
    if (*(*tty).term).flags & TERM_VT100LIKE != 0 {
        tty_puts(
            tty,
            b"\x1B[?2031h\x1B[?996n\0".as_ptr() as *const ::core::ffi::c_char,
        );
    }
    tty_start_start_timer(tty);
    (*tty).flags |= TTY_STARTED;
    tty_invalidate(tty);
    if (*tty).ccolour != -1 as ::core::ffi::c_int {
        tty_force_cursor_colour(tty, -1 as ::core::ffi::c_int);
    }
    (*tty).mouse_drag_flag = 0 as ::core::ffi::c_int;
    (*tty).mouse_drag_update = None;
    (*tty).mouse_drag_release = None;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_send_requests(mut tty: *mut tty) {
    if !(*tty).flags & TTY_STARTED != 0 {
        return;
    }
    if (*(*tty).term).flags & TERM_VT100LIKE != 0 {
        if !(*tty).flags & TTY_HAVEDA != 0 {
            tty_puts(tty, b"\x1B[c\0".as_ptr() as *const ::core::ffi::c_char);
        }
        if !(*tty).flags & TTY_HAVEDA2 != 0 {
            tty_puts(tty, b"\x1B[>c\0".as_ptr() as *const ::core::ffi::c_char);
        }
        if !(*tty).flags & TTY_HAVEXDA != 0 {
            tty_puts(tty, b"\x1B[>q\0".as_ptr() as *const ::core::ffi::c_char);
        }
        if !(*tty).flags & TTY_HAVESYNC != 0 {
            tty_puts(
                tty,
                b"\x1B[?2026$p\0".as_ptr() as *const ::core::ffi::c_char,
            );
        }
        tty_puts(
            tty,
            b"\x1B]10;?\x1B\\\x1B]11;?\x1B\\\0".as_ptr() as *const ::core::ffi::c_char,
        );
        (*tty).flags |= TTY_WAITBG | TTY_WAITFG;
    } else {
        (*tty).flags |= TTY_ALL_REQUEST_FLAGS;
    }
    (*tty).last_requests = time(::core::ptr::null_mut::<time_t>());
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_repeat_requests(mut tty: *mut tty, mut force: ::core::ffi::c_int) {
    let mut c: *mut client = (*tty).client;
    let mut t: time_t = time(::core::ptr::null_mut::<time_t>());
    let mut n: u_int = (t - (*tty).last_requests) as u_int;
    if !(*tty).flags & TTY_STARTED != 0 {
        return;
    }
    if force == 0 && n <= TTY_REQUEST_LIMIT as u_int {
        log_debug(
            b"%s: not repeating requests (%u seconds)\0".as_ptr() as *const ::core::ffi::c_char,
            (*c).name,
            n,
        );
        return;
    }
    log_debug(
        b"%s: %srepeating requests (%u seconds)\0".as_ptr() as *const ::core::ffi::c_char,
        (*c).name,
        if force != 0 {
            b"(force) \0".as_ptr() as *const ::core::ffi::c_char
        } else {
            b"\0".as_ptr() as *const ::core::ffi::c_char
        },
        n,
    );
    (*tty).last_requests = t;
    if (*(*tty).term).flags & TERM_VT100LIKE != 0 {
        tty_puts(
            tty,
            b"\x1B]10;?\x1B\\\x1B]11;?\x1B\\\0".as_ptr() as *const ::core::ffi::c_char,
        );
        (*tty).flags |= TTY_WAITBG | TTY_WAITFG;
    }
    tty_start_start_timer(tty);
}

unsafe fn tty_restore_plan(tty: *mut tty) -> Option<RestorePlan> {
    let saved_termios = (*tty).tio.clone()?;
    let term = (*tty).term;
    if term.is_null() {
        return Some(RestorePlan {
            saved_termios,
            csr_format: None,
            controls: Vec::new(),
        });
    }
    let csr = (*term).codes.add(tty_code_code::TTYC_CSR.0 as usize);
    let csr_format = ((*csr).r#type.0 == tty_code_type::TTYCODE_STRING.0)
        .then(|| copy_control((*csr).value.string))
        .flatten();
    let mut controls = Vec::new();
    if tty_acs_needed(tty) != 0 {
        push_control(
            &mut controls,
            tty_term_string(term, tty_code_code::TTYC_RMACS),
        );
    }
    push_control(
        &mut controls,
        tty_term_string(term, tty_code_code::TTYC_SGR0),
    );
    push_control(
        &mut controls,
        tty_term_string(term, tty_code_code::TTYC_RMKX),
    );
    if options_get_number(global_options, b"clear-on-attach\0".as_ptr().cast()) != 0 {
        push_control(
            &mut controls,
            tty_term_string(term, tty_code_code::TTYC_CLEAR),
        );
    }
    if (*tty).cstyle.0 != screen_cursor_style::SCREEN_CURSOR_DEFAULT.0 {
        if tty_term_has(term, tty_code_code::TTYC_SE) != 0 {
            push_control(&mut controls, tty_term_string(term, tty_code_code::TTYC_SE));
        } else if tty_term_has(term, tty_code_code::TTYC_SS) != 0 {
            push_control(
                &mut controls,
                tty_term_string_i(term, tty_code_code::TTYC_SS, 0),
            );
        }
    }
    if (*tty).ccolour != -1 {
        push_control(&mut controls, tty_term_string(term, tty_code_code::TTYC_CR));
    }
    push_control(
        &mut controls,
        tty_term_string(term, tty_code_code::TTYC_CNORM),
    );
    if tty_term_has(term, tty_code_code::TTYC_KMOUS) != 0 {
        controls.push(b"\x1b[?1000l\x1b[?1002l\x1b[?1003l".to_vec());
        controls.push(b"\x1b[?1006l\x1b[?1005l".to_vec());
    }
    if tty_term_has(term, tty_code_code::TTYC_DSBP) != 0 {
        push_control(
            &mut controls,
            tty_term_string(term, tty_code_code::TTYC_DSBP),
        );
    }
    if (*term).flags & TERM_VT100LIKE != 0 {
        controls.push(b"\x1b[?7727l".to_vec());
    }
    push_control(
        &mut controls,
        tty_term_string(term, tty_code_code::TTYC_DSFCS),
    );
    push_control(
        &mut controls,
        tty_term_string(term, tty_code_code::TTYC_DSEKS),
    );
    if (*term).flags & TERM_DECSLRM != 0 {
        push_control(
            &mut controls,
            tty_term_string(term, tty_code_code::TTYC_DSMG),
        );
    }
    if options_get_number(global_options, b"clear-on-attach\0".as_ptr().cast()) != 0 {
        push_control(
            &mut controls,
            tty_term_string(term, tty_code_code::TTYC_RMCUP),
        );
    } else {
        push_control(
            &mut controls,
            tty_term_string(term, tty_code_code::TTYC_CLEAR),
        );
    }
    if (*term).flags & TERM_VT100LIKE != 0 {
        controls.push(b"\x1b[?2031l".to_vec());
    }
    Some(RestorePlan {
        saved_termios,
        csr_format,
        controls,
    })
}

unsafe fn copy_control(value: *const ::core::ffi::c_char) -> Option<Vec<u8>> {
    (!value.is_null()).then(|| CStr::from_ptr(value).to_bytes().to_vec())
}

unsafe fn push_control(controls: &mut Vec<Vec<u8>>, value: *const ::core::ffi::c_char) {
    if let Some(bytes) = copy_control(value) {
        controls.push(bytes);
    }
}

unsafe fn tty_request_close(tty: *mut tty, notify_peer: bool) {
    if (*(*tty).native).lifecycle == TtyNativeLifecycle::Closed {
        return;
    }
    if (*tty).flags & TTY_STARTED != 0 {
        tty_stop_tty(tty);
    } else if (*(*tty).native).restore_plan.is_none() {
        (*(*tty).native).restore_plan = tty_restore_plan(tty);
    }
    (*(*tty).native).requested_stop = Some(QuiesceIntent::Close);
    (*(*tty).native).notify_closed |= notify_peer;
}

unsafe fn tty_finish_close(tty: *mut tty) {
    tty_remove_deadline_owner(tty);
    if (*tty).flags & TTY_OPENED != 0 {
        tty_term_free((*tty).term);
        (*tty).term = ::core::ptr::null_mut();
        tty_keys_free(tty);
        (*tty).flags &= !TTY_OPENED;
    }
    free((*tty).r.ranges as *mut ::core::ffi::c_void);
    (*tty).r.ranges = ::core::ptr::null_mut();
    (*(*tty).input).clear();
    (*(*tty).native).output_backlog.clear();
    (*(*tty).native).output_backlog_bytes = 0;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_stop_tty(mut tty: *mut tty) {
    if (*tty).flags & TTY_STARTED == 0 {
        tty_remove_deadline_owner(tty);
        return;
    }
    (*tty).flags &= !TTY_STARTED;
    (*tty).flags &= !TTY_BLOCK;
    for kind in [
        DeadlineKind::TtyKey,
        DeadlineKind::TtyStart,
        DeadlineKind::TtyClipboard,
        DeadlineKind::TtyBlock,
    ] {
        tty_cancel_deadline(tty, kind);
    }
    tty_remove_deadline_owner(tty);
    (*(*tty).native).restore_plan = tty_restore_plan(tty);
    (*(*tty).native).requested_stop = Some(QuiesceIntent::Suspend);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_close(mut tty: *mut tty) {
    tty_request_close(tty, true);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_free(mut tty: *mut tty) {
    tty_remove_deadline_owner(tty);
    tty_request_close(tty, false);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_update_features(mut tty: *mut tty) {
    let mut c: *mut client = (*tty).client;
    if tty_apply_features((*tty).term) != 0 {
        tty_term_apply_overrides((*tty).term);
    }
    if (*(*tty).term).flags & TERM_DECSLRM != 0 {
        tty_putcode(tty, tty_code_code::TTYC_ENMG);
    }
    if options_get_number(
        global_options,
        b"extended-keys\0".as_ptr() as *const ::core::ffi::c_char,
    ) != 0
    {
        tty_puts(tty, tty_term_string((*tty).term, tty_code_code::TTYC_ENEKS));
    }
    if options_get_number(
        global_options,
        b"focus-events\0".as_ptr() as *const ::core::ffi::c_char,
    ) != 0
    {
        tty_puts(tty, tty_term_string((*tty).term, tty_code_code::TTYC_ENFCS));
    }
    if (*(*tty).term).flags & TERM_VT100LIKE != 0 {
        tty_puts(tty, b"\x1B[?7727h\0".as_ptr() as *const ::core::ffi::c_char);
    }
    server_redraw_client(c);
    tty_invalidate(tty);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_putcode(mut tty: *mut tty, mut code: tty_code_code) {
    tty_puts(tty, tty_term_string((*tty).term, code));
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_putcode_i(
    mut tty: *mut tty,
    mut code: tty_code_code,
    mut a: ::core::ffi::c_int,
) {
    if a < 0 as ::core::ffi::c_int {
        return;
    }
    tty_puts(tty, tty_term_string_i((*tty).term, code, a));
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_putcode_ii(
    mut tty: *mut tty,
    mut code: tty_code_code,
    mut a: ::core::ffi::c_int,
    mut b: ::core::ffi::c_int,
) {
    if a < 0 as ::core::ffi::c_int || b < 0 as ::core::ffi::c_int {
        return;
    }
    tty_puts(tty, tty_term_string_ii((*tty).term, code, a, b));
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_putcode_iii(
    mut tty: *mut tty,
    mut code: tty_code_code,
    mut a: ::core::ffi::c_int,
    mut b: ::core::ffi::c_int,
    mut c: ::core::ffi::c_int,
) {
    if a < 0 as ::core::ffi::c_int || b < 0 as ::core::ffi::c_int || c < 0 as ::core::ffi::c_int {
        return;
    }
    tty_puts(tty, tty_term_string_iii((*tty).term, code, a, b, c));
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_putcode_s(
    mut tty: *mut tty,
    mut code: tty_code_code,
    mut a: *const ::core::ffi::c_char,
) {
    if !a.is_null() {
        tty_puts(tty, tty_term_string_s((*tty).term, code, a));
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_putcode_ss(
    mut tty: *mut tty,
    mut code: tty_code_code,
    mut a: *const ::core::ffi::c_char,
    mut b: *const ::core::ffi::c_char,
) {
    if !a.is_null() && !b.is_null() {
        tty_puts(tty, tty_term_string_ss((*tty).term, code, a, b));
    }
}
unsafe extern "C" fn tty_add(
    mut tty: *mut tty,
    mut buf: *const ::core::ffi::c_char,
    mut len: size_t,
) {
    let mut c: *mut client = (*tty).client;
    if (*tty).flags & TTY_BLOCK != 0 {
        (*tty).discarded = (*tty).discarded.wrapping_add(len);
        return;
    }
    let bytes = ::core::slice::from_raw_parts(buf.cast::<u8>(), len);
    if let Some(last) = (*(*tty).native).output_backlog.back_mut()
        && last.try_reserve(len).is_ok()
    {
        last.extend_from_slice(bytes);
    } else {
        let mut chunk = Vec::new();
        if chunk.try_reserve_exact(len).is_err() {
            fatal(b"out of memory\0".as_ptr().cast());
        }
        chunk.extend_from_slice(bytes);
        (*(*tty).native).output_backlog.push_back(chunk);
    }
    (*(*tty).native).output_backlog_bytes += len;
    log_debug(
        b"%s: %.*s\0".as_ptr() as *const ::core::ffi::c_char,
        (*c).name,
        len as ::core::ffi::c_int,
        buf,
    );
    (*c).written = (*c).written.wrapping_add(len);
    if tty_log_fd != -1 as ::core::ffi::c_int {
        write(tty_log_fd, buf as *const ::core::ffi::c_void, len);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_puts(mut tty: *mut tty, mut s: *const ::core::ffi::c_char) {
    if *s as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
        tty_add(tty, s, strlen(s));
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_putc(mut tty: *mut tty, mut ch: u_char) {
    let mut acs: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    if (*(*tty).term).flags & TERM_NOAM != 0
        && ch as ::core::ffi::c_int >= 0x20 as ::core::ffi::c_int
        && ch as ::core::ffi::c_int != 0x7f as ::core::ffi::c_int
        && (*tty).cy == (*tty).sy.wrapping_sub(1 as u_int)
        && (*tty).cx.wrapping_add(1 as u_int) >= (*tty).sx
    {
        return;
    }
    if (*tty).cell.attr as ::core::ffi::c_int & GRID_ATTR_CHARSET != 0 {
        acs = tty_acs_get(tty, ch);
        if !acs.is_null() {
            tty_add(tty, acs, strlen(acs));
        } else {
            tty_add(tty, &raw mut ch as *const ::core::ffi::c_char, 1 as size_t);
        }
    } else {
        tty_add(tty, &raw mut ch as *const ::core::ffi::c_char, 1 as size_t);
    }
    if ch as ::core::ffi::c_int >= 0x20 as ::core::ffi::c_int
        && ch as ::core::ffi::c_int != 0x7f as ::core::ffi::c_int
    {
        if (*tty).cx >= (*tty).sx {
            (*tty).cx = 1 as u_int;
            if (*tty).cy != (*tty).rlower {
                (*tty).cy = (*tty).cy.wrapping_add(1);
            }
            if (*(*tty).term).flags & TERM_NOAM != 0 {
                tty_putcode_ii(
                    tty,
                    tty_code_code::TTYC_CUP,
                    (*tty).cy as ::core::ffi::c_int,
                    (*tty).cx as ::core::ffi::c_int,
                );
            }
        } else {
            (*tty).cx = (*tty).cx.wrapping_add(1);
        }
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_putn(
    mut tty: *mut tty,
    mut buf: *const ::core::ffi::c_void,
    mut len: size_t,
    mut width: u_int,
) {
    if (*(*tty).term).flags & TERM_NOAM != 0
        && (*tty).cy == (*tty).sy.wrapping_sub(1 as u_int)
        && ((*tty).cx as size_t).wrapping_add(len) >= (*tty).sx as size_t
    {
        len = (*tty).sx.wrapping_sub((*tty).cx).wrapping_sub(1 as u_int) as size_t;
    }
    tty_add(tty, buf as *const ::core::ffi::c_char, len);
    if (*tty).cx.wrapping_add(width) > (*tty).sx {
        (*tty).cx = (*tty).cx.wrapping_add(width).wrapping_sub((*tty).sx);
        if (*tty).cx <= (*tty).sx {
            (*tty).cy = (*tty).cy.wrapping_add(1);
        } else {
            (*tty).cy = UINT_MAX as u_int;
            (*tty).cx = (*tty).cy;
        }
    } else {
        (*tty).cx = (*tty).cx.wrapping_add(width);
    };
}
unsafe extern "C" fn tty_set_italics(mut tty: *mut tty) {
    let mut s: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    if tty_term_has((*tty).term, tty_code_code::TTYC_SITM) != 0 {
        s = options_get_string(
            global_options,
            b"default-terminal\0".as_ptr() as *const ::core::ffi::c_char,
        );
        if strcmp(s, b"screen\0".as_ptr() as *const ::core::ffi::c_char) != 0 as ::core::ffi::c_int
            && strncmp(
                s,
                b"screen-\0".as_ptr() as *const ::core::ffi::c_char,
                7 as size_t,
            ) != 0 as ::core::ffi::c_int
        {
            tty_putcode(tty, tty_code_code::TTYC_SITM);
            return;
        }
    }
    tty_putcode(tty, tty_code_code::TTYC_SMSO);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_set_title(mut tty: *mut tty, mut title: *const ::core::ffi::c_char) {
    if tty_term_has((*tty).term, tty_code_code::TTYC_TSL) == 0
        || tty_term_has((*tty).term, tty_code_code::TTYC_FSL) == 0
    {
        return;
    }
    tty_putcode(tty, tty_code_code::TTYC_TSL);
    tty_puts(tty, title);
    tty_putcode(tty, tty_code_code::TTYC_FSL);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_set_path(mut tty: *mut tty, mut title: *const ::core::ffi::c_char) {
    if tty_term_has((*tty).term, tty_code_code::TTYC_SWD) == 0
        || tty_term_has((*tty).term, tty_code_code::TTYC_FSL) == 0
    {
        return;
    }
    tty_putcode(tty, tty_code_code::TTYC_SWD);
    tty_puts(tty, title);
    tty_putcode(tty, tty_code_code::TTYC_FSL);
}
unsafe extern "C" fn tty_force_cursor_colour(mut tty: *mut tty, mut c: ::core::ffi::c_int) {
    let mut r: u_char = 0;
    let mut g: u_char = 0;
    let mut b: u_char = 0;
    let mut s: [::core::ffi::c_char; 13] = [0; 13];
    if c != -1 as ::core::ffi::c_int {
        c = tty_map_theme_colour(tty, c);
        c = colour_force_rgb(c);
    }
    if c == (*tty).ccolour {
        return;
    }
    if c == -1 as ::core::ffi::c_int {
        tty_putcode(tty, tty_code_code::TTYC_CR);
    } else {
        colour_split_rgb(c, &raw mut r, &raw mut g, &raw mut b);
        xsnprintf(
            &raw mut s as *mut ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 13]>(),
            b"rgb:%02hhx/%02hhx/%02hhx\0".as_ptr() as *const ::core::ffi::c_char,
            r as ::core::ffi::c_int,
            g as ::core::ffi::c_int,
            b as ::core::ffi::c_int,
        );
        tty_putcode_s(
            tty,
            tty_code_code::TTYC_CS,
            &raw mut s as *mut ::core::ffi::c_char,
        );
    }
    (*tty).ccolour = c;
}
unsafe extern "C" fn tty_update_cursor(
    mut tty: *mut tty,
    mut mode: ::core::ffi::c_int,
    mut s: *mut screen,
) -> ::core::ffi::c_int {
    let mut cstyle: screen_cursor_style = screen_cursor_style::SCREEN_CURSOR_DEFAULT;
    let mut ccolour: ::core::ffi::c_int = 0;
    let mut changed: ::core::ffi::c_int = 0;
    let mut cmode: ::core::ffi::c_int = mode;
    if !s.is_null() {
        ccolour = (*s).ccolour;
        if (*s).ccolour == -1 as ::core::ffi::c_int {
            ccolour = (*s).default_ccolour;
        }
        tty_force_cursor_colour(tty, ccolour);
    }
    if !cmode & MODE_CURSOR != 0 {
        if (*tty).mode & MODE_CURSOR != 0 {
            tty_putcode(tty, tty_code_code::TTYC_CIVIS);
        }
        return cmode;
    }
    if s.is_null() {
        cstyle = (*tty).cstyle;
    } else {
        cstyle = (*s).cstyle;
        if cstyle.0 == screen_cursor_style::SCREEN_CURSOR_DEFAULT.0 {
            if !cmode & MODE_CURSOR_BLINKING_SET != 0 {
                if (*s).default_mode & MODE_CURSOR_BLINKING != 0 {
                    cmode |= MODE_CURSOR_BLINKING;
                } else {
                    cmode &= !MODE_CURSOR_BLINKING;
                }
            }
            cstyle = (*s).default_cstyle;
        }
    }
    changed = cmode ^ (*tty).mode;
    if changed & CURSOR_MODES == 0 as ::core::ffi::c_int && cstyle.0 == (*tty).cstyle.0 {
        return cmode;
    }
    tty_putcode(tty, tty_code_code::TTYC_CNORM);
    match cstyle {
        screen_cursor_style::SCREEN_CURSOR_DEFAULT => {
            if (*tty).cstyle.0 != screen_cursor_style::SCREEN_CURSOR_DEFAULT.0 {
                if tty_term_has((*tty).term, tty_code_code::TTYC_SE) != 0 {
                    tty_putcode(tty, tty_code_code::TTYC_SE);
                } else {
                    tty_putcode_i(tty, tty_code_code::TTYC_SS, 0 as ::core::ffi::c_int);
                }
            }
            if cmode & (MODE_CURSOR_BLINKING | MODE_CURSOR_VERY_VISIBLE) != 0 {
                tty_putcode(tty, tty_code_code::TTYC_CVVIS);
            }
        }
        screen_cursor_style::SCREEN_CURSOR_BLOCK => {
            if tty_term_has((*tty).term, tty_code_code::TTYC_SS) != 0 {
                if cmode & MODE_CURSOR_BLINKING != 0 {
                    tty_putcode_i(tty, tty_code_code::TTYC_SS, 1 as ::core::ffi::c_int);
                } else {
                    tty_putcode_i(tty, tty_code_code::TTYC_SS, 2 as ::core::ffi::c_int);
                }
            } else if cmode & MODE_CURSOR_BLINKING != 0 {
                tty_putcode(tty, tty_code_code::TTYC_CVVIS);
            }
        }
        screen_cursor_style::SCREEN_CURSOR_UNDERLINE => {
            if tty_term_has((*tty).term, tty_code_code::TTYC_SS) != 0 {
                if cmode & MODE_CURSOR_BLINKING != 0 {
                    tty_putcode_i(tty, tty_code_code::TTYC_SS, 3 as ::core::ffi::c_int);
                } else {
                    tty_putcode_i(tty, tty_code_code::TTYC_SS, 4 as ::core::ffi::c_int);
                }
            } else if cmode & MODE_CURSOR_BLINKING != 0 {
                tty_putcode(tty, tty_code_code::TTYC_CVVIS);
            }
        }
        screen_cursor_style::SCREEN_CURSOR_BAR => {
            if tty_term_has((*tty).term, tty_code_code::TTYC_SS) != 0 {
                if cmode & MODE_CURSOR_BLINKING != 0 {
                    tty_putcode_i(tty, tty_code_code::TTYC_SS, 5 as ::core::ffi::c_int);
                } else {
                    tty_putcode_i(tty, tty_code_code::TTYC_SS, 6 as ::core::ffi::c_int);
                }
            } else if cmode & MODE_CURSOR_BLINKING != 0 {
                tty_putcode(tty, tty_code_code::TTYC_CVVIS);
            }
        }
        _ => {}
    }
    (*tty).cstyle = cstyle;
    return cmode;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_update_mode(
    mut tty: *mut tty,
    mut mode: ::core::ffi::c_int,
    mut s: *mut screen,
) {
    let mut term: *mut tty_term = (*tty).term;
    let mut c: *mut client = (*tty).client;
    let mut changed: ::core::ffi::c_int = 0;
    if (*tty).flags & TTY_NOCURSOR != 0 {
        mode &= !MODE_CURSOR;
    }
    if tty_update_cursor(tty, mode, s) & MODE_CURSOR_BLINKING != 0 {
        mode |= MODE_CURSOR_BLINKING;
    } else {
        mode &= !MODE_CURSOR_BLINKING;
    }
    changed = mode ^ (*tty).mode;
    if log_get_level() != 0 as ::core::ffi::c_int && changed != 0 as ::core::ffi::c_int {
        log_debug(
            b"%s: current mode %s\0".as_ptr() as *const ::core::ffi::c_char,
            (*c).name,
            screen_mode_to_string((*tty).mode),
        );
        log_debug(
            b"%s: setting mode %s\0".as_ptr() as *const ::core::ffi::c_char,
            (*c).name,
            screen_mode_to_string(mode),
        );
    }
    if changed & ALL_MOUSE_MODES != 0 && tty_term_has(term, tty_code_code::TTYC_KMOUS) != 0 {
        tty_puts(
            tty,
            b"\x1B[?1006l\x1B[?1000l\x1B[?1002l\x1B[?1003l\0".as_ptr()
                as *const ::core::ffi::c_char,
        );
        if mode & ALL_MOUSE_MODES != 0 {
            tty_puts(tty, b"\x1B[?1006h\0".as_ptr() as *const ::core::ffi::c_char);
        }
        if mode & MODE_MOUSE_ALL != 0 {
            tty_puts(
                tty,
                b"\x1B[?1000h\x1B[?1002h\x1B[?1003h\0".as_ptr() as *const ::core::ffi::c_char,
            );
        } else if mode & MODE_MOUSE_BUTTON != 0 {
            tty_puts(
                tty,
                b"\x1B[?1000h\x1B[?1002h\0".as_ptr() as *const ::core::ffi::c_char,
            );
        } else if mode & MODE_MOUSE_STANDARD != 0 {
            tty_puts(tty, b"\x1B[?1000h\0".as_ptr() as *const ::core::ffi::c_char);
        }
    }
    (*tty).mode = mode;
}
unsafe extern "C" fn tty_emulate_repeat(
    mut tty: *mut tty,
    mut code: tty_code_code,
    mut code1: tty_code_code,
    mut n: u_int,
) {
    if tty_term_has((*tty).term, code) != 0 {
        tty_putcode_i(tty, code, n as ::core::ffi::c_int);
    } else {
        loop {
            let c2rust_fresh0 = n;
            n = n.wrapping_sub(1);
            if c2rust_fresh0 <= 0 as u_int {
                break;
            }
            tty_putcode(tty, code1);
        }
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_repeat_space(mut tty: *mut tty, mut n: u_int) {
    static mut s: [::core::ffi::c_char; 500] = [0; 500];
    if *(&raw mut s as *mut ::core::ffi::c_char) as ::core::ffi::c_int != ' ' as ::core::ffi::c_int
    {
        memset(
            &raw mut s as *mut ::core::ffi::c_char as *mut ::core::ffi::c_void,
            ' ' as ::core::ffi::c_int,
            ::core::mem::size_of::<[::core::ffi::c_char; 500]>(),
        );
    }
    while n as usize > ::core::mem::size_of::<[::core::ffi::c_char; 500]>() {
        tty_putn(
            tty,
            &raw mut s as *mut ::core::ffi::c_char as *const ::core::ffi::c_void,
            ::core::mem::size_of::<[::core::ffi::c_char; 500]>(),
            ::core::mem::size_of::<[::core::ffi::c_char; 500]>() as u_int,
        );
        n = (n as usize).wrapping_sub(::core::mem::size_of::<[::core::ffi::c_char; 500]>() as usize)
            as u_int;
    }
    if n != 0 as u_int {
        tty_putn(
            tty,
            &raw mut s as *mut ::core::ffi::c_char as *const ::core::ffi::c_void,
            n as size_t,
            n,
        );
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_window_bigger(mut tty: *mut tty) -> ::core::ffi::c_int {
    let mut c: *mut client = (*tty).client;
    let mut w: *mut window = (*(*(*c).session).curw).window;
    return ((*tty).sx < (*w).sx || (*tty).sy.wrapping_sub(status_line_size(c)) < (*w).sy)
        as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_window_offset(
    mut tty: *mut tty,
    mut ox: *mut u_int,
    mut oy: *mut u_int,
    mut sx: *mut u_int,
    mut sy: *mut u_int,
) -> ::core::ffi::c_int {
    *ox = (*tty).oox;
    *oy = (*tty).ooy;
    *sx = (*tty).osx;
    *sy = (*tty).osy;
    return (*tty).oflag;
}
unsafe extern "C" fn tty_window_offset1(
    mut tty: *mut tty,
    mut ox: *mut u_int,
    mut oy: *mut u_int,
    mut sx: *mut u_int,
    mut sy: *mut u_int,
) -> ::core::ffi::c_int {
    let mut c: *mut client = (*tty).client;
    let mut w: *mut window = (*(*(*c).session).curw).window;
    let mut wp: *mut window_pane = (*w).active;
    let mut cx: u_int = 0;
    let mut cy: u_int = 0;
    let mut lines: u_int = 0;
    lines = status_line_size(c);
    if (*tty).sx >= (*w).sx && (*tty).sy.wrapping_sub(lines) >= (*w).sy {
        *ox = 0 as u_int;
        *oy = 0 as u_int;
        *sx = (*w).sx;
        *sy = (*w).sy;
        (*c).pan_window = NULL;
        return 0 as ::core::ffi::c_int;
    }
    *sx = (*tty).sx;
    *sy = (*tty).sy.wrapping_sub(lines);
    if (*c).pan_window == w as *mut ::core::ffi::c_void {
        if *sx >= (*w).sx {
            (*c).pan_ox = 0 as u_int;
        } else if (*c).pan_ox.wrapping_add(*sx) > (*w).sx {
            (*c).pan_ox = (*w).sx.wrapping_sub(*sx);
        }
        *ox = (*c).pan_ox;
        if *sy >= (*w).sy {
            (*c).pan_oy = 0 as u_int;
        } else if (*c).pan_oy.wrapping_add(*sy) > (*w).sy {
            (*c).pan_oy = (*w).sy.wrapping_sub(*sy);
        }
        *oy = (*c).pan_oy;
        return 1 as ::core::ffi::c_int;
    }
    if !(*(*wp).screen).mode & MODE_CURSOR != 0 {
        *ox = 0 as u_int;
        *oy = 0 as u_int;
    } else {
        cx = ((*wp).xoff as u_int).wrapping_add((*(*wp).screen).cx);
        cy = ((*wp).yoff as u_int).wrapping_add((*(*wp).screen).cy);
        if cx < *sx {
            *ox = 0 as u_int;
        } else if cx > (*w).sx.wrapping_sub(*sx) {
            *ox = (*w).sx.wrapping_sub(*sx);
        } else {
            *ox = cx.wrapping_sub((*sx).wrapping_div(2 as u_int));
        }
        if cy < *sy {
            *oy = 0 as u_int;
        } else if cy > (*w).sy.wrapping_sub(*sy) {
            *oy = (*w).sy.wrapping_sub(*sy);
        } else {
            *oy = cy.wrapping_sub(*sy).wrapping_add(1 as u_int);
        }
    }
    (*c).pan_window = NULL;
    return 1 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_update_window_offset(mut w: *mut window) {
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    c = server_clients.tqh_first;
    while !c.is_null() {
        if !(*c).session.is_null()
            && !(*(*c).session).curw.is_null()
            && (*(*(*c).session).curw).window == w
        {
            tty_update_client_offset(c);
        }
        c = (*c).entry.tqe_next;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_update_client_offset(mut c: *mut client) {
    let mut ox: u_int = 0;
    let mut oy: u_int = 0;
    let mut sx: u_int = 0;
    let mut sy: u_int = 0;
    if !(*c).flags & CLIENT_TERMINAL as uint64_t != 0 {
        return;
    }
    (*c).tty.oflag = tty_window_offset1(
        &raw mut (*c).tty,
        &raw mut ox,
        &raw mut oy,
        &raw mut sx,
        &raw mut sy,
    );
    if ox == (*c).tty.oox && oy == (*c).tty.ooy && sx == (*c).tty.osx && sy == (*c).tty.osy {
        return;
    }
    log_debug(
        b"%s: %s offset has changed (%u,%u %ux%u -> %u,%u %ux%u)\0".as_ptr()
            as *const ::core::ffi::c_char,
        b"tty_update_client_offset\0".as_ptr() as *const ::core::ffi::c_char,
        (*c).name,
        (*c).tty.oox,
        (*c).tty.ooy,
        (*c).tty.osx,
        (*c).tty.osy,
        ox,
        oy,
        sx,
        sy,
    );
    (*c).tty.oox = ox;
    (*c).tty.ooy = oy;
    (*c).tty.osx = sx;
    (*c).tty.osy = sy;
    (*c).flags |= (CLIENT_REDRAWWINDOW | CLIENT_REDRAWSTATUS) as uint64_t;
}
unsafe extern "C" fn tty_large_region(
    _tty: *mut tty,
    mut ctx: *const tty_ctx,
) -> ::core::ffi::c_int {
    return ((*ctx).orlower.wrapping_sub((*ctx).orupper) >= (*ctx).sy.wrapping_div(2 as u_int))
        as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_fake_bce(
    mut tty: *const tty,
    mut gc: *const grid_cell,
    mut bg: u_int,
) -> ::core::ffi::c_int {
    if tty_term_flag((*tty).term, tty_code_code::TTYC_BCE) != 0 {
        return 0 as ::core::ffi::c_int;
    }
    if !(bg == 8 as u_int || bg == 9 as u_int)
        || !((*gc).bg == 8 as ::core::ffi::c_int || (*gc).bg == 9 as ::core::ffi::c_int)
    {
        return 1 as ::core::ffi::c_int;
    }
    return 0 as ::core::ffi::c_int;
}
unsafe extern "C" fn tty_redraw_region(mut tty: *mut tty, mut ctx: *const tty_ctx) {
    let mut c: *mut client = (*tty).client;
    let mut i: u_int = 0;
    if tty_large_region(tty, ctx) != 0 || (*ctx).flags & TTY_CTX_PANE_OBSCURED != 0 {
        log_debug(
            b"%s: %s large region redraw\0".as_ptr() as *const ::core::ffi::c_char,
            b"tty_redraw_region\0".as_ptr() as *const ::core::ffi::c_char,
            (*c).name,
        );
        (*ctx).redraw_cb.expect("non-null function pointer")(ctx);
        return;
    }
    log_debug(
        b"%s: %s small region redraw (%u-%u)\0".as_ptr() as *const ::core::ffi::c_char,
        b"tty_redraw_region\0".as_ptr() as *const ::core::ffi::c_char,
        (*c).name,
        (*ctx).orupper,
        (*ctx).orlower,
    );
    i = (*ctx).orupper;
    while i <= (*ctx).orlower {
        tty_draw_pane(tty, ctx, i);
        i = i.wrapping_add(1);
    }
}
unsafe extern "C" fn tty_is_visible(
    _tty: *mut tty,
    mut ctx: *const tty_ctx,
    mut px: u_int,
    mut py: u_int,
    mut nx: u_int,
    mut ny: u_int,
) -> ::core::ffi::c_int {
    let mut xoff: u_int = ((*ctx).rxoff as u_int).wrapping_add(px);
    let mut yoff: u_int = ((*ctx).ryoff as u_int).wrapping_add(py);
    if !(*ctx).flags & TTY_CTX_WINDOW_BIGGER != 0 {
        return 1 as ::core::ffi::c_int;
    }
    if xoff.wrapping_add(nx) <= (*ctx).wox
        || xoff >= (*ctx).wox.wrapping_add((*ctx).wsx)
        || yoff.wrapping_add(ny) <= (*ctx).woy
        || yoff >= (*ctx).woy.wrapping_add((*ctx).wsy)
    {
        return 0 as ::core::ffi::c_int;
    }
    return 1 as ::core::ffi::c_int;
}
unsafe extern "C" fn tty_clamp_line(
    mut tty: *mut tty,
    mut ctx: *const tty_ctx,
    mut px: u_int,
    mut py: u_int,
    mut nx: u_int,
    mut i: *mut u_int,
    mut x: *mut u_int,
    mut rx: *mut u_int,
    mut ry: *mut u_int,
) -> ::core::ffi::c_int {
    let mut xoff: ::core::ffi::c_int =
        ((*ctx).rxoff as u_int).wrapping_add(px) as ::core::ffi::c_int;
    if tty_is_visible(tty, ctx, px, py, nx, 1 as u_int) == 0 {
        return 0 as ::core::ffi::c_int;
    }
    *ry = ((*ctx).yoff as u_int)
        .wrapping_add(py)
        .wrapping_sub((*ctx).woy);
    if xoff >= (*ctx).wox as ::core::ffi::c_int
        && (xoff as u_int).wrapping_add(nx) <= (*ctx).wox.wrapping_add((*ctx).wsx)
    {
        *i = 0 as u_int;
        *x = ((*ctx).xoff as u_int)
            .wrapping_add(px)
            .wrapping_sub((*ctx).wox);
        *rx = nx;
    } else if xoff < (*ctx).wox as ::core::ffi::c_int
        && (xoff as u_int).wrapping_add(nx) > (*ctx).wox.wrapping_add((*ctx).wsx)
    {
        *i = (*ctx).wox;
        *x = 0 as u_int;
        *rx = (*ctx).wsx;
    } else if xoff < (*ctx).wox as ::core::ffi::c_int {
        *i = (*ctx)
            .wox
            .wrapping_sub(((*ctx).xoff as u_int).wrapping_add(px));
        *x = 0 as u_int;
        *rx = nx.wrapping_sub(*i);
    } else {
        *i = 0 as u_int;
        *x = ((*ctx).xoff as u_int)
            .wrapping_add(px)
            .wrapping_sub((*ctx).wox);
        *rx = (*ctx).wsx.wrapping_sub(*x);
    }
    if *rx > nx {
        fatalx(
            b"%s: x too big, %u > %u\0".as_ptr() as *const ::core::ffi::c_char,
            b"tty_clamp_line\0".as_ptr() as *const ::core::ffi::c_char,
            *rx,
            nx,
        );
    }
    return 1 as ::core::ffi::c_int;
}
unsafe extern "C" fn tty_clear_line(
    mut tty: *mut tty,
    mut defaults: *const grid_cell,
    mut py: u_int,
    mut px: u_int,
    mut nx: u_int,
    mut bg: u_int,
) {
    let mut c: *mut client = (*tty).client;
    let mut r: *mut visible_ranges = ::core::ptr::null_mut::<visible_ranges>();
    let mut rr: *mut visible_range = ::core::ptr::null_mut::<visible_range>();
    let mut i: u_int = 0;
    log_debug(
        b"%s: %s, %u at %u,%u\0".as_ptr() as *const ::core::ffi::c_char,
        b"tty_clear_line\0".as_ptr() as *const ::core::ffi::c_char,
        (*c).name,
        nx,
        px,
        py,
    );
    if nx == 0 as u_int {
        return;
    }
    if (*c).overlay_check.is_none() && tty_fake_bce(tty, defaults, bg) == 0 {
        if px.wrapping_add(nx) >= (*tty).sx
            && tty_term_has((*tty).term, tty_code_code::TTYC_EL) != 0
        {
            tty_cursor(tty, px, py);
            tty_putcode(tty, tty_code_code::TTYC_EL);
            return;
        }
        if px == 0 as u_int && tty_term_has((*tty).term, tty_code_code::TTYC_EL1) != 0 {
            tty_cursor(tty, px.wrapping_add(nx).wrapping_sub(1 as u_int), py);
            tty_putcode(tty, tty_code_code::TTYC_EL1);
            return;
        }
        if tty_term_has((*tty).term, tty_code_code::TTYC_ECH) != 0 {
            tty_cursor(tty, px, py);
            tty_putcode_i(tty, tty_code_code::TTYC_ECH, nx as ::core::ffi::c_int);
            return;
        }
    }
    r = tty_check_overlay_range(tty, px, py, nx);
    i = 0 as u_int;
    while i < (*r).used {
        rr = (*r).ranges.offset(i as isize);
        if (*rr).nx != 0 as u_int {
            tty_cursor(tty, (*rr).px, py);
            tty_repeat_space(tty, (*rr).nx);
        }
        i = i.wrapping_add(1);
    }
}
unsafe extern "C" fn tty_clear_pane_line(
    mut tty: *mut tty,
    mut ctx: *const tty_ctx,
    mut py: u_int,
    mut px: u_int,
    mut nx: u_int,
    mut bg: u_int,
) {
    let mut c: *mut client = (*tty).client;
    let mut r: *mut visible_ranges = ::core::ptr::null_mut::<visible_ranges>();
    let mut ri: *mut visible_range = ::core::ptr::null_mut::<visible_range>();
    let mut i: u_int = 0;
    let mut l: u_int = 0;
    let mut x: u_int = 0;
    let mut rx: u_int = 0;
    let mut ry: u_int = 0;
    log_debug(
        b"%s: %s, %u at %u,%u\0".as_ptr() as *const ::core::ffi::c_char,
        b"tty_clear_pane_line\0".as_ptr() as *const ::core::ffi::c_char,
        (*c).name,
        nx,
        px,
        py,
    );
    if tty_clamp_line(
        tty,
        ctx,
        px,
        py,
        nx,
        &raw mut l,
        &raw mut x,
        &raw mut rx,
        &raw mut ry,
    ) != 0
    {
        r = tty_check_overlay_range(tty, x, ry, rx);
        i = 0 as u_int;
        while i < (*r).used {
            ri = (*r).ranges.offset(i as isize);
            if (*ri).nx != 0 as u_int {
                tty_clear_line(tty, &raw const (*ctx).defaults, ry, (*ri).px, (*ri).nx, bg);
            }
            i = i.wrapping_add(1);
        }
    }
}
unsafe extern "C" fn tty_clamp_area(
    mut tty: *mut tty,
    mut ctx: *const tty_ctx,
    mut px: u_int,
    mut py: u_int,
    mut nx: u_int,
    mut ny: u_int,
    mut i: *mut u_int,
    mut j: *mut u_int,
    mut x: *mut u_int,
    mut y: *mut u_int,
    mut rx: *mut u_int,
    mut ry: *mut u_int,
) -> ::core::ffi::c_int {
    let mut xoff: u_int = ((*ctx).rxoff as u_int).wrapping_add(px);
    let mut yoff: u_int = ((*ctx).ryoff as u_int).wrapping_add(py);
    if tty_is_visible(tty, ctx, px, py, nx, ny) == 0 {
        return 0 as ::core::ffi::c_int;
    }
    if xoff >= (*ctx).wox && xoff.wrapping_add(nx) <= (*ctx).wox.wrapping_add((*ctx).wsx) {
        *i = 0 as u_int;
        *x = ((*ctx).xoff as u_int)
            .wrapping_add(px)
            .wrapping_sub((*ctx).wox);
        *rx = nx;
    } else if xoff < (*ctx).wox && xoff.wrapping_add(nx) > (*ctx).wox.wrapping_add((*ctx).wsx) {
        *i = (*ctx).wox;
        *x = 0 as u_int;
        *rx = (*ctx).wsx;
    } else if xoff < (*ctx).wox {
        *i = (*ctx)
            .wox
            .wrapping_sub(((*ctx).xoff as u_int).wrapping_add(px));
        *x = 0 as u_int;
        *rx = nx.wrapping_sub(*i);
    } else {
        *i = 0 as u_int;
        *x = ((*ctx).xoff as u_int)
            .wrapping_add(px)
            .wrapping_sub((*ctx).wox);
        *rx = (*ctx).wsx.wrapping_sub(*x);
    }
    if *rx > nx {
        fatalx(
            b"%s: x too big, %u > %u\0".as_ptr() as *const ::core::ffi::c_char,
            b"tty_clamp_area\0".as_ptr() as *const ::core::ffi::c_char,
            *rx,
            nx,
        );
    }
    if yoff >= (*ctx).woy && yoff.wrapping_add(ny) <= (*ctx).woy.wrapping_add((*ctx).wsy) {
        *j = 0 as u_int;
        *y = ((*ctx).yoff as u_int)
            .wrapping_add(py)
            .wrapping_sub((*ctx).woy);
        *ry = ny;
    } else if yoff < (*ctx).woy && yoff.wrapping_add(ny) > (*ctx).woy.wrapping_add((*ctx).wsy) {
        *j = (*ctx).woy;
        *y = 0 as u_int;
        *ry = (*ctx).wsy;
    } else if yoff < (*ctx).woy {
        *j = (*ctx)
            .woy
            .wrapping_sub(((*ctx).yoff as u_int).wrapping_add(py));
        *y = 0 as u_int;
        *ry = ny.wrapping_sub(*j);
    } else {
        *j = 0 as u_int;
        *y = ((*ctx).yoff as u_int)
            .wrapping_add(py)
            .wrapping_sub((*ctx).woy);
        *ry = (*ctx).wsy.wrapping_sub(*y);
    }
    if *ry > ny {
        fatalx(
            b"%s: y too big, %u > %u\0".as_ptr() as *const ::core::ffi::c_char,
            b"tty_clamp_area\0".as_ptr() as *const ::core::ffi::c_char,
            *ry,
            ny,
        );
    }
    return 1 as ::core::ffi::c_int;
}
unsafe extern "C" fn tty_clear_area(
    mut tty: *mut tty,
    mut ctx: *const tty_ctx,
    mut py: u_int,
    mut ny: u_int,
    mut px: u_int,
    mut nx: u_int,
    mut bg: u_int,
) {
    let mut c: *mut client = (*tty).client;
    let mut defaults: *const grid_cell = &raw const (*ctx).defaults;
    let mut yy: u_int = 0;
    let mut tmp: [::core::ffi::c_char; 64] = [0; 64];
    log_debug(
        b"%s: %s, %u,%u at %u,%u\0".as_ptr() as *const ::core::ffi::c_char,
        b"tty_clear_area\0".as_ptr() as *const ::core::ffi::c_char,
        (*c).name,
        nx,
        ny,
        px,
        py,
    );
    if nx == 0 as u_int || ny == 0 as u_int {
        return;
    }
    if (*c).overlay_check.is_none() && tty_fake_bce(tty, defaults, bg) == 0 {
        if px == 0 as u_int
            && px.wrapping_add(nx) >= (*tty).sx
            && py.wrapping_add(ny) >= (*tty).sy
            && tty_term_has((*tty).term, tty_code_code::TTYC_ED) != 0
        {
            tty_cursor(tty, 0 as u_int, py);
            tty_putcode(tty, tty_code_code::TTYC_ED);
            return;
        }
        if (*(*tty).term).flags & TERM_DECFRA != 0 && !(bg == 8 as u_int || bg == 9 as u_int) {
            xsnprintf(
                &raw mut tmp as *mut ::core::ffi::c_char,
                ::core::mem::size_of::<[::core::ffi::c_char; 64]>(),
                b"\x1B[32;%u;%u;%u;%u$x\0".as_ptr() as *const ::core::ffi::c_char,
                py.wrapping_add(1 as u_int),
                px.wrapping_add(1 as u_int),
                py.wrapping_add(ny),
                px.wrapping_add(nx),
            );
            tty_puts(tty, &raw mut tmp as *mut ::core::ffi::c_char);
            return;
        }
        if px == 0 as u_int
            && px.wrapping_add(nx) >= (*tty).sx
            && ny > 2 as u_int
            && tty_term_has((*tty).term, tty_code_code::TTYC_CSR) != 0
            && tty_term_has((*tty).term, tty_code_code::TTYC_INDN) != 0
        {
            tty_region(tty, py, py.wrapping_add(ny).wrapping_sub(1 as u_int));
            tty_margin_off(tty);
            tty_putcode_i(tty, tty_code_code::TTYC_INDN, ny as ::core::ffi::c_int);
            return;
        }
        if nx > 2 as u_int
            && ny > 2 as u_int
            && tty_term_has((*tty).term, tty_code_code::TTYC_CSR) != 0
            && (*(*tty).term).flags & TERM_DECSLRM != 0
            && tty_term_has((*tty).term, tty_code_code::TTYC_INDN) != 0
        {
            tty_region(tty, py, py.wrapping_add(ny).wrapping_sub(1 as u_int));
            tty_margin(tty, px, px.wrapping_add(nx).wrapping_sub(1 as u_int));
            tty_putcode_i(tty, tty_code_code::TTYC_INDN, ny as ::core::ffi::c_int);
            return;
        }
    }
    yy = py;
    while yy < py.wrapping_add(ny) {
        tty_clear_line(tty, defaults, yy, px, nx, bg);
        yy = yy.wrapping_add(1);
    }
}
unsafe extern "C" fn tty_clear_pane_area(
    mut tty: *mut tty,
    mut ctx: *const tty_ctx,
    mut py: u_int,
    mut ny: u_int,
    mut px: u_int,
    mut nx: u_int,
    mut bg: u_int,
) {
    let mut i: u_int = 0;
    let mut j: u_int = 0;
    let mut x: u_int = 0;
    let mut y: u_int = 0;
    let mut rx: u_int = 0;
    let mut ry: u_int = 0;
    if tty_clamp_area(
        tty,
        ctx,
        px,
        py,
        nx,
        ny,
        &raw mut i,
        &raw mut j,
        &raw mut x,
        &raw mut y,
        &raw mut rx,
        &raw mut ry,
    ) != 0
    {
        tty_clear_area(tty, ctx, y, ry, x, rx, bg);
    }
}
unsafe extern "C" fn tty_draw_pane(mut tty: *mut tty, mut ctx: *const tty_ctx, mut py: u_int) {
    let mut s: *mut screen = (*ctx).s;
    let mut nx: u_int = (*ctx).sx;
    let mut i: u_int = 0;
    let mut x: u_int = 0;
    let mut rx: u_int = 0;
    let mut ry: u_int = 0;
    let mut j: u_int = 0;
    let mut r: *mut visible_ranges = ::core::ptr::null_mut::<visible_ranges>();
    let mut rr: *mut visible_range = ::core::ptr::null_mut::<visible_range>();
    log_debug(
        b"%s: %s %u\0".as_ptr() as *const ::core::ffi::c_char,
        b"tty_draw_pane\0".as_ptr() as *const ::core::ffi::c_char,
        (*(*tty).client).name,
        py,
    );
    if !(*ctx).flags & TTY_CTX_WINDOW_BIGGER != 0 {
        r = tty_check_overlay_range(
            tty,
            (*ctx).xoff as u_int,
            ((*ctx).yoff as u_int).wrapping_add(py),
            nx,
        );
        j = 0 as u_int;
        while j < (*r).used {
            rr = (*r).ranges.offset(j as isize);
            if (*rr).nx != 0 as u_int {
                tty_draw_line(
                    tty,
                    s,
                    (*rr).px.wrapping_sub((*ctx).xoff as u_int),
                    py,
                    (*rr).nx,
                    (*rr).px,
                    ((*ctx).yoff as u_int).wrapping_add(py),
                    &raw const (*ctx).style_ctx,
                );
            }
            j = j.wrapping_add(1);
        }
        return;
    }
    if tty_clamp_line(
        tty,
        ctx,
        0 as u_int,
        py,
        nx,
        &raw mut i,
        &raw mut x,
        &raw mut rx,
        &raw mut ry,
    ) != 0
    {
        r = tty_check_overlay_range(tty, x, ry, rx);
        j = 0 as u_int;
        while j < (*r).used {
            rr = (*r).ranges.offset(j as isize);
            if (*rr).nx != 0 as u_int {
                tty_draw_line(
                    tty,
                    s,
                    i.wrapping_add((*rr).px).wrapping_sub(x),
                    py,
                    (*rr).nx,
                    (*rr).px,
                    ry,
                    &raw const (*ctx).style_ctx,
                );
            }
            j = j.wrapping_add(1);
        }
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_cmd_redrawline(mut tty: *mut tty, mut ctx: *const tty_ctx) {
    let mut i: u_int = 0;
    let mut x: u_int = 0;
    let mut rx: u_int = 0;
    let mut ry: u_int = 0;
    let mut j: u_int = 0;
    let mut r: *mut visible_ranges = ::core::ptr::null_mut::<visible_ranges>();
    let mut rr: *mut visible_range = ::core::ptr::null_mut::<visible_range>();
    if tty_clamp_line(
        tty,
        ctx,
        (*ctx).ocx,
        (*ctx).ocy,
        (*ctx).c2rust_unnamed.n,
        &raw mut i,
        &raw mut x,
        &raw mut rx,
        &raw mut ry,
    ) != 0
    {
        r = tty_check_overlay_range(tty, x, ry, rx);
        j = 0 as u_int;
        while j < (*r).used {
            rr = (*r).ranges.offset(j as isize);
            if (*rr).nx != 0 as u_int {
                tty_draw_line(
                    tty,
                    (*ctx).s,
                    (*ctx)
                        .ocx
                        .wrapping_add(i)
                        .wrapping_add((*rr).px)
                        .wrapping_sub(x),
                    (*ctx).ocy,
                    (*rr).nx,
                    (*rr).px,
                    ry,
                    &raw const (*ctx).style_ctx,
                );
            }
            j = j.wrapping_add(1);
        }
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_check_codeset(
    mut tty: *mut tty,
    mut gc: *const grid_cell,
) -> *const grid_cell {
    static mut new: grid_cell = grid_cell {
        data: utf8_data {
            data: [0; 32],
            have: 0,
            size: 0,
            width: 0,
        },
        attr: 0,
        flags: 0,
        fg: 0,
        bg: 0,
        us: 0,
        link: 0,
    };
    let mut c: ::core::ffi::c_int = 0;
    if (*gc).data.size as ::core::ffi::c_int == 1 as ::core::ffi::c_int
        && (*(&raw const (*gc).data.data as *const u_char) as ::core::ffi::c_int)
            < 0x7f as ::core::ffi::c_int
    {
        return gc;
    }
    if (*gc).flags as ::core::ffi::c_int & GRID_FLAG_TAB != 0 {
        return gc;
    }
    if (*(*tty).client).flags & CLIENT_UTF8 as uint64_t != 0 {
        return gc;
    }
    memcpy(
        &raw mut new as *mut ::core::ffi::c_void,
        gc as *const ::core::ffi::c_void,
        ::core::mem::size_of::<grid_cell>(),
    );
    c = tty_acs_reverse_get(
        tty,
        &raw const (*gc).data.data as *const u_char as *const ::core::ffi::c_char,
        (*gc).data.size as size_t,
    );
    if c != -1 as ::core::ffi::c_int {
        utf8_set(&raw mut new.data, c as u_char);
        new.attr = (new.attr as ::core::ffi::c_int | GRID_ATTR_CHARSET) as u_short;
        return &raw mut new;
    }
    new.data.size = (*gc).data.width;
    if new.data.size as ::core::ffi::c_int > UTF8_SIZE {
        new.data.size = UTF8_SIZE as u_char;
    }
    memset(
        &raw mut new.data.data as *mut u_char as *mut ::core::ffi::c_void,
        '_' as ::core::ffi::c_int,
        new.data.size as size_t,
    );
    return &raw mut new;
}
unsafe extern "C" fn tty_check_overlay(
    mut tty: *mut tty,
    mut px: u_int,
    mut py: u_int,
) -> ::core::ffi::c_int {
    let mut r: *mut visible_ranges = ::core::ptr::null_mut::<visible_ranges>();
    r = tty_check_overlay_range(tty, px, py, 1 as u_int);
    return (server_client_ranges_is_empty(r) == 0) as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_check_overlay_range(
    mut tty: *mut tty,
    mut px: u_int,
    mut py: u_int,
    mut nx: u_int,
) -> *mut visible_ranges {
    let mut c: *mut client = (*tty).client;
    if (*c).overlay_check.is_none() {
        server_client_ensure_ranges(&raw mut (*tty).r, 1 as u_int);
        (*(*tty).r.ranges.offset(0isize)).px = px;
        (*(*tty).r.ranges.offset(0isize)).nx = nx;
        (*tty).r.used = 1 as u_int;
        return &raw mut (*tty).r;
    }
    return (*c).overlay_check.expect("non-null function pointer")(
        c,
        (*c).overlay_data,
        px,
        py,
        nx,
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_sync_start(mut tty: *mut tty) {
    if (*tty).flags & TTY_BLOCK != 0 {
        return;
    }
    if (*tty).flags & TTY_SYNCING != 0 {
        return;
    }
    (*tty).flags |= TTY_SYNCING;
    if tty_term_has((*tty).term, tty_code_code::TTYC_SYNC) != 0 {
        log_debug(
            b"%s sync start\0".as_ptr() as *const ::core::ffi::c_char,
            (*(*tty).client).name,
        );
        tty_putcode_i(tty, tty_code_code::TTYC_SYNC, 1 as ::core::ffi::c_int);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_sync_end(mut tty: *mut tty) {
    if (*tty).flags & TTY_BLOCK != 0 {
        return;
    }
    if !(*tty).flags & TTY_SYNCING != 0 {
        return;
    }
    (*tty).flags &= !TTY_SYNCING;
    if tty_term_has((*tty).term, tty_code_code::TTYC_SYNC) != 0 {
        log_debug(
            b"%s sync end\0".as_ptr() as *const ::core::ffi::c_char,
            (*(*tty).client).name,
        );
        tty_putcode_i(tty, tty_code_code::TTYC_SYNC, 2 as ::core::ffi::c_int);
    }
}
unsafe extern "C" fn tty_client_ready(
    mut ctx: *const tty_ctx,
    mut c: *mut client,
) -> ::core::ffi::c_int {
    if (*c).session.is_null() || (*c).tty.term.is_null() {
        return 0 as ::core::ffi::c_int;
    }
    if (*c).flags & CLIENT_SUSPENDED as uint64_t != 0 {
        return 0 as ::core::ffi::c_int;
    }
    if (*ctx).flags & TTY_CTX_INVISIBLE_PANES != 0 {
        return 1 as ::core::ffi::c_int;
    }
    if (*c).flags & CLIENT_REDRAWWINDOW as uint64_t != 0 {
        return 0 as ::core::ffi::c_int;
    }
    if (*c).tty.flags & TTY_FREEZE != 0 {
        return 0 as ::core::ffi::c_int;
    }
    return 1 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_write(
    mut cmdfn: Option<unsafe extern "C" fn(*mut tty, *const tty_ctx) -> ()>,
    mut ctx: *mut tty_ctx,
) {
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    let mut state: ::core::ffi::c_int = 0;
    if (*ctx).set_client_cb.is_none() {
        return;
    }
    c = server_clients.tqh_first;
    while !c.is_null() {
        if tty_client_ready(ctx, c) != 0 {
            state = (*ctx).set_client_cb.expect("non-null function pointer")(ctx, c);
            if state == -1 as ::core::ffi::c_int {
                break;
            }
            if state != 0 as ::core::ffi::c_int {
                cmdfn.expect("non-null function pointer")(&raw mut (*c).tty, ctx);
            }
        }
        c = (*c).entry.tqe_next;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_cmd_insertcharacter(mut tty: *mut tty, mut ctx: *const tty_ctx) {
    let mut c: *mut client = (*tty).client;
    if (*ctx).flags & TTY_CTX_WINDOW_BIGGER != 0
        || !((*ctx).xoff == 0 as ::core::ffi::c_int && (*ctx).sx >= (*tty).sx)
        || tty_fake_bce(tty, &raw const (*ctx).defaults, (*ctx).bg) != 0
        || tty_term_has((*tty).term, tty_code_code::TTYC_ICH) == 0
            && tty_term_has((*tty).term, tty_code_code::TTYC_ICH1) == 0
        || (*c).overlay_check.is_some()
    {
        tty_draw_pane(tty, ctx, (*ctx).ocy);
        return;
    }
    tty_default_attributes(tty, (*ctx).bg, &raw const (*ctx).style_ctx);
    tty_cursor_pane(tty, ctx, (*ctx).ocx, (*ctx).ocy);
    tty_emulate_repeat(
        tty,
        tty_code_code::TTYC_ICH,
        tty_code_code::TTYC_ICH1,
        (*ctx).c2rust_unnamed.n,
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_cmd_deletecharacter(mut tty: *mut tty, mut ctx: *const tty_ctx) {
    let mut c: *mut client = (*tty).client;
    if (*ctx).flags & TTY_CTX_WINDOW_BIGGER != 0
        || !((*ctx).xoff == 0 as ::core::ffi::c_int && (*ctx).sx >= (*tty).sx)
        || tty_fake_bce(tty, &raw const (*ctx).defaults, (*ctx).bg) != 0
        || tty_term_has((*tty).term, tty_code_code::TTYC_DCH) == 0
            && tty_term_has((*tty).term, tty_code_code::TTYC_DCH1) == 0
        || (*c).overlay_check.is_some()
    {
        tty_draw_pane(tty, ctx, (*ctx).ocy);
        return;
    }
    tty_default_attributes(tty, (*ctx).bg, &raw const (*ctx).style_ctx);
    tty_cursor_pane(tty, ctx, (*ctx).ocx, (*ctx).ocy);
    tty_emulate_repeat(
        tty,
        tty_code_code::TTYC_DCH,
        tty_code_code::TTYC_DCH1,
        (*ctx).c2rust_unnamed.n,
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_cmd_clearcharacter(mut tty: *mut tty, mut ctx: *const tty_ctx) {
    tty_default_attributes(tty, (*ctx).bg, &raw const (*ctx).style_ctx);
    tty_clear_pane_line(
        tty,
        ctx,
        (*ctx).ocy,
        (*ctx).ocx,
        (*ctx).c2rust_unnamed.n,
        (*ctx).bg,
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_cmd_insertline(mut tty: *mut tty, mut ctx: *const tty_ctx) {
    let mut c: *mut client = (*tty).client;
    if (*ctx).flags & TTY_CTX_WINDOW_BIGGER != 0
        || !((*ctx).xoff == 0 as ::core::ffi::c_int && (*ctx).sx >= (*tty).sx)
        || tty_fake_bce(tty, &raw const (*ctx).defaults, (*ctx).bg) != 0
        || tty_term_has((*tty).term, tty_code_code::TTYC_CSR) == 0
        || tty_term_has((*tty).term, tty_code_code::TTYC_IL1) == 0
        || (*ctx).sx == 1 as u_int
        || (*ctx).sy == 1 as u_int
        || (*c).overlay_check.is_some()
    {
        tty_redraw_region(tty, ctx);
        return;
    }
    tty_default_attributes(tty, (*ctx).bg, &raw const (*ctx).style_ctx);
    tty_region_pane(tty, ctx, (*ctx).orupper, (*ctx).orlower);
    tty_margin_off(tty);
    tty_cursor_pane(tty, ctx, (*ctx).ocx, (*ctx).ocy);
    tty_emulate_repeat(
        tty,
        tty_code_code::TTYC_IL,
        tty_code_code::TTYC_IL1,
        (*ctx).c2rust_unnamed.n,
    );
    (*tty).cy = UINT_MAX as u_int;
    (*tty).cx = (*tty).cy;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_cmd_deleteline(mut tty: *mut tty, mut ctx: *const tty_ctx) {
    let mut c: *mut client = (*tty).client;
    if (*ctx).flags & TTY_CTX_WINDOW_BIGGER != 0
        || !((*ctx).xoff == 0 as ::core::ffi::c_int && (*ctx).sx >= (*tty).sx)
        || tty_fake_bce(tty, &raw const (*ctx).defaults, (*ctx).bg) != 0
        || tty_term_has((*tty).term, tty_code_code::TTYC_CSR) == 0
        || tty_term_has((*tty).term, tty_code_code::TTYC_DL1) == 0
        || (*ctx).sx == 1 as u_int
        || (*ctx).sy == 1 as u_int
        || (*c).overlay_check.is_some()
    {
        tty_redraw_region(tty, ctx);
        return;
    }
    tty_default_attributes(tty, (*ctx).bg, &raw const (*ctx).style_ctx);
    tty_region_pane(tty, ctx, (*ctx).orupper, (*ctx).orlower);
    tty_margin_off(tty);
    tty_cursor_pane(tty, ctx, (*ctx).ocx, (*ctx).ocy);
    tty_emulate_repeat(
        tty,
        tty_code_code::TTYC_DL,
        tty_code_code::TTYC_DL1,
        (*ctx).c2rust_unnamed.n,
    );
    (*tty).cy = UINT_MAX as u_int;
    (*tty).cx = (*tty).cy;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_cmd_clearline(mut tty: *mut tty, mut ctx: *const tty_ctx) {
    tty_default_attributes(tty, (*ctx).bg, &raw const (*ctx).style_ctx);
    tty_clear_pane_line(tty, ctx, (*ctx).ocy, 0 as u_int, (*ctx).sx, (*ctx).bg);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_cmd_clearendofline(mut tty: *mut tty, mut ctx: *const tty_ctx) {
    let mut nx: u_int = (*ctx).sx.wrapping_sub((*ctx).ocx);
    tty_default_attributes(tty, (*ctx).bg, &raw const (*ctx).style_ctx);
    tty_clear_pane_line(tty, ctx, (*ctx).ocy, (*ctx).ocx, nx, (*ctx).bg);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_cmd_clearstartofline(mut tty: *mut tty, mut ctx: *const tty_ctx) {
    tty_default_attributes(tty, (*ctx).bg, &raw const (*ctx).style_ctx);
    tty_clear_pane_line(
        tty,
        ctx,
        (*ctx).ocy,
        0 as u_int,
        (*ctx).ocx.wrapping_add(1 as u_int),
        (*ctx).bg,
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_cmd_reverseindex(mut tty: *mut tty, mut ctx: *const tty_ctx) {
    let mut c: *mut client = (*tty).client;
    if (*ctx).ocy != (*ctx).orupper {
        return;
    }
    if (*ctx).flags & TTY_CTX_WINDOW_BIGGER != 0
        || !((*ctx).xoff == 0 as ::core::ffi::c_int && (*ctx).sx >= (*tty).sx)
            && (*(*tty).term).flags & TERM_DECSLRM == 0
        || tty_fake_bce(tty, &raw const (*ctx).defaults, 8 as u_int) != 0
        || tty_term_has((*tty).term, tty_code_code::TTYC_CSR) == 0
        || tty_term_has((*tty).term, tty_code_code::TTYC_RI) == 0
            && tty_term_has((*tty).term, tty_code_code::TTYC_RIN) == 0
        || (*ctx).sx == 1 as u_int
        || (*ctx).sy == 1 as u_int
        || (*c).overlay_check.is_some()
    {
        tty_redraw_region(tty, ctx);
        return;
    }
    tty_default_attributes(tty, (*ctx).bg, &raw const (*ctx).style_ctx);
    tty_region_pane(tty, ctx, (*ctx).orupper, (*ctx).orlower);
    tty_margin_pane(tty, ctx);
    tty_cursor_pane(tty, ctx, (*ctx).ocx, (*ctx).orupper);
    if tty_term_has((*tty).term, tty_code_code::TTYC_RI) != 0 {
        tty_putcode(tty, tty_code_code::TTYC_RI);
    } else {
        tty_putcode_i(tty, tty_code_code::TTYC_RIN, 1 as ::core::ffi::c_int);
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_cmd_linefeed(mut tty: *mut tty, mut ctx: *const tty_ctx) {
    let mut c: *mut client = (*tty).client;
    if (*ctx).ocy != (*ctx).orlower {
        return;
    }
    if (*ctx).flags & TTY_CTX_WINDOW_BIGGER != 0
        || !((*ctx).xoff == 0 as ::core::ffi::c_int && (*ctx).sx >= (*tty).sx)
            && (*(*tty).term).flags & TERM_DECSLRM == 0
        || tty_fake_bce(tty, &raw const (*ctx).defaults, 8 as u_int) != 0
        || tty_term_has((*tty).term, tty_code_code::TTYC_CSR) == 0
        || (*ctx).sx == 1 as u_int
        || (*ctx).sy == 1 as u_int
        || (*c).overlay_check.is_some()
    {
        tty_redraw_region(tty, ctx);
        return;
    }
    tty_default_attributes(tty, (*ctx).bg, &raw const (*ctx).style_ctx);
    tty_region_pane(tty, ctx, (*ctx).orupper, (*ctx).orlower);
    tty_margin_pane(tty, ctx);
    if ((*ctx).xoff as u_int).wrapping_add((*ctx).ocx) > (*tty).rright {
        if (*(*tty).term).flags & TERM_DECSLRM == 0 {
            tty_cursor(
                tty,
                0 as u_int,
                ((*ctx).yoff as u_int).wrapping_add((*ctx).ocy),
            );
        } else {
            tty_cursor(
                tty,
                (*tty).rright,
                ((*ctx).yoff as u_int).wrapping_add((*ctx).ocy),
            );
        }
    } else {
        tty_cursor_pane(tty, ctx, (*ctx).ocx, (*ctx).ocy);
    }
    tty_putc(tty, '\n' as u_char);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_cmd_scrollup(mut tty: *mut tty, mut ctx: *const tty_ctx) {
    let mut c: *mut client = (*tty).client;
    let mut i: u_int = 0;
    if (*ctx).flags & TTY_CTX_WINDOW_BIGGER != 0
        || !((*ctx).xoff == 0 as ::core::ffi::c_int && (*ctx).sx >= (*tty).sx)
            && (*(*tty).term).flags & TERM_DECSLRM == 0
        || tty_fake_bce(tty, &raw const (*ctx).defaults, 8 as u_int) != 0
        || tty_term_has((*tty).term, tty_code_code::TTYC_CSR) == 0
        || (*ctx).sx == 1 as u_int
        || (*ctx).sy == 1 as u_int
        || (*c).overlay_check.is_some()
    {
        tty_redraw_region(tty, ctx);
        return;
    }
    tty_default_attributes(tty, (*ctx).bg, &raw const (*ctx).style_ctx);
    tty_region_pane(tty, ctx, (*ctx).orupper, (*ctx).orlower);
    tty_margin_pane(tty, ctx);
    if (*ctx).c2rust_unnamed.n == 1 as u_int
        || tty_term_has((*tty).term, tty_code_code::TTYC_INDN) == 0
    {
        if (*(*tty).term).flags & TERM_DECSLRM == 0 {
            tty_cursor(tty, 0 as u_int, (*tty).rlower);
        } else {
            tty_cursor(tty, (*tty).rright, (*tty).rlower);
        }
        i = 0 as u_int;
        while i < (*ctx).c2rust_unnamed.n {
            tty_putc(tty, '\n' as u_char);
            i = i.wrapping_add(1);
        }
    } else {
        if (*tty).cy == UINT_MAX {
            tty_cursor(tty, 0 as u_int, 0 as u_int);
        } else {
            tty_cursor(tty, 0 as u_int, (*tty).cy);
        }
        tty_putcode_i(
            tty,
            tty_code_code::TTYC_INDN,
            (*ctx).c2rust_unnamed.n as ::core::ffi::c_int,
        );
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_cmd_scrolldown(mut tty: *mut tty, mut ctx: *const tty_ctx) {
    let mut i: u_int = 0;
    let mut c: *mut client = (*tty).client;
    if (*ctx).flags & TTY_CTX_WINDOW_BIGGER != 0
        || !((*ctx).xoff == 0 as ::core::ffi::c_int && (*ctx).sx >= (*tty).sx)
            && (*(*tty).term).flags & TERM_DECSLRM == 0
        || tty_fake_bce(tty, &raw const (*ctx).defaults, 8 as u_int) != 0
        || tty_term_has((*tty).term, tty_code_code::TTYC_CSR) == 0
        || tty_term_has((*tty).term, tty_code_code::TTYC_RI) == 0
            && tty_term_has((*tty).term, tty_code_code::TTYC_RIN) == 0
        || (*ctx).sx == 1 as u_int
        || (*ctx).sy == 1 as u_int
        || (*c).overlay_check.is_some()
    {
        tty_redraw_region(tty, ctx);
        return;
    }
    tty_default_attributes(tty, (*ctx).bg, &raw const (*ctx).style_ctx);
    tty_region_pane(tty, ctx, (*ctx).orupper, (*ctx).orlower);
    tty_margin_pane(tty, ctx);
    tty_cursor_pane(tty, ctx, (*ctx).ocx, (*ctx).orupper);
    if tty_term_has((*tty).term, tty_code_code::TTYC_RIN) != 0 {
        tty_putcode_i(
            tty,
            tty_code_code::TTYC_RIN,
            (*ctx).c2rust_unnamed.n as ::core::ffi::c_int,
        );
    } else {
        i = 0 as u_int;
        while i < (*ctx).c2rust_unnamed.n {
            tty_putcode(tty, tty_code_code::TTYC_RI);
            i = i.wrapping_add(1);
        }
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_cmd_clearendofscreen(mut tty: *mut tty, mut ctx: *const tty_ctx) {
    let mut px: u_int = 0;
    let mut py: u_int = 0;
    let mut nx: u_int = 0;
    let mut ny: u_int = 0;
    tty_default_attributes(tty, (*ctx).bg, &raw const (*ctx).style_ctx);
    tty_region_pane(tty, ctx, 0 as u_int, (*ctx).sy.wrapping_sub(1 as u_int));
    tty_margin_off(tty);
    px = 0 as u_int;
    nx = (*ctx).sx;
    py = (*ctx).ocy.wrapping_add(1 as u_int);
    ny = (*ctx).sy.wrapping_sub((*ctx).ocy).wrapping_sub(1 as u_int);
    tty_clear_pane_area(tty, ctx, py, ny, px, nx, (*ctx).bg);
    px = (*ctx).ocx;
    nx = (*ctx).sx.wrapping_sub((*ctx).ocx);
    py = (*ctx).ocy;
    tty_clear_pane_line(tty, ctx, py, px, nx, (*ctx).bg);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_cmd_clearstartofscreen(mut tty: *mut tty, mut ctx: *const tty_ctx) {
    let mut px: u_int = 0;
    let mut py: u_int = 0;
    let mut nx: u_int = 0;
    let mut ny: u_int = 0;
    tty_default_attributes(tty, (*ctx).bg, &raw const (*ctx).style_ctx);
    tty_region_pane(tty, ctx, 0 as u_int, (*ctx).sy.wrapping_sub(1 as u_int));
    tty_margin_off(tty);
    px = 0 as u_int;
    nx = (*ctx).sx;
    py = 0 as u_int;
    ny = (*ctx).ocy;
    tty_clear_pane_area(tty, ctx, py, ny, px, nx, (*ctx).bg);
    px = 0 as u_int;
    nx = (*ctx).ocx.wrapping_add(1 as u_int);
    py = (*ctx).ocy;
    tty_clear_pane_line(tty, ctx, py, px, nx, (*ctx).bg);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_cmd_clearscreen(mut tty: *mut tty, mut ctx: *const tty_ctx) {
    let mut px: u_int = 0;
    let mut py: u_int = 0;
    let mut nx: u_int = 0;
    let mut ny: u_int = 0;
    tty_default_attributes(tty, (*ctx).bg, &raw const (*ctx).style_ctx);
    tty_region_pane(tty, ctx, 0 as u_int, (*ctx).sy.wrapping_sub(1 as u_int));
    tty_margin_off(tty);
    px = 0 as u_int;
    nx = (*ctx).sx;
    py = 0 as u_int;
    ny = (*ctx).sy;
    tty_clear_pane_area(tty, ctx, py, ny, px, nx, (*ctx).bg);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_cmd_alignmenttest(mut tty: *mut tty, mut ctx: *const tty_ctx) {
    let mut c: *mut client = (*tty).client;
    let mut i: u_int = 0;
    let mut j: u_int = 0;
    if (*ctx).flags & TTY_CTX_WINDOW_BIGGER != 0 || (*c).overlay_check.is_some() {
        (*ctx).redraw_cb.expect("non-null function pointer")(ctx);
        return;
    }
    tty_attributes(
        tty,
        &raw const grid_default_cell,
        &raw const (*ctx).style_ctx,
    );
    tty_region_pane(tty, ctx, 0 as u_int, (*ctx).sy.wrapping_sub(1 as u_int));
    tty_margin_off(tty);
    j = 0 as u_int;
    while j < (*ctx).sy {
        tty_cursor_pane(tty, ctx, 0 as u_int, j);
        i = 0 as u_int;
        while i < (*ctx).sx {
            tty_putc(tty, 'E' as u_char);
            i = i.wrapping_add(1);
        }
        j = j.wrapping_add(1);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_cmd_cell(mut tty: *mut tty, mut ctx: *const tty_ctx) {
    let mut gcp: *const grid_cell = (*ctx).cell;
    let mut s: *mut screen = (*ctx).s;
    let mut r: *mut visible_ranges = ::core::ptr::null_mut::<visible_ranges>();
    let mut px: u_int = 0;
    let mut py: u_int = 0;
    let mut i: u_int = 0;
    let mut vis: u_int = 0 as u_int;
    px = ((*ctx).xoff as u_int)
        .wrapping_add((*ctx).ocx)
        .wrapping_sub((*ctx).wox);
    py = ((*ctx).yoff as u_int)
        .wrapping_add((*ctx).ocy)
        .wrapping_sub((*ctx).woy);
    if tty_is_visible(tty, ctx, (*ctx).ocx, (*ctx).ocy, 1 as u_int, 1 as u_int) == 0 {
        return;
    }
    if (*gcp).data.width as ::core::ffi::c_int == 1 as ::core::ffi::c_int
        && tty_check_overlay(tty, px, py) == 0
    {
        return;
    }
    if (*gcp).data.width as ::core::ffi::c_int > 1 as ::core::ffi::c_int {
        r = tty_check_overlay_range(tty, px, py, (*gcp).data.width as u_int);
        i = 0 as u_int;
        while i < (*r).used {
            vis = vis.wrapping_add((*(*r).ranges.offset(i as isize)).nx);
            i = i.wrapping_add(1);
        }
        if vis < (*gcp).data.width as u_int {
            tty_draw_line(
                tty,
                s,
                (*s).cx,
                (*s).cy,
                (*gcp).data.width as u_int,
                px,
                py,
                &raw const (*ctx).style_ctx,
            );
            return;
        }
    }
    if ((*ctx).xoff as u_int)
        .wrapping_add((*ctx).ocx)
        .wrapping_sub((*ctx).wox)
        > (*tty).sx.wrapping_sub(1 as u_int)
        && (*ctx).ocy == (*ctx).orlower
        && ((*ctx).xoff == 0 as ::core::ffi::c_int && (*ctx).sx >= (*tty).sx)
    {
        tty_region_pane(tty, ctx, (*ctx).orupper, (*ctx).orlower);
    }
    tty_margin_off(tty);
    if (*ctx).flags & TTY_CTX_CELL_INVALIDATE != 0 {
        tty_invalidate(tty);
    }
    tty_cursor_pane_unless_wrap(tty, ctx, (*ctx).ocx, (*ctx).ocy);
    tty_cell(tty, (*ctx).cell, &raw const (*ctx).style_ctx);
    if (*ctx).flags & TTY_CTX_CELL_INVALIDATE != 0 {
        tty_invalidate(tty);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_cmd_cells(mut tty: *mut tty, mut ctx: *const tty_ctx) {
    let mut r: *mut visible_ranges = ::core::ptr::null_mut::<visible_ranges>();
    let mut ri: *mut visible_range = ::core::ptr::null_mut::<visible_range>();
    let mut i: u_int = 0;
    let mut px: u_int = 0;
    let mut py: u_int = 0;
    let mut cx: u_int = 0;
    let mut cp: *const ::core::ffi::c_char = (*ctx).c2rust_unnamed.data.data;
    let mut n: size_t = (*ctx).c2rust_unnamed.data.size;
    if tty_is_visible(tty, ctx, (*ctx).ocx, (*ctx).ocy, n as u_int, 1 as u_int) == 0 {
        return;
    }
    if (*ctx).flags & TTY_CTX_WINDOW_BIGGER != 0
        && (((*ctx).xoff as u_int).wrapping_add((*ctx).ocx) < (*ctx).wox
            || (((*ctx).xoff as u_int).wrapping_add((*ctx).ocx) as size_t).wrapping_add(n)
                > (*ctx).wox.wrapping_add((*ctx).wsx) as size_t)
    {
        if !(*ctx).flags & TTY_CTX_WRAPPED != 0
            || !((*ctx).xoff == 0 as ::core::ffi::c_int && (*ctx).sx >= (*tty).sx)
            || (*(*tty).term).flags & TERM_NOAM != 0
            || ((*ctx).xoff as u_int).wrapping_add((*ctx).ocx) != 0 as u_int
            || ((*ctx).yoff as u_int).wrapping_add((*ctx).ocy) != (*tty).cy.wrapping_add(1 as u_int)
            || (*tty).cx < (*tty).sx
            || (*tty).cy == (*tty).rlower
        {
            tty_draw_pane(tty, ctx, (*ctx).ocy);
        } else {
            (*ctx).redraw_cb.expect("non-null function pointer")(ctx);
        }
        return;
    }
    tty_margin_off(tty);
    tty_cursor_pane_unless_wrap(tty, ctx, (*ctx).ocx, (*ctx).ocy);
    tty_attributes(tty, (*ctx).cell, &raw const (*ctx).style_ctx);
    px = ((*ctx).xoff as u_int)
        .wrapping_add((*ctx).ocx)
        .wrapping_sub((*ctx).wox);
    py = ((*ctx).yoff as u_int)
        .wrapping_add((*ctx).ocy)
        .wrapping_sub((*ctx).woy);
    r = tty_check_overlay_range(tty, px, py, n as u_int);
    i = 0 as u_int;
    while i < (*r).used {
        ri = (*r).ranges.offset(i as isize);
        if (*ri).nx != 0 as u_int {
            cx = (*ri)
                .px
                .wrapping_sub((*ctx).xoff as u_int)
                .wrapping_add((*ctx).wox);
            tty_cursor_pane_unless_wrap(tty, ctx, cx, (*ctx).ocy);
            tty_putn(
                tty,
                cp.offset((*ri).px as isize).offset(-(px as isize)) as *const ::core::ffi::c_void,
                (*ri).nx as size_t,
                (*ri).nx,
            );
        }
        i = i.wrapping_add(1);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_cmd_setselection(mut tty: *mut tty, mut ctx: *const tty_ctx) {
    tty_set_selection(
        tty,
        (*ctx).c2rust_unnamed.sel.clip,
        (*ctx).c2rust_unnamed.sel.data,
        (*ctx).c2rust_unnamed.sel.size,
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_set_selection(
    mut tty: *mut tty,
    mut clip: *const ::core::ffi::c_char,
    mut buf: *const ::core::ffi::c_char,
    mut len: size_t,
) {
    let mut encoded: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut size: size_t = 0;
    if !(*tty).flags & TTY_STARTED != 0 {
        return;
    }
    if tty_term_has((*tty).term, tty_code_code::TTYC_MS) == 0 {
        return;
    }
    size = (4 as size_t)
        .wrapping_mul(len.wrapping_add(2 as size_t).wrapping_div(3 as size_t))
        .wrapping_add(1 as size_t);
    encoded = xmalloc(size) as *mut ::core::ffi::c_char;
    __b64_ntop(buf as *const ::core::ffi::c_uchar, len, encoded, size);
    (*tty).flags |= TTY_NOBLOCK;
    tty_putcode_ss(tty, tty_code_code::TTYC_MS, clip, encoded);
    free(encoded as *mut ::core::ffi::c_void);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_cmd_rawstring(mut tty: *mut tty, mut ctx: *const tty_ctx) {
    (*tty).flags |= TTY_NOBLOCK;
    tty_add(
        tty,
        (*ctx).c2rust_unnamed.data.data,
        (*ctx).c2rust_unnamed.data.size,
    );
    tty_invalidate(tty);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_cmd_syncstart(mut tty: *mut tty, mut ctx: *const tty_ctx) {
    let mut c: *mut client = (*tty).client;
    if (*ctx).flags & TTY_CTX_OVERLAY_SYNC != 0 && (*ctx).flags & TTY_CTX_SYNC != 0 {
        tty_sync_start(tty);
    } else if !(*ctx).flags & TTY_CTX_OVERLAY_SYNC != 0 {
        if (*ctx).flags & TTY_CTX_SYNC != 0 || (*c).overlay_draw.is_some() {
            tty_sync_start(tty);
        }
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_cell(
    mut tty: *mut tty,
    mut gc: *const grid_cell,
    mut style_ctx: *const tty_style_ctx,
) {
    let mut gcp: *const grid_cell = ::core::ptr::null::<grid_cell>();
    if (*(*tty).term).flags & TERM_NOAM != 0
        && (*tty).cy == (*tty).sy.wrapping_sub(1 as u_int)
        && (*tty).cx == (*tty).sx.wrapping_sub(1 as u_int)
    {
        return;
    }
    if (*gc).flags as ::core::ffi::c_int & GRID_FLAG_PADDING != 0 {
        return;
    }
    if tty_check_overlay(tty, (*tty).cx, (*tty).cy) == 0 {
        return;
    }
    gcp = tty_check_codeset(tty, gc);
    tty_attributes(tty, gcp, style_ctx);
    if (*gcp).data.size as ::core::ffi::c_int == 1 as ::core::ffi::c_int {
        if (*(&raw const (*gcp).data.data as *const u_char) as ::core::ffi::c_int)
            < 0x20 as ::core::ffi::c_int
            || *(&raw const (*gcp).data.data as *const u_char) as ::core::ffi::c_int
                == 0x7f as ::core::ffi::c_int
        {
            return;
        }
        tty_putc(tty, *(&raw const (*gcp).data.data as *const u_char));
        return;
    }
    tty_putn(
        tty,
        &raw const (*gcp).data.data as *const u_char as *const ::core::ffi::c_void,
        (*gcp).data.size as size_t,
        (*gcp).data.width as u_int,
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_reset(mut tty: *mut tty) {
    let mut gc: *mut grid_cell = &raw mut (*tty).cell;
    if grid_cells_equal(gc, &raw const grid_default_cell) == 0 {
        if (*gc).link != 0 as u_int {
            tty_putcode_ss(
                tty,
                tty_code_code::TTYC_HLS,
                b"\0".as_ptr() as *const ::core::ffi::c_char,
                b"\0".as_ptr() as *const ::core::ffi::c_char,
            );
        }
        if (*gc).attr as ::core::ffi::c_int & GRID_ATTR_CHARSET != 0 && tty_acs_needed(tty) != 0 {
            tty_putcode(tty, tty_code_code::TTYC_RMACS);
        }
        tty_putcode(tty, tty_code_code::TTYC_SGR0);
        memcpy(
            gc as *mut ::core::ffi::c_void,
            &raw const grid_default_cell as *const ::core::ffi::c_void,
            ::core::mem::size_of::<grid_cell>(),
        );
    }
    memcpy(
        &raw mut (*tty).last_cell as *mut ::core::ffi::c_void,
        &raw const grid_default_cell as *const ::core::ffi::c_void,
        ::core::mem::size_of::<grid_cell>(),
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_invalidate(mut tty: *mut tty) {
    memcpy(
        &raw mut (*tty).cell as *mut ::core::ffi::c_void,
        &raw const grid_default_cell as *const ::core::ffi::c_void,
        ::core::mem::size_of::<grid_cell>(),
    );
    memcpy(
        &raw mut (*tty).last_cell as *mut ::core::ffi::c_void,
        &raw const grid_default_cell as *const ::core::ffi::c_void,
        ::core::mem::size_of::<grid_cell>(),
    );
    (*tty).cy = UINT_MAX as u_int;
    (*tty).cx = (*tty).cy;
    (*tty).rleft = UINT_MAX as u_int;
    (*tty).rupper = (*tty).rleft;
    (*tty).rright = UINT_MAX as u_int;
    (*tty).rlower = (*tty).rright;
    if (*tty).flags & TTY_STARTED != 0 {
        if (*(*tty).term).flags & TERM_DECSLRM != 0 {
            tty_putcode(tty, tty_code_code::TTYC_ENMG);
        }
        tty_putcode(tty, tty_code_code::TTYC_SGR0);
        (*tty).mode = ALL_MODES;
        tty_update_mode(tty, MODE_CURSOR, ::core::ptr::null_mut::<screen>());
        tty_cursor(tty, 0 as u_int, 0 as u_int);
        tty_region_off(tty);
        tty_margin_off(tty);
    } else {
        (*tty).mode = MODE_CURSOR;
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_region_off(mut tty: *mut tty) {
    tty_region(tty, 0 as u_int, (*tty).sy.wrapping_sub(1 as u_int));
}
unsafe extern "C" fn tty_region_pane(
    mut tty: *mut tty,
    mut ctx: *const tty_ctx,
    mut rupper: u_int,
    mut rlower: u_int,
) {
    tty_region(
        tty,
        ((*ctx).yoff as u_int)
            .wrapping_add(rupper)
            .wrapping_sub((*ctx).woy),
        ((*ctx).yoff as u_int)
            .wrapping_add(rlower)
            .wrapping_sub((*ctx).woy),
    );
}
unsafe extern "C" fn tty_region(mut tty: *mut tty, mut rupper: u_int, mut rlower: u_int) {
    if (*tty).rlower == rlower && (*tty).rupper == rupper {
        return;
    }
    if tty_term_has((*tty).term, tty_code_code::TTYC_CSR) == 0 {
        return;
    }
    (*tty).rupper = rupper;
    (*tty).rlower = rlower;
    if (*tty).cx >= (*tty).sx {
        if (*tty).cy == UINT_MAX {
            tty_cursor(tty, 0 as u_int, 0 as u_int);
        } else {
            tty_cursor(tty, 0 as u_int, (*tty).cy);
        }
    }
    tty_putcode_ii(
        tty,
        tty_code_code::TTYC_CSR,
        (*tty).rupper as ::core::ffi::c_int,
        (*tty).rlower as ::core::ffi::c_int,
    );
    (*tty).cy = UINT_MAX as u_int;
    (*tty).cx = (*tty).cy;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_margin_off(mut tty: *mut tty) {
    tty_margin(tty, 0 as u_int, (*tty).sx.wrapping_sub(1 as u_int));
}
unsafe extern "C" fn tty_margin_pane(mut tty: *mut tty, mut ctx: *const tty_ctx) {
    let mut l: ::core::ffi::c_int = 0;
    let mut r: ::core::ffi::c_int = 0;
    l = ((*ctx).xoff as u_int).wrapping_sub((*ctx).wox) as ::core::ffi::c_int;
    r = ((*ctx).xoff as u_int)
        .wrapping_add((*ctx).sx)
        .wrapping_sub(1 as u_int)
        .wrapping_sub((*ctx).wox) as ::core::ffi::c_int;
    if l < 0 as ::core::ffi::c_int {
        l = 0 as ::core::ffi::c_int;
    }
    if l > (*ctx).wsx as ::core::ffi::c_int {
        l = (*ctx).wsx as ::core::ffi::c_int;
    }
    if r < 0 as ::core::ffi::c_int {
        r = 0 as ::core::ffi::c_int;
    }
    if r > (*ctx).wsx as ::core::ffi::c_int {
        r = (*ctx).wsx as ::core::ffi::c_int;
    }
    tty_margin(tty, l as u_int, r as u_int);
}
unsafe extern "C" fn tty_margin(mut tty: *mut tty, mut rleft: u_int, mut rright: u_int) {
    if (*(*tty).term).flags & TERM_DECSLRM == 0 {
        return;
    }
    if (*tty).rleft == rleft && (*tty).rright == rright {
        return;
    }
    tty_putcode_ii(
        tty,
        tty_code_code::TTYC_CSR,
        (*tty).rupper as ::core::ffi::c_int,
        (*tty).rlower as ::core::ffi::c_int,
    );
    (*tty).rleft = rleft;
    (*tty).rright = rright;
    if rleft == 0 as u_int && rright == (*tty).sx.wrapping_sub(1 as u_int) {
        tty_putcode(tty, tty_code_code::TTYC_CLMG);
    } else {
        tty_putcode_ii(
            tty,
            tty_code_code::TTYC_CMG,
            rleft as ::core::ffi::c_int,
            rright as ::core::ffi::c_int,
        );
    }
    (*tty).cy = UINT_MAX as u_int;
    (*tty).cx = (*tty).cy;
}
unsafe extern "C" fn tty_cursor_pane_unless_wrap(
    mut tty: *mut tty,
    mut ctx: *const tty_ctx,
    mut cx: u_int,
    mut cy: u_int,
) {
    if !(*ctx).flags & TTY_CTX_WRAPPED != 0
        || !((*ctx).xoff == 0 as ::core::ffi::c_int && (*ctx).sx >= (*tty).sx)
        || (*(*tty).term).flags & TERM_NOAM != 0
        || ((*ctx).xoff as u_int).wrapping_add(cx) != 0 as u_int
        || ((*ctx).yoff as u_int).wrapping_add(cy) != (*tty).cy.wrapping_add(1 as u_int)
        || (*tty).cx < (*tty).sx
        || (*tty).cy == (*tty).rlower
    {
        tty_cursor_pane(tty, ctx, cx, cy);
    } else {
        log_debug(
            b"%s: will wrap at %u,%u\0".as_ptr() as *const ::core::ffi::c_char,
            b"tty_cursor_pane_unless_wrap\0".as_ptr() as *const ::core::ffi::c_char,
            (*tty).cx,
            (*tty).cy,
        );
    };
}
unsafe extern "C" fn tty_cursor_pane(
    mut tty: *mut tty,
    mut ctx: *const tty_ctx,
    mut cx: u_int,
    mut cy: u_int,
) {
    tty_cursor(
        tty,
        ((*ctx).xoff as u_int)
            .wrapping_add(cx)
            .wrapping_sub((*ctx).wox),
        ((*ctx).yoff as u_int)
            .wrapping_add(cy)
            .wrapping_sub((*ctx).woy),
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_cursor(mut tty: *mut tty, mut cx: u_int, mut cy: u_int) {
    let mut term: *mut tty_term = (*tty).term;
    let mut thisx: u_int = 0;
    let mut thisy: u_int = 0;
    let mut change: ::core::ffi::c_int = 0;
    if (*tty).flags & TTY_BLOCK != 0 {
        return;
    }
    thisx = (*tty).cx;
    thisy = (*tty).cy;
    if cx == thisx && cy == thisy && cx == (*tty).sx {
        return;
    }
    if cx > (*tty).sx.wrapping_sub(1 as u_int) {
        log_debug(
            b"%s: x too big %u > %u\0".as_ptr() as *const ::core::ffi::c_char,
            b"tty_cursor\0".as_ptr() as *const ::core::ffi::c_char,
            cx,
            (*tty).sx.wrapping_sub(1 as u_int),
        );
        cx = (*tty).sx.wrapping_sub(1 as u_int);
    }
    if cx == thisx && cy == thisy {
        return;
    }
    '_out: {
        if thisx <= (*tty).sx.wrapping_sub(1 as u_int) {
            if cx == 0 as u_int
                && cy == 0 as u_int
                && tty_term_has(term, tty_code_code::TTYC_HOME) != 0
            {
                tty_putcode(tty, tty_code_code::TTYC_HOME);
                break '_out;
            } else if cx == 0 as u_int
                && cy == thisy.wrapping_add(1 as u_int)
                && thisy != (*tty).rlower
                && ((*(*tty).term).flags & TERM_DECSLRM == 0 || (*tty).rleft == 0 as u_int)
            {
                tty_putc(tty, '\r' as u_char);
                tty_putc(tty, '\n' as u_char);
                break '_out;
            } else if cy == thisy {
                if cx == 0 as u_int
                    && ((*(*tty).term).flags & TERM_DECSLRM == 0 || (*tty).rleft == 0 as u_int)
                {
                    tty_putc(tty, '\r' as u_char);
                    break '_out;
                } else if cx == thisx.wrapping_sub(1 as u_int)
                    && tty_term_has(term, tty_code_code::TTYC_CUB1) != 0
                {
                    tty_putcode(tty, tty_code_code::TTYC_CUB1);
                    break '_out;
                } else if cx == thisx.wrapping_add(1 as u_int)
                    && tty_term_has(term, tty_code_code::TTYC_CUF1) != 0
                {
                    tty_putcode(tty, tty_code_code::TTYC_CUF1);
                    break '_out;
                } else {
                    change = thisx.wrapping_sub(cx) as ::core::ffi::c_int;
                    if abs(change) as u_int > cx && tty_term_has(term, tty_code_code::TTYC_HPA) != 0
                    {
                        tty_putcode_i(tty, tty_code_code::TTYC_HPA, cx as ::core::ffi::c_int);
                        break '_out;
                    } else if change > 0 as ::core::ffi::c_int
                        && tty_term_has(term, tty_code_code::TTYC_CUB) != 0
                        && (*(*tty).term).flags & TERM_DECSLRM == 0
                    {
                        if change == 2 as ::core::ffi::c_int
                            && tty_term_has(term, tty_code_code::TTYC_CUB1) != 0
                        {
                            tty_putcode(tty, tty_code_code::TTYC_CUB1);
                            tty_putcode(tty, tty_code_code::TTYC_CUB1);
                            break '_out;
                        } else {
                            tty_putcode_i(tty, tty_code_code::TTYC_CUB, change);
                            break '_out;
                        }
                    } else if change < 0 as ::core::ffi::c_int
                        && tty_term_has(term, tty_code_code::TTYC_CUF) != 0
                        && (*(*tty).term).flags & TERM_DECSLRM == 0
                    {
                        tty_putcode_i(tty, tty_code_code::TTYC_CUF, -change);
                        break '_out;
                    }
                }
            } else if cx == thisx {
                if thisy != (*tty).rupper
                    && cy == thisy.wrapping_sub(1 as u_int)
                    && tty_term_has(term, tty_code_code::TTYC_CUU1) != 0
                {
                    tty_putcode(tty, tty_code_code::TTYC_CUU1);
                    break '_out;
                } else if thisy != (*tty).rlower
                    && cy == thisy.wrapping_add(1 as u_int)
                    && tty_term_has(term, tty_code_code::TTYC_CUD1) != 0
                {
                    tty_putcode(tty, tty_code_code::TTYC_CUD1);
                    break '_out;
                } else {
                    change = thisy.wrapping_sub(cy) as ::core::ffi::c_int;
                    if abs(change) as u_int > cy
                        || change < 0 as ::core::ffi::c_int
                            && cy.wrapping_sub(change as u_int) > (*tty).rlower
                        || change > 0 as ::core::ffi::c_int
                            && cy.wrapping_sub(change as u_int) < (*tty).rupper
                    {
                        if tty_term_has(term, tty_code_code::TTYC_VPA) != 0 {
                            tty_putcode_i(tty, tty_code_code::TTYC_VPA, cy as ::core::ffi::c_int);
                            break '_out;
                        }
                    } else if change > 0 as ::core::ffi::c_int
                        && tty_term_has(term, tty_code_code::TTYC_CUU) != 0
                    {
                        tty_putcode_i(tty, tty_code_code::TTYC_CUU, change);
                        break '_out;
                    } else if change < 0 as ::core::ffi::c_int
                        && tty_term_has(term, tty_code_code::TTYC_CUD) != 0
                    {
                        tty_putcode_i(tty, tty_code_code::TTYC_CUD, -change);
                        break '_out;
                    }
                }
            }
        }
        tty_putcode_ii(
            tty,
            tty_code_code::TTYC_CUP,
            cy as ::core::ffi::c_int,
            cx as ::core::ffi::c_int,
        );
    }
    (*tty).cx = cx;
    (*tty).cy = cy;
}
unsafe extern "C" fn tty_hyperlink(
    mut tty: *mut tty,
    mut gc: *const grid_cell,
    mut hl: *mut hyperlinks,
) {
    let mut uri: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut id: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    if (*gc).link == (*tty).cell.link {
        return;
    }
    (*tty).cell.link = (*gc).link;
    if hl.is_null() {
        return;
    }
    if (*gc).link == 0 as u_int
        || hyperlinks_get(
            hl,
            (*gc).link,
            &raw mut uri,
            ::core::ptr::null_mut::<*const ::core::ffi::c_char>(),
            &raw mut id,
        ) == 0
    {
        tty_putcode_ss(
            tty,
            tty_code_code::TTYC_HLS,
            b"\0".as_ptr() as *const ::core::ffi::c_char,
            b"\0".as_ptr() as *const ::core::ffi::c_char,
        );
    } else {
        tty_putcode_ss(tty, tty_code_code::TTYC_HLS, id, uri);
    };
}
unsafe extern "C" fn tty_dim_default_colour(
    mut tty: *mut tty,
    mut c: ::core::ffi::c_int,
    mut foreground: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let mut theme: client_theme = client_theme::THEME_UNKNOWN;
    if !(c == 8 as ::core::ffi::c_int || c == 9 as ::core::ffi::c_int) {
        return c;
    }
    if foreground != 0 && (*tty).fg != -1 as ::core::ffi::c_int {
        return (*tty).fg;
    }
    if foreground == 0 && (*tty).bg != -1 as ::core::ffi::c_int {
        return (*tty).bg;
    }
    theme = (*(*tty).client).theme;
    if theme.0 == client_theme::THEME_DARK.0 {
        return if foreground != 0 {
            7 as ::core::ffi::c_int
        } else {
            0 as ::core::ffi::c_int
        };
    }
    if theme.0 == client_theme::THEME_LIGHT.0 {
        return if foreground != 0 {
            0 as ::core::ffi::c_int
        } else {
            7 as ::core::ffi::c_int
        };
    }
    return c;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_attributes(
    mut tty: *mut tty,
    mut gc: *const grid_cell,
    mut style_ctx: *const tty_style_ctx,
) {
    let mut tc: *mut grid_cell = &raw mut (*tty).cell;
    let mut gc2: grid_cell = grid_cell {
        data: utf8_data {
            data: [0; 32],
            have: 0,
            size: 0,
            width: 0,
        },
        attr: 0,
        flags: 0,
        fg: 0,
        bg: 0,
        us: 0,
        link: 0,
    };
    let mut palette: *mut colour_palette = ::core::ptr::null_mut::<colour_palette>();
    let mut changed: ::core::ffi::c_int = 0;
    if style_ctx.is_null() {
        style_ctx = &raw mut tty_default_style_ctx;
    }
    palette = (*style_ctx).palette;
    memcpy(
        &raw mut gc2 as *mut ::core::ffi::c_void,
        gc as *const ::core::ffi::c_void,
        ::core::mem::size_of::<grid_cell>(),
    );
    if !((*gc).flags as ::core::ffi::c_int) & GRID_FLAG_NOPALETTE != 0 {
        if gc2.fg == 8 as ::core::ffi::c_int {
            gc2.fg = (*(*style_ctx).defaults).fg;
        }
        if gc2.bg == 8 as ::core::ffi::c_int {
            gc2.bg = (*(*style_ctx).defaults).bg;
        }
        if !palette.is_null() {
            changed = colour_palette_get(palette, gc2.fg);
            if changed != -1 as ::core::ffi::c_int {
                gc2.fg = changed;
            }
            changed = colour_palette_get(palette, gc2.bg);
            if changed != -1 as ::core::ffi::c_int {
                gc2.bg = changed;
            }
        }
    }
    gc2.fg = tty_map_theme_colour(tty, gc2.fg);
    gc2.bg = tty_map_theme_colour(tty, gc2.bg);
    gc2.us = tty_map_theme_colour(tty, gc2.us);
    if (*style_ctx).dim != 0 as u_int {
        gc2.fg = tty_dim_default_colour(tty, gc2.fg, 1 as ::core::ffi::c_int);
        gc2.bg = tty_dim_default_colour(tty, gc2.bg, 0 as ::core::ffi::c_int);
        changed = colour_dim(gc2.fg, (*style_ctx).dim);
        if changed != -1 as ::core::ffi::c_int {
            gc2.fg = changed;
        }
        changed = colour_dim(gc2.bg, (*style_ctx).dim);
        if changed != -1 as ::core::ffi::c_int {
            gc2.bg = changed;
        }
    }
    if gc2.attr as ::core::ffi::c_int == (*tty).last_cell.attr as ::core::ffi::c_int
        && gc2.fg == (*tty).last_cell.fg
        && gc2.bg == (*tty).last_cell.bg
        && gc2.us == (*tty).last_cell.us
        && gc2.link == (*tty).last_cell.link
    {
        return;
    }
    if tty_term_has((*tty).term, tty_code_code::TTYC_SETAB) == 0 {
        if gc2.attr as ::core::ffi::c_int & GRID_ATTR_REVERSE != 0 {
            if gc2.fg != 7 as ::core::ffi::c_int
                && !(gc2.fg == 8 as ::core::ffi::c_int || gc2.fg == 9 as ::core::ffi::c_int)
            {
                gc2.attr = (gc2.attr as ::core::ffi::c_int & !GRID_ATTR_REVERSE) as u_short;
            }
        } else if gc2.bg != 0 as ::core::ffi::c_int
            && !(gc2.bg == 8 as ::core::ffi::c_int || gc2.bg == 9 as ::core::ffi::c_int)
        {
            gc2.attr = (gc2.attr as ::core::ffi::c_int | GRID_ATTR_REVERSE) as u_short;
        }
    }
    tty_check_fg(tty, palette, &raw mut gc2);
    tty_check_bg(tty, palette, &raw mut gc2);
    tty_check_us(tty, palette, &raw mut gc2);
    if (*tc).attr as ::core::ffi::c_int & !(gc2.attr as ::core::ffi::c_int) != 0
        || (*tc).us != gc2.us && gc2.us == 0 as ::core::ffi::c_int
    {
        tty_reset(tty);
    }
    tty_colours(tty, &raw mut gc2);
    changed = gc2.attr as ::core::ffi::c_int & !((*tc).attr as ::core::ffi::c_int);
    (*tc).attr = gc2.attr;
    if changed & GRID_ATTR_BRIGHT != 0 {
        tty_putcode(tty, tty_code_code::TTYC_BOLD);
    }
    if changed & GRID_ATTR_DIM != 0 {
        tty_putcode(tty, tty_code_code::TTYC_DIM);
    }
    if changed & GRID_ATTR_ITALICS != 0 {
        tty_set_italics(tty);
    }
    if changed & GRID_ATTR_ALL_UNDERSCORE != 0 {
        if changed & GRID_ATTR_UNDERSCORE != 0 {
            tty_putcode(tty, tty_code_code::TTYC_SMUL);
        } else if changed & GRID_ATTR_UNDERSCORE_2 != 0 {
            tty_putcode_i(tty, tty_code_code::TTYC_SMULX, 2 as ::core::ffi::c_int);
        } else if changed & GRID_ATTR_UNDERSCORE_3 != 0 {
            tty_putcode_i(tty, tty_code_code::TTYC_SMULX, 3 as ::core::ffi::c_int);
        } else if changed & GRID_ATTR_UNDERSCORE_4 != 0 {
            tty_putcode_i(tty, tty_code_code::TTYC_SMULX, 4 as ::core::ffi::c_int);
        } else if changed & GRID_ATTR_UNDERSCORE_5 != 0 {
            tty_putcode_i(tty, tty_code_code::TTYC_SMULX, 5 as ::core::ffi::c_int);
        }
    }
    if changed & GRID_ATTR_BLINK != 0 {
        tty_putcode(tty, tty_code_code::TTYC_BLINK);
    }
    if changed & GRID_ATTR_REVERSE != 0 {
        if tty_term_has((*tty).term, tty_code_code::TTYC_REV) != 0 {
            tty_putcode(tty, tty_code_code::TTYC_REV);
        } else if tty_term_has((*tty).term, tty_code_code::TTYC_SMSO) != 0 {
            tty_putcode(tty, tty_code_code::TTYC_SMSO);
        }
    }
    if changed & GRID_ATTR_HIDDEN != 0 {
        tty_putcode(tty, tty_code_code::TTYC_INVIS);
    }
    if changed & GRID_ATTR_STRIKETHROUGH != 0 {
        tty_putcode(tty, tty_code_code::TTYC_SMXX);
    }
    if changed & GRID_ATTR_OVERLINE != 0 {
        tty_putcode(tty, tty_code_code::TTYC_SMOL);
    }
    if changed & GRID_ATTR_CHARSET != 0 && tty_acs_needed(tty) != 0 {
        tty_putcode(tty, tty_code_code::TTYC_SMACS);
    }
    tty_hyperlink(tty, gc, (*style_ctx).hyperlinks);
    memcpy(
        &raw mut (*tty).last_cell as *mut ::core::ffi::c_void,
        &raw mut gc2 as *const ::core::ffi::c_void,
        ::core::mem::size_of::<grid_cell>(),
    );
}
unsafe extern "C" fn tty_colours(mut tty: *mut tty, mut gc: *const grid_cell) {
    let mut tc: *mut grid_cell = &raw mut (*tty).cell;
    if (*gc).fg == (*tc).fg && (*gc).bg == (*tc).bg && (*gc).us == (*tc).us {
        return;
    }
    if (*gc).fg == 8 as ::core::ffi::c_int
        || (*gc).fg == 9 as ::core::ffi::c_int
        || ((*gc).bg == 8 as ::core::ffi::c_int || (*gc).bg == 9 as ::core::ffi::c_int)
    {
        if tty_term_flag((*tty).term, tty_code_code::TTYC_AX) == 0 {
            tty_reset(tty);
        } else {
            if ((*gc).fg == 8 as ::core::ffi::c_int || (*gc).fg == 9 as ::core::ffi::c_int)
                && !((*tc).fg == 8 as ::core::ffi::c_int || (*tc).fg == 9 as ::core::ffi::c_int)
            {
                tty_puts(tty, b"\x1B[39m\0".as_ptr() as *const ::core::ffi::c_char);
                (*tc).fg = (*gc).fg;
            }
            if ((*gc).bg == 8 as ::core::ffi::c_int || (*gc).bg == 9 as ::core::ffi::c_int)
                && !((*tc).bg == 8 as ::core::ffi::c_int || (*tc).bg == 9 as ::core::ffi::c_int)
            {
                tty_puts(tty, b"\x1B[49m\0".as_ptr() as *const ::core::ffi::c_char);
                (*tc).bg = (*gc).bg;
            }
        }
    }
    if !((*gc).fg == 8 as ::core::ffi::c_int || (*gc).fg == 9 as ::core::ffi::c_int)
        && (*gc).fg != (*tc).fg
    {
        tty_colours_fg(tty, gc);
    }
    if !((*gc).bg == 8 as ::core::ffi::c_int || (*gc).bg == 9 as ::core::ffi::c_int)
        && (*gc).bg != (*tc).bg
    {
        tty_colours_bg(tty, gc);
    }
    if (*gc).us != (*tc).us {
        tty_colours_us(tty, gc);
    }
}
unsafe extern "C" fn tty_map_theme_colour(
    mut tty: *mut tty,
    mut colour: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    let mut n: u_int = 0;
    let mut m: ::core::ffi::c_int = 0;
    if !colour & COLOUR_FLAG_THEME != 0 {
        return colour;
    }
    n = (colour & 0xff as ::core::ffi::c_int) as u_int;
    if n >= COLOUR_THEME_COUNT as u_int {
        return 8 as ::core::ffi::c_int;
    }
    if tty.is_null() || {
        c = (*tty).client as *mut client;
        c.is_null()
    } {
        return 8 as ::core::ffi::c_int;
    }
    m = (*c).theme_colours[n as usize];
    if m == -1 as ::core::ffi::c_int || m & COLOUR_FLAG_THEME != 0 {
        return 8 as ::core::ffi::c_int;
    }
    return m;
}
unsafe extern "C" fn tty_check_fg(
    mut tty: *mut tty,
    mut palette: *mut colour_palette,
    mut gc: *mut grid_cell,
) {
    let mut r: u_char = 0;
    let mut g: u_char = 0;
    let mut b: u_char = 0;
    let mut colours: u_int = 0;
    let mut c: ::core::ffi::c_int = 0;
    if !((*gc).flags as ::core::ffi::c_int) & GRID_FLAG_NOPALETTE != 0 {
        c = (*gc).fg;
        if c < 8 as ::core::ffi::c_int
            && (*gc).attr as ::core::ffi::c_int & GRID_ATTR_BRIGHT != 0
            && tty_term_has((*tty).term, tty_code_code::TTYC_NOBR) == 0
        {
            c += 90 as ::core::ffi::c_int;
        }
        c = colour_palette_get(palette, c);
        if c != -1 as ::core::ffi::c_int {
            (*gc).fg = c;
        }
    }
    (*gc).fg = tty_map_theme_colour(tty, (*gc).fg);
    if (*gc).fg & COLOUR_FLAG_RGB != 0 {
        if (*(*tty).term).flags & TERM_RGBCOLOURS != 0 {
            return;
        }
        colour_split_rgb((*gc).fg, &raw mut r, &raw mut g, &raw mut b);
        (*gc).fg = colour_find_rgb(r, g, b);
    }
    if (*(*tty).term).flags & TERM_256COLOURS != 0 {
        colours = 256 as u_int;
    } else {
        colours = tty_term_number((*tty).term, tty_code_code::TTYC_COLORS) as u_int;
    }
    if (*gc).fg & COLOUR_FLAG_256 != 0 {
        if colours >= 256 as u_int {
            return;
        }
        (*gc).fg = colour_256to16((*gc).fg);
        if !(*gc).fg & 8 as ::core::ffi::c_int != 0 {
            return;
        }
        (*gc).fg &= 7 as ::core::ffi::c_int;
        if colours >= 16 as u_int {
            (*gc).fg += 90 as ::core::ffi::c_int;
        } else if (*gc).fg == 0 as ::core::ffi::c_int && (*gc).bg == 0 as ::core::ffi::c_int {
            (*gc).fg = 7 as ::core::ffi::c_int;
        } else if (*gc).fg == 7 as ::core::ffi::c_int && (*gc).bg == 7 as ::core::ffi::c_int {
            (*gc).fg = 0 as ::core::ffi::c_int;
        }
        return;
    }
    if (*gc).fg >= 90 as ::core::ffi::c_int
        && (*gc).fg <= 97 as ::core::ffi::c_int
        && colours < 16 as u_int
    {
        (*gc).fg -= 90 as ::core::ffi::c_int;
        (*gc).attr = ((*gc).attr as ::core::ffi::c_int | GRID_ATTR_BRIGHT) as u_short;
    }
}
unsafe extern "C" fn tty_check_bg(
    mut tty: *mut tty,
    mut palette: *mut colour_palette,
    mut gc: *mut grid_cell,
) {
    let mut r: u_char = 0;
    let mut g: u_char = 0;
    let mut b: u_char = 0;
    let mut colours: u_int = 0;
    let mut c: ::core::ffi::c_int = 0;
    if !((*gc).flags as ::core::ffi::c_int) & GRID_FLAG_NOPALETTE != 0 {
        c = colour_palette_get(palette, (*gc).bg);
        if c != -1 as ::core::ffi::c_int {
            (*gc).bg = c;
        }
    }
    (*gc).bg = tty_map_theme_colour(tty, (*gc).bg);
    if (*gc).bg & COLOUR_FLAG_RGB != 0 {
        if (*(*tty).term).flags & TERM_RGBCOLOURS != 0 {
            return;
        }
        colour_split_rgb((*gc).bg, &raw mut r, &raw mut g, &raw mut b);
        (*gc).bg = colour_find_rgb(r, g, b);
    }
    if (*(*tty).term).flags & TERM_256COLOURS != 0 {
        colours = 256 as u_int;
    } else {
        colours = tty_term_number((*tty).term, tty_code_code::TTYC_COLORS) as u_int;
    }
    if (*gc).bg & COLOUR_FLAG_256 != 0 {
        if colours >= 256 as u_int {
            return;
        }
        (*gc).bg = colour_256to16((*gc).bg);
        if !(*gc).bg & 8 as ::core::ffi::c_int != 0 {
            return;
        }
        (*gc).bg &= 7 as ::core::ffi::c_int;
        if colours >= 16 as u_int {
            (*gc).bg += 90 as ::core::ffi::c_int;
        }
        return;
    }
    if (*gc).bg >= 90 as ::core::ffi::c_int
        && (*gc).bg <= 97 as ::core::ffi::c_int
        && colours < 16 as u_int
    {
        (*gc).bg -= 90 as ::core::ffi::c_int;
    }
}
unsafe extern "C" fn tty_check_us(
    mut tty: *mut tty,
    mut palette: *mut colour_palette,
    mut gc: *mut grid_cell,
) {
    let mut c: ::core::ffi::c_int = 0;
    if !((*gc).flags as ::core::ffi::c_int) & GRID_FLAG_NOPALETTE != 0 {
        c = colour_palette_get(palette, (*gc).us);
        if c != -1 as ::core::ffi::c_int {
            (*gc).us = c;
        }
    }
    (*gc).us = tty_map_theme_colour(tty, (*gc).us);
    if tty_term_has((*tty).term, tty_code_code::TTYC_SETULC1) == 0 {
        c = colour_force_rgb((*gc).us);
        if c == -1 as ::core::ffi::c_int {
            (*gc).us = 8 as ::core::ffi::c_int;
        } else {
            (*gc).us = c;
        }
    }
}
unsafe extern "C" fn tty_colours_fg(mut tty: *mut tty, mut gc: *const grid_cell) {
    let mut tc: *mut grid_cell = &raw mut (*tty).cell;
    let mut s: [::core::ffi::c_char; 32] = [0; 32];
    if (*tty).cell.fg >= 90 as ::core::ffi::c_int
        && (*tty).cell.bg <= 97 as ::core::ffi::c_int
        && ((*gc).fg < 90 as ::core::ffi::c_int || (*gc).fg > 97 as ::core::ffi::c_int)
    {
        tty_reset(tty);
    }
    if (*gc).fg & COLOUR_FLAG_RGB != 0 || (*gc).fg & COLOUR_FLAG_256 != 0 {
        if tty_try_colour(
            tty,
            (*gc).fg,
            b"38\0".as_ptr() as *const ::core::ffi::c_char,
        ) != 0 as ::core::ffi::c_int
        {
            return;
        }
    } else if (*gc).fg >= 90 as ::core::ffi::c_int && (*gc).fg <= 97 as ::core::ffi::c_int {
        if (*(*tty).term).flags & TERM_256COLOURS != 0 {
            xsnprintf(
                &raw mut s as *mut ::core::ffi::c_char,
                ::core::mem::size_of::<[::core::ffi::c_char; 32]>(),
                b"\x1B[%dm\0".as_ptr() as *const ::core::ffi::c_char,
                (*gc).fg,
            );
            tty_puts(tty, &raw mut s as *mut ::core::ffi::c_char);
        } else {
            tty_putcode_i(
                tty,
                tty_code_code::TTYC_SETAF,
                (*gc).fg - 90 as ::core::ffi::c_int + 8 as ::core::ffi::c_int,
            );
        }
    } else {
        tty_putcode_i(tty, tty_code_code::TTYC_SETAF, (*gc).fg);
    }
    (*tc).fg = (*gc).fg;
}
unsafe extern "C" fn tty_colours_bg(mut tty: *mut tty, mut gc: *const grid_cell) {
    let mut tc: *mut grid_cell = &raw mut (*tty).cell;
    let mut s: [::core::ffi::c_char; 32] = [0; 32];
    if (*gc).bg & COLOUR_FLAG_RGB != 0 || (*gc).bg & COLOUR_FLAG_256 != 0 {
        if tty_try_colour(
            tty,
            (*gc).bg,
            b"48\0".as_ptr() as *const ::core::ffi::c_char,
        ) != 0 as ::core::ffi::c_int
        {
            return;
        }
    } else if (*gc).bg >= 90 as ::core::ffi::c_int && (*gc).bg <= 97 as ::core::ffi::c_int {
        if (*(*tty).term).flags & TERM_256COLOURS != 0 {
            xsnprintf(
                &raw mut s as *mut ::core::ffi::c_char,
                ::core::mem::size_of::<[::core::ffi::c_char; 32]>(),
                b"\x1B[%dm\0".as_ptr() as *const ::core::ffi::c_char,
                (*gc).bg + 10 as ::core::ffi::c_int,
            );
            tty_puts(tty, &raw mut s as *mut ::core::ffi::c_char);
        } else {
            tty_putcode_i(
                tty,
                tty_code_code::TTYC_SETAB,
                (*gc).bg - 90 as ::core::ffi::c_int + 8 as ::core::ffi::c_int,
            );
        }
    } else {
        tty_putcode_i(tty, tty_code_code::TTYC_SETAB, (*gc).bg);
    }
    (*tc).bg = (*gc).bg;
}
unsafe extern "C" fn tty_colours_us(mut tty: *mut tty, mut gc: *const grid_cell) {
    let mut tc: *mut grid_cell = &raw mut (*tty).cell;
    let mut c: u_int = 0;
    let mut r: u_char = 0;
    let mut g: u_char = 0;
    let mut b: u_char = 0;
    if (*gc).us == 8 as ::core::ffi::c_int || (*gc).us == 9 as ::core::ffi::c_int {
        tty_putcode(tty, tty_code_code::TTYC_OL);
    } else {
        if !(*gc).us & COLOUR_FLAG_RGB != 0 {
            c = (*gc).us as u_int;
            if !c & COLOUR_FLAG_256 as u_int != 0 && (c >= 90 as u_int && c <= 97 as u_int) {
                c = c.wrapping_sub(82 as u_int);
            }
            tty_putcode_i(
                tty,
                tty_code_code::TTYC_SETULC1,
                (c & !COLOUR_FLAG_256 as u_int) as ::core::ffi::c_int,
            );
            return;
        }
        colour_split_rgb((*gc).us, &raw mut r, &raw mut g, &raw mut b);
        c = (65536 as ::core::ffi::c_int * r as ::core::ffi::c_int
            + 256 as ::core::ffi::c_int * g as ::core::ffi::c_int
            + b as ::core::ffi::c_int) as u_int;
        if tty_term_has((*tty).term, tty_code_code::TTYC_SETULC) != 0 {
            tty_putcode_i(tty, tty_code_code::TTYC_SETULC, c as ::core::ffi::c_int);
        } else if tty_term_has((*tty).term, tty_code_code::TTYC_SETAL) != 0
            && tty_term_has((*tty).term, tty_code_code::TTYC_RGB) != 0
        {
            tty_putcode_i(tty, tty_code_code::TTYC_SETAL, c as ::core::ffi::c_int);
        }
    }
    (*tc).us = (*gc).us;
}
unsafe extern "C" fn tty_try_colour(
    mut tty: *mut tty,
    mut colour: ::core::ffi::c_int,
    mut r#type: *const ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut r: u_char = 0;
    let mut g: u_char = 0;
    let mut b: u_char = 0;
    if colour & COLOUR_FLAG_256 != 0 {
        if *r#type as ::core::ffi::c_int == '3' as ::core::ffi::c_int
            && tty_term_has((*tty).term, tty_code_code::TTYC_SETAF) != 0
        {
            tty_putcode_i(
                tty,
                tty_code_code::TTYC_SETAF,
                colour & 0xff as ::core::ffi::c_int,
            );
        } else if tty_term_has((*tty).term, tty_code_code::TTYC_SETAB) != 0 {
            tty_putcode_i(
                tty,
                tty_code_code::TTYC_SETAB,
                colour & 0xff as ::core::ffi::c_int,
            );
        }
        return 0 as ::core::ffi::c_int;
    }
    if colour & COLOUR_FLAG_RGB != 0 {
        colour_split_rgb(
            colour & 0xffffff as ::core::ffi::c_int,
            &raw mut r,
            &raw mut g,
            &raw mut b,
        );
        if *r#type as ::core::ffi::c_int == '3' as ::core::ffi::c_int
            && tty_term_has((*tty).term, tty_code_code::TTYC_SETRGBF) != 0
        {
            tty_putcode_iii(
                tty,
                tty_code_code::TTYC_SETRGBF,
                r as ::core::ffi::c_int,
                g as ::core::ffi::c_int,
                b as ::core::ffi::c_int,
            );
        } else if tty_term_has((*tty).term, tty_code_code::TTYC_SETRGBB) != 0 {
            tty_putcode_iii(
                tty,
                tty_code_code::TTYC_SETRGBB,
                r as ::core::ffi::c_int,
                g as ::core::ffi::c_int,
                b as ::core::ffi::c_int,
            );
        }
        return 0 as ::core::ffi::c_int;
    }
    return -1 as ::core::ffi::c_int;
}
unsafe extern "C" fn tty_window_default_style(mut gc: *mut grid_cell, mut wp: *mut window_pane) {
    memcpy(
        gc as *mut ::core::ffi::c_void,
        &raw const grid_default_cell as *const ::core::ffi::c_void,
        ::core::mem::size_of::<grid_cell>(),
    );
    (*gc).fg = (*wp).palette.fg;
    (*gc).bg = (*wp).palette.bg;
}
unsafe extern "C" fn tty_style_changed(mut wp: *mut window_pane) {
    let mut oo: *mut options = (*wp).options;
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut sy: *mut style = ::core::ptr::null_mut::<style>();
    log_debug(
        b"%%%u: style changed\0".as_ptr() as *const ::core::ffi::c_char,
        (*wp).id.get(),
    );
    (*wp).flags &= !PANE_STYLECHANGED;
    ft = format_create_no_jobs(
        ::core::ptr::null_mut::<client>(),
        ::core::ptr::null_mut::<cmdq_item>(),
        (FORMAT_PANE | (*wp).id.get()) as ::core::ffi::c_int,
        FORMAT_NOJOBS,
    );
    format_defaults(
        ft,
        ::core::ptr::null_mut::<client>(),
        ::core::ptr::null_mut::<session>(),
        ::core::ptr::null_mut::<winlink>(),
        wp,
    );
    tty_window_default_style(&raw mut (*wp).cached_active_gc, wp);
    sy = style_add(
        &raw mut (*wp).cached_active_gc,
        oo,
        b"window-active-style\0".as_ptr() as *const ::core::ffi::c_char,
        ft,
    );
    (*wp).cached_active_dim = (*sy).dim as u_int;
    tty_window_default_style(&raw mut (*wp).cached_gc, wp);
    sy = style_add(
        &raw mut (*wp).cached_gc,
        oo,
        b"window-style\0".as_ptr() as *const ::core::ffi::c_char,
        ft,
    );
    (*wp).cached_dim = (*sy).dim as u_int;
    format_free(ft);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_default_colours(
    mut gc: *mut grid_cell,
    mut wp: *mut window_pane,
    mut dim: *mut u_int,
) {
    if (*wp).flags & PANE_STYLECHANGED != 0 {
        tty_style_changed(wp);
    }
    memcpy(
        gc as *mut ::core::ffi::c_void,
        &raw const grid_default_cell as *const ::core::ffi::c_void,
        ::core::mem::size_of::<grid_cell>(),
    );
    if wp == (*(*wp).window).active && (*wp).cached_active_gc.fg != 8 as ::core::ffi::c_int {
        (*gc).fg = (*wp).cached_active_gc.fg;
    } else {
        (*gc).fg = (*wp).cached_gc.fg;
    }
    if wp == (*(*wp).window).active && (*wp).cached_active_gc.bg != 8 as ::core::ffi::c_int {
        (*gc).bg = (*wp).cached_active_gc.bg;
    } else {
        (*gc).bg = (*wp).cached_gc.bg;
    }
    if !dim.is_null() {
        if wp == (*(*wp).window).active {
            *dim = (*wp).cached_active_dim;
        } else {
            *dim = (*wp).cached_dim;
        }
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_default_attributes(
    mut tty: *mut tty,
    mut bg: u_int,
    mut style_ctx: *const tty_style_ctx,
) {
    let mut gc: grid_cell = grid_cell {
        data: utf8_data {
            data: [0; 32],
            have: 0,
            size: 0,
            width: 0,
        },
        attr: 0,
        flags: 0,
        fg: 0,
        bg: 0,
        us: 0,
        link: 0,
    };
    memcpy(
        &raw mut gc as *mut ::core::ffi::c_void,
        &raw const grid_default_cell as *const ::core::ffi::c_void,
        ::core::mem::size_of::<grid_cell>(),
    );
    gc.bg = bg as ::core::ffi::c_int;
    tty_attributes(tty, &raw mut gc, style_ctx);
}
unsafe extern "C" fn tty_clipboard_query_callback(
    _fd: ::core::ffi::c_int,
    _events: ::core::ffi::c_short,
    mut data: *mut ::core::ffi::c_void,
) {
    let mut tty: *mut tty = data as *mut tty;
    (*tty).flags &= !TTY_OSC52QUERY;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_clipboard_query(mut tty: *mut tty) {
    if (*tty).flags & TTY_STARTED != 0 && !(*tty).flags & TTY_OSC52QUERY != 0 {
        tty_putcode_ss(
            tty,
            tty_code_code::TTYC_MS,
            b"\0".as_ptr() as *const ::core::ffi::c_char,
            b"?\0".as_ptr() as *const ::core::ffi::c_char,
        );
        (*tty).flags |= TTY_OSC52QUERY;
        tty_arm_deadline(
            tty,
            DeadlineKind::TtyClipboard,
            std::time::Duration::from_secs(TTY_QUERY_TIMEOUT as u64),
        );
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_set_progress_bar(mut tty: *mut tty, mut pb: *mut progress_bar) {
    if tty_term_has((*tty).term, tty_code_code::TTYC_SPB) != 0 {
        tty_putcode_ii(
            tty,
            tty_code_code::TTYC_SPB,
            (*pb).state.0 as ::core::ffi::c_int,
            (*pb).progress,
        );
    }
}

#[cfg(test)]
mod deadline_tests {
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
            std::ptr::addr_of_mut!((*client_ptr).core_handle).write(Some(handle));
            std::ptr::addr_of_mut!((*client_ptr).name).write(c"tty-deadline-test".as_ptr());
            std::ptr::addr_of_mut!((*client_ptr).flags).write(0);
            std::ptr::addr_of_mut!((*client_ptr).discarded).write(0);

            let mut tty = Box::new(super::tty::new());
            tty.client = client_ptr;
            let resource = ResourceId::new(1, 1).expect("test resource identity is nonzero");
            tty.native.resource = Some(resource);
            tty.native.source = Some(ResourceEpoch::new(resource, IoEpoch::INITIAL));

            Self {
                core,
                _client: client,
                tty,
            }
        }

        fn handle(&self) -> crate::app::core::CoreHandle {
            self.core.handle()
        }

        fn owner(&self) -> DeadlineOwner {
            DeadlineOwner::Tty {
                resource: self.tty.native.resource.expect("test TTY has no resource"),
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
            tty_arm_deadline(
                fixture.tty_ptr(),
                DeadlineKind::TtyBlock,
                std::time::Duration::from_secs(1),
            );
            assert!(handle.is_armed(owner, DeadlineKind::TtyBlock));
            assert!(handle.disarm(owner, DeadlineKind::TtyBlock));

            let revision = handle
                .try_arm(
                    owner,
                    DeadlineKind::TtyBlock,
                    DeadlineDispatchOrder::new(99).unwrap(),
                    Instant::now(),
                )
                .unwrap();
            assert!(handle.disarm(owner, DeadlineKind::TtyBlock));
            fixture.tty.discarded = 300;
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
            fixture.tty.flags |= TTY_STARTED;
            tty_arm_deadline(
                fixture.tty_ptr(),
                DeadlineKind::TtyKey,
                std::time::Duration::from_secs(1),
            );
            tty_arm_deadline(
                fixture.tty_ptr(),
                DeadlineKind::TtyClipboard,
                std::time::Duration::from_secs(1),
            );
            tty_stop_tty(fixture.tty_ptr());
            assert!(!handle.is_armed(first_owner, DeadlineKind::TtyKey));
            assert!(!handle.is_armed(first_owner, DeadlineKind::TtyClipboard));

            let resource = fixture.tty.native.resource.unwrap();
            fixture.tty.native.source = Some(ResourceEpoch::new(
                resource,
                IoEpoch::INITIAL.checked_next().unwrap(),
            ));
            let resumed_owner = fixture.owner();
            tty_arm_deadline(
                fixture.tty_ptr(),
                DeadlineKind::TtyKey,
                std::time::Duration::from_secs(1),
            );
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
        fixture.tty.native.resource = None;

        unsafe {
            tty_arm_deadline(
                fixture.tty_ptr(),
                DeadlineKind::TtyKey,
                std::time::Duration::from_secs(1),
            );
        }
    }
}
