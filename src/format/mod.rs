pub mod draw;
pub mod fuzzy;
pub mod json;
pub mod regsub;

use crate::app::core::{CoreHandle, FormatStartRequest, StartRequestId};
use crate::app::log::{fatal, fatalx, log_debug, log_get_level};
use crate::app::paste::{
    paste_buffer, paste_buffer_created, paste_buffer_data, paste_buffer_name, paste_get_top, paste_make_sample,
};
use crate::app::server::{clients as server_clients, marked_pane, server_check_marked};
pub use crate::app::server_client::{client, key_event};
use crate::app::server_client::{
    server_client_get_cwd, server_client_get_flags, server_client_get_key_table, server_client_unref,
};
use crate::app::server_fn::server_status_client;
use crate::app::tmux::{
    get_timer, getversion, global_environ, global_options, global_s_options, global_w_options, sig2name,
    socket_path, start_time,
};
use crate::command::arguments::args_escape;
use crate::command::cmd::{cmd_free_argv, cmd_mouse_at, cmd_mouse_pane, cmd_stringify_argv};
pub use crate::command::cmd_find::cmd_find_state;
use crate::command::cmd_queue::{
    cmdq_get_client, cmdq_get_event, cmdq_get_target, cmdq_get_target_client, cmdq_merge_formats, cmdq_print_fmt,
};
use crate::environment::{self as environment, Environment, EnvironmentValue};
use crate::mux::layout::layout_add_horizontal_border;
use crate::mux::layout_custom::layout_dump;
use crate::mux::session::{
    next_session_id, session_alive, session_group, session_group_attached_count, session_group_contains,
    session_group_count, session_groups_first, session_groups_next, sessions_first, sessions_next,
};
use crate::platform::libc_bindings::{
    __ctype_b_loc, __xpg_basename, ctime_r, dirname, fnmatch, free, gethostname, getpid, getpwuid, getuid,
    localtime_r, memcmp, memcpy, memset, regcomp, regexec, regfree, strcasecmp, strchr, strcmp, strcspn,
    strftime, strlcat, strlen, strstr, strtod, strtonum, time,
};
use crate::terminal::colour::{Colour, colour_toescape};
use crate::terminal::tty::{TtyFlags, tty_default_colours, tty_window_offset};
use crate::terminal::tty_features::{tty_feature_present, tty_get_features};
use crate::terminal::tty_keys::MouseEvent;
use crate::terminal::tty_term::{TermCaps, TermFlags, tty_term_has_name, tty_term_number};
use crate::ui::sort::{sort_get_clients, sort_get_panes_window, sort_get_sessions, sort_get_winlinks_session};
use crate::ui::status::status_get_range;
use crate::ui::window_buffer::window_buffer_mode;
use crate::ui::window_client::window_client_mode;
use crate::ui::window_copy::{window_copy_get_hyperlink, window_copy_get_line, window_copy_get_word};
use crate::ui::window_tree::window_tree_mode;
use std::ffi::{CStr, CString};

pub use crate::command::cmd_queue::cmdq_item;
pub use crate::format::draw::style_range;
use crate::format::draw::{format_trim_left, format_trim_right, format_width};
use crate::format::fuzzy::fuzzy_match;
use crate::format::regsub::regsub;
use crate::mux::names::parse_window_name;
pub use crate::mux::session::session;
pub use crate::mux::window::layout_cell;
pub use crate::mux::window::window_mode_entry;
pub use crate::mux::window::{window, window_pane, winlink};
use crate::mux::window::{
    window_count_panes, window_get_pane_status, window_pane_get_pane_status, window_pane_index,
    window_pane_is_floating, window_pane_mode, window_pane_printable_flags, window_pane_scrollbar_reserve,
    window_pane_search, window_pane_zindex, window_printable_flags, winlink_count, winlink_find_by_window,
    winlinks_first, winlinks_last, winlinks_next,
};
use crate::process::proc::proc_get_peer_uid;
use crate::terminal::grid::{
    Cell, CellFlags, Grid, HISTORY_CELL_BYTES, HISTORY_EXTENDED_CELL_BYTES, HISTORY_LINE_BYTES, Line, LineFlags,
    grid_get_cell, grid_get_line, grid_line_length, grid_peek_line,
};
use crate::terminal::grid_view::grid_view_get_cell;
use crate::terminal::hyperlinks::hyperlinks_get;
pub use crate::terminal::screen::Screen;
use crate::terminal::screen::ScreenMode;
pub use crate::terminal::screen::{CursorStyle, progress_bar_state};
use crate::terminal::style::RangeType;
pub use crate::terminal::tty::tty_code_code;
use crate::terminal::utf8::{Utf8Char, utf8_cstrhas, utf8_padcstr, utf8_rpadcstr, utf8_set};
pub use crate::ui::sort::{sort_criteria, sort_order};

pub use crate::config::options::options_table_entry;
use crate::config::options_table::{OptionDef, OptionFlags};

use crate::config::options::{
    OptionArrayItem, OptionEntry, OptionStore, options_array_first, options_array_item_key, options_array_next,
    options_first, options_get_number, options_get_string, options_is_array, options_name, options_next,
    options_parse_get, options_to_string,
};

use crate::config::cfg::{cfg_files, cfg_nfiles};
use crate::mux::model::{FormatJobKey, FormatJobScope};
use crate::platform::bytes::{ByteWriter, build_c_string_or_fatal, c_string_bytes};
use crate::platform::osdep_linux::{osdep_get_cwd, osdep_get_name};
use crate::platform::xmalloc::{
    xasprintf, xcalloc, xmalloc, xmemdup, xreallocarray, xsnprintf, xstrdup, xstrndup,
};
pub use crate::process::job::job;
use crate::process::job::{JobHandle, job_free, job_get_data, job_run, job_take_lines, job_take_output};
use crate::runtime::deadline::{DeadlineKind, DeadlineOwner, DueDeadline};
use std::time::Duration;
use tokio::time::Instant;

pub use crate::platform::libc_bindings::bitstr_t;
pub use crate::platform::libc_bindings::{
    CTypeMask as C2Rust_Unnamed, passwd, re_dfa_t, regex_t, regmatch_t, size_t, time_t, tm, u_char, u_int,
    uid_t, uint64_t,
};

pub struct format_tree {
    context: FormatContext,
    pub r#type: format_type,
    pub c: *mut client,
    pub s: *mut session,
    pub wl: *mut winlink,
    pub w: *mut window,
    pub wp: *mut window_pane,
    pub pb: *mut paste_buffer,
    pub item: *mut cmdq_item,
    pub client: *mut client,
    pub flags: ::core::ffi::c_int,
    pub tag: u_int,
    pub m: MouseEvent,
    /// Entries added to this tree, ordered by raw key bytes and owned by it.
    /// Private, so every read and write goes through the helpers that keep the
    /// order.
    entries: Vec<FormatEntry>,
}

/// One entry a caller added to a tree.
///
/// The three producers stay apart the way C kept them: a non-zero `time` is a
/// timestamp, a `cb` is a value computed on the first read, and anything else is
/// already a string. `value` doubles as that lazy read's cache, so a callback
/// runs at most once per tree, and `None` is not the same as an empty string.
struct FormatEntry {
    key: CString,
    value: Option<CString>,
    time: time_t,
    cb: Option<StringCallback>,
}

/// Produces one format value, or `None` where C returned NULL.
///
/// The tree arrives as a raw pointer, not a reference: a callback reads the tree
/// while the tree is resolving one of its own entries, and an exclusive Rust
/// borrow would be a lie across that reentry. Nothing outside this crate
/// installs one, so this is a plain Rust function type with no C ABI to keep.
pub type StringCallback = unsafe fn(*mut format_tree) -> Option<CString>;

/// Produces one format timestamp, or `None` where C returned NULL.
///
/// Only the builtin table has these. The seconds come back by value, so the
/// per-callback `static timeval` C needed in order to hand out a pointer is
/// gone.
type TimeCallback = unsafe fn(*mut format_tree) -> Option<time_t>;
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct format_type(pub ::core::ffi::c_uint);
impl format_type {
    pub const FORMAT_TYPE_UNKNOWN: Self = Self(0);
    pub const FORMAT_TYPE_SESSION: Self = Self(1);
    pub const FORMAT_TYPE_WINDOW: Self = Self(2);
    pub const FORMAT_TYPE_PANE: Self = Self(3);
}
pub struct format_job {
    core: CoreHandle,
    key: Option<FormatJobKey>,
    client: *mut client,
    command: OwnedFormatBytes,
    expanded: OwnedFormatBytes,
    last: time_t,
    out: Option<OwnedFormatBytes>,
    updated: bool,
    status: bool,
    state: FormatJobState,
}

#[derive(Clone, Copy)]
enum FormatContext {
    Jobs(CoreHandle),
    NoJobs,
}

enum FormatJobState {
    Idle,
    Queued(StartRequestId),
    Running(JobHandle),
    ClosingForRestart(JobHandle),
    Retiring(Option<JobHandle>),
}

#[derive(Clone)]
struct OwnedFormatBytes {
    bytes: Vec<u8>,
}

impl OwnedFormatBytes {
    unsafe fn from_c(value: *const ::core::ffi::c_char) -> Self {
        Self::from_payload(unsafe { CStr::from_ptr(value) }.to_bytes())
    }

    fn from_payload(payload: &[u8]) -> Self {
        let mut bytes = Vec::with_capacity(payload.len() + 1);
        bytes.extend_from_slice(payload);
        bytes.push(0);
        Self {
            bytes,
        }
    }

    fn payload(&self) -> &[u8] {
        &self.bytes[..self
            .bytes
            .len()
            - 1]
    }

    fn as_ptr(&self) -> *const ::core::ffi::c_char {
        self.bytes
            .as_ptr()
            .cast()
    }
}

impl format_job {
    fn new(
        core: CoreHandle,
        client: *mut client,
        command: OwnedFormatBytes,
        expanded: OwnedFormatBytes,
    ) -> Self {
        Self {
            core,
            key: None,
            client,
            command,
            expanded,
            last: 0,
            out: None,
            updated: false,
            status: false,
            state: FormatJobState::Idle,
        }
    }

    #[cfg(test)]
    fn for_test(core: CoreHandle, state: FormatJobState) -> Self {
        let mut job = Self::new(
            core,
            ::core::ptr::null_mut(),
            OwnedFormatBytes::from_payload(b"printf old"),
            OwnedFormatBytes::from_payload(b"printf old"),
        );
        job.state = state;
        job
    }
}

#[cfg(test)]
pub(crate) fn format_job_registry_fixture(core: CoreHandle) -> Box<format_job> {
    Box::new(format_job::for_test(core, FormatJobState::Idle))
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct format_modifier {
    pub modifier: [::core::ffi::c_char; 3],
    pub size: u_int,
    pub argv: *mut *mut ::core::ffi::c_char,
    pub argc: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct format_expand_state {
    pub ft: *mut format_tree,
    pub r#loop: u_int,
    pub start_time: uint64_t,
    pub flags: ::core::ffi::c_int,
    pub time: time_t,
    pub tm: tm,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_43 {
    pub mode: ScreenMode,
    pub number: ::core::ffi::c_int,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct C2Rust_Unnamed_44(pub ::core::ffi::c_uint);
impl C2Rust_Unnamed_44 {
    pub const ADD: Self = Self(0);
    pub const SUBTRACT: Self = Self(1);
    pub const MULTIPLY: Self = Self(2);
    pub const DIVIDE: Self = Self(3);
    pub const MODULUS: Self = Self(4);
    pub const EQUAL: Self = Self(5);
    pub const NOT_EQUAL: Self = Self(6);
    pub const GREATER_THAN: Self = Self(7);
    pub const GREATER_THAN_EQUAL: Self = Self(8);
    pub const LESS_THAN: Self = Self(9);
    pub const LESS_THAN_EQUAL: Self = Self(10);
}
pub use crate::platform::libc_bindings::{FNM_CASEFOLD, INT64_MAX, REG_EXTENDED, REG_ICASE, REG_NOSUB};
pub const FORMAT_MAX_WIDTH: ::core::ffi::c_int = 10000 as ::core::ffi::c_int;
pub const FORMAT_MAX_REPEAT: ::core::ffi::c_int = 10000 as ::core::ffi::c_int;
pub const FORMAT_MAX_PRECISION: ::core::ffi::c_int = 100 as ::core::ffi::c_int;
pub const FORMAT_TIMESTRING: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const FORMAT_BASENAME: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const FORMAT_DIRNAME: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const FORMAT_QUOTE_SHELL: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const FORMAT_LITERAL: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const FORMAT_EXPAND: ::core::ffi::c_int = 0x20 as ::core::ffi::c_int;
pub const FORMAT_EXPANDTIME: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const FORMAT_SESSIONS: ::core::ffi::c_int = 0x80 as ::core::ffi::c_int;
pub const FORMAT_WINDOWS: ::core::ffi::c_int = 0x100 as ::core::ffi::c_int;
pub const FORMAT_PANES: ::core::ffi::c_int = 0x200 as ::core::ffi::c_int;
pub const FORMAT_PRETTY: ::core::ffi::c_int = 0x400 as ::core::ffi::c_int;
pub const FORMAT_LENGTH: ::core::ffi::c_int = 0x800 as ::core::ffi::c_int;
pub const FORMAT_WIDTH: ::core::ffi::c_int = 0x1000 as ::core::ffi::c_int;
pub const FORMAT_QUOTE_STYLE: ::core::ffi::c_int = 0x2000 as ::core::ffi::c_int;
pub const FORMAT_WINDOW_NAME: ::core::ffi::c_int = 0x4000 as ::core::ffi::c_int;
pub const FORMAT_SESSION_NAME: ::core::ffi::c_int = 0x8000 as ::core::ffi::c_int;
pub const FORMAT_CHARACTER: ::core::ffi::c_int = 0x10000 as ::core::ffi::c_int;
pub const FORMAT_COLOUR: ::core::ffi::c_int = 0x20000 as ::core::ffi::c_int;
pub const FORMAT_CLIENTS: ::core::ffi::c_int = 0x40000 as ::core::ffi::c_int;
pub const FORMAT_NOT: ::core::ffi::c_int = 0x80000 as ::core::ffi::c_int;
pub const FORMAT_NOT_NOT: ::core::ffi::c_int = 0x100000 as ::core::ffi::c_int;
pub const FORMAT_REPEAT: ::core::ffi::c_int = 0x200000 as ::core::ffi::c_int;
pub const FORMAT_QUOTE_ARGUMENTS: ::core::ffi::c_int = 0x400000 as ::core::ffi::c_int;
pub const FORMAT_RELATIVE: ::core::ffi::c_int = 0x800000 as ::core::ffi::c_int;
pub const FORMAT_CLIENT_TERMCAP: ::core::ffi::c_int = 0x1000000 as ::core::ffi::c_int;
pub const FORMAT_CLIENT_TERMFEAT: ::core::ffi::c_int = 0x2000000 as ::core::ffi::c_int;
pub const FORMAT_CLIENT_ENVIRON: ::core::ffi::c_int = 0x4000000 as ::core::ffi::c_int;
pub const FORMAT_COLOUR_ESC_FG: ::core::ffi::c_int = 0x8000000 as ::core::ffi::c_int;
pub const FORMAT_COLOUR_ESC_BG: ::core::ffi::c_int = 0x10000000 as ::core::ffi::c_int;
pub const FORMAT_QUOTE_SHELL_SQ: ::core::ffi::c_int = 0x20000000 as ::core::ffi::c_int;
pub const FORMAT_OPTIONS: ::core::ffi::c_int = 0x40000000 as ::core::ffi::c_int;
pub const FORMAT_ENVIRON: ::core::ffi::c_ulonglong = 0x80000000 as ::core::ffi::c_ulonglong;
pub const FORMAT_DIFFERENCE: ::core::ffi::c_ulonglong = 0x100000000 as ::core::ffi::c_ulonglong;
pub const FORMAT_CYCLE: ::core::ffi::c_ulonglong = 0x200000000 as ::core::ffi::c_ulonglong;
pub const FORMAT_LOOP_LIMIT: ::core::ffi::c_int = 100 as ::core::ffi::c_int;
pub const FORMAT_TIME_LIMIT: ::core::ffi::c_int = 100 as ::core::ffi::c_int;
pub const FORMAT_TIME_LOOP_CHECK: ::core::ffi::c_int = 10000 as ::core::ffi::c_int;
pub const FORMAT_CYCLE_PERIOD: ::core::ffi::c_int = 100 as ::core::ffi::c_int;
pub const FORMAT_EXPAND_TIME: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const FORMAT_EXPAND_NOJOBS: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const FORMAT_EXPAND_NOCYCLE: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
static mut sort_crit: sort_criteria = sort_criteria {
    order: sort_order::SORT_ACTIVITY,
    reversed: 0,
    order_seq: ::core::ptr::null_mut::<sort_order>(),
};
/// Where `key` sits among `entries`, or where it would be inserted.
///
/// The order is the raw byte order `strcmp` gave the C tree, so keys are
/// compared without any encoding assumption.
fn format_entry_position(entries: &[FormatEntry], key: &[u8]) -> Result<usize, usize> {
    entries.binary_search_by(|entry| {
        entry
            .key
            .as_bytes()
            .cmp(key)
    })
}

/// Installs `key` with a value, a timestamp or a lazy callback, dropping
/// whatever an earlier add left under that key.
///
/// The key copy and the slot both happen before anything is replaced, so a
/// refused allocation ends the process with the tree intact — the guarantee the
/// C order of `xstrdup` then the tree insert gave.
unsafe fn format_set_entry(
    ft: *mut format_tree,
    key: *const ::core::ffi::c_char,
    value: Option<CString>,
    time: time_t,
    cb: Option<StringCallback>,
) {
    let entry = FormatEntry {
        key: build_c_string_or_fatal(|message| message.c_str(key)),
        value,
        time,
        cb,
    };
    let entries = &mut (*ft).entries;
    match format_entry_position(
        entries,
        entry
            .key
            .as_bytes(),
    ) {
        Ok(at) => entries[at] = entry,
        Err(at) => {
            if entries
                .try_reserve(1)
                .is_err()
            {
                fatalx(
                    b"format entry allocation failed\0"
                        .as_ptr()
                        .cast(),
                );
            }
            entries.insert(at, entry);
        }
    }
}

/// Computes a lazy entry's value once and caches it, so the callback runs at
/// most once per tree.
///
/// The callback is copied out before it runs, so no borrow of the entry is held
/// while the callback reads the tree. It returns its own value, and a `None`
/// caches as the empty string, which is what makes the run single.
unsafe fn format_entry_resolve(ft: *mut format_tree, at: usize) {
    let entry = &(&(*ft).entries)[at];
    if entry
        .value
        .is_some()
    {
        return;
    }
    let Some(cb) = entry.cb else {
        return;
    };

    let value = cb(ft).unwrap_or_else(|| literal_value(b""));
    (&mut (*ft).entries)[at].value = Some(value);
}
static mut format_upper: [*const ::core::ffi::c_char; 26] = [
    ::core::ptr::null::<::core::ffi::c_char>(),
    ::core::ptr::null::<::core::ffi::c_char>(),
    ::core::ptr::null::<::core::ffi::c_char>(),
    b"pane_id\0".as_ptr() as *const ::core::ffi::c_char,
    ::core::ptr::null::<::core::ffi::c_char>(),
    b"window_flags\0".as_ptr() as *const ::core::ffi::c_char,
    ::core::ptr::null::<::core::ffi::c_char>(),
    b"host\0".as_ptr() as *const ::core::ffi::c_char,
    b"window_index\0".as_ptr() as *const ::core::ffi::c_char,
    ::core::ptr::null::<::core::ffi::c_char>(),
    ::core::ptr::null::<::core::ffi::c_char>(),
    ::core::ptr::null::<::core::ffi::c_char>(),
    ::core::ptr::null::<::core::ffi::c_char>(),
    ::core::ptr::null::<::core::ffi::c_char>(),
    ::core::ptr::null::<::core::ffi::c_char>(),
    b"pane_index\0".as_ptr() as *const ::core::ffi::c_char,
    ::core::ptr::null::<::core::ffi::c_char>(),
    ::core::ptr::null::<::core::ffi::c_char>(),
    b"session_name\0".as_ptr() as *const ::core::ffi::c_char,
    b"pane_title\0".as_ptr() as *const ::core::ffi::c_char,
    ::core::ptr::null::<::core::ffi::c_char>(),
    ::core::ptr::null::<::core::ffi::c_char>(),
    b"window_name\0".as_ptr() as *const ::core::ffi::c_char,
    ::core::ptr::null::<::core::ffi::c_char>(),
    ::core::ptr::null::<::core::ffi::c_char>(),
    ::core::ptr::null::<::core::ffi::c_char>(),
];
static mut format_lower: [*const ::core::ffi::c_char; 26] = [
    ::core::ptr::null::<::core::ffi::c_char>(),
    ::core::ptr::null::<::core::ffi::c_char>(),
    ::core::ptr::null::<::core::ffi::c_char>(),
    ::core::ptr::null::<::core::ffi::c_char>(),
    ::core::ptr::null::<::core::ffi::c_char>(),
    ::core::ptr::null::<::core::ffi::c_char>(),
    ::core::ptr::null::<::core::ffi::c_char>(),
    b"host_short\0".as_ptr() as *const ::core::ffi::c_char,
    ::core::ptr::null::<::core::ffi::c_char>(),
    ::core::ptr::null::<::core::ffi::c_char>(),
    ::core::ptr::null::<::core::ffi::c_char>(),
    ::core::ptr::null::<::core::ffi::c_char>(),
    ::core::ptr::null::<::core::ffi::c_char>(),
    ::core::ptr::null::<::core::ffi::c_char>(),
    ::core::ptr::null::<::core::ffi::c_char>(),
    ::core::ptr::null::<::core::ffi::c_char>(),
    ::core::ptr::null::<::core::ffi::c_char>(),
    ::core::ptr::null::<::core::ffi::c_char>(),
    ::core::ptr::null::<::core::ffi::c_char>(),
    ::core::ptr::null::<::core::ffi::c_char>(),
    ::core::ptr::null::<::core::ffi::c_char>(),
    ::core::ptr::null::<::core::ffi::c_char>(),
    ::core::ptr::null::<::core::ffi::c_char>(),
    ::core::ptr::null::<::core::ffi::c_char>(),
    ::core::ptr::null::<::core::ffi::c_char>(),
    ::core::ptr::null::<::core::ffi::c_char>(),
];
#[inline]
unsafe extern "C" fn format_logging(mut ft: *mut format_tree) -> ::core::ffi::c_int {
    return (log_get_level() != 0 as ::core::ffi::c_int || (*ft).flags & FORMAT_VERBOSE != 0)
        as ::core::ffi::c_int;
}
unsafe fn format_log(
    es: *mut format_expand_state,
    from: *const ::core::ffi::c_char,
    build: impl FnOnce(&mut ByteWriter),
) {
    let ft: *mut format_tree = (*es).ft;
    static mut spaces: [::core::ffi::c_char; 11] =
        unsafe { ::core::mem::transmute::<[u8; 11], [::core::ffi::c_char; 11]>(*b"          \0") };
    if format_logging(ft) == 0 {
        return;
    }
    let s = build_c_string_or_fatal(build);
    log_debug(b"%s: %s\0".as_ptr() as *const ::core::ffi::c_char, from, s.as_ptr());
    if !(*ft)
        .item
        .is_null()
        && (*ft).flags & FORMAT_VERBOSE != 0
    {
        cmdq_print_fmt((*ft).item, |message| {
            message.bytes(b"#");
            // The expansion depth indented the line through `%.*s`, so it is
            // still read as a signed precision and still clamped by `spaces`.
            message.c_str_precision(
                &raw const spaces as *const ::core::ffi::c_char,
                (*es).r#loop as ::core::ffi::c_int,
            );
            message.c_str(s.as_ptr());
        });
    }
}

/// Appends one C `%.*f` value under the application's C numeric locale and
/// default round-to-nearest mode.
fn append_fixed_float(message: &mut ByteWriter, prec: u_int, value: ::core::ffi::c_double) {
    if value.is_nan() {
        if value.is_sign_negative() {
            message.bytes(b"-");
        }
        message.bytes(b"nan");
        return;
    }
    if value == ::core::f64::INFINITY {
        message.bytes(b"inf");
        return;
    }
    if value == ::core::f64::NEG_INFINITY {
        message.bytes(b"-inf");
        return;
    }

    let precision = prec as ::core::ffi::c_int;
    let precision = if precision < 0 { 6 } else { precision as usize };
    write!(message, "{value:.precision$}");
}
unsafe extern "C" fn format_copy_state(
    mut to: *mut format_expand_state,
    mut from: *mut format_expand_state,
    mut flags: ::core::ffi::c_int,
) {
    (*to).ft = (*from).ft;
    (*to).r#loop = (*from).r#loop;
    (*to).time = (*from).time;
    memcpy(
        &raw mut (*to).tm as *mut ::core::ffi::c_void,
        &raw mut (*from).tm as *const ::core::ffi::c_void,
        ::core::mem::size_of::<tm>(),
    );
    (*to).flags = (*from).flags | flags;
    (*to).start_time = (*from).start_time;
}
unsafe fn format_job_update(job: *mut job, _io: &mut crate::app::driver::IoContext<'_>) {
    let format_job = job_get_data(job).cast::<format_job>();
    let Some(line) = job_take_lines(job)
        .into_iter()
        .last()
    else {
        return;
    };
    (*format_job).updated = true;
    (*format_job).out = Some(OwnedFormatBytes::from_payload(&line));
    log_debug(
        b"%s: %p %s: %s\0"
            .as_ptr()
            .cast(),
        b"format_job_update\0"
            .as_ptr()
            .cast::<::core::ffi::c_char>(),
        format_job,
        (*format_job)
            .command
            .as_ptr(),
        (*format_job)
            .out
            .as_ref()
            .expect("stored format output disappeared")
            .as_ptr(),
    );
    let now = time(::core::ptr::null_mut());
    if (*format_job).status && (*format_job).last != now {
        if !(*format_job)
            .client
            .is_null()
        {
            server_status_client((*format_job).client);
        }
        (*format_job).last = now;
    }
}

unsafe fn format_job_complete(job: *mut job, _io: &mut crate::app::driver::IoContext<'_>) {
    let format_job = job_get_data(job).cast::<format_job>();
    let output = OwnedFormatBytes::from_payload(&job_take_output(job));
    log_debug(
        b"%s: %p %s: %s\0"
            .as_ptr()
            .cast(),
        b"format_job_complete\0"
            .as_ptr()
            .cast::<::core::ffi::c_char>(),
        format_job,
        (*format_job)
            .command
            .as_ptr(),
        output.as_ptr(),
    );
    if output
        .payload()
        .first()
        .copied()
        .unwrap_or(0)
        != 0
        || !(*format_job).updated
    {
        (*format_job).out = Some(output);
    }
    if (*format_job).status {
        if !(*format_job)
            .client
            .is_null()
        {
            server_status_client((*format_job).client);
        }
        (*format_job).status = false;
    }
}

unsafe fn format_job_scope(tree: *mut format_tree) -> FormatJobScope {
    if (*tree)
        .client
        .is_null()
    {
        FormatJobScope::Role
    } else {
        let key = (*(*tree).client)
            .model_key
            .expect("format client missing model key");
        FormatJobScope::Client(key)
    }
}

unsafe fn enqueue_format_start(core: CoreHandle, key: FormatJobKey) -> StartRequestId {
    core.try_enqueue_format_start(key)
        .unwrap_or_else(|_| {
            fatalx(
                b"format start queue allocation failed\0"
                    .as_ptr()
                    .cast(),
            )
        })
}

pub(crate) unsafe fn format_job_dispatch(driver: &mut crate::app::driver::RoleDriver, remaining: &mut usize) {
    while let Some(request) = driver.pop_format_start(remaining) {
        format_job_start(request, &mut driver.io_context());
    }
}

unsafe fn format_job_start(request: FormatStartRequest, io: &mut crate::app::driver::IoContext<'_>) {
    let core = io.core_handle();
    let Some((expanded, client, data)) = core.with_registry(|registry| {
        let format_job = registry.format_job_mut(request.job)?;
        if !matches!(format_job.state, FormatJobState::Queued(id) if id == request.id) {
            return None;
        }
        Some((
            format_job
                .expanded
                .as_ptr(),
            format_job.client,
            (format_job as *mut format_job).cast(),
        ))
    }) else {
        return;
    };
    let pointer = job_run(
        io,
        expanded,
        0,
        ::core::ptr::null_mut(),
        ::core::ptr::null_mut(),
        ::core::ptr::null_mut(),
        server_client_get_cwd(client, ::core::ptr::null_mut()),
        Some(format_job_update),
        Some(format_job_complete),
        Some(format_job_closed),
        data,
        JOB_NOWAIT,
        -1,
        -1,
    );
    let handle = JobHandle::new(pointer);
    let accepted = core.with_registry(|registry| {
        let Some(format_job) = registry.format_job_mut(request.job) else {
            return false;
        };
        if !matches!(format_job.state, FormatJobState::Queued(id) if id == request.id) {
            return false;
        }
        if pointer.is_null() {
            let mut output = Vec::with_capacity(
                format_job
                    .command
                    .payload()
                    .len()
                    + 22,
            );
            output.extend_from_slice(b"<'");
            output.extend_from_slice(
                format_job
                    .command
                    .payload(),
            );
            output.extend_from_slice(b"' didn't start>");
            format_job.out = Some(OwnedFormatBytes::from_payload(&output));
            format_job.state = FormatJobState::Idle;
        } else {
            format_job.state = FormatJobState::Running(handle);
        }
        true
    });
    if !accepted && !pointer.is_null() {
        job_free(pointer);
    }
}

unsafe extern "C" fn format_job_closed(data: *mut ::core::ffi::c_void) {
    let format_job = data.cast::<format_job>();
    let core = (*format_job).core;
    let key = (*format_job)
        .key
        .expect("registered format job missing key");
    format_job_closed_for_key(core, key);
}

unsafe fn format_job_closed_for_key(core: CoreHandle, key: FormatJobKey) {
    enum ClosedAction {
        None,
        Restart,
        Remove,
    }

    let action = core.with_registry(|registry| {
        let Some(format_job) = registry.format_job_mut(key) else {
            return ClosedAction::None;
        };
        if core.is_shutting_down() {
            format_job.state = FormatJobState::Retiring(None);
            return ClosedAction::Remove;
        }
        match format_job.state {
            FormatJobState::Running(_) => {
                format_job.state = FormatJobState::Idle;
                ClosedAction::None
            }
            FormatJobState::ClosingForRestart(_) => ClosedAction::Restart,
            FormatJobState::Retiring(Some(_)) => {
                format_job.state = FormatJobState::Retiring(None);
                ClosedAction::Remove
            }
            FormatJobState::Idle | FormatJobState::Queued(_) | FormatJobState::Retiring(None) => {
                ClosedAction::None
            }
        }
    });
    match action {
        ClosedAction::None => {}
        ClosedAction::Restart => {
            let request = enqueue_format_start(core, key);
            core.with_registry(|registry| {
                let format_job = registry
                    .format_job_mut(key)
                    .expect("closing format job disappeared before restart");
                assert!(matches!(format_job.state, FormatJobState::ClosingForRestart(_)));
                format_job.last = time(::core::ptr::null_mut());
                format_job.updated = false;
                format_job.state = FormatJobState::Queued(request);
            });
        }
        ClosedAction::Remove => {
            let retired = core
                .with_registry(|registry| registry.remove_format_job(key))
                .expect("retiring format job owner disappeared");
            drop(retired);
        }
    }
}

unsafe extern "C" fn format_job_get(
    es: *mut format_expand_state,
    cmd: *const ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let ft = (*es).ft;
    let FormatContext::Jobs(core) = (*ft).context else {
        unreachable!("NoJobs format reached format job expansion");
    };
    if core.is_shutting_down() {
        return xstrdup(
            b"\0"
                .as_ptr()
                .cast(),
        );
    }
    let scope = format_job_scope(ft);
    let command = OwnedFormatBytes::from_c(cmd);
    let command_key = command
        .payload()
        .to_vec();
    let mut next: format_expand_state = format_expand_state {
        ft: ::core::ptr::null_mut::<format_tree>(),
        r#loop: 0,
        start_time: 0,
        flags: 0,
        time: 0,
        tm: tm {
            tm_sec: 0,
            tm_min: 0,
            tm_hour: 0,
            tm_mday: 0,
            tm_mon: 0,
            tm_year: 0,
            tm_wday: 0,
            tm_yday: 0,
            tm_isdst: 0,
            tm_gmtoff: 0,
            tm_zone: ::core::ptr::null::<::core::ffi::c_char>(),
        },
    };
    format_copy_state(&raw mut next, es, FORMAT_EXPAND_NOJOBS | FORMAT_EXPAND_NOCYCLE);
    next.flags &= !FORMAT_EXPAND_TIME;
    let expanded_pointer = format_expand1(&raw mut next, cmd);
    let expanded = OwnedFormatBytes::from_c(expanded_pointer);
    free(expanded_pointer.cast());
    let mut pending_expanded = Some(expanded);

    let existing = core.with_registry(|registry| registry.format_job_key(scope, (*ft).tag, &command_key));
    let (key, created) = if let Some(key) = existing {
        (key, false)
    } else {
        let inserted = core.with_registry(|registry| {
            registry.try_insert_format_job(
                scope,
                (*ft).tag,
                command_key,
                Box::new(format_job::new(
                    core,
                    (*ft).client,
                    command,
                    pending_expanded
                        .take()
                        .expect("new format job missing expansion"),
                )),
            )
        });
        let key = match inserted {
            Ok(key) => key,
            Err(_) => fatalx(
                b"format job registry allocation failed\0"
                    .as_ptr()
                    .cast(),
            ),
        };
        core.with_registry(|registry| {
            registry
                .format_job_mut(key)
                .expect("inserted format job disappeared")
                .key = Some(key);
        });
        (key, true)
    };

    enum RequestAction {
        None,
        Enqueue,
        Close(JobHandle),
    }

    let now = time(::core::ptr::null_mut());
    let action = core.with_registry(|registry| {
        let format_job = registry
            .format_job_mut(key)
            .expect("indexed format job disappeared");
        let changed = if created {
            true
        } else if format_job
            .expanded
            .payload()
            != pending_expanded
                .as_ref()
                .expect("existing format job missing expansion")
                .payload()
        {
            format_job.expanded = pending_expanded
                .take()
                .expect("existing format job missing changed expansion");
            true
        } else {
            false
        };
        let force = created || changed || (*ft).flags & FORMAT_FORCE != 0;
        let action = match format_job.state {
            FormatJobState::Idle if force || format_job.last != now => RequestAction::Enqueue,
            FormatJobState::Running(handle) if force => {
                format_job.state = FormatJobState::ClosingForRestart(handle);
                RequestAction::Close(handle)
            }
            FormatJobState::Running(_)
                if now - format_job.last > 1
                    && format_job
                        .out
                        .is_none() =>
            {
                let mut output = Vec::with_capacity(
                    format_job
                        .command
                        .payload()
                        .len()
                        + 18,
                );
                output.extend_from_slice(b"<'");
                output.extend_from_slice(
                    format_job
                        .command
                        .payload(),
                );
                output.extend_from_slice(b"' not ready>");
                format_job.out = Some(OwnedFormatBytes::from_payload(&output));
                RequestAction::None
            }
            FormatJobState::Idle
            | FormatJobState::Queued(_)
            | FormatJobState::Running(_)
            | FormatJobState::ClosingForRestart(_)
            | FormatJobState::Retiring(_) => RequestAction::None,
        };
        if !matches!(action, RequestAction::None) {
            format_job.last = now;
            format_job.updated = false;
        }
        if (*ft).flags & FORMAT_STATUS != 0 {
            format_job.status = true;
        }
        action
    });
    match action {
        RequestAction::None => {}
        RequestAction::Enqueue => {
            let request = enqueue_format_start(core, key);
            core.with_registry(|registry| {
                let format_job = registry
                    .format_job_mut(key)
                    .expect("queued format job disappeared");
                assert!(matches!(format_job.state, FormatJobState::Idle));
                format_job.state = FormatJobState::Queued(request);
            });
        }
        RequestAction::Close(handle) => job_free(handle.get()),
    }

    let output = core.with_registry(|registry| {
        registry
            .format_job(key)
            .and_then(|format_job| {
                format_job
                    .out
                    .as_ref()
            })
            .map(|output| OwnedFormatBytes::from_payload(output.payload()))
    });
    match output {
        Some(output) => format_expand1(&raw mut next, output.as_ptr()),
        None => xstrdup(
            b"\0"
                .as_ptr()
                .cast(),
        ),
    }
}

unsafe fn retire_format_job(core: CoreHandle, key: FormatJobKey) {
    enum RetireAction {
        None,
        Remove,
        Close(JobHandle),
    }

    let action = core.with_registry(|registry| {
        if registry
            .format_job(key)
            .is_none()
        {
            return RetireAction::None;
        }
        registry.detach_format_job_index(key);
        let format_job = registry
            .format_job_mut(key)
            .expect("detached format job owner disappeared");
        format_job.client = ::core::ptr::null_mut();
        match format_job.state {
            FormatJobState::Running(handle) | FormatJobState::ClosingForRestart(handle) => {
                format_job.state = FormatJobState::Retiring(Some(handle));
                RetireAction::Close(handle)
            }
            FormatJobState::Idle | FormatJobState::Queued(_) => {
                format_job.state = FormatJobState::Retiring(None);
                RetireAction::Remove
            }
            FormatJobState::Retiring(Some(handle)) => RetireAction::Close(handle),
            FormatJobState::Retiring(None) => RetireAction::Remove,
        }
    });
    match action {
        RetireAction::None => {}
        RetireAction::Remove => {
            let retired = core
                .with_registry(|registry| registry.remove_format_job(key))
                .expect("detached format job owner disappeared");
            drop(retired);
        }
        RetireAction::Close(handle) => job_free(handle.get()),
    }
}

pub(crate) unsafe fn format_shutdown_jobs(core: CoreHandle) {
    let keys = core.with_registry(|registry| {
        registry
            .format_job_keys_all()
            .collect::<Vec<_>>()
    });
    for key in keys {
        retire_format_job(core, key);
    }
}

unsafe fn format_job_tidy(core: CoreHandle, scope: FormatJobScope, force: bool) {
    let now = time(::core::ptr::null_mut());
    let keys = core.with_registry(|registry| {
        registry
            .format_job_keys(scope)
            .collect::<Vec<_>>()
    });
    for key in keys {
        let expired = core.with_registry(|registry| {
            registry
                .format_job(key)
                .is_some_and(|job| force || (job.last <= now && now - job.last >= 3600))
        });
        if expired {
            retire_format_job(core, key);
        }
    }
}
unsafe extern "C" fn format_strftime(
    mut s: *mut ::core::ffi::c_char,
    mut max: size_t,
    mut fmt: *const ::core::ffi::c_char,
    mut tm: *const tm,
) -> size_t {
    return strftime(s, max, fmt, tm);
}
pub unsafe fn format_tidy_jobs(core: CoreHandle) {
    let mut c = server_clients.tqh_first;
    format_job_tidy(core, FormatJobScope::Role, false);
    while !c.is_null() {
        if let Some(key) = (*c).model_key {
            format_job_tidy(core, FormatJobScope::Client(key), false);
        }
        c = (*c)
            .entry
            .tqe_next;
    }
}
pub unsafe fn format_lost_client(core: CoreHandle, c: *mut client) {
    let key = (*c)
        .model_key
        .expect("lost format client missing model key");
    format_job_tidy(core, FormatJobScope::Client(key), true);
}

unsafe fn append_c_string_bytes(buffer: &mut Vec<u8>, value: *const ::core::ffi::c_char) {
    buffer.extend_from_slice(CStr::from_ptr(value).to_bytes());
}

fn append_decimal(buffer: &mut Vec<u8>, value: u_int) {
    buffer.extend_from_slice(
        value
            .to_string()
            .as_bytes(),
    );
}

unsafe fn format_bytes(buffer: &[u8]) -> *mut ::core::ffi::c_char {
    xmemdup(
        buffer
            .as_ptr()
            .cast(),
        buffer.len(),
    )
}

/// One value a callback assembled itself, the old `format_printf`.
///
/// `xvasprintf` ended the process when it could not allocate, and
/// [`build_c_string_or_fatal`] keeps that: a callback has no partial value worth
/// returning.
fn composed_value(build: impl FnOnce(&mut ByteWriter)) -> CString {
    // Safe on its own: only a caller that appends through a pointer method has
    // anything to uphold, and those call sites are already `unsafe`.
    unsafe { build_c_string_or_fatal(build) }
}

/// One value a callback already knows in full, such as a flag's `0` or `1`.
fn literal_value(bytes: &[u8]) -> CString {
    composed_value(|message| message.bytes(bytes))
}

/// One plain number, the old `format_printf` with a single integer conversion.
///
/// The `Some` belongs here: a callback only reaches this once it has decided the
/// key has a value, and repeating the wrapper at every arithmetic call site
/// would bury that decision. The caller picks the Rust type, so the width
/// C spelled in the conversion is no longer a second place to keep in step.
fn number_value(value: impl ::core::fmt::Display) -> Option<CString> {
    Some(composed_value(|message| write!(message, "{value}")))
}

/// One object id, the `%`, `$` or `@` prefix C put in front of the number.
fn id_value(prefix: char, id: u_int) -> Option<CString> {
    Some(composed_value(|message| write!(message, "{prefix}{id}")))
}

/// A timestamp spelled the way both readers of a time spell it: C's `%lld` of
/// the seconds, with the microseconds dropped.
fn seconds_value(seconds: time_t) -> CString {
    composed_value(|message| write!(message, "{}", seconds as ::core::ffi::c_longlong))
}

/// Copies a NUL-terminated string the callback only borrowed, the old
/// `xstrdup`.
///
/// # Safety
/// `value` must point at a NUL-terminated string valid for this call.
unsafe fn copied_value(value: *const ::core::ffi::c_char) -> CString {
    build_c_string_or_fatal(|message| message.c_str(value))
}

/// One value read out of a bounded byte field that is not NUL-terminated.
///
/// The grid cell and the paste buffer both hand out a fixed region plus a
/// length, so the length is the only safe bound. C read them with `%.*s` and
/// `xstrndup`, which still stopped at an embedded NUL, and that is kept.
fn bounded_value(data: &[u8], size: usize) -> CString {
    literal_value(c_string_bytes(&data[..size]))
}

/// A list a callback joined itself: empty means the key is absent, which is how
/// C distinguished an empty list from an empty string.
fn nonempty_value(buffer: &[u8]) -> Option<CString> {
    if buffer.is_empty() {
        None
    } else {
        Some(literal_value(buffer))
    }
}

/// Adopts a value a C function allocated: the bytes are copied into the returned
/// value and the C block released here.
///
/// This is the remaining allocator boundary. The producers named at each call
/// site still hand out `malloc` memory, so nothing is adopted by a Rust owner
/// and the pointer is never given to `CString::from_raw`.
unsafe fn adopted_c_value(produced: *mut ::core::ffi::c_char) -> Option<CString> {
    if produced.is_null() {
        return None;
    }
    let copied = copied_value(produced);
    free(produced as *mut ::core::ffi::c_void);
    Some(copied)
}

/// One list value a callback joins item by item, the old per-item `xrealloc`
/// scratch buffer.
///
/// C regrew one C buffer at every item and asked for exactly the joined bytes
/// plus the byte it kept for the terminator, so a refused growth reported that
/// size. Both facts are kept: the bytes are owned here rather than handed to C,
/// and a refused growth still ends the process under `xreallocarray`'s own
/// diagnostic instead of aborting inside the allocator.
struct JoinedValue {
    joined: Vec<u8>,
}

impl JoinedValue {
    fn new() -> Self {
        Self {
            joined: Vec::new(),
        }
    }

    /// Appends `pieces` as one item's step of the walk, first reserving the size
    /// C asked for there: everything joined afterwards, plus the terminator's
    /// byte. A callback that spends that byte on a trailing separator asks for
    /// the same size C did, because the separator is one of its pieces.
    fn append(&mut self, pieces: &[&[u8]]) {
        let appended: usize = pieces
            .iter()
            .map(|piece| piece.len())
            .sum();
        let requested = self
            .joined
            .len()
            + appended
            + 1;
        if self
            .joined
            .try_reserve_exact(appended + 1)
            .is_err()
        {
            // `errno` is the refused allocation's, as it was when `reallocarray`
            // returned NULL under C.
            unsafe {
                fatal(c"xreallocarray: allocating %zu bytes".as_ptr(), requested as size_t);
            }
        }
        for piece in pieces {
            self.joined
                .extend_from_slice(piece);
        }
    }

    fn into_c_string(self) -> CString {
        reallocated_value(self.joined)
    }

    /// The joined value with its trailing separator replaced by the terminator,
    /// C's overwrite of the separator it had appended after the last item.
    ///
    /// Only for a non-empty walk, which the empty list's own value covers.
    fn into_c_string_over_trailing_separator(mut self) -> CString {
        self.joined
            .pop();
        self.into_c_string()
    }
}

fn reallocated_value(mut bytes: Vec<u8>) -> CString {
    let visible = c_string_bytes(&bytes).len();
    bytes.truncate(visible);
    let size = bytes.len() + 1;
    // CString boxes the vector and may shrink spare capacity infallibly. Keep
    // an already exact allocation, or make the final copy explicitly fallible.
    if bytes.capacity() != size {
        let mut exact = Vec::new();
        if exact
            .try_reserve_exact(size)
            .is_err()
        {
            unsafe { fatal(c"xreallocarray: allocating %zu bytes".as_ptr(), size as size_t) };
        }
        exact.extend_from_slice(&bytes);
        bytes = exact;
    }
    bytes.push(0);
    CString::from_vec_with_nul(bytes).expect("the value was cut at the first NUL")
}
unsafe fn format_cb_host(_ft: *mut format_tree) -> Option<CString> {
    let mut host: [::core::ffi::c_char; 65] = [0; 65];
    if gethostname(
        &raw mut host as *mut ::core::ffi::c_char,
        ::core::mem::size_of::<[::core::ffi::c_char; 65]>(),
    ) != 0 as ::core::ffi::c_int
    {
        return Some(literal_value(b""));
    }
    return Some(copied_value(&raw const host as *const ::core::ffi::c_char));
}
unsafe fn format_cb_host_short(_ft: *mut format_tree) -> Option<CString> {
    let mut host: [::core::ffi::c_char; 65] = [0; 65];
    let mut cp: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    if gethostname(
        &raw mut host as *mut ::core::ffi::c_char,
        ::core::mem::size_of::<[::core::ffi::c_char; 65]>(),
    ) != 0 as ::core::ffi::c_int
    {
        return Some(literal_value(b""));
    }
    cp = strchr(&raw mut host as *mut ::core::ffi::c_char, '.' as ::core::ffi::c_int);
    if !cp.is_null() {
        *cp = '\0' as ::core::ffi::c_char;
    }
    return Some(copied_value(&raw const host as *const ::core::ffi::c_char));
}
unsafe fn format_cb_pid(_ft: *mut format_tree) -> Option<CString> {
    return number_value(getpid() as ::core::ffi::c_long);
}
unsafe fn format_cb_session_attached_list(mut ft: *mut format_tree) -> Option<CString> {
    let mut s: *mut session = (*ft).s;
    let mut r#loop: *mut client = ::core::ptr::null_mut::<client>();
    let mut buffer = Vec::new();
    if s.is_null() {
        return None;
    }
    r#loop = server_clients.tqh_first;
    while !r#loop.is_null() {
        if (*r#loop).session == s {
            if !buffer.is_empty() {
                buffer.push(b',');
            }
            append_c_string_bytes(&mut buffer, (*r#loop).name);
        }
        r#loop = (*r#loop)
            .entry
            .tqe_next;
    }
    return nonempty_value(&buffer);
}
unsafe fn format_cb_session_alert(mut ft: *mut format_tree) -> Option<CString> {
    let mut s: *mut session = (*ft).s;
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut alerts: [::core::ffi::c_char; 1024] = [0; 1024];
    let mut alerted: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    if s.is_null() {
        return None;
    }
    *(&raw mut alerts as *mut ::core::ffi::c_char) = '\0' as ::core::ffi::c_char;
    wl = winlinks_first(&raw mut (*s).windows);
    while !wl.is_null() {
        if (*wl).flags & WINLINK_ALERTFLAGS != 0 as ::core::ffi::c_int {
            if !alerted & (*wl).flags & WINLINK_ACTIVITY != 0 {
                strlcat(
                    &raw mut alerts as *mut ::core::ffi::c_char,
                    b"#\0".as_ptr() as *const ::core::ffi::c_char,
                    ::core::mem::size_of::<[::core::ffi::c_char; 1024]>(),
                );
                alerted |= WINLINK_ACTIVITY;
            }
            if !alerted & (*wl).flags & WINLINK_BELL != 0 {
                strlcat(
                    &raw mut alerts as *mut ::core::ffi::c_char,
                    b"!\0".as_ptr() as *const ::core::ffi::c_char,
                    ::core::mem::size_of::<[::core::ffi::c_char; 1024]>(),
                );
                alerted |= WINLINK_BELL;
            }
            if !alerted & (*wl).flags & WINLINK_SILENCE != 0 {
                strlcat(
                    &raw mut alerts as *mut ::core::ffi::c_char,
                    b"~\0".as_ptr() as *const ::core::ffi::c_char,
                    ::core::mem::size_of::<[::core::ffi::c_char; 1024]>(),
                );
                alerted |= WINLINK_SILENCE;
            }
        }
        wl = winlinks_next(wl);
    }
    return Some(copied_value(&raw const alerts as *const ::core::ffi::c_char));
}
unsafe fn format_cb_session_alerts(mut ft: *mut format_tree) -> Option<CString> {
    let mut s: *mut session = (*ft).s;
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut alerts: [::core::ffi::c_char; 1024] = [0; 1024];
    let mut tmp: [::core::ffi::c_char; 16] = [0; 16];
    if s.is_null() {
        return None;
    }
    *(&raw mut alerts as *mut ::core::ffi::c_char) = '\0' as ::core::ffi::c_char;
    wl = winlinks_first(&raw mut (*s).windows);
    while !wl.is_null() {
        if (*wl).flags & WINLINK_ALERTFLAGS != 0 as ::core::ffi::c_int {
            xsnprintf(
                &raw mut tmp as *mut ::core::ffi::c_char,
                ::core::mem::size_of::<[::core::ffi::c_char; 16]>(),
                b"%u\0".as_ptr() as *const ::core::ffi::c_char,
                (*wl).idx,
            );
            if *(&raw mut alerts as *mut ::core::ffi::c_char) as ::core::ffi::c_int != '\0' as ::core::ffi::c_int
            {
                strlcat(
                    &raw mut alerts as *mut ::core::ffi::c_char,
                    b",\0".as_ptr() as *const ::core::ffi::c_char,
                    ::core::mem::size_of::<[::core::ffi::c_char; 1024]>(),
                );
            }
            strlcat(
                &raw mut alerts as *mut ::core::ffi::c_char,
                &raw mut tmp as *mut ::core::ffi::c_char,
                ::core::mem::size_of::<[::core::ffi::c_char; 1024]>(),
            );
            if (*wl).flags & WINLINK_ACTIVITY != 0 {
                strlcat(
                    &raw mut alerts as *mut ::core::ffi::c_char,
                    b"#\0".as_ptr() as *const ::core::ffi::c_char,
                    ::core::mem::size_of::<[::core::ffi::c_char; 1024]>(),
                );
            }
            if (*wl).flags & WINLINK_BELL != 0 {
                strlcat(
                    &raw mut alerts as *mut ::core::ffi::c_char,
                    b"!\0".as_ptr() as *const ::core::ffi::c_char,
                    ::core::mem::size_of::<[::core::ffi::c_char; 1024]>(),
                );
            }
            if (*wl).flags & WINLINK_SILENCE != 0 {
                strlcat(
                    &raw mut alerts as *mut ::core::ffi::c_char,
                    b"~\0".as_ptr() as *const ::core::ffi::c_char,
                    ::core::mem::size_of::<[::core::ffi::c_char; 1024]>(),
                );
            }
        }
        wl = winlinks_next(wl);
    }
    return Some(copied_value(&raw const alerts as *const ::core::ffi::c_char));
}
unsafe fn format_cb_session_stack(mut ft: *mut format_tree) -> Option<CString> {
    let mut s: *mut session = (*ft).s;
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut result: [::core::ffi::c_char; 1024] = [0; 1024];
    let mut tmp: [::core::ffi::c_char; 16] = [0; 16];
    if s.is_null() {
        return None;
    }
    xsnprintf(
        &raw mut result as *mut ::core::ffi::c_char,
        ::core::mem::size_of::<[::core::ffi::c_char; 1024]>(),
        b"%u\0".as_ptr() as *const ::core::ffi::c_char,
        (*(*s).curw).idx,
    );
    wl = (*s)
        .lastw
        .tqh_first;
    while !wl.is_null() {
        xsnprintf(
            &raw mut tmp as *mut ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 16]>(),
            b"%u\0".as_ptr() as *const ::core::ffi::c_char,
            (*wl).idx,
        );
        if *(&raw mut result as *mut ::core::ffi::c_char) as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
            strlcat(
                &raw mut result as *mut ::core::ffi::c_char,
                b",\0".as_ptr() as *const ::core::ffi::c_char,
                ::core::mem::size_of::<[::core::ffi::c_char; 1024]>(),
            );
        }
        strlcat(
            &raw mut result as *mut ::core::ffi::c_char,
            &raw mut tmp as *mut ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 1024]>(),
        );
        wl = (*wl)
            .sentry
            .tqe_next;
    }
    return Some(copied_value(&raw const result as *const ::core::ffi::c_char));
}
unsafe fn format_cb_window_stack_index(mut ft: *mut format_tree) -> Option<CString> {
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut idx: u_int = 0;
    if (*ft)
        .wl
        .is_null()
    {
        return None;
    }
    s = (*(*ft).wl).session as *mut session;
    idx = 0 as u_int;
    wl = (*s)
        .lastw
        .tqh_first;
    while !wl.is_null() {
        idx = idx.wrapping_add(1);
        if wl == (*ft).wl {
            break;
        }
        wl = (*wl)
            .sentry
            .tqe_next;
    }
    if wl.is_null() {
        return Some(literal_value(b"0"));
    }
    return number_value(idx);
}
unsafe fn format_cb_window_linked_sessions_list(mut ft: *mut format_tree) -> Option<CString> {
    let mut w: *mut window = ::core::ptr::null_mut::<window>();
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut buffer = Vec::new();
    if (*ft)
        .wl
        .is_null()
    {
        return None;
    }
    w = (*(*ft).wl).window;
    wl = (*w)
        .winlinks
        .tqh_first as *mut winlink;
    while !wl.is_null() {
        if !buffer.is_empty() {
            buffer.push(b',');
        }
        append_c_string_bytes(&mut buffer, (*(*wl).session).name);
        wl = (*wl)
            .wentry
            .tqe_next;
    }
    return nonempty_value(&buffer);
}
unsafe fn format_cb_window_active_sessions(mut ft: *mut format_tree) -> Option<CString> {
    let mut w: *mut window = ::core::ptr::null_mut::<window>();
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut n: u_int = 0 as u_int;
    if (*ft)
        .wl
        .is_null()
    {
        return None;
    }
    w = (*(*ft).wl).window;
    wl = (*w)
        .winlinks
        .tqh_first as *mut winlink;
    while !wl.is_null() {
        if (*(*wl).session).curw == wl {
            n = n.wrapping_add(1);
        }
        wl = (*wl)
            .wentry
            .tqe_next;
    }
    return number_value(n);
}
unsafe fn format_cb_window_active_sessions_list(mut ft: *mut format_tree) -> Option<CString> {
    let mut w: *mut window = ::core::ptr::null_mut::<window>();
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut buffer = Vec::new();
    if (*ft)
        .wl
        .is_null()
    {
        return None;
    }
    w = (*(*ft).wl).window;
    wl = (*w)
        .winlinks
        .tqh_first as *mut winlink;
    while !wl.is_null() {
        if (*(*wl).session).curw == wl {
            if !buffer.is_empty() {
                buffer.push(b',');
            }
            append_c_string_bytes(&mut buffer, (*(*wl).session).name);
        }
        wl = (*wl)
            .wentry
            .tqe_next;
    }
    return nonempty_value(&buffer);
}
unsafe fn format_cb_window_active_clients(mut ft: *mut format_tree) -> Option<CString> {
    let mut w: *mut window = ::core::ptr::null_mut::<window>();
    let mut r#loop: *mut client = ::core::ptr::null_mut::<client>();
    let mut client_session: *mut session = ::core::ptr::null_mut::<session>();
    let mut n: u_int = 0 as u_int;
    if (*ft)
        .wl
        .is_null()
    {
        return None;
    }
    w = (*(*ft).wl).window;
    r#loop = server_clients.tqh_first;
    while !r#loop.is_null() {
        client_session = (*r#loop).session;
        if !client_session.is_null() {
            if w == (*(*client_session).curw).window {
                n = n.wrapping_add(1);
            }
        }
        r#loop = (*r#loop)
            .entry
            .tqe_next;
    }
    return number_value(n);
}
unsafe fn format_cb_window_active_clients_list(mut ft: *mut format_tree) -> Option<CString> {
    let mut w: *mut window = ::core::ptr::null_mut::<window>();
    let mut r#loop: *mut client = ::core::ptr::null_mut::<client>();
    let mut client_session: *mut session = ::core::ptr::null_mut::<session>();
    let mut buffer = Vec::new();
    if (*ft)
        .wl
        .is_null()
    {
        return None;
    }
    w = (*(*ft).wl).window;
    r#loop = server_clients.tqh_first;
    while !r#loop.is_null() {
        client_session = (*r#loop).session;
        if !client_session.is_null() {
            if w == (*(*client_session).curw).window {
                if !buffer.is_empty() {
                    buffer.push(b',');
                }
                append_c_string_bytes(&mut buffer, (*r#loop).name);
            }
        }
        r#loop = (*r#loop)
            .entry
            .tqe_next;
    }
    return nonempty_value(&buffer);
}
unsafe fn format_cb_window_layout(mut ft: *mut format_tree) -> Option<CString> {
    let mut c: *mut client = (*ft).client;
    let mut w: *mut window = (*ft).w;
    let mut lcroot: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    let mut flags: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    if w.is_null() {
        return None;
    }
    if !(*w)
        .saved_layout_root
        .is_null()
    {
        lcroot = (*w).saved_layout_root as *mut layout_cell;
    } else {
        lcroot = (*w).layout_root as *mut layout_cell;
    }
    if !c.is_null()
        && (*c).flags & CLIENT_CONTROL as uint64_t != 0
        && !(*c).flags as ::core::ffi::c_ulonglong & CLIENT_CONTROL_NEWLAYOUTS != 0
    {
        flags |= LAYOUT_CUSTOM_OLD_FORMAT;
    }
    return adopted_c_value(layout_dump(w, lcroot, flags));
}
unsafe fn format_cb_window_visible_layout(mut ft: *mut format_tree) -> Option<CString> {
    let mut c: *mut client = (*ft).client;
    let mut w: *mut window = (*ft).w;
    let mut flags: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    if w.is_null() {
        return None;
    }
    if !c.is_null()
        && (*c).flags & CLIENT_CONTROL as uint64_t != 0
        && !(*c).flags as ::core::ffi::c_ulonglong & CLIENT_CONTROL_NEWLAYOUTS != 0
    {
        flags |= LAYOUT_CUSTOM_OLD_FORMAT;
    }
    return adopted_c_value(layout_dump(w, (*w).layout_root, flags));
}
unsafe fn format_cb_start_command(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = (*ft).wp;
    if wp.is_null() {
        return None;
    }
    return adopted_c_value(cmd_stringify_argv((*wp).argc, (*wp).argv));
}
unsafe fn format_cb_start_command_list(mut ft: *mut format_tree) -> Option<CString> {
    let wp: *mut window_pane = (*ft).wp;
    if wp.is_null() {
        return None;
    }
    if (*wp).argc == 0 as ::core::ffi::c_int {
        return Some(literal_value(b""));
    }

    let mut joined = JoinedValue::new();
    for i in 0 as ::core::ffi::c_int..(*wp).argc {
        // The quoting rules and the quoted copy's allocation both stay C's; the
        // copy is released before the next argument is quoted.
        let quoted = format_quote_shell_single(
            *(*wp)
                .argv
                .offset(i as isize),
        );
        let argument = CStr::from_ptr(quoted).to_bytes();
        if i == 0 as ::core::ffi::c_int {
            joined.append(&[argument]);
        } else {
            joined.append(&[b" ".as_slice(), argument]);
        }
        free(quoted as *mut ::core::ffi::c_void);
    }
    Some(joined.into_c_string())
}
unsafe fn format_cb_start_path(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = (*ft).wp;
    if wp.is_null() {
        return None;
    }
    if (*wp)
        .cwd
        .is_null()
    {
        return Some(literal_value(b""));
    }
    return Some(copied_value((*wp).cwd));
}
unsafe fn format_cb_current_command(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = (*ft).wp;
    let mut cmd: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut value: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    if wp.is_null()
        || (*wp)
            .shell
            .is_null()
    {
        return None;
    }
    cmd = osdep_get_name((*wp).fd, &raw mut (*wp).tty as *mut ::core::ffi::c_char);
    if cmd.is_null() || *cmd as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
        free(cmd as *mut ::core::ffi::c_void);
        cmd = cmd_stringify_argv((*wp).argc, (*wp).argv);
        if cmd.is_null() || *cmd as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
            free(cmd as *mut ::core::ffi::c_void);
            cmd = xstrdup((*wp).shell);
        }
    }
    value = parse_window_name(cmd);
    free(cmd as *mut ::core::ffi::c_void);
    return adopted_c_value(value);
}
unsafe fn format_cb_current_path(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = (*ft).wp;
    let mut cwd: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    if wp.is_null() {
        return None;
    }
    cwd = osdep_get_cwd((*wp).fd);
    if cwd.is_null() {
        return None;
    }
    // `osdep_get_cwd` hands back a borrowed static buffer, so there is nothing
    // to free here.
    return Some(copied_value(cwd));
}
unsafe fn format_cb_history_bytes(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = (*ft).wp;
    let mut gd: *mut Grid = ::core::ptr::null_mut::<Grid>();
    let mut gl: *mut Line = ::core::ptr::null_mut::<Line>();
    let mut size: size_t = 0 as size_t;
    let mut i: u_int = 0;
    if wp.is_null() {
        return None;
    }
    gd = (*wp)
        .base
        .grid;
    i = 0 as u_int;
    while i
        < (*gd)
            .history_size
            .wrapping_add((*gd).height)
    {
        gl = grid_get_line(gd, i);
        size =
            (size as ::core::ffi::c_ulong)
                .wrapping_add(((*gl).stored_cell_count() as usize).wrapping_mul(HISTORY_CELL_BYTES)
                    as ::core::ffi::c_ulong) as size_t;
        size = (size as ::core::ffi::c_ulong)
            .wrapping_add(((*gl).extended_cell_count() as usize).wrapping_mul(HISTORY_EXTENDED_CELL_BYTES)
                as ::core::ffi::c_ulong) as size_t;
        i = i.wrapping_add(1);
    }
    size = (size as ::core::ffi::c_ulong).wrapping_add(
        ((*gd)
            .history_size
            .wrapping_add((*gd).height) as usize)
            .wrapping_mul(HISTORY_LINE_BYTES) as ::core::ffi::c_ulong,
    ) as size_t;
    return number_value(size);
}
unsafe fn format_cb_history_all_bytes(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = (*ft).wp;
    let mut gd: *mut Grid = ::core::ptr::null_mut::<Grid>();
    let mut gl: *mut Line = ::core::ptr::null_mut::<Line>();
    let mut i: u_int = 0;
    let mut lines: u_int = 0;
    let mut cells: u_int = 0 as u_int;
    let mut extended_cells: u_int = 0 as u_int;
    if wp.is_null() {
        return None;
    }
    gd = (*wp)
        .base
        .grid;
    lines = (*gd)
        .history_size
        .wrapping_add((*gd).height);
    i = 0 as u_int;
    while i < lines {
        gl = grid_get_line(gd, i);
        cells = cells.wrapping_add((*gl).stored_cell_count());
        extended_cells = extended_cells.wrapping_add((*gl).extended_cell_count());
        i = i.wrapping_add(1);
    }
    return Some(composed_value(|value| {
        write!(
            value,
            "{},{},{},{},{},{}",
            lines,
            (lines as usize).wrapping_mul(HISTORY_LINE_BYTES),
            cells,
            (cells as usize).wrapping_mul(HISTORY_CELL_BYTES),
            extended_cells,
            (extended_cells as usize).wrapping_mul(HISTORY_EXTENDED_CELL_BYTES),
        )
    }));
}
unsafe fn format_cb_pane_tabs(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = (*ft).wp;
    let mut buffer = Vec::new();
    let mut i: u_int = 0;
    if wp.is_null() {
        return None;
    }
    i = 0 as u_int;
    while i
        < (*(*wp)
            .base
            .grid)
            .width
    {
        if (*wp)
            .base
            .tab_stops
            .contains(i)
        {
            if !buffer.is_empty() {
                buffer.push(b',');
            }
            append_decimal(&mut buffer, i);
        }
        i = i.wrapping_add(1);
    }
    return nonempty_value(&buffer);
}
unsafe fn format_cb_pane_fg(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = (*ft).wp;
    let mut gc: Cell = Cell::default();
    if wp.is_null() {
        return None;
    }
    tty_default_colours(&raw mut gc, wp, ::core::ptr::null_mut::<u_int>());
    return Some(
        gc.foreground
            .into(),
    );
}
unsafe fn format_cb_pane_flags(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wp
        .is_null()
    {
        return Some(copied_value(window_pane_printable_flags((*ft).wp)));
    }
    return None;
}
unsafe fn format_cb_pane_floating_flag(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = (*ft).wp;
    if !wp.is_null() {
        if window_pane_is_floating(wp) != 0 {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_pane_modal_flag(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = (*ft).wp;
    if !wp.is_null() {
        if wp == (*(*wp).window).modal {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_pane_bg(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = (*ft).wp;
    let mut gc: Cell = Cell::default();
    if wp.is_null() {
        return None;
    }
    tty_default_colours(&raw mut gc, wp, ::core::ptr::null_mut::<u_int>());
    return Some(
        gc.background
            .into(),
    );
}
unsafe fn format_cb_session_group_list(mut ft: *mut format_tree) -> Option<CString> {
    let mut s: *mut session = (*ft).s;
    let mut sg: *mut session_group = ::core::ptr::null_mut::<session_group>();
    let mut r#loop: *mut session = ::core::ptr::null_mut::<session>();
    let mut buffer = Vec::new();
    if s.is_null() {
        return None;
    }
    sg = session_group_contains(s);
    if sg.is_null() {
        return None;
    }
    r#loop = (*sg)
        .sessions
        .tqh_first as *mut session;
    while !r#loop.is_null() {
        if !buffer.is_empty() {
            buffer.push(b',');
        }
        append_c_string_bytes(&mut buffer, (*r#loop).name);
        r#loop = (*r#loop)
            .gentry
            .tqe_next;
    }
    return nonempty_value(&buffer);
}
unsafe fn format_cb_session_group_attached_list(mut ft: *mut format_tree) -> Option<CString> {
    let mut s: *mut session = (*ft).s;
    let mut client_session: *mut session = ::core::ptr::null_mut::<session>();
    let mut session_loop: *mut session = ::core::ptr::null_mut::<session>();
    let mut sg: *mut session_group = ::core::ptr::null_mut::<session_group>();
    let mut r#loop: *mut client = ::core::ptr::null_mut::<client>();
    let mut buffer = Vec::new();
    if s.is_null() {
        return None;
    }
    sg = session_group_contains(s);
    if sg.is_null() {
        return None;
    }
    r#loop = server_clients.tqh_first;
    while !r#loop.is_null() {
        client_session = (*r#loop).session;
        if !client_session.is_null() {
            session_loop = (*sg)
                .sessions
                .tqh_first as *mut session;
            while !session_loop.is_null() {
                if session_loop == client_session {
                    if !buffer.is_empty() {
                        buffer.push(b',');
                    }
                    append_c_string_bytes(&mut buffer, (*r#loop).name);
                }
                session_loop = (*session_loop)
                    .gentry
                    .tqe_next;
            }
        }
        r#loop = (*r#loop)
            .entry
            .tqe_next;
    }
    return nonempty_value(&buffer);
}
unsafe fn format_cb_pane_in_mode(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = (*ft).wp;
    let mut n: u_int = 0 as u_int;
    let mut wme: *mut window_mode_entry = ::core::ptr::null_mut::<window_mode_entry>();
    if wp.is_null() {
        return None;
    }
    wme = (*wp)
        .modes
        .tqh_first;
    while !wme.is_null() {
        n = n.wrapping_add(1);
        wme = (*wme)
            .entry
            .tqe_next;
    }
    return number_value(n);
}
unsafe fn format_cb_pane_at_top(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = (*ft).wp;
    let mut status: ::core::ffi::c_int = 0;
    let mut flag: ::core::ffi::c_int = 0;
    if wp.is_null() {
        return None;
    }
    status = window_pane_get_pane_status(wp);
    if status == PANE_STATUS_TOP {
        flag = ((*wp).yoff == 1 as ::core::ffi::c_int) as ::core::ffi::c_int;
    } else {
        flag = ((*wp).yoff == 0 as ::core::ffi::c_int) as ::core::ffi::c_int;
    }
    return number_value(flag);
}
unsafe fn format_cb_pane_at_bottom(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = (*ft).wp;
    let mut w: *mut window = ::core::ptr::null_mut::<window>();
    let mut status: ::core::ffi::c_int = 0;
    let mut flag: ::core::ffi::c_int = 0;
    if wp.is_null() {
        return None;
    }
    w = (*wp).window as *mut window;
    status = window_pane_get_pane_status(wp);
    if status == PANE_STATUS_BOTTOM {
        flag = ((*wp).yoff + (*wp).sy as ::core::ffi::c_int
            == (*w).sy as ::core::ffi::c_int - 1 as ::core::ffi::c_int) as ::core::ffi::c_int;
    } else {
        flag =
            ((*wp).yoff + (*wp).sy as ::core::ffi::c_int == (*w).sy as ::core::ffi::c_int) as ::core::ffi::c_int;
    }
    return number_value(flag);
}
unsafe fn format_cb_cursor_character(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = (*ft).wp;
    let mut gc: Cell = Cell::default();
    if wp.is_null() {
        return None;
    }
    grid_view_get_cell(
        (*wp)
            .base
            .grid,
        (*wp)
            .base
            .cursor_x,
        (*wp)
            .base
            .cursor_y,
        &raw mut gc,
    );
    if gc
        .flags
        .contains(CellFlags::PADDING)
    {
        return None;
    }
    return Some(bounded_value(
        gc.character
            .as_bytes(),
        gc.character
            .len(),
    ));
}
unsafe fn format_cb_cursor_colour(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = (*ft).wp;
    if wp.is_null()
        || (*wp)
            .screen
            .is_null()
    {
        return None;
    }
    if (*(*wp).screen).cursor_colour != Colour::Unset {
        return Some(
            (*(*wp).screen)
                .cursor_colour
                .into(),
        );
    }
    return Some(
        (*(*wp).screen)
            .default_cursor_colour
            .into(),
    );
}
unsafe fn format_cb_mouse_word(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut gd: *mut Grid = ::core::ptr::null_mut::<Grid>();
    let mut x: u_int = 0;
    let mut y: u_int = 0;
    if !(*ft)
        .m
        .valid
    {
        return None;
    }
    wp = cmd_mouse_pane(
        &raw mut (*ft).m,
        ::core::ptr::null_mut::<*mut session>(),
        ::core::ptr::null_mut::<*mut winlink>(),
    );
    if wp.is_null() {
        return None;
    }
    if cmd_mouse_at(wp, &raw mut (*ft).m, &raw mut x, &raw mut y, 0 as ::core::ffi::c_int)
        != 0 as ::core::ffi::c_int
    {
        return None;
    }
    if !(*wp)
        .modes
        .tqh_first
        .is_null()
    {
        if window_pane_mode(wp) != WINDOW_PANE_NO_MODE {
            return window_copy_get_word(wp, x, y);
        }
        return None;
    }
    gd = (*wp)
        .base
        .grid;
    return format_grid_word(
        gd,
        x,
        (*gd)
            .history_size
            .wrapping_add(y),
    );
}
unsafe fn format_cb_mouse_hyperlink(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut gd: *mut Grid = ::core::ptr::null_mut::<Grid>();
    let mut x: u_int = 0;
    let mut y: u_int = 0;
    if !(*ft)
        .m
        .valid
    {
        return None;
    }
    wp = cmd_mouse_pane(
        &raw mut (*ft).m,
        ::core::ptr::null_mut::<*mut session>(),
        ::core::ptr::null_mut::<*mut winlink>(),
    );
    if wp.is_null() {
        return None;
    }
    if cmd_mouse_at(wp, &raw mut (*ft).m, &raw mut x, &raw mut y, 0 as ::core::ffi::c_int)
        != 0 as ::core::ffi::c_int
    {
        return None;
    }
    if !(*wp)
        .modes
        .tqh_first
        .is_null()
    {
        if window_pane_mode(wp) != WINDOW_PANE_NO_MODE {
            return window_copy_get_hyperlink(wp, x, y);
        }
        return None;
    }
    gd = (*wp)
        .base
        .grid;
    return format_grid_hyperlink(
        gd,
        x,
        (*gd)
            .history_size
            .wrapping_add(y),
        (*wp).screen,
    );
}
unsafe fn format_cb_mouse_line(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut gd: *mut Grid = ::core::ptr::null_mut::<Grid>();
    let mut x: u_int = 0;
    let mut y: u_int = 0;
    if !(*ft)
        .m
        .valid
    {
        return None;
    }
    wp = cmd_mouse_pane(
        &raw mut (*ft).m,
        ::core::ptr::null_mut::<*mut session>(),
        ::core::ptr::null_mut::<*mut winlink>(),
    );
    if wp.is_null() {
        return None;
    }
    if cmd_mouse_at(wp, &raw mut (*ft).m, &raw mut x, &raw mut y, 0 as ::core::ffi::c_int)
        != 0 as ::core::ffi::c_int
    {
        return None;
    }
    if !(*wp)
        .modes
        .tqh_first
        .is_null()
    {
        if window_pane_mode(wp) != WINDOW_PANE_NO_MODE {
            return window_copy_get_line(wp, y);
        }
        return None;
    }
    gd = (*wp)
        .base
        .grid;
    return format_grid_line(
        gd,
        (*gd)
            .history_size
            .wrapping_add(y),
    );
}
unsafe fn format_cb_mouse_status_line(mut ft: *mut format_tree) -> Option<CString> {
    let mut y: u_int = 0;
    if !(*ft)
        .m
        .valid
    {
        return None;
    }
    if (*ft)
        .c
        .is_null()
        || !(*(*ft).c)
            .tty
            .flags
            .contains(TtyFlags::STARTED)
    {
        return None;
    }
    if (*ft)
        .m
        .status_at
        == 0 as ::core::ffi::c_int
        && (*ft)
            .m
            .y
            < (*ft)
                .m
                .status_lines
    {
        y = (*ft)
            .m
            .y;
    } else if (*ft)
        .m
        .status_at
        > 0 as ::core::ffi::c_int
        && (*ft)
            .m
            .y
            >= (*ft)
                .m
                .status_at as u_int
    {
        y = (*ft)
            .m
            .y
            .wrapping_sub(
                (*ft)
                    .m
                    .status_at as u_int,
            );
    } else {
        return None;
    }
    return number_value(y);
}
unsafe fn format_cb_mouse_status_range(mut ft: *mut format_tree) -> Option<CString> {
    let mut sr: *mut style_range = ::core::ptr::null_mut::<style_range>();
    let mut x: u_int = 0;
    let mut y: u_int = 0;
    if !(*ft)
        .m
        .valid
    {
        return None;
    }
    if (*ft)
        .c
        .is_null()
        || !(*(*ft).c)
            .tty
            .flags
            .contains(TtyFlags::STARTED)
    {
        return None;
    }
    if (*ft)
        .m
        .status_at
        == 0 as ::core::ffi::c_int
        && (*ft)
            .m
            .y
            < (*ft)
                .m
                .status_lines
    {
        x = (*ft)
            .m
            .x;
        y = (*ft)
            .m
            .y;
    } else if (*ft)
        .m
        .status_at
        > 0 as ::core::ffi::c_int
        && (*ft)
            .m
            .y
            >= (*ft)
                .m
                .status_at as u_int
    {
        x = (*ft)
            .m
            .x;
        y = (*ft)
            .m
            .y
            .wrapping_sub(
                (*ft)
                    .m
                    .status_at as u_int,
            );
    } else {
        return None;
    }
    sr = status_get_range((*ft).c, x, y);
    if sr.is_null() {
        return None;
    }
    match (*sr).r#type {
        RangeType::None => return None,
        RangeType::Left => {
            return Some(literal_value(b"left"));
        }
        RangeType::Right => {
            return Some(literal_value(b"right"));
        }
        RangeType::Pane => {
            return Some(literal_value(b"pane"));
        }
        RangeType::Window => {
            return Some(literal_value(b"window"));
        }
        RangeType::Session => {
            return Some(literal_value(b"session"));
        }
        RangeType::User => {
            return Some(literal_value(
                (*sr)
                    .string
                    .as_bytes(),
            ));
        }
        RangeType::Control => {
            return Some(literal_value(b"control"));
        }
    }
}
unsafe fn format_cb_alternate_on(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wp
        .is_null()
    {
        if (*(*ft).wp)
            .base
            .saved_grid
            .is_some()
        {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_alternate_saved_x(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wp
        .is_null()
    {
        return number_value(
            (*(*ft).wp)
                .base
                .saved_cursor_x,
        );
    }
    return None;
}
unsafe fn format_cb_alternate_saved_y(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wp
        .is_null()
    {
        return number_value(
            (*(*ft).wp)
                .base
                .saved_cursor_y,
        );
    }
    return None;
}
unsafe fn format_cb_bracket_paste_flag(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wp
        .is_null()
        && !(*(*ft).wp)
            .screen
            .is_null()
    {
        if (*(*(*ft).wp).screen)
            .mode
            .contains(ScreenMode::BRACKET_PASTE)
        {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_buffer_name(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .pb
        .is_null()
    {
        return Some(copied_value(paste_buffer_name((*ft).pb)));
    }
    return None;
}
unsafe fn format_cb_buffer_sample(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .pb
        .is_null()
    {
        return Some(paste_make_sample((*ft).pb));
    }
    return None;
}
unsafe fn format_cb_buffer_full(mut ft: *mut format_tree) -> Option<CString> {
    let mut size: size_t = 0;
    let mut s: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    if !(*ft)
        .pb
        .is_null()
    {
        s = paste_buffer_data((*ft).pb, &raw mut size);
        if !s.is_null() {
            return Some(bounded_value(::core::slice::from_raw_parts(s.cast::<u8>(), size), size));
        }
    }
    return None;
}
unsafe fn format_cb_buffer_size(mut ft: *mut format_tree) -> Option<CString> {
    let mut size: size_t = 0;
    if !(*ft)
        .pb
        .is_null()
    {
        paste_buffer_data((*ft).pb, &raw mut size);
        return number_value(size);
    }
    return None;
}
unsafe fn format_cb_client_cell_height(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .c
        .is_null()
        && (*(*ft).c)
            .tty
            .flags
            .contains(TtyFlags::STARTED)
    {
        return number_value(
            (*(*ft).c)
                .tty
                .ypixel,
        );
    }
    return None;
}
unsafe fn format_cb_client_cell_width(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .c
        .is_null()
        && (*(*ft).c)
            .tty
            .flags
            .contains(TtyFlags::STARTED)
    {
        return number_value(
            (*(*ft).c)
                .tty
                .xpixel,
        );
    }
    return None;
}
unsafe fn format_cb_client_colours(mut ft: *mut format_tree) -> Option<CString> {
    let mut term: *mut TermCaps = ::core::ptr::null_mut::<TermCaps>();
    let mut colours: u_int = 0;
    if (*ft)
        .c
        .is_null()
        || !(*(*ft).c)
            .tty
            .flags
            .contains(TtyFlags::STARTED)
    {
        return None;
    }
    term = (*(*ft).c)
        .tty
        .term;
    if (*term)
        .flags
        .contains(TermFlags::RGB_COLOURS)
    {
        colours = 16777216 as ::core::ffi::c_int as u_int;
    } else if (*term)
        .flags
        .contains(TermFlags::COLOURS_256)
    {
        colours = 256 as u_int;
    } else {
        colours = tty_term_number(term, tty_code_code::TTYC_COLORS) as u_int;
        if colours < 8 as u_int {
            colours = 2 as u_int;
        } else if colours < 16 as u_int {
            colours = 8 as u_int;
        } else {
            colours = 16 as u_int;
        }
    }
    return number_value(colours);
}
unsafe fn format_cb_client_control_mode(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .c
        .is_null()
    {
        if (*(*ft).c).flags & CLIENT_CONTROL as uint64_t != 0 {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_client_discarded(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .c
        .is_null()
    {
        return number_value((*(*ft).c).discarded);
    }
    return None;
}
unsafe fn format_cb_client_flags(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .c
        .is_null()
    {
        return Some(copied_value(server_client_get_flags((*ft).c)));
    }
    return None;
}
unsafe fn format_cb_client_height(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .c
        .is_null()
        && (*(*ft).c)
            .tty
            .flags
            .contains(TtyFlags::STARTED)
    {
        return number_value(
            (*(*ft).c)
                .tty
                .height,
        );
    }
    return None;
}
unsafe fn format_cb_client_key_table(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .c
        .is_null()
    {
        return Some(copied_value(
            (*(*(*ft).c).keytable)
                .name()
                .as_ptr(),
        ));
    }
    return None;
}
unsafe fn format_cb_client_last_session(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .c
        .is_null()
        && !(*(*ft).c)
            .last_session
            .is_null()
        && session_alive((*(*ft).c).last_session) != 0
    {
        return Some(copied_value((*(*(*ft).c).last_session).name));
    }
    return None;
}
unsafe fn format_cb_client_name(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .c
        .is_null()
    {
        return Some(copied_value((*(*ft).c).name));
    }
    return None;
}
unsafe fn format_cb_client_pid(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .c
        .is_null()
    {
        return number_value((*(*ft).c).pid as ::core::ffi::c_long);
    }
    return None;
}
unsafe fn format_cb_client_prefix(mut ft: *mut format_tree) -> Option<CString> {
    let mut name: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    if !(*ft)
        .c
        .is_null()
    {
        name = server_client_get_key_table((*ft).c);
        if strcmp(
            (*(*(*ft).c).keytable)
                .name()
                .as_ptr(),
            name,
        ) == 0 as ::core::ffi::c_int
        {
            return Some(literal_value(b"0"));
        }
        return Some(literal_value(b"1"));
    }
    return None;
}
unsafe fn format_cb_client_readonly(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .c
        .is_null()
    {
        if (*(*ft).c).flags & CLIENT_READONLY as uint64_t != 0 {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_client_session(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .c
        .is_null()
        && !(*(*ft).c)
            .session
            .is_null()
    {
        return Some(copied_value((*(*(*ft).c).session).name));
    }
    return None;
}
unsafe fn format_cb_client_termfeatures(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .c
        .is_null()
    {
        return Some(tty_get_features((*(*ft).c).term_features));
    }
    return None;
}
unsafe fn format_cb_client_termname(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .c
        .is_null()
    {
        return Some(copied_value((*(*ft).c).term_name));
    }
    return None;
}
unsafe fn format_cb_client_termtype(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .c
        .is_null()
    {
        if (*(*ft).c)
            .term_type
            .is_null()
        {
            return Some(literal_value(b""));
        }
        return Some(copied_value((*(*ft).c).term_type));
    }
    return None;
}
unsafe fn format_cb_client_tty(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .c
        .is_null()
    {
        return Some(copied_value((*(*ft).c).ttyname));
    }
    return None;
}
unsafe fn format_cb_client_uid(mut ft: *mut format_tree) -> Option<CString> {
    let mut uid: uid_t = 0;
    if !(*ft)
        .c
        .is_null()
    {
        uid = proc_get_peer_uid((*(*ft).c).peer);
        if uid != -1 as ::core::ffi::c_int as uid_t {
            return number_value(uid as ::core::ffi::c_long);
        }
    }
    return None;
}
unsafe fn format_cb_client_user(mut ft: *mut format_tree) -> Option<CString> {
    let mut uid: uid_t = 0;
    let mut pw: *mut passwd = ::core::ptr::null_mut::<passwd>();
    if !(*ft)
        .c
        .is_null()
    {
        if !(*(*ft).c)
            .user
            .is_null()
        {
            return Some(copied_value((*(*ft).c).user));
        }
        uid = proc_get_peer_uid((*(*ft).c).peer);
        if uid != -1 as ::core::ffi::c_int as uid_t && {
            pw = getpwuid(uid);
            !pw.is_null()
        } {
            // The client keeps owning its own cached name; only a copy of it
            // leaves here.
            (*(*ft).c).user = xstrdup((*pw).pw_name);
            return Some(copied_value((*(*ft).c).user));
        }
    }
    return None;
}
unsafe fn format_cb_client_utf8(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .c
        .is_null()
    {
        if (*(*ft).c).flags & CLIENT_UTF8 as uint64_t != 0 {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_client_width(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .c
        .is_null()
    {
        return number_value(
            (*(*ft).c)
                .tty
                .width,
        );
    }
    return None;
}
unsafe fn format_cb_client_written(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .c
        .is_null()
    {
        return number_value((*(*ft).c).written);
    }
    return None;
}
unsafe fn format_cb_client_theme(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .c
        .is_null()
    {
        match (*(*ft).c).theme {
            crate::app::server_client::client_theme::THEME_DARK => {
                return Some(literal_value(b"dark"));
            }
            crate::app::server_client::client_theme::THEME_LIGHT => {
                return Some(literal_value(b"light"));
            }
            crate::app::server_client::client_theme::THEME_UNKNOWN => return None,
            _ => {}
        }
    }
    return None;
}
unsafe fn format_cb_config_files(_ft: *mut format_tree) -> Option<CString> {
    // No file at all is still a value, not an absent key: C's scratch stayed
    // NULL and it returned an empty string for it.
    if cfg_nfiles == 0 as u_int {
        return Some(literal_value(b""));
    }

    let mut joined = JoinedValue::new();
    for i in 0 as u_int..cfg_nfiles {
        let name = CStr::from_ptr(*cfg_files.offset(i as isize)).to_bytes();
        joined.append(&[name, b",".as_slice()]);
    }
    Some(joined.into_c_string_over_trailing_separator())
}
unsafe fn format_cb_cursor_flag(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wp
        .is_null()
    {
        if (*(*ft).wp)
            .base
            .mode
            .contains(ScreenMode::CURSOR)
        {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_cursor_shape(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wp
        .is_null()
        && !(*(*ft).wp)
            .screen
            .is_null()
    {
        match (*(*(*ft).wp).screen).cursor_style {
            CursorStyle::Block => {
                return Some(literal_value(b"block"));
            }
            CursorStyle::Underline => {
                return Some(literal_value(b"underline"));
            }
            CursorStyle::Bar => {
                return Some(literal_value(b"bar"));
            }
            CursorStyle::Default => {
                return Some(literal_value(b"default"));
            }
        }
    }
    return None;
}
unsafe fn format_cb_cursor_very_visible(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wp
        .is_null()
        && !(*(*ft).wp)
            .screen
            .is_null()
    {
        if (*(*(*ft).wp).screen)
            .mode
            .contains(ScreenMode::CURSOR_VERY_VISIBLE)
        {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_cursor_x(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wp
        .is_null()
    {
        return number_value(
            (*(*ft).wp)
                .base
                .cursor_x,
        );
    }
    return None;
}
unsafe fn format_cb_cursor_y(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wp
        .is_null()
    {
        return number_value(
            (*(*ft).wp)
                .base
                .cursor_y,
        );
    }
    return None;
}
unsafe fn format_cb_cursor_blinking(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wp
        .is_null()
        && !(*(*ft).wp)
            .screen
            .is_null()
    {
        if (*(*(*ft).wp).screen)
            .mode
            .contains(ScreenMode::CURSOR_BLINKING)
        {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_history_added(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wp
        .is_null()
    {
        return number_value(
            (*(*(*ft).wp)
                .base
                .grid)
                .scroll_added,
        );
    }
    return None;
}
unsafe fn format_cb_history_collected(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = (*ft).wp;
    if !wp.is_null() {
        return number_value(
            (*(*wp)
                .base
                .grid)
                .scroll_collected,
        );
    }
    return None;
}
unsafe fn format_cb_history_generation(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = (*ft).wp;
    if !wp.is_null() {
        return number_value(
            (*(*wp)
                .base
                .grid)
                .scroll_generation,
        );
    }
    return None;
}
unsafe fn format_cb_history_limit(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wp
        .is_null()
    {
        return number_value(
            (*(*(*ft).wp)
                .base
                .grid)
                .history_limit,
        );
    }
    return None;
}
unsafe fn format_cb_history_size(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wp
        .is_null()
    {
        return number_value(
            (*(*(*ft).wp)
                .base
                .grid)
                .history_size,
        );
    }
    return None;
}
unsafe fn format_cb_insert_flag(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wp
        .is_null()
    {
        if (*(*ft).wp)
            .base
            .mode
            .contains(ScreenMode::INSERT)
        {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_keypad_cursor_flag(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wp
        .is_null()
    {
        if (*(*ft).wp)
            .base
            .mode
            .contains(ScreenMode::CURSOR_KEYS)
        {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_keypad_flag(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wp
        .is_null()
    {
        if (*(*ft).wp)
            .base
            .mode
            .contains(ScreenMode::KEYPAD)
        {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_mouse_all_flag(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wp
        .is_null()
    {
        if (*(*ft).wp)
            .base
            .mode
            .contains(ScreenMode::MOUSE_ALL)
        {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_mouse_any_flag(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wp
        .is_null()
    {
        if (*(*ft).wp)
            .base
            .mode
            .intersects(ScreenMode::ALL_MOUSE_MODES)
        {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_mouse_button_flag(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wp
        .is_null()
    {
        if (*(*ft).wp)
            .base
            .mode
            .contains(ScreenMode::MOUSE_BUTTON)
        {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_mouse_pane(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    if (*ft)
        .m
        .valid
    {
        wp = cmd_mouse_pane(
            &raw mut (*ft).m,
            ::core::ptr::null_mut::<*mut session>(),
            ::core::ptr::null_mut::<*mut winlink>(),
        );
        if !wp.is_null() {
            return id_value(
                '%',
                (*wp)
                    .id
                    .get(),
            );
        }
        return None;
    }
    return None;
}
unsafe fn format_cb_mouse_sgr_flag(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wp
        .is_null()
    {
        if (*(*ft).wp)
            .base
            .mode
            .contains(ScreenMode::MOUSE_SGR)
        {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_mouse_standard_flag(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wp
        .is_null()
    {
        if (*(*ft).wp)
            .base
            .mode
            .contains(ScreenMode::MOUSE_STANDARD)
        {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_mouse_utf8_flag(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wp
        .is_null()
    {
        if (*(*ft).wp)
            .base
            .mode
            .contains(ScreenMode::MOUSE_UTF8)
        {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_mouse_x(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut x: u_int = 0;
    let mut y: u_int = 0;
    if !(*ft)
        .m
        .valid
    {
        return None;
    }
    wp = cmd_mouse_pane(
        &raw mut (*ft).m,
        ::core::ptr::null_mut::<*mut session>(),
        ::core::ptr::null_mut::<*mut winlink>(),
    );
    if !wp.is_null()
        && cmd_mouse_at(wp, &raw mut (*ft).m, &raw mut x, &raw mut y, 0 as ::core::ffi::c_int)
            == 0 as ::core::ffi::c_int
    {
        return number_value(x);
    }
    if !(*ft)
        .c
        .is_null()
        && (*(*ft).c)
            .tty
            .flags
            .contains(TtyFlags::STARTED)
    {
        if (*ft)
            .m
            .status_at
            == 0 as ::core::ffi::c_int
            && (*ft)
                .m
                .y
                < (*ft)
                    .m
                    .status_lines
        {
            return number_value(
                (*ft)
                    .m
                    .x,
            );
        }
        if (*ft)
            .m
            .status_at
            > 0 as ::core::ffi::c_int
            && (*ft)
                .m
                .y
                >= (*ft)
                    .m
                    .status_at as u_int
        {
            return number_value(
                (*ft)
                    .m
                    .x,
            );
        }
    }
    return None;
}
unsafe fn format_cb_mouse_y(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut x: u_int = 0;
    let mut y: u_int = 0;
    if !(*ft)
        .m
        .valid
    {
        return None;
    }
    wp = cmd_mouse_pane(
        &raw mut (*ft).m,
        ::core::ptr::null_mut::<*mut session>(),
        ::core::ptr::null_mut::<*mut winlink>(),
    );
    if !wp.is_null()
        && cmd_mouse_at(wp, &raw mut (*ft).m, &raw mut x, &raw mut y, 0 as ::core::ffi::c_int)
            == 0 as ::core::ffi::c_int
    {
        return number_value(y);
    }
    if !(*ft)
        .c
        .is_null()
        && (*(*ft).c)
            .tty
            .flags
            .contains(TtyFlags::STARTED)
    {
        if (*ft)
            .m
            .status_at
            == 0 as ::core::ffi::c_int
            && (*ft)
                .m
                .y
                < (*ft)
                    .m
                    .status_lines
        {
            return number_value(
                (*ft)
                    .m
                    .y,
            );
        }
        if (*ft)
            .m
            .status_at
            > 0 as ::core::ffi::c_int
            && (*ft)
                .m
                .y
                >= (*ft)
                    .m
                    .status_at as u_int
        {
            return number_value(
                (*ft)
                    .m
                    .y
                    .wrapping_sub(
                        (*ft)
                            .m
                            .status_at as u_int,
                    ),
            );
        }
    }
    return None;
}
unsafe fn format_cb_next_session_id(_ft: *mut format_tree) -> Option<CString> {
    return id_value('$', next_session_id);
}
unsafe fn format_cb_origin_flag(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wp
        .is_null()
    {
        if (*(*ft).wp)
            .base
            .mode
            .contains(ScreenMode::ORIGIN)
        {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_synchronized_output_flag(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wp
        .is_null()
    {
        if (*(*ft).wp)
            .base
            .mode
            .contains(ScreenMode::SYNC)
        {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_pane_private_modes(mut ft: *mut format_tree) -> Option<CString> {
    static TABLE: [C2Rust_Unnamed_43; 14] = [
        C2Rust_Unnamed_43 {
            mode: ScreenMode::CURSOR_KEYS,
            number: 1 as ::core::ffi::c_int,
        },
        C2Rust_Unnamed_43 {
            mode: ScreenMode::ORIGIN,
            number: 6 as ::core::ffi::c_int,
        },
        C2Rust_Unnamed_43 {
            mode: ScreenMode::WRAP,
            number: 7 as ::core::ffi::c_int,
        },
        C2Rust_Unnamed_43 {
            mode: ScreenMode::CURSOR_BLINKING,
            number: 12 as ::core::ffi::c_int,
        },
        C2Rust_Unnamed_43 {
            mode: ScreenMode::CURSOR,
            number: 25 as ::core::ffi::c_int,
        },
        C2Rust_Unnamed_43 {
            mode: ScreenMode::MOUSE_STANDARD,
            number: 1000 as ::core::ffi::c_int,
        },
        C2Rust_Unnamed_43 {
            mode: ScreenMode::MOUSE_BUTTON,
            number: 1002 as ::core::ffi::c_int,
        },
        C2Rust_Unnamed_43 {
            mode: ScreenMode::MOUSE_ALL,
            number: 1003 as ::core::ffi::c_int,
        },
        C2Rust_Unnamed_43 {
            mode: ScreenMode::FOCUS_EVENTS,
            number: 1004 as ::core::ffi::c_int,
        },
        C2Rust_Unnamed_43 {
            mode: ScreenMode::MOUSE_UTF8,
            number: 1005 as ::core::ffi::c_int,
        },
        C2Rust_Unnamed_43 {
            mode: ScreenMode::MOUSE_SGR,
            number: 1006 as ::core::ffi::c_int,
        },
        C2Rust_Unnamed_43 {
            mode: ScreenMode::BRACKET_PASTE,
            number: 2004 as ::core::ffi::c_int,
        },
        C2Rust_Unnamed_43 {
            mode: ScreenMode::SYNC,
            number: 2026 as ::core::ffi::c_int,
        },
        C2Rust_Unnamed_43 {
            mode: ScreenMode::THEME_UPDATES,
            number: 2031 as ::core::ffi::c_int,
        },
    ];
    if (*ft)
        .wp
        .is_null()
    {
        return None;
    }
    let mode = (*(*ft).wp)
        .base
        .mode;

    let mut enabled = Vec::new();
    for entry in TABLE {
        if !mode.contains(entry.mode) {
            continue;
        }
        // Blinking is only reported once the pane has actually been told which
        // way round it is; C skipped it otherwise.
        if entry.mode == ScreenMode::CURSOR_BLINKING && !mode.contains(ScreenMode::CURSOR_BLINKING_SET) {
            continue;
        }
        if !enabled.is_empty() {
            enabled.push(b',');
        }
        append_decimal(&mut enabled, entry.number as u_int);
    }
    // No mode set is still a value: C returned the empty string, not NULL.
    return Some(literal_value(&enabled));
}
unsafe fn format_cb_pane_active(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wp
        .is_null()
    {
        if (*ft).wp == (*(*(*ft).wp).window).active {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_pane_at_left(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wp
        .is_null()
    {
        if (*(*ft).wp).xoff == 0 as ::core::ffi::c_int {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_pane_at_right(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wp
        .is_null()
    {
        if (*(*ft).wp).xoff + (*(*ft).wp).sx as ::core::ffi::c_int
            == (*(*(*ft).wp).window).sx as ::core::ffi::c_int
        {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_pane_bottom(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = (*ft).wp;
    if !wp.is_null() {
        return number_value((*wp).yoff + (*wp).sy as ::core::ffi::c_int - 1 as ::core::ffi::c_int);
    }
    return None;
}
unsafe fn format_cb_pane_dead(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = (*ft).wp;
    if !wp.is_null() {
        if (*wp).fd == -1 as ::core::ffi::c_int && (*wp).flags & PANE_STATUSREADY != 0 {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_pane_dead_signal(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = (*ft).wp;
    let mut name: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    if !wp.is_null() {
        if (*wp).flags & PANE_STATUSREADY != 0
            && (((*wp).status & 0x7f as ::core::ffi::c_int) + 1 as ::core::ffi::c_int) as ::core::ffi::c_schar
                as ::core::ffi::c_int
                >> 1 as ::core::ffi::c_int
                > 0 as ::core::ffi::c_int
        {
            name = sig2name((*wp).status & 0x7f as ::core::ffi::c_int);
            return Some(copied_value(name));
        }
        return None;
    }
    return None;
}
unsafe fn format_cb_pane_dead_status(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = (*ft).wp;
    if !wp.is_null() {
        if (*wp).flags & PANE_STATUSREADY != 0
            && (*wp).status & 0x7f as ::core::ffi::c_int == 0 as ::core::ffi::c_int
        {
            return number_value(((*wp).status & 0xff00 as ::core::ffi::c_int) >> 8 as ::core::ffi::c_int);
        }
        return None;
    }
    return None;
}
unsafe fn format_cb_pane_dead_time(mut ft: *mut format_tree) -> Option<time_t> {
    let mut wp: *mut window_pane = (*ft).wp;
    if !wp.is_null() {
        if (*wp).flags & PANE_STATUSDRAWN != 0 {
            return Some(
                (*wp)
                    .dead_time
                    .tv_sec as time_t,
            );
        }
        return None;
    }
    return None;
}
unsafe fn format_cb_pane_last_output_time(mut ft: *mut format_tree) -> Option<time_t> {
    let mut wp: *mut window_pane = (*ft).wp;
    if !wp.is_null() && (*wp).last_output_time != 0 as time_t {
        return Some((*wp).last_output_time);
    }
    return None;
}
unsafe fn format_cb_pane_output_generation(mut ft: *mut format_tree) -> Option<CString> {
    let mut value: ::core::ffi::c_ulonglong = 0;
    if !(*ft)
        .wp
        .is_null()
    {
        value = (*(*ft).wp).output_generation as ::core::ffi::c_ulonglong;
        return number_value(value);
    }
    return None;
}
unsafe fn format_cb_pane_last_prompt_time(mut ft: *mut format_tree) -> Option<time_t> {
    let mut wp: *mut window_pane = (*ft).wp;
    if !wp.is_null() && (*wp).last_prompt_time != 0 as time_t {
        return Some((*wp).last_prompt_time);
    }
    return None;
}
unsafe fn format_cb_pane_command_start_time(mut ft: *mut format_tree) -> Option<time_t> {
    let mut wp: *mut window_pane = (*ft).wp;
    if !wp.is_null() && (*wp).cmd_start_time != 0 as time_t {
        return Some((*wp).cmd_start_time);
    }
    return None;
}
unsafe fn format_cb_pane_command_end_time(mut ft: *mut format_tree) -> Option<time_t> {
    let mut wp: *mut window_pane = (*ft).wp;
    if !wp.is_null() && (*wp).cmd_end_time != 0 as time_t {
        return Some((*wp).cmd_end_time);
    }
    return None;
}
unsafe fn format_cb_pane_command_running(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = (*ft).wp;
    if !wp.is_null() {
        return number_value(((*wp).flags & PANE_CMDRUNNING != 0) as ::core::ffi::c_int);
    }
    return None;
}
unsafe fn format_cb_pane_command_duration(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = (*ft).wp;
    let mut end: time_t = 0;
    if wp.is_null() || (*wp).cmd_start_time == 0 as time_t {
        return None;
    }
    if (*wp).flags & PANE_CMDRUNNING != 0 {
        end = time(::core::ptr::null_mut::<time_t>());
    } else {
        end = (*wp).cmd_end_time;
    }
    if end < (*wp).cmd_start_time {
        end = (*wp).cmd_start_time;
    }
    return number_value((end - (*wp).cmd_start_time) as ::core::ffi::c_longlong);
}
unsafe fn format_cb_pane_command_status(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = (*ft).wp;
    if !wp.is_null() && (*wp).cmd_status != -1 as ::core::ffi::c_int {
        return number_value((*wp).cmd_status);
    }
    return None;
}
unsafe fn format_cb_pane_format(mut ft: *mut format_tree) -> Option<CString> {
    if (*ft)
        .r#type
        .0
        == format_type::FORMAT_TYPE_PANE.0
    {
        return Some(literal_value(b"1"));
    }
    return Some(literal_value(b"0"));
}
unsafe fn format_cb_pane_height(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wp
        .is_null()
    {
        return number_value((*(*ft).wp).sy);
    }
    return None;
}
unsafe fn format_cb_pane_id(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wp
        .is_null()
    {
        return id_value(
            '%',
            (*(*ft).wp)
                .id
                .get(),
        );
    }
    return None;
}
unsafe fn format_cb_pane_index(mut ft: *mut format_tree) -> Option<CString> {
    let mut idx: u_int = 0;
    if !(*ft)
        .wp
        .is_null()
        && window_pane_index((*ft).wp, &raw mut idx) == 0 as ::core::ffi::c_int
    {
        return number_value(idx);
    }
    return None;
}
unsafe fn format_cb_pane_input_off(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wp
        .is_null()
    {
        if (*(*ft).wp).flags & PANE_INPUTOFF != 0 {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_pane_unseen_changes(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wp
        .is_null()
    {
        if (*(*ft).wp).flags & PANE_UNSEENCHANGES != 0 {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_pane_key_mode(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wp
        .is_null()
        && !(*(*ft).wp)
            .screen
            .is_null()
    {
        match (*(*(*ft).wp).screen).mode & ScreenMode::EXTENDED_KEY_MODES {
            ScreenMode::EXTENDED_KEYS => {
                return Some(literal_value(b"Ext 1"));
            }
            ScreenMode::EXTENDED_KEYS_2 => {
                return Some(literal_value(b"Ext 2"));
            }
            _ => {
                return Some(literal_value(b"VT10x"));
            }
        }
    }
    return None;
}
unsafe fn format_cb_pane_last(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wp
        .is_null()
    {
        if (*ft).wp
            == (*(*(*ft).wp).window)
                .last_panes
                .tqh_first
        {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_pane_left(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wp
        .is_null()
    {
        return number_value((*(*ft).wp).xoff);
    }
    return None;
}
unsafe fn format_cb_pane_marked(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wp
        .is_null()
    {
        if server_check_marked() != 0 && marked_pane.wp == (*ft).wp {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_pane_marked_set(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wp
        .is_null()
    {
        if server_check_marked() != 0 {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_pane_mode(mut ft: *mut format_tree) -> Option<CString> {
    let mut wme: *mut window_mode_entry = ::core::ptr::null_mut::<window_mode_entry>();
    if !(*ft)
        .wp
        .is_null()
    {
        wme = (*(*ft).wp)
            .modes
            .tqh_first;
        if !wme.is_null() {
            return Some(copied_value((*(*wme).mode).name));
        }
        return None;
    }
    return None;
}
unsafe fn format_cb_pane_path(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wp
        .is_null()
    {
        return Some(
            (*(*ft).wp)
                .base
                .path
                .clone()
                .unwrap_or_default(),
        );
    }
    return None;
}
unsafe fn format_cb_pane_pid(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wp
        .is_null()
        && (*(*ft).wp).fd != -1 as ::core::ffi::c_int
    {
        return number_value((*(*ft).wp).pid as ::core::ffi::c_long);
    }
    return None;
}
unsafe fn format_cb_pane_pipe(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wp
        .is_null()
    {
        if (*(*ft).wp).pipe_fd != -1 as ::core::ffi::c_int {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_pane_pipe_pid(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wp
        .is_null()
        && (*(*ft).wp).pipe_fd != -1 as ::core::ffi::c_int
    {
        return number_value((*(*ft).wp).pipe_pid as ::core::ffi::c_long);
    }
    return None;
}
unsafe fn format_cb_pane_pb_progress(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wp
        .is_null()
    {
        return number_value(
            (*(*ft).wp)
                .base
                .progress_bar
                .progress,
        );
    }
    return None;
}
unsafe fn format_cb_pane_pb_state(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wp
        .is_null()
    {
        match (*(*ft).wp)
            .base
            .progress_bar
            .state
        {
            progress_bar_state::PROGRESS_BAR_HIDDEN => {
                return Some(literal_value(b"hidden"));
            }
            progress_bar_state::PROGRESS_BAR_NORMAL => {
                return Some(literal_value(b"normal"));
            }
            progress_bar_state::PROGRESS_BAR_ERROR => {
                return Some(literal_value(b"error"));
            }
            progress_bar_state::PROGRESS_BAR_INDETERMINATE => {
                return Some(literal_value(b"indeterminate"));
            }
            progress_bar_state::PROGRESS_BAR_PAUSED => {
                return Some(literal_value(b"paused"));
            }
            _ => {}
        }
    }
    return None;
}
unsafe fn format_cb_pane_right(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = (*ft).wp;
    if !wp.is_null() {
        return number_value((*wp).xoff + (*wp).sx as ::core::ffi::c_int - 1 as ::core::ffi::c_int);
    }
    return None;
}
unsafe fn format_cb_pane_search_string(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wp
        .is_null()
    {
        if (*(*ft).wp)
            .searchstr
            .is_null()
        {
            return Some(literal_value(b""));
        }
        return Some(copied_value((*(*ft).wp).searchstr));
    }
    return None;
}
unsafe fn format_cb_pane_synchronized(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wp
        .is_null()
    {
        if options_get_number((*(*ft).wp).options, b"synchronize-panes\0".as_ptr() as *const ::core::ffi::c_char)
            != 0
        {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_pane_title(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wp
        .is_null()
    {
        return Some(literal_value(
            &(*(*ft).wp)
                .base
                .title,
        ));
    }
    return None;
}
unsafe fn format_cb_pane_top(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wp
        .is_null()
    {
        return number_value((*(*ft).wp).yoff);
    }
    return None;
}
unsafe fn format_cb_pane_tty(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wp
        .is_null()
    {
        return Some(copied_value(&raw const (*(*ft).wp).tty as *const ::core::ffi::c_char));
    }
    return None;
}
unsafe fn format_cb_pane_unzoomed_height(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = (*ft).wp;
    let mut w: *mut window = ::core::ptr::null_mut::<window>();
    let mut lc: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    let mut root: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    let mut status: ::core::ffi::c_int = 0;
    let mut floating: ::core::ffi::c_int = 0;
    let mut sy: u_int = 0;
    if wp.is_null() {
        return None;
    }
    w = (*wp).window as *mut window;
    lc = (*wp).saved_layout_cell as *mut layout_cell;
    if lc.is_null() {
        lc = (*wp).layout_cell as *mut layout_cell;
    }
    if lc.is_null() {
        return None;
    }
    sy = (*lc)
        .g
        .sy;
    floating = (*lc).flags & LAYOUT_CELL_FLOATING;
    root = (*w).saved_layout_root as *mut layout_cell;
    if root.is_null() {
        root = (*w).layout_root as *mut layout_cell;
    }
    if lc == (*wp).saved_layout_cell && floating == 0 {
        status = window_get_pane_status(w);
    } else {
        status = window_pane_get_pane_status(wp);
    }
    if floating == 0 && !root.is_null() && layout_add_horizontal_border(root, lc, status) != 0 && sy > 1 as u_int
    {
        sy = sy.wrapping_sub(1);
    }
    return number_value(sy);
}
unsafe fn format_cb_pane_unzoomed_width(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = (*ft).wp;
    let mut lc: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    let mut saved: ::core::ffi::c_int = 0;
    let mut sb_w: ::core::ffi::c_int = 0;
    let mut sb_pad: ::core::ffi::c_int = 0;
    let mut sx: u_int = 0;
    if wp.is_null() {
        return None;
    }
    lc = (*wp).saved_layout_cell as *mut layout_cell;
    saved = !lc.is_null() as ::core::ffi::c_int;
    if lc.is_null() {
        lc = (*wp).layout_cell as *mut layout_cell;
    }
    if lc.is_null() {
        return None;
    }
    sx = (*lc)
        .g
        .sx;
    if saved != 0
        && (*wp)
            .base
            .saved_grid
            .is_none()
        && (*(*wp).window).sb == PANE_SCROLLBARS_ALWAYS
        || saved == 0 && window_pane_scrollbar_reserve(wp) != 0
    {
        sb_w = (*wp)
            .scrollbar_style
            .scrollbar_width();
        sb_pad = (*wp)
            .scrollbar_style
            .scrollbar_pad();
        if sb_w < 1 as ::core::ffi::c_int {
            sb_w = 1 as ::core::ffi::c_int;
        }
        if sb_pad < 0 as ::core::ffi::c_int {
            sb_pad = 0 as ::core::ffi::c_int;
        }
        if sx as ::core::ffi::c_int - sb_w - sb_pad < PANE_MINIMUM {
            sx = PANE_MINIMUM as u_int;
        } else {
            sx = sx.wrapping_sub((sb_w + sb_pad) as u_int);
        }
    }
    return number_value(sx);
}
unsafe fn format_cb_pane_width(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wp
        .is_null()
    {
        return number_value((*(*ft).wp).sx);
    }
    return None;
}
unsafe fn format_cb_pane_x(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wp
        .is_null()
    {
        return number_value((*(*ft).wp).xoff);
    }
    return None;
}
unsafe fn format_cb_pane_y(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wp
        .is_null()
    {
        return number_value((*(*ft).wp).yoff);
    }
    return None;
}
unsafe fn format_cb_pane_z(mut ft: *mut format_tree) -> Option<CString> {
    let mut idx: u_int = 0;
    if !(*ft)
        .wp
        .is_null()
        && window_pane_zindex((*ft).wp, &raw mut idx) == 0 as ::core::ffi::c_int
    {
        return number_value(idx);
    }
    return None;
}
unsafe fn format_cb_pane_zoomed_flag(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = (*ft).wp;
    if !wp.is_null() {
        if (*wp).flags & PANE_ZOOMED != 0 {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_scroll_region_lower(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wp
        .is_null()
    {
        return number_value(
            (*(*ft).wp)
                .base
                .scroll_lower,
        );
    }
    return None;
}
unsafe fn format_cb_scroll_region_upper(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wp
        .is_null()
    {
        return number_value(
            (*(*ft).wp)
                .base
                .scroll_upper,
        );
    }
    return None;
}
unsafe fn format_cb_server_sessions(_ft: *mut format_tree) -> Option<CString> {
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    let mut n: u_int = 0 as u_int;
    s = sessions_first();
    while !s.is_null() {
        n = n.wrapping_add(1);
        s = sessions_next(s);
    }
    return number_value(n);
}
unsafe fn format_cb_session_active(mut ft: *mut format_tree) -> Option<CString> {
    if (*ft)
        .s
        .is_null()
        || (*ft)
            .c
            .is_null()
    {
        return None;
    }
    if (*(*ft).c).session == (*ft).s {
        return Some(literal_value(b"1"));
    }
    return Some(literal_value(b"0"));
}
unsafe fn format_cb_session_activity_flag(mut ft: *mut format_tree) -> Option<CString> {
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    if !(*ft)
        .s
        .is_null()
    {
        wl = winlinks_first(&raw mut (*(*ft).s).windows);
        if !wl.is_null() {
            if (*(*ft).wl).flags & WINLINK_ACTIVITY != 0 {
                return Some(literal_value(b"1"));
            }
            return Some(literal_value(b"0"));
        }
    }
    return None;
}
unsafe fn format_cb_session_bell_flag(mut ft: *mut format_tree) -> Option<CString> {
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    if !(*ft)
        .s
        .is_null()
    {
        wl = winlinks_first(&raw mut (*(*ft).s).windows);
        if !wl.is_null() {
            if (*wl).flags & WINLINK_BELL != 0 {
                return Some(literal_value(b"1"));
            }
            return Some(literal_value(b"0"));
        }
    }
    return None;
}
unsafe fn format_cb_session_silence_flag(mut ft: *mut format_tree) -> Option<CString> {
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    if !(*ft)
        .s
        .is_null()
    {
        wl = winlinks_first(&raw mut (*(*ft).s).windows);
        if !wl.is_null() {
            if (*(*ft).wl).flags & WINLINK_SILENCE != 0 {
                return Some(literal_value(b"1"));
            }
            return Some(literal_value(b"0"));
        }
    }
    return None;
}
unsafe fn format_cb_session_attached(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .s
        .is_null()
    {
        return number_value((*(*ft).s).attached);
    }
    return None;
}
unsafe fn format_cb_session_format(mut ft: *mut format_tree) -> Option<CString> {
    if (*ft)
        .r#type
        .0
        == format_type::FORMAT_TYPE_SESSION.0
    {
        return Some(literal_value(b"1"));
    }
    return Some(literal_value(b"0"));
}
unsafe fn format_cb_session_group(mut ft: *mut format_tree) -> Option<CString> {
    let mut sg: *mut session_group = ::core::ptr::null_mut::<session_group>();
    if !(*ft)
        .s
        .is_null()
        && {
            sg = session_group_contains((*ft).s);
            !sg.is_null()
        }
    {
        return Some(copied_value((*sg).name));
    }
    return None;
}
unsafe fn format_cb_session_group_attached(mut ft: *mut format_tree) -> Option<CString> {
    let mut sg: *mut session_group = ::core::ptr::null_mut::<session_group>();
    if !(*ft)
        .s
        .is_null()
        && {
            sg = session_group_contains((*ft).s);
            !sg.is_null()
        }
    {
        return number_value(session_group_attached_count(sg));
    }
    return None;
}
unsafe fn format_cb_session_group_many_attached(mut ft: *mut format_tree) -> Option<CString> {
    let mut sg: *mut session_group = ::core::ptr::null_mut::<session_group>();
    if !(*ft)
        .s
        .is_null()
        && {
            sg = session_group_contains((*ft).s);
            !sg.is_null()
        }
    {
        if session_group_attached_count(sg) > 1 as u_int {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_session_group_size(mut ft: *mut format_tree) -> Option<CString> {
    let mut sg: *mut session_group = ::core::ptr::null_mut::<session_group>();
    if !(*ft)
        .s
        .is_null()
        && {
            sg = session_group_contains((*ft).s);
            !sg.is_null()
        }
    {
        return number_value(session_group_count(sg));
    }
    return None;
}
unsafe fn format_cb_session_grouped(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .s
        .is_null()
    {
        if !session_group_contains((*ft).s).is_null() {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_session_id(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .s
        .is_null()
    {
        return id_value(
            '$',
            (*(*ft).s)
                .id
                .get(),
        );
    }
    return None;
}
unsafe fn format_cb_session_many_attached(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .s
        .is_null()
    {
        if (*(*ft).s).attached > 1 as u_int {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_session_marked(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .s
        .is_null()
    {
        if server_check_marked() != 0 && marked_pane.s == (*ft).s {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_session_name(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .s
        .is_null()
    {
        return Some(copied_value((*(*ft).s).name));
    }
    return None;
}
unsafe fn format_cb_session_path(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .s
        .is_null()
    {
        return Some(copied_value((*(*ft).s).cwd));
    }
    return None;
}
unsafe fn format_cb_session_windows(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .s
        .is_null()
    {
        return number_value(winlink_count(&raw mut (*(*ft).s).windows));
    }
    return None;
}
unsafe fn format_cb_socket_path(_ft: *mut format_tree) -> Option<CString> {
    return Some(copied_value(socket_path));
}
unsafe fn format_cb_version(_ft: *mut format_tree) -> Option<CString> {
    return Some(copied_value(getversion()));
}
unsafe fn format_cb_sixel_support(_ft: *mut format_tree) -> Option<CString> {
    return Some(literal_value(b"0"));
}
unsafe fn format_cb_active_window_index(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .s
        .is_null()
    {
        return number_value((*(*(*ft).s).curw).idx);
    }
    return None;
}
unsafe fn format_cb_last_window_index(mut ft: *mut format_tree) -> Option<CString> {
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    if !(*ft)
        .s
        .is_null()
    {
        wl = winlinks_last(&raw mut (*(*ft).s).windows);
        return number_value((*wl).idx);
    }
    return None;
}
unsafe fn format_cb_window_active(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wl
        .is_null()
    {
        if (*ft).wl == (*(*(*ft).wl).session).curw {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_window_activity_flag(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wl
        .is_null()
    {
        if (*(*ft).wl).flags & WINLINK_ACTIVITY != 0 {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_window_bell_flag(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wl
        .is_null()
    {
        if (*(*ft).wl).flags & WINLINK_BELL != 0 {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_window_bigger(mut ft: *mut format_tree) -> Option<CString> {
    let mut ox: u_int = 0;
    let mut oy: u_int = 0;
    let mut sx: u_int = 0;
    let mut sy: u_int = 0;
    if !(*ft)
        .c
        .is_null()
    {
        if tty_window_offset(&raw mut (*(*ft).c).tty, &raw mut ox, &raw mut oy, &raw mut sx, &raw mut sy) {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_window_cell_height(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .w
        .is_null()
    {
        return number_value((*(*ft).w).ypixel);
    }
    return None;
}
unsafe fn format_cb_window_cell_width(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .w
        .is_null()
    {
        return number_value((*(*ft).w).xpixel);
    }
    return None;
}
unsafe fn format_cb_window_end_flag(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wl
        .is_null()
    {
        if (*ft).wl == winlinks_last(&raw mut (*(*(*ft).wl).session).windows) {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_window_flags(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wl
        .is_null()
    {
        return Some(copied_value(window_printable_flags((*ft).wl, 1 as ::core::ffi::c_int)));
    }
    return None;
}
unsafe fn format_cb_window_format(mut ft: *mut format_tree) -> Option<CString> {
    if (*ft)
        .r#type
        .0
        == format_type::FORMAT_TYPE_WINDOW.0
    {
        return Some(literal_value(b"1"));
    }
    return Some(literal_value(b"0"));
}
unsafe fn format_cb_window_height(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .w
        .is_null()
    {
        return number_value((*(*ft).w).sy);
    }
    return None;
}
unsafe fn format_cb_window_manual_height(mut ft: *mut format_tree) -> Option<CString> {
    let mut w: *mut window = (*ft).w;
    if w.is_null() {
        return None;
    }
    if options_get_number((*w).options, b"window-size\0".as_ptr() as *const ::core::ffi::c_char)
        != WINDOW_SIZE_MANUAL as ::core::ffi::c_longlong
    {
        return Some(literal_value(b""));
    }
    return Some(composed_value(|value| write!(value, "{}", (*w).manual_sy)));
}
unsafe fn format_cb_window_id(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .w
        .is_null()
    {
        return id_value(
            '@',
            (*(*ft).w)
                .id
                .get(),
        );
    }
    return None;
}
unsafe fn format_cb_window_index(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wl
        .is_null()
    {
        return number_value((*(*ft).wl).idx);
    }
    return None;
}
unsafe fn format_cb_window_last_flag(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wl
        .is_null()
    {
        if (*ft).wl
            == (*(*(*ft).wl).session)
                .lastw
                .tqh_first
        {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_window_linked(mut ft: *mut format_tree) -> Option<CString> {
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    let mut found: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    if !(*ft)
        .wl
        .is_null()
    {
        s = sessions_first();
        while !s.is_null() {
            wl = winlinks_first(&raw mut (*s).windows);
            while !wl.is_null() {
                if (*wl).window == (*(*ft).wl).window {
                    if found != 0 {
                        return Some(literal_value(b"1"));
                    }
                    found = 1 as ::core::ffi::c_int;
                }
                wl = winlinks_next(wl);
            }
            s = sessions_next(s);
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_window_linked_sessions(mut ft: *mut format_tree) -> Option<CString> {
    let mut w: *mut window = ::core::ptr::null_mut::<window>();
    let mut sg: *mut session_group = ::core::ptr::null_mut::<session_group>();
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    let mut n: u_int = 0 as u_int;
    if (*ft)
        .wl
        .is_null()
    {
        return None;
    }
    w = (*(*ft).wl).window;
    sg = session_groups_first();
    while !sg.is_null() {
        s = (*sg)
            .sessions
            .tqh_first as *mut session;
        if !winlink_find_by_window(&raw mut (*s).windows, w).is_null() {
            n = n.wrapping_add(1);
        }
        sg = session_groups_next(sg);
    }
    s = sessions_first();
    while !s.is_null() {
        if session_group_contains(s).is_null() {
            if !winlink_find_by_window(&raw mut (*s).windows, w).is_null() {
                n = n.wrapping_add(1);
            }
        }
        s = sessions_next(s);
    }
    return number_value(n);
}
unsafe fn format_cb_window_marked_flag(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wl
        .is_null()
    {
        if server_check_marked() != 0 && marked_pane.wl == (*ft).wl {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_window_modal_pane(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .w
        .is_null()
        && !(*(*ft).w)
            .modal
            .is_null()
    {
        return id_value(
            '%',
            (*(*(*ft).w).modal)
                .id
                .get(),
        );
    }
    return None;
}
unsafe fn format_cb_window_name(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .w
        .is_null()
    {
        return Some(copied_value((*(*ft).w).name));
    }
    return None;
}
unsafe fn format_cb_window_offset_x(mut ft: *mut format_tree) -> Option<CString> {
    let mut ox: u_int = 0;
    let mut oy: u_int = 0;
    let mut sx: u_int = 0;
    let mut sy: u_int = 0;
    if !(*ft)
        .c
        .is_null()
    {
        if tty_window_offset(&raw mut (*(*ft).c).tty, &raw mut ox, &raw mut oy, &raw mut sx, &raw mut sy) {
            return number_value(ox);
        }
        return None;
    }
    return None;
}
unsafe fn format_cb_window_offset_y(mut ft: *mut format_tree) -> Option<CString> {
    let mut ox: u_int = 0;
    let mut oy: u_int = 0;
    let mut sx: u_int = 0;
    let mut sy: u_int = 0;
    if !(*ft)
        .c
        .is_null()
    {
        if tty_window_offset(&raw mut (*(*ft).c).tty, &raw mut ox, &raw mut oy, &raw mut sx, &raw mut sy) {
            return number_value(oy);
        }
        return None;
    }
    return None;
}
unsafe fn format_cb_window_panes(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .w
        .is_null()
    {
        return number_value(window_count_panes((*ft).w, 1 as ::core::ffi::c_int));
    }
    return None;
}
unsafe fn format_cb_window_raw_flags(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wl
        .is_null()
    {
        return Some(copied_value(window_printable_flags((*ft).wl, 0 as ::core::ffi::c_int)));
    }
    return None;
}
unsafe fn format_cb_window_silence_flag(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wl
        .is_null()
    {
        if (*(*ft).wl).flags & WINLINK_SILENCE != 0 {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_window_start_flag(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wl
        .is_null()
    {
        if (*ft).wl == winlinks_first(&raw mut (*(*(*ft).wl).session).windows) {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_window_width(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .w
        .is_null()
    {
        return number_value((*(*ft).w).sx);
    }
    return None;
}
unsafe fn format_cb_window_manual_width(mut ft: *mut format_tree) -> Option<CString> {
    let mut w: *mut window = (*ft).w;
    if w.is_null() {
        return None;
    }
    if options_get_number((*w).options, b"window-size\0".as_ptr() as *const ::core::ffi::c_char)
        != WINDOW_SIZE_MANUAL as ::core::ffi::c_longlong
    {
        return Some(literal_value(b""));
    }
    return Some(composed_value(|value| write!(value, "{}", (*w).manual_sx)));
}
unsafe fn format_cb_window_zoomed_flag(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .w
        .is_null()
    {
        if (*(*ft).w).flags & WINDOW_ZOOMED != 0 {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_wrap_flag(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .wp
        .is_null()
    {
        if (*(*ft).wp)
            .base
            .mode
            .contains(ScreenMode::WRAP)
        {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_buffer_created(mut ft: *mut format_tree) -> Option<time_t> {
    if !(*ft)
        .pb
        .is_null()
    {
        return Some(paste_buffer_created((*ft).pb));
    }
    return None;
}
unsafe fn format_cb_client_activity(mut ft: *mut format_tree) -> Option<time_t> {
    if !(*ft)
        .c
        .is_null()
    {
        return Some(
            (*(*ft).c)
                .activity_time
                .tv_sec as time_t,
        );
    }
    return None;
}
unsafe fn format_cb_client_created(mut ft: *mut format_tree) -> Option<time_t> {
    if !(*ft)
        .c
        .is_null()
    {
        return Some(
            (*(*ft).c)
                .creation_time
                .tv_sec as time_t,
        );
    }
    return None;
}
unsafe fn format_cb_session_activity(mut ft: *mut format_tree) -> Option<time_t> {
    if !(*ft)
        .s
        .is_null()
    {
        return Some(
            (*(*ft).s)
                .activity_time
                .tv_sec as time_t,
        );
    }
    return None;
}
unsafe fn format_cb_session_created(mut ft: *mut format_tree) -> Option<time_t> {
    if !(*ft)
        .s
        .is_null()
    {
        return Some(
            (*(*ft).s)
                .creation_time
                .tv_sec as time_t,
        );
    }
    return None;
}
unsafe fn format_cb_session_last_attached(mut ft: *mut format_tree) -> Option<time_t> {
    if !(*ft)
        .s
        .is_null()
    {
        return Some(
            (*(*ft).s)
                .last_attached_time
                .tv_sec as time_t,
        );
    }
    return None;
}
unsafe fn format_cb_start_time(_ft: *mut format_tree) -> Option<time_t> {
    return Some(start_time.tv_sec as time_t);
}
unsafe fn format_cb_window_activity(mut ft: *mut format_tree) -> Option<time_t> {
    if !(*ft)
        .w
        .is_null()
    {
        return Some(
            (*(*ft).w)
                .activity_time
                .tv_sec as time_t,
        );
    }
    return None;
}
unsafe fn format_cb_buffer_mode_format(_ft: *mut format_tree) -> Option<CString> {
    return Some(copied_value(window_buffer_mode.default_format));
}
unsafe fn format_cb_client_mode_format(_ft: *mut format_tree) -> Option<CString> {
    return Some(copied_value(window_client_mode.default_format));
}
unsafe fn format_cb_tree_mode_format(_ft: *mut format_tree) -> Option<CString> {
    return Some(copied_value(window_tree_mode.default_format));
}
unsafe fn format_cb_uid(_ft: *mut format_tree) -> Option<CString> {
    return number_value(getuid() as ::core::ffi::c_long);
}
unsafe fn format_cb_user(_ft: *mut format_tree) -> Option<CString> {
    static mut cached: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut pw: *mut passwd = ::core::ptr::null_mut::<passwd>();
    if cached.is_null() && {
        pw = getpwuid(getuid());
        !pw.is_null()
    } {
        cached = xstrdup((*pw).pw_name);
    }
    if !cached.is_null() {
        return Some(copied_value(cached));
    }
    return None;
}
/// One builtin key and the callback that answers it.
struct BuiltinEntry {
    key: &'static CStr,
    callback: BuiltinCallback,
}

/// What a builtin key produces. The two kinds are read differently — a
/// timestamp can be reformatted by the time modifiers, a string cannot — so the
/// distinction the C `type` column carried is in the callback itself.
#[derive(Clone, Copy)]
enum BuiltinCallback {
    String(StringCallback),
    Time(TimeCallback),
}

/// Keeps [`FORMAT_TABLE`] to one readable row per key.
const fn builtin(key: &'static CStr, callback: BuiltinCallback) -> BuiltinEntry {
    BuiltinEntry {
        key,
        callback,
    }
}

/// Every key tmux answers without the caller adding it.
///
/// Sorted by raw key bytes, the order `strcmp` and `bsearch` gave C, and read
/// only through [`format_table_get`] and `format_each`.
static FORMAT_TABLE: [BuiltinEntry; 214] = [
    builtin(c"active_window_index", BuiltinCallback::String(format_cb_active_window_index)),
    builtin(c"alternate_on", BuiltinCallback::String(format_cb_alternate_on)),
    builtin(c"alternate_saved_x", BuiltinCallback::String(format_cb_alternate_saved_x)),
    builtin(c"alternate_saved_y", BuiltinCallback::String(format_cb_alternate_saved_y)),
    builtin(c"bracket_paste_flag", BuiltinCallback::String(format_cb_bracket_paste_flag)),
    builtin(c"buffer_created", BuiltinCallback::Time(format_cb_buffer_created)),
    builtin(c"buffer_full", BuiltinCallback::String(format_cb_buffer_full)),
    builtin(c"buffer_mode_format", BuiltinCallback::String(format_cb_buffer_mode_format)),
    builtin(c"buffer_name", BuiltinCallback::String(format_cb_buffer_name)),
    builtin(c"buffer_sample", BuiltinCallback::String(format_cb_buffer_sample)),
    builtin(c"buffer_size", BuiltinCallback::String(format_cb_buffer_size)),
    builtin(c"client_activity", BuiltinCallback::Time(format_cb_client_activity)),
    builtin(c"client_cell_height", BuiltinCallback::String(format_cb_client_cell_height)),
    builtin(c"client_cell_width", BuiltinCallback::String(format_cb_client_cell_width)),
    builtin(c"client_colours", BuiltinCallback::String(format_cb_client_colours)),
    builtin(c"client_control_mode", BuiltinCallback::String(format_cb_client_control_mode)),
    builtin(c"client_created", BuiltinCallback::Time(format_cb_client_created)),
    builtin(c"client_discarded", BuiltinCallback::String(format_cb_client_discarded)),
    builtin(c"client_flags", BuiltinCallback::String(format_cb_client_flags)),
    builtin(c"client_height", BuiltinCallback::String(format_cb_client_height)),
    builtin(c"client_key_table", BuiltinCallback::String(format_cb_client_key_table)),
    builtin(c"client_last_session", BuiltinCallback::String(format_cb_client_last_session)),
    builtin(c"client_mode_format", BuiltinCallback::String(format_cb_client_mode_format)),
    builtin(c"client_name", BuiltinCallback::String(format_cb_client_name)),
    builtin(c"client_pid", BuiltinCallback::String(format_cb_client_pid)),
    builtin(c"client_prefix", BuiltinCallback::String(format_cb_client_prefix)),
    builtin(c"client_readonly", BuiltinCallback::String(format_cb_client_readonly)),
    builtin(c"client_session", BuiltinCallback::String(format_cb_client_session)),
    builtin(c"client_termfeatures", BuiltinCallback::String(format_cb_client_termfeatures)),
    builtin(c"client_termname", BuiltinCallback::String(format_cb_client_termname)),
    builtin(c"client_termtype", BuiltinCallback::String(format_cb_client_termtype)),
    builtin(c"client_theme", BuiltinCallback::String(format_cb_client_theme)),
    builtin(c"client_tty", BuiltinCallback::String(format_cb_client_tty)),
    builtin(c"client_uid", BuiltinCallback::String(format_cb_client_uid)),
    builtin(c"client_user", BuiltinCallback::String(format_cb_client_user)),
    builtin(c"client_utf8", BuiltinCallback::String(format_cb_client_utf8)),
    builtin(c"client_width", BuiltinCallback::String(format_cb_client_width)),
    builtin(c"client_written", BuiltinCallback::String(format_cb_client_written)),
    builtin(c"config_files", BuiltinCallback::String(format_cb_config_files)),
    builtin(c"cursor_blinking", BuiltinCallback::String(format_cb_cursor_blinking)),
    builtin(c"cursor_character", BuiltinCallback::String(format_cb_cursor_character)),
    builtin(c"cursor_colour", BuiltinCallback::String(format_cb_cursor_colour)),
    builtin(c"cursor_flag", BuiltinCallback::String(format_cb_cursor_flag)),
    builtin(c"cursor_shape", BuiltinCallback::String(format_cb_cursor_shape)),
    builtin(c"cursor_very_visible", BuiltinCallback::String(format_cb_cursor_very_visible)),
    builtin(c"cursor_x", BuiltinCallback::String(format_cb_cursor_x)),
    builtin(c"cursor_y", BuiltinCallback::String(format_cb_cursor_y)),
    builtin(c"history_added", BuiltinCallback::String(format_cb_history_added)),
    builtin(c"history_all_bytes", BuiltinCallback::String(format_cb_history_all_bytes)),
    builtin(c"history_bytes", BuiltinCallback::String(format_cb_history_bytes)),
    builtin(c"history_collected", BuiltinCallback::String(format_cb_history_collected)),
    builtin(c"history_generation", BuiltinCallback::String(format_cb_history_generation)),
    builtin(c"history_limit", BuiltinCallback::String(format_cb_history_limit)),
    builtin(c"history_size", BuiltinCallback::String(format_cb_history_size)),
    builtin(c"host", BuiltinCallback::String(format_cb_host)),
    builtin(c"host_short", BuiltinCallback::String(format_cb_host_short)),
    builtin(c"insert_flag", BuiltinCallback::String(format_cb_insert_flag)),
    builtin(c"keypad_cursor_flag", BuiltinCallback::String(format_cb_keypad_cursor_flag)),
    builtin(c"keypad_flag", BuiltinCallback::String(format_cb_keypad_flag)),
    builtin(c"last_window_index", BuiltinCallback::String(format_cb_last_window_index)),
    builtin(c"mouse_all_flag", BuiltinCallback::String(format_cb_mouse_all_flag)),
    builtin(c"mouse_any_flag", BuiltinCallback::String(format_cb_mouse_any_flag)),
    builtin(c"mouse_button_flag", BuiltinCallback::String(format_cb_mouse_button_flag)),
    builtin(c"mouse_hyperlink", BuiltinCallback::String(format_cb_mouse_hyperlink)),
    builtin(c"mouse_line", BuiltinCallback::String(format_cb_mouse_line)),
    builtin(c"mouse_pane", BuiltinCallback::String(format_cb_mouse_pane)),
    builtin(c"mouse_sgr_flag", BuiltinCallback::String(format_cb_mouse_sgr_flag)),
    builtin(c"mouse_standard_flag", BuiltinCallback::String(format_cb_mouse_standard_flag)),
    builtin(c"mouse_status_line", BuiltinCallback::String(format_cb_mouse_status_line)),
    builtin(c"mouse_status_range", BuiltinCallback::String(format_cb_mouse_status_range)),
    builtin(c"mouse_utf8_flag", BuiltinCallback::String(format_cb_mouse_utf8_flag)),
    builtin(c"mouse_word", BuiltinCallback::String(format_cb_mouse_word)),
    builtin(c"mouse_x", BuiltinCallback::String(format_cb_mouse_x)),
    builtin(c"mouse_y", BuiltinCallback::String(format_cb_mouse_y)),
    builtin(c"next_session_id", BuiltinCallback::String(format_cb_next_session_id)),
    builtin(c"origin_flag", BuiltinCallback::String(format_cb_origin_flag)),
    builtin(c"pane_active", BuiltinCallback::String(format_cb_pane_active)),
    builtin(c"pane_at_bottom", BuiltinCallback::String(format_cb_pane_at_bottom)),
    builtin(c"pane_at_left", BuiltinCallback::String(format_cb_pane_at_left)),
    builtin(c"pane_at_right", BuiltinCallback::String(format_cb_pane_at_right)),
    builtin(c"pane_at_top", BuiltinCallback::String(format_cb_pane_at_top)),
    builtin(c"pane_bg", BuiltinCallback::String(format_cb_pane_bg)),
    builtin(c"pane_bottom", BuiltinCallback::String(format_cb_pane_bottom)),
    builtin(c"pane_command_duration", BuiltinCallback::String(format_cb_pane_command_duration)),
    builtin(c"pane_command_end_time", BuiltinCallback::Time(format_cb_pane_command_end_time)),
    builtin(c"pane_command_running", BuiltinCallback::String(format_cb_pane_command_running)),
    builtin(c"pane_command_start_time", BuiltinCallback::Time(format_cb_pane_command_start_time)),
    builtin(c"pane_command_status", BuiltinCallback::String(format_cb_pane_command_status)),
    builtin(c"pane_current_command", BuiltinCallback::String(format_cb_current_command)),
    builtin(c"pane_current_path", BuiltinCallback::String(format_cb_current_path)),
    builtin(c"pane_dead", BuiltinCallback::String(format_cb_pane_dead)),
    builtin(c"pane_dead_signal", BuiltinCallback::String(format_cb_pane_dead_signal)),
    builtin(c"pane_dead_status", BuiltinCallback::String(format_cb_pane_dead_status)),
    builtin(c"pane_dead_time", BuiltinCallback::Time(format_cb_pane_dead_time)),
    builtin(c"pane_fg", BuiltinCallback::String(format_cb_pane_fg)),
    builtin(c"pane_flags", BuiltinCallback::String(format_cb_pane_flags)),
    builtin(c"pane_floating_flag", BuiltinCallback::String(format_cb_pane_floating_flag)),
    builtin(c"pane_format", BuiltinCallback::String(format_cb_pane_format)),
    builtin(c"pane_height", BuiltinCallback::String(format_cb_pane_height)),
    builtin(c"pane_id", BuiltinCallback::String(format_cb_pane_id)),
    builtin(c"pane_in_mode", BuiltinCallback::String(format_cb_pane_in_mode)),
    builtin(c"pane_index", BuiltinCallback::String(format_cb_pane_index)),
    builtin(c"pane_input_off", BuiltinCallback::String(format_cb_pane_input_off)),
    builtin(c"pane_key_mode", BuiltinCallback::String(format_cb_pane_key_mode)),
    builtin(c"pane_last", BuiltinCallback::String(format_cb_pane_last)),
    builtin(c"pane_last_output_time", BuiltinCallback::Time(format_cb_pane_last_output_time)),
    builtin(c"pane_last_prompt_time", BuiltinCallback::Time(format_cb_pane_last_prompt_time)),
    builtin(c"pane_left", BuiltinCallback::String(format_cb_pane_left)),
    builtin(c"pane_marked", BuiltinCallback::String(format_cb_pane_marked)),
    builtin(c"pane_marked_set", BuiltinCallback::String(format_cb_pane_marked_set)),
    builtin(c"pane_modal_flag", BuiltinCallback::String(format_cb_pane_modal_flag)),
    builtin(c"pane_mode", BuiltinCallback::String(format_cb_pane_mode)),
    builtin(c"pane_output_generation", BuiltinCallback::String(format_cb_pane_output_generation)),
    builtin(c"pane_path", BuiltinCallback::String(format_cb_pane_path)),
    builtin(c"pane_pb_progress", BuiltinCallback::String(format_cb_pane_pb_progress)),
    builtin(c"pane_pb_state", BuiltinCallback::String(format_cb_pane_pb_state)),
    builtin(c"pane_pid", BuiltinCallback::String(format_cb_pane_pid)),
    builtin(c"pane_pipe", BuiltinCallback::String(format_cb_pane_pipe)),
    builtin(c"pane_pipe_pid", BuiltinCallback::String(format_cb_pane_pipe_pid)),
    builtin(c"pane_private_modes", BuiltinCallback::String(format_cb_pane_private_modes)),
    builtin(c"pane_right", BuiltinCallback::String(format_cb_pane_right)),
    builtin(c"pane_search_string", BuiltinCallback::String(format_cb_pane_search_string)),
    builtin(c"pane_start_command", BuiltinCallback::String(format_cb_start_command)),
    builtin(c"pane_start_command_list", BuiltinCallback::String(format_cb_start_command_list)),
    builtin(c"pane_start_path", BuiltinCallback::String(format_cb_start_path)),
    builtin(c"pane_synchronized", BuiltinCallback::String(format_cb_pane_synchronized)),
    builtin(c"pane_tabs", BuiltinCallback::String(format_cb_pane_tabs)),
    builtin(c"pane_title", BuiltinCallback::String(format_cb_pane_title)),
    builtin(c"pane_top", BuiltinCallback::String(format_cb_pane_top)),
    builtin(c"pane_tty", BuiltinCallback::String(format_cb_pane_tty)),
    builtin(c"pane_unseen_changes", BuiltinCallback::String(format_cb_pane_unseen_changes)),
    builtin(c"pane_unzoomed_height", BuiltinCallback::String(format_cb_pane_unzoomed_height)),
    builtin(c"pane_unzoomed_width", BuiltinCallback::String(format_cb_pane_unzoomed_width)),
    builtin(c"pane_width", BuiltinCallback::String(format_cb_pane_width)),
    builtin(c"pane_x", BuiltinCallback::String(format_cb_pane_x)),
    builtin(c"pane_y", BuiltinCallback::String(format_cb_pane_y)),
    builtin(c"pane_z", BuiltinCallback::String(format_cb_pane_z)),
    builtin(c"pane_zoomed_flag", BuiltinCallback::String(format_cb_pane_zoomed_flag)),
    builtin(c"pid", BuiltinCallback::String(format_cb_pid)),
    builtin(c"scroll_region_lower", BuiltinCallback::String(format_cb_scroll_region_lower)),
    builtin(c"scroll_region_upper", BuiltinCallback::String(format_cb_scroll_region_upper)),
    builtin(c"server_sessions", BuiltinCallback::String(format_cb_server_sessions)),
    builtin(c"session_active", BuiltinCallback::String(format_cb_session_active)),
    builtin(c"session_activity", BuiltinCallback::Time(format_cb_session_activity)),
    builtin(c"session_activity_flag", BuiltinCallback::String(format_cb_session_activity_flag)),
    builtin(c"session_alert", BuiltinCallback::String(format_cb_session_alert)),
    builtin(c"session_alerts", BuiltinCallback::String(format_cb_session_alerts)),
    builtin(c"session_attached", BuiltinCallback::String(format_cb_session_attached)),
    builtin(c"session_attached_list", BuiltinCallback::String(format_cb_session_attached_list)),
    builtin(c"session_bell_flag", BuiltinCallback::String(format_cb_session_bell_flag)),
    builtin(c"session_created", BuiltinCallback::Time(format_cb_session_created)),
    builtin(c"session_format", BuiltinCallback::String(format_cb_session_format)),
    builtin(c"session_group", BuiltinCallback::String(format_cb_session_group)),
    builtin(c"session_group_attached", BuiltinCallback::String(format_cb_session_group_attached)),
    builtin(c"session_group_attached_list", BuiltinCallback::String(format_cb_session_group_attached_list)),
    builtin(c"session_group_list", BuiltinCallback::String(format_cb_session_group_list)),
    builtin(c"session_group_many_attached", BuiltinCallback::String(format_cb_session_group_many_attached)),
    builtin(c"session_group_size", BuiltinCallback::String(format_cb_session_group_size)),
    builtin(c"session_grouped", BuiltinCallback::String(format_cb_session_grouped)),
    builtin(c"session_id", BuiltinCallback::String(format_cb_session_id)),
    builtin(c"session_last_attached", BuiltinCallback::Time(format_cb_session_last_attached)),
    builtin(c"session_many_attached", BuiltinCallback::String(format_cb_session_many_attached)),
    builtin(c"session_marked", BuiltinCallback::String(format_cb_session_marked)),
    builtin(c"session_name", BuiltinCallback::String(format_cb_session_name)),
    builtin(c"session_path", BuiltinCallback::String(format_cb_session_path)),
    builtin(c"session_silence_flag", BuiltinCallback::String(format_cb_session_silence_flag)),
    builtin(c"session_stack", BuiltinCallback::String(format_cb_session_stack)),
    builtin(c"session_windows", BuiltinCallback::String(format_cb_session_windows)),
    builtin(c"sixel_support", BuiltinCallback::String(format_cb_sixel_support)),
    builtin(c"socket_path", BuiltinCallback::String(format_cb_socket_path)),
    builtin(c"start_time", BuiltinCallback::Time(format_cb_start_time)),
    builtin(c"synchronized_output_flag", BuiltinCallback::String(format_cb_synchronized_output_flag)),
    builtin(c"tree_mode_format", BuiltinCallback::String(format_cb_tree_mode_format)),
    builtin(c"uid", BuiltinCallback::String(format_cb_uid)),
    builtin(c"user", BuiltinCallback::String(format_cb_user)),
    builtin(c"version", BuiltinCallback::String(format_cb_version)),
    builtin(c"window_active", BuiltinCallback::String(format_cb_window_active)),
    builtin(c"window_active_clients", BuiltinCallback::String(format_cb_window_active_clients)),
    builtin(c"window_active_clients_list", BuiltinCallback::String(format_cb_window_active_clients_list)),
    builtin(c"window_active_sessions", BuiltinCallback::String(format_cb_window_active_sessions)),
    builtin(c"window_active_sessions_list", BuiltinCallback::String(format_cb_window_active_sessions_list)),
    builtin(c"window_activity", BuiltinCallback::Time(format_cb_window_activity)),
    builtin(c"window_activity_flag", BuiltinCallback::String(format_cb_window_activity_flag)),
    builtin(c"window_bell_flag", BuiltinCallback::String(format_cb_window_bell_flag)),
    builtin(c"window_bigger", BuiltinCallback::String(format_cb_window_bigger)),
    builtin(c"window_cell_height", BuiltinCallback::String(format_cb_window_cell_height)),
    builtin(c"window_cell_width", BuiltinCallback::String(format_cb_window_cell_width)),
    builtin(c"window_end_flag", BuiltinCallback::String(format_cb_window_end_flag)),
    builtin(c"window_flags", BuiltinCallback::String(format_cb_window_flags)),
    builtin(c"window_format", BuiltinCallback::String(format_cb_window_format)),
    builtin(c"window_height", BuiltinCallback::String(format_cb_window_height)),
    builtin(c"window_id", BuiltinCallback::String(format_cb_window_id)),
    builtin(c"window_index", BuiltinCallback::String(format_cb_window_index)),
    builtin(c"window_last_flag", BuiltinCallback::String(format_cb_window_last_flag)),
    builtin(c"window_layout", BuiltinCallback::String(format_cb_window_layout)),
    builtin(c"window_linked", BuiltinCallback::String(format_cb_window_linked)),
    builtin(c"window_linked_sessions", BuiltinCallback::String(format_cb_window_linked_sessions)),
    builtin(c"window_linked_sessions_list", BuiltinCallback::String(format_cb_window_linked_sessions_list)),
    builtin(c"window_manual_height", BuiltinCallback::String(format_cb_window_manual_height)),
    builtin(c"window_manual_width", BuiltinCallback::String(format_cb_window_manual_width)),
    builtin(c"window_marked_flag", BuiltinCallback::String(format_cb_window_marked_flag)),
    builtin(c"window_modal_pane", BuiltinCallback::String(format_cb_window_modal_pane)),
    builtin(c"window_name", BuiltinCallback::String(format_cb_window_name)),
    builtin(c"window_offset_x", BuiltinCallback::String(format_cb_window_offset_x)),
    builtin(c"window_offset_y", BuiltinCallback::String(format_cb_window_offset_y)),
    builtin(c"window_panes", BuiltinCallback::String(format_cb_window_panes)),
    builtin(c"window_raw_flags", BuiltinCallback::String(format_cb_window_raw_flags)),
    builtin(c"window_silence_flag", BuiltinCallback::String(format_cb_window_silence_flag)),
    builtin(c"window_stack_index", BuiltinCallback::String(format_cb_window_stack_index)),
    builtin(c"window_start_flag", BuiltinCallback::String(format_cb_window_start_flag)),
    builtin(c"window_visible_layout", BuiltinCallback::String(format_cb_window_visible_layout)),
    builtin(c"window_width", BuiltinCallback::String(format_cb_window_width)),
    builtin(c"window_zoomed_flag", BuiltinCallback::String(format_cb_window_zoomed_flag)),
    builtin(c"wrap_flag", BuiltinCallback::String(format_cb_wrap_flag)),
];
/// The builtin row for `key`, compared by raw bytes the way `strcmp` and
/// `bsearch` compared them.
fn format_table_get(key: &[u8]) -> Option<&'static BuiltinEntry> {
    FORMAT_TABLE
        .binary_search_by(|entry| {
            entry
                .key
                .to_bytes()
                .cmp(key)
        })
        .ok()
        .map(|at| &FORMAT_TABLE[at])
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn format_merge(mut ft: *mut format_tree, mut from: *mut format_tree) {
    let mut at: usize = 0;
    while at < (&(*from).entries).len() {
        // Only values already resolved to a string carry over: an unresolved
        // callback, a timestamp and the builtin table all stay behind.
        let entry = &(&(*from).entries)[at];
        if let Some(value) = entry
            .value
            .as_ref()
        {
            format_add_owned(
                ft,
                entry
                    .key
                    .as_ptr(),
                value.clone(),
            );
        }
        at = at.wrapping_add(1);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn format_get_pane(mut ft: *mut format_tree) -> *mut window_pane {
    return (*ft).wp;
}
unsafe extern "C" fn format_create_add_item(mut ft: *mut format_tree, mut item: *mut cmdq_item) {
    let mut event: *mut key_event = cmdq_get_event(item);
    let mut m: *mut MouseEvent = &raw mut (*event).m;
    cmdq_merge_formats(item, ft);
    (*ft).m = *m;
}
unsafe fn format_create_with_context(
    context: FormatContext,
    c: *mut client,
    item: *mut cmdq_item,
    tag: ::core::ffi::c_int,
    flags: ::core::ffi::c_int,
) -> *mut format_tree {
    let flags = if matches!(context, FormatContext::NoJobs) {
        flags | FORMAT_NOJOBS
    } else {
        flags
    };
    let mut owner = Box::new(format_tree {
        context,
        r#type: format_type::FORMAT_TYPE_UNKNOWN,
        c: ::core::ptr::null_mut(),
        s: ::core::ptr::null_mut(),
        wl: ::core::ptr::null_mut(),
        w: ::core::ptr::null_mut(),
        wp: ::core::ptr::null_mut(),
        pb: ::core::ptr::null_mut(),
        item,
        client: ::core::ptr::null_mut(),
        flags,
        tag: tag as u_int,
        m: ::core::mem::zeroed(),
        entries: Vec::new(),
    });
    let ft = (&mut *owner) as *mut format_tree;
    if !c.is_null() {
        (*ft).client = c;
        (*(*ft).client).references += 1;
    }
    if !item.is_null() {
        format_create_add_item(ft, item);
    }
    Box::into_raw(owner)
}

pub unsafe fn format_create(
    core: CoreHandle,
    c: *mut client,
    item: *mut cmdq_item,
    tag: ::core::ffi::c_int,
    flags: ::core::ffi::c_int,
) -> *mut format_tree {
    format_create_with_context(FormatContext::Jobs(core), c, item, tag, flags)
}

pub unsafe fn format_create_no_jobs(
    c: *mut client,
    item: *mut cmdq_item,
    tag: ::core::ffi::c_int,
    flags: ::core::ffi::c_int,
) -> *mut format_tree {
    format_create_with_context(FormatContext::NoJobs, c, item, tag, flags)
}

unsafe fn format_create_child(
    parent: *mut format_tree,
    c: *mut client,
    item: *mut cmdq_item,
    tag: ::core::ffi::c_int,
    flags: ::core::ffi::c_int,
) -> *mut format_tree {
    format_create_with_context((*parent).context, c, item, tag, flags)
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn format_free(mut ft: *mut format_tree) {
    // The entries own their key and value storage and go first, the order in
    // which C released them before dropping the client reference.
    (*ft)
        .entries
        .clear();
    if !(*ft)
        .client
        .is_null()
    {
        server_client_unref((*ft).client);
    }
    drop(Box::from_raw(ft));
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn format_log_debug(mut ft: *mut format_tree, mut prefix: *const ::core::ffi::c_char) {
    if log_get_level() == 0 as ::core::ffi::c_int {
        return;
    }
    format_each(ft, |key, value| {
        // `log_debug` is still a C sink, so a key with no value goes on
        // reaching its `%s` as NULL and prints whatever the platform renders.
        log_debug(
            b"%s: %s=%s\0".as_ptr() as *const ::core::ffi::c_char,
            prefix,
            key.as_ptr(),
            value.map_or(::core::ptr::null(), CStr::as_ptr),
        );
    });
}

/// Reports every key the tree can answer to `visit`.
///
/// A value of `None` means the key has no value at all, which is what C passed
/// as a NULL string. Only the tree's own entries can be in that state; a
/// builtin that answers nothing is skipped instead.
///
/// `visit` runs synchronously and borrows each pair only for its own call. It
/// must not add to or free the tree.
pub unsafe fn format_each(ft: *mut format_tree, mut visit: impl FnMut(&CStr, Option<&CStr>)) {
    // The builtin table first.
    for entry in &FORMAT_TABLE {
        let produced = match entry.callback {
            BuiltinCallback::String(callback) => callback(ft),
            BuiltinCallback::Time(callback) => callback(ft).map(seconds_value),
        };
        if let Some(value) = produced {
            visit(entry.key, Some(&value));
        }
    }
    // The tree's own entries follow the builtin table, in raw key order. A key
    // that both segments carry is therefore reported twice, as it was before.
    let mut at: usize = 0;
    while at < (&(*ft).entries).len() {
        let time = (&(*ft).entries)[at].time;
        if time != 0 as time_t {
            let value = seconds_value(time);
            // Read out as pointers, so no borrow of the entry list is alive
            // while the visitor runs.
            let key = CStr::from_ptr(
                (&(*ft).entries)[at]
                    .key
                    .as_ptr(),
            );
            visit(key, Some(&value));
        } else {
            // Resolving may run a lazy producer that reads the tree, so it
            // happens before anything of the entry is taken out.
            format_entry_resolve(ft, at);
            let entry = &(&(*ft).entries)[at];
            let key = entry
                .key
                .as_ptr();
            let value = entry
                .value
                .as_ref()
                .map_or(::core::ptr::null(), |value| value.as_ptr());
            // A timestamp added with a zero second count still has no value at
            // all, and reaches the visitor as `None` exactly as it did in C.
            visit(CStr::from_ptr(key), (!value.is_null()).then(|| CStr::from_ptr(value)));
        }
        at = at.wrapping_add(1);
    }
}
/// Installs a key with a value assembled by `build`.
///
/// The whole value exists before the entry is touched, so a refused allocation
/// leaves the tree as it was — including a value this key already held.
pub(crate) unsafe fn format_add(
    ft: *mut format_tree,
    key: *const ::core::ffi::c_char,
    build: impl FnOnce(&mut ByteWriter),
) {
    let value = build_c_string_or_fatal(build);
    format_add_owned(ft, key, value);
}

/// Installs a key with a value the caller already owns.
pub(crate) unsafe fn format_add_owned(ft: *mut format_tree, key: *const ::core::ffi::c_char, value: CString) {
    format_set_entry(ft, key, Some(value), 0 as time_t, None);
}
/// Installs a key holding a timestamp, formatted only when something reads it.
pub(crate) unsafe fn format_add_time(ft: *mut format_tree, key: *const ::core::ffi::c_char, seconds: time_t) {
    // A zero second count is kept as it arrives; C never read it as "no
    // timestamp" at this point either, and normalising it here would change
    // which branch every later read takes.
    format_set_entry(ft, key, None, seconds, None);
}
/// Installs a key whose value is only computed if something reads it.
pub unsafe fn format_add_cb(ft: *mut format_tree, key: *const ::core::ffi::c_char, cb: StringCallback) {
    format_set_entry(ft, key, None, 0 as time_t, Some(cb));
}
unsafe extern "C" fn format_quote_shell(mut s: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char {
    let mut cp: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut out: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut at: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    out = xmalloc(
        strlen(s)
            .wrapping_mul(2 as size_t)
            .wrapping_add(1 as size_t),
    ) as *mut ::core::ffi::c_char;
    at = out;
    cp = s;
    while *cp as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
        if !(strchr(
            b"|&;<>(){}$`\\\"'*?[# =%\n\t\0".as_ptr() as *const ::core::ffi::c_char,
            *cp as ::core::ffi::c_int,
        ) as *const ::core::ffi::c_char)
            .is_null()
        {
            let c2rust_fresh19 = at;
            at = at.offset(1);
            *c2rust_fresh19 = '\\' as ::core::ffi::c_char;
        }
        let c2rust_fresh20 = at;
        at = at.offset(1);
        *c2rust_fresh20 = *cp;
        cp = cp.offset(1);
    }
    *at = '\0' as ::core::ffi::c_char;
    return out;
}
unsafe extern "C" fn format_quote_shell_single(mut s: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char {
    let mut cp: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut out: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut at: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    out = xmalloc(
        strlen(s)
            .wrapping_mul(4 as size_t)
            .wrapping_add(3 as size_t),
    ) as *mut ::core::ffi::c_char;
    at = out;
    let c2rust_fresh0 = at;
    at = at.offset(1);
    *c2rust_fresh0 = '\'' as ::core::ffi::c_char;
    cp = s;
    while *cp as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
        if *cp as ::core::ffi::c_int == '\'' as ::core::ffi::c_int {
            let c2rust_fresh1 = at;
            at = at.offset(1);
            *c2rust_fresh1 = '\'' as ::core::ffi::c_char;
            let c2rust_fresh2 = at;
            at = at.offset(1);
            *c2rust_fresh2 = '\\' as ::core::ffi::c_char;
            let c2rust_fresh3 = at;
            at = at.offset(1);
            *c2rust_fresh3 = '\'' as ::core::ffi::c_char;
            let c2rust_fresh4 = at;
            at = at.offset(1);
            *c2rust_fresh4 = '\'' as ::core::ffi::c_char;
        } else {
            let c2rust_fresh5 = at;
            at = at.offset(1);
            *c2rust_fresh5 = *cp;
        }
        cp = cp.offset(1);
    }
    let c2rust_fresh6 = at;
    at = at.offset(1);
    *c2rust_fresh6 = '\'' as ::core::ffi::c_char;
    *at = '\0' as ::core::ffi::c_char;
    return out;
}
unsafe extern "C" fn format_quote_style(mut s: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char {
    let mut cp: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut out: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut at: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    out = xmalloc(
        strlen(s)
            .wrapping_mul(2 as size_t)
            .wrapping_add(1 as size_t),
    ) as *mut ::core::ffi::c_char;
    at = out;
    cp = s;
    while *cp as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
        if *cp as ::core::ffi::c_int == '#' as ::core::ffi::c_int {
            let c2rust_fresh17 = at;
            at = at.offset(1);
            *c2rust_fresh17 = '#' as ::core::ffi::c_char;
        }
        let c2rust_fresh18 = at;
        at = at.offset(1);
        *c2rust_fresh18 = *cp;
        cp = cp.offset(1);
    }
    *at = '\0' as ::core::ffi::c_char;
    return out;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn format_pretty_time(
    mut t: time_t,
    mut seconds: ::core::ffi::c_int,
) -> *mut ::core::ffi::c_char {
    let mut now_tm: tm = tm {
        tm_sec: 0,
        tm_min: 0,
        tm_hour: 0,
        tm_mday: 0,
        tm_mon: 0,
        tm_year: 0,
        tm_wday: 0,
        tm_yday: 0,
        tm_isdst: 0,
        tm_gmtoff: 0,
        tm_zone: ::core::ptr::null::<::core::ffi::c_char>(),
    };
    let mut tm: tm = tm {
        tm_sec: 0,
        tm_min: 0,
        tm_hour: 0,
        tm_mday: 0,
        tm_mon: 0,
        tm_year: 0,
        tm_wday: 0,
        tm_yday: 0,
        tm_isdst: 0,
        tm_gmtoff: 0,
        tm_zone: ::core::ptr::null::<::core::ffi::c_char>(),
    };
    let mut now: time_t = 0;
    let mut age: time_t = 0;
    let mut s: [::core::ffi::c_char; 9] = [0; 9];
    time(&raw mut now);
    if now < t {
        now = t;
    }
    age = now - t;
    localtime_r(&raw mut now, &raw mut now_tm);
    localtime_r(&raw mut t, &raw mut tm);
    if age < (24 as ::core::ffi::c_int * 3600 as ::core::ffi::c_int) as time_t {
        if seconds != 0 {
            strftime(
                &raw mut s as *mut ::core::ffi::c_char,
                ::core::mem::size_of::<[::core::ffi::c_char; 9]>(),
                b"%H:%M:%S\0".as_ptr() as *const ::core::ffi::c_char,
                &raw mut tm as *const tm,
            );
        } else {
            strftime(
                &raw mut s as *mut ::core::ffi::c_char,
                ::core::mem::size_of::<[::core::ffi::c_char; 9]>(),
                b"%H:%M\0".as_ptr() as *const ::core::ffi::c_char,
                &raw mut tm as *const tm,
            );
        }
        return xstrdup(&raw mut s as *mut ::core::ffi::c_char);
    }
    if tm.tm_year == now_tm.tm_year && tm.tm_mon == now_tm.tm_mon
        || age < (28 as ::core::ffi::c_int * 24 as ::core::ffi::c_int * 3600 as ::core::ffi::c_int) as time_t
    {
        strftime(
            &raw mut s as *mut ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 9]>(),
            b"%a%d\0".as_ptr() as *const ::core::ffi::c_char,
            &raw mut tm as *const tm,
        );
        return xstrdup(&raw mut s as *mut ::core::ffi::c_char);
    }
    if tm.tm_year == now_tm.tm_year && tm.tm_mon < now_tm.tm_mon
        || tm.tm_year == now_tm.tm_year - 1 as ::core::ffi::c_int && tm.tm_mon > now_tm.tm_mon
    {
        strftime(
            &raw mut s as *mut ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 9]>(),
            b"%d%b\0".as_ptr() as *const ::core::ffi::c_char,
            &raw mut tm as *const tm,
        );
        return xstrdup(&raw mut s as *mut ::core::ffi::c_char);
    }
    strftime(
        &raw mut s as *mut ::core::ffi::c_char,
        ::core::mem::size_of::<[::core::ffi::c_char; 9]>(),
        b"%h%y\0".as_ptr() as *const ::core::ffi::c_char,
        &raw mut tm as *const tm,
    );
    return xstrdup(&raw mut s as *mut ::core::ffi::c_char);
}
unsafe extern "C" fn format_relative_time(mut t: time_t) -> *mut ::core::ffi::c_char {
    let mut now: time_t = 0;
    let mut age: time_t = 0;
    let mut d: u_int = 0;
    let mut h: u_int = 0;
    let mut m: u_int = 0;
    let mut s: u_int = 0;
    let mut out: [::core::ffi::c_char; 32] = [0; 32];
    time(&raw mut now);
    if t > now {
        return ::core::ptr::null_mut::<::core::ffi::c_char>();
    }
    if t == now {
        return xstrdup(b"0s\0".as_ptr() as *const ::core::ffi::c_char);
    }
    age = now - t;
    d = (age / 86400 as time_t) as u_int;
    h = (age % 86400 as time_t / 3600 as time_t) as u_int;
    m = (age % 3600 as time_t / 60 as time_t) as u_int;
    s = (age % 60 as time_t) as u_int;
    if d != 0 as u_int {
        if h != 0 as u_int {
            xsnprintf(
                &raw mut out as *mut ::core::ffi::c_char,
                ::core::mem::size_of::<[::core::ffi::c_char; 32]>(),
                b"%ud%uh\0".as_ptr() as *const ::core::ffi::c_char,
                d,
                h,
            );
        } else {
            xsnprintf(
                &raw mut out as *mut ::core::ffi::c_char,
                ::core::mem::size_of::<[::core::ffi::c_char; 32]>(),
                b"%ud\0".as_ptr() as *const ::core::ffi::c_char,
                d,
            );
        }
    } else if h != 0 as u_int {
        if m != 0 as u_int {
            xsnprintf(
                &raw mut out as *mut ::core::ffi::c_char,
                ::core::mem::size_of::<[::core::ffi::c_char; 32]>(),
                b"%uh%um\0".as_ptr() as *const ::core::ffi::c_char,
                h,
                m,
            );
        } else {
            xsnprintf(
                &raw mut out as *mut ::core::ffi::c_char,
                ::core::mem::size_of::<[::core::ffi::c_char; 32]>(),
                b"%uh\0".as_ptr() as *const ::core::ffi::c_char,
                h,
            );
        }
    } else if m != 0 as u_int {
        if s != 0 as u_int {
            xsnprintf(
                &raw mut out as *mut ::core::ffi::c_char,
                ::core::mem::size_of::<[::core::ffi::c_char; 32]>(),
                b"%um%us\0".as_ptr() as *const ::core::ffi::c_char,
                m,
                s,
            );
        } else {
            xsnprintf(
                &raw mut out as *mut ::core::ffi::c_char,
                ::core::mem::size_of::<[::core::ffi::c_char; 32]>(),
                b"%um\0".as_ptr() as *const ::core::ffi::c_char,
                m,
            );
        }
    } else {
        xsnprintf(
            &raw mut out as *mut ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 32]>(),
            b"%us\0".as_ptr() as *const ::core::ffi::c_char,
            s,
        );
    }
    return xstrdup(&raw mut out as *mut ::core::ffi::c_char);
}
unsafe extern "C" fn format_time_difference(mut t: time_t) -> *mut ::core::ffi::c_char {
    let mut now: time_t = time(::core::ptr::null_mut::<time_t>());
    let mut out: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    xasprintf(&raw mut out, b"%ld\0".as_ptr() as *const ::core::ffi::c_char, now - t);
    return out;
}
unsafe extern "C" fn format_find(
    mut ft: *mut format_tree,
    mut key: *const ::core::ffi::c_char,
    mut modifiers: uint64_t,
    mut time_format: *const ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let mut found: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut saved: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut s: [::core::ffi::c_char; 512] = [0; 512];
    let mut errstr: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut t: time_t = 0 as time_t;
    let mut tm: tm = tm {
        tm_sec: 0,
        tm_min: 0,
        tm_hour: 0,
        tm_mday: 0,
        tm_mon: 0,
        tm_year: 0,
        tm_wday: 0,
        tm_yday: 0,
        tm_isdst: 0,
        tm_gmtoff: 0,
        tm_zone: ::core::ptr::null::<::core::ffi::c_char>(),
    };
    let mut option = options_parse_get(global_options, key, false);
    if option.is_none()
        && !(*ft)
            .wp
            .is_null()
    {
        option = options_parse_get((*(*ft).wp).options, key, false);
    }
    if option.is_none()
        && !(*ft)
            .w
            .is_null()
    {
        option = options_parse_get((*(*ft).w).options, key, false);
    }
    if option.is_none() {
        option = options_parse_get(global_w_options, key, false);
    }
    if option.is_none()
        && !(*ft)
            .s
            .is_null()
    {
        option = options_parse_get((*(*ft).s).options, key, false);
    }
    if option.is_none() {
        option = options_parse_get(global_s_options, key, false);
    }
    '_found: {
        if let Some((o, array_key)) = option {
            // The rest of this function hands `found` to `free`, so the
            // option's owned value is copied back into a C allocation here.
            let array_key = array_key
                .as_deref()
                .map_or(::core::ptr::null(), CStr::as_ptr);
            let value = options_to_string(o, array_key, 1 as ::core::ffi::c_int);
            found = xstrdup(value.as_ptr());
        } else {
            let builtin = format_table_get(CStr::from_ptr(key).to_bytes());
            if let Some(entry) = builtin {
                // A builtin that answers nothing stops the search here: the
                // environment is not consulted for a key the table owns.
                match entry.callback {
                    BuiltinCallback::Time(callback) => {
                        if let Some(seconds) = callback(ft) {
                            t = seconds;
                        }
                    }
                    BuiltinCallback::String(callback) => {
                        // The rest of this function hands `found` to `free`, so
                        // the value is copied back into a C allocation here.
                        found = callback(ft).map_or(::core::ptr::null_mut(), |value| xstrdup(value.as_ptr()));
                    }
                }
            } else {
                let at = format_entry_position(&(*ft).entries, CStr::from_ptr(key).to_bytes());
                if let Ok(at) = at {
                    let time = (&(*ft).entries)[at].time;
                    if time != 0 as time_t {
                        t = time;
                    } else {
                        format_entry_resolve(ft, at);
                        // An entry with no value at all still reaches `xstrdup`
                        // as NULL, the way a zero-second `format_add_time` did.
                        found = xstrdup(
                            (&(*ft).entries)[at]
                                .value
                                .as_ref()
                                .map_or(::core::ptr::null(), |value| value.as_ptr()),
                        );
                    }
                } else {
                    if !modifiers & FORMAT_TIMESTRING as uint64_t != 0 {
                        let mut envent = None;
                        if !(*ft)
                            .s
                            .is_null()
                        {
                            envent = environment::find_entry((*(*ft).s).environ, key);
                        }
                        if envent.is_none() {
                            envent = environment::find_entry(global_environ, key);
                        }
                        if let Some(envent) = envent {
                            if let EnvironmentValue::Value(value) = envent.value() {
                                found = xstrdup(value.as_ptr());
                                break '_found;
                            }
                        }
                    }
                    return ::core::ptr::null_mut::<::core::ffi::c_char>();
                }
            }
        }
    }
    if modifiers & FORMAT_TIMESTRING as uint64_t != 0 {
        if t == 0 as time_t && !found.is_null() {
            t = strtonum(
                found,
                0 as ::core::ffi::c_longlong,
                INT64_MAX as ::core::ffi::c_longlong,
                &raw mut errstr,
            ) as time_t;
            if !errstr.is_null() {
                t = 0 as time_t;
            }
            free(found as *mut ::core::ffi::c_void);
        }
        if t == 0 as time_t {
            return ::core::ptr::null_mut::<::core::ffi::c_char>();
        }
        if modifiers & FORMAT_RELATIVE as uint64_t != 0 {
            found = format_relative_time(t);
        } else if modifiers as ::core::ffi::c_ulonglong & FORMAT_DIFFERENCE != 0 {
            found = format_time_difference(t);
        } else if modifiers & FORMAT_PRETTY as uint64_t != 0 {
            found = format_pretty_time(t, 0 as ::core::ffi::c_int);
        } else {
            if !time_format.is_null() {
                localtime_r(&raw mut t, &raw mut tm);
                format_strftime(
                    &raw mut s as *mut ::core::ffi::c_char,
                    ::core::mem::size_of::<[::core::ffi::c_char; 512]>(),
                    time_format,
                    &raw mut tm,
                );
            } else {
                ctime_r(&raw mut t, &raw mut s as *mut ::core::ffi::c_char);
                s[strcspn(
                    &raw mut s as *mut ::core::ffi::c_char,
                    b"\n\0".as_ptr() as *const ::core::ffi::c_char,
                )] = '\0' as ::core::ffi::c_char;
            }
            found = xstrdup(&raw mut s as *mut ::core::ffi::c_char);
        }
        return found;
    }
    if t != 0 as time_t {
        xasprintf(
            &raw mut found,
            b"%lld\0".as_ptr() as *const ::core::ffi::c_char,
            t as ::core::ffi::c_longlong,
        );
    } else if found.is_null() {
        return ::core::ptr::null_mut::<::core::ffi::c_char>();
    }
    if modifiers & FORMAT_BASENAME as uint64_t != 0 {
        saved = found;
        found = xstrdup(__xpg_basename(saved));
        free(saved as *mut ::core::ffi::c_void);
    }
    if modifiers & FORMAT_DIRNAME as uint64_t != 0 {
        saved = found;
        found = xstrdup(dirname(saved));
        free(saved as *mut ::core::ffi::c_void);
    }
    if modifiers & FORMAT_QUOTE_SHELL as uint64_t != 0 {
        saved = found;
        found = format_quote_shell(saved);
        free(saved as *mut ::core::ffi::c_void);
    }
    if modifiers & FORMAT_QUOTE_SHELL_SQ as uint64_t != 0 {
        saved = found;
        found = format_quote_shell_single(saved);
        free(saved as *mut ::core::ffi::c_void);
    }
    if modifiers & FORMAT_QUOTE_STYLE as uint64_t != 0 {
        saved = found;
        found = format_quote_style(saved);
        free(saved as *mut ::core::ffi::c_void);
    }
    if modifiers & FORMAT_QUOTE_ARGUMENTS as uint64_t != 0 {
        saved = found;
        found = args_escape(saved);
        free(saved as *mut ::core::ffi::c_void);
    }
    return found;
}
unsafe extern "C" fn format_check_time(
    mut es: *mut format_expand_state,
    mut check: *mut u_int,
) -> ::core::ffi::c_int {
    let mut t: uint64_t = 0;
    if !check.is_null() && {
        *check = (*check).wrapping_add(1);
        (*check).wrapping_rem(FORMAT_TIME_LOOP_CHECK as u_int) != 0 as u_int
    } {
        return 1 as ::core::ffi::c_int;
    }
    t = get_timer();
    if t.wrapping_sub((*es).start_time) < FORMAT_TIME_LIMIT as uint64_t {
        return 1 as ::core::ffi::c_int;
    }
    t = t.wrapping_sub((*es).start_time);
    format_log(es, b"format_check_time\0".as_ptr() as *const ::core::ffi::c_char, |message| {
        write!(message, "reached time limit ({t})")
    });
    return 0 as ::core::ffi::c_int;
}
unsafe extern "C" fn format_unescape(
    mut es: *mut format_expand_state,
    mut s: *const ::core::ffi::c_char,
    mut n: size_t,
) -> *mut ::core::ffi::c_char {
    let mut end: *const ::core::ffi::c_char = s.offset(n as isize);
    let mut out: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut cp: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut brackets: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut check: u_int = 0 as u_int;
    out = xmalloc(n.wrapping_add(1 as size_t)) as *mut ::core::ffi::c_char;
    cp = out;
    while s != end {
        if format_check_time(es, &raw mut check) == 0 {
            free(out as *mut ::core::ffi::c_void);
            return xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
        }
        if *s as ::core::ffi::c_int == '#' as ::core::ffi::c_int
            && s.offset(1 as ::core::ffi::c_int as isize) != end
            && *s.offset(1isize) as ::core::ffi::c_int == '{' as ::core::ffi::c_int
        {
            brackets += 1;
        }
        if brackets == 0 as ::core::ffi::c_int
            && *s as ::core::ffi::c_int == '#' as ::core::ffi::c_int
            && s.offset(1 as ::core::ffi::c_int as isize) != end
            && !(strchr(
                b",#{}:\0".as_ptr() as *const ::core::ffi::c_char,
                *s.offset(1isize) as ::core::ffi::c_int,
            ) as *const ::core::ffi::c_char)
                .is_null()
        {
            s = s.offset(1);
            let c2rust_fresh21 = cp;
            cp = cp.offset(1);
            *c2rust_fresh21 = *s;
        } else {
            if *s as ::core::ffi::c_int == '}' as ::core::ffi::c_int {
                brackets -= 1;
            }
            let c2rust_fresh22 = cp;
            cp = cp.offset(1);
            *c2rust_fresh22 = *s;
        }
        s = s.offset(1);
    }
    *cp = '\0' as ::core::ffi::c_char;
    return out;
}
unsafe extern "C" fn format_strip(
    mut es: *mut format_expand_state,
    mut s: *const ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let mut out: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut cp: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut brackets: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut check: u_int = 0 as u_int;
    out = xmalloc(strlen(s).wrapping_add(1 as size_t)) as *mut ::core::ffi::c_char;
    cp = out;
    while *s as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
        if format_check_time(es, &raw mut check) == 0 {
            free(out as *mut ::core::ffi::c_void);
            return xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
        }
        if *s as ::core::ffi::c_int == '#' as ::core::ffi::c_int
            && *s.offset(1isize) as ::core::ffi::c_int == '{' as ::core::ffi::c_int
        {
            brackets += 1;
        }
        if *s as ::core::ffi::c_int == '#' as ::core::ffi::c_int
            && !(strchr(
                b",#{}:\0".as_ptr() as *const ::core::ffi::c_char,
                *s.offset(1isize) as ::core::ffi::c_int,
            ) as *const ::core::ffi::c_char)
                .is_null()
        {
            if brackets != 0 as ::core::ffi::c_int {
                let c2rust_fresh23 = cp;
                cp = cp.offset(1);
                *c2rust_fresh23 = *s;
            }
        } else {
            if *s as ::core::ffi::c_int == '}' as ::core::ffi::c_int {
                brackets -= 1;
            }
            let c2rust_fresh24 = cp;
            cp = cp.offset(1);
            *c2rust_fresh24 = *s;
        }
        s = s.offset(1);
    }
    *cp = '\0' as ::core::ffi::c_char;
    return out;
}
unsafe extern "C" fn format_skip1(
    mut es: *mut format_expand_state,
    mut s: *const ::core::ffi::c_char,
    mut end: *const ::core::ffi::c_char,
) -> *const ::core::ffi::c_char {
    let mut brackets: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut check: u_int = 0 as u_int;
    while *s as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
        if !es.is_null() && format_check_time(es, &raw mut check) == 0 {
            return ::core::ptr::null::<::core::ffi::c_char>();
        }
        if *s as ::core::ffi::c_int == '#' as ::core::ffi::c_int
            && *s.offset(1isize) as ::core::ffi::c_int == '{' as ::core::ffi::c_int
        {
            brackets += 1;
        }
        if *s as ::core::ffi::c_int == '#' as ::core::ffi::c_int
            && *s.offset(1isize) as ::core::ffi::c_int != '\0' as ::core::ffi::c_int
            && !(strchr(
                b",#{}:\0".as_ptr() as *const ::core::ffi::c_char,
                *s.offset(1isize) as ::core::ffi::c_int,
            ) as *const ::core::ffi::c_char)
                .is_null()
        {
            s = s.offset(1);
        } else {
            if *s as ::core::ffi::c_int == '}' as ::core::ffi::c_int {
                brackets -= 1;
            }
            if !(strchr(end, *s as ::core::ffi::c_int) as *const ::core::ffi::c_char).is_null()
                && brackets == 0 as ::core::ffi::c_int
            {
                break;
            }
        }
        s = s.offset(1);
    }
    if *s as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
        return ::core::ptr::null::<::core::ffi::c_char>();
    }
    return s;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn format_skip(
    mut s: *const ::core::ffi::c_char,
    mut end: *const ::core::ffi::c_char,
) -> *const ::core::ffi::c_char {
    return format_skip1(::core::ptr::null_mut::<format_expand_state>(), s, end);
}
unsafe extern "C" fn format_choose(
    mut es: *mut format_expand_state,
    mut s: *const ::core::ffi::c_char,
    mut left: *mut *mut ::core::ffi::c_char,
    mut right: *mut *mut ::core::ffi::c_char,
    mut expand: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let mut cp: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut left0: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut right0: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    cp = format_skip1(es, s, b",\0".as_ptr() as *const ::core::ffi::c_char);
    if cp.is_null() {
        return -1 as ::core::ffi::c_int;
    }
    left0 = xstrndup(s, cp.offset_from(s) as size_t);
    right0 = xstrdup(cp.offset(1 as ::core::ffi::c_int as isize));
    if expand != 0 {
        *left = format_expand1(es, left0);
        free(left0 as *mut ::core::ffi::c_void);
        *right = format_expand1(es, right0);
        free(right0 as *mut ::core::ffi::c_void);
    } else {
        *left = left0;
        *right = right0;
    }
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn format_true(mut s: *const ::core::ffi::c_char) -> ::core::ffi::c_int {
    if !s.is_null()
        && *s as ::core::ffi::c_int != '\0' as ::core::ffi::c_int
        && (*s.offset(0isize) as ::core::ffi::c_int != '0' as ::core::ffi::c_int
            || *s.offset(1isize) as ::core::ffi::c_int != '\0' as ::core::ffi::c_int)
    {
        return 1 as ::core::ffi::c_int;
    }
    return 0 as ::core::ffi::c_int;
}
unsafe extern "C" fn format_is_end(mut c: ::core::ffi::c_char) -> ::core::ffi::c_int {
    return (c as ::core::ffi::c_int == ';' as ::core::ffi::c_int
        || c as ::core::ffi::c_int == ':' as ::core::ffi::c_int) as ::core::ffi::c_int;
}
unsafe extern "C" fn format_add_modifier(
    mut list: *mut *mut format_modifier,
    mut count: *mut u_int,
    mut c: *const ::core::ffi::c_char,
    mut n: size_t,
    mut argv: *mut *mut ::core::ffi::c_char,
    mut argc: ::core::ffi::c_int,
) {
    let mut fm: *mut format_modifier = ::core::ptr::null_mut::<format_modifier>();
    *list = xreallocarray(
        *list as *mut ::core::ffi::c_void,
        (*count).wrapping_add(1 as u_int) as size_t,
        ::core::mem::size_of::<format_modifier>(),
    ) as *mut format_modifier;
    let c2rust_fresh26 = *count;
    *count = (*count).wrapping_add(1);
    fm = (*list).offset(c2rust_fresh26 as isize);
    memcpy(
        &raw mut (*fm).modifier as *mut ::core::ffi::c_char as *mut ::core::ffi::c_void,
        c as *const ::core::ffi::c_void,
        n,
    );
    (*fm).modifier[n] = '\0' as ::core::ffi::c_char;
    (*fm).size = n as u_int;
    (*fm).argv = argv;
    (*fm).argc = argc;
}
unsafe extern "C" fn format_free_modifiers(mut list: *mut format_modifier, mut count: u_int) {
    let mut i: u_int = 0;
    i = 0 as u_int;
    while i < count {
        cmd_free_argv((*list.offset(i as isize)).argc, (*list.offset(i as isize)).argv);
        i = i.wrapping_add(1);
    }
    free(list as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn format_build_modifiers(
    mut es: *mut format_expand_state,
    mut s: *mut *const ::core::ffi::c_char,
    mut count: *mut u_int,
) -> *mut format_modifier {
    let mut cp: *const ::core::ffi::c_char = *s;
    let mut end: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut list: *mut format_modifier = ::core::ptr::null_mut::<format_modifier>();
    let mut c: ::core::ffi::c_char = 0;
    let mut last: [::core::ffi::c_char; 4] =
        ::core::mem::transmute::<[u8; 4], [::core::ffi::c_char; 4]>(*b"X;:\0");
    let mut argv: *mut *mut ::core::ffi::c_char = ::core::ptr::null_mut::<*mut ::core::ffi::c_char>();
    let mut value: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut argc: ::core::ffi::c_int = 0;
    *count = 0 as u_int;
    while *cp as ::core::ffi::c_int != '\0' as ::core::ffi::c_int
        && *cp as ::core::ffi::c_int != ':' as ::core::ffi::c_int
    {
        if *cp as ::core::ffi::c_int == ';' as ::core::ffi::c_int {
            cp = cp.offset(1);
        }
        if *cp as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
            break;
        }
        if !(strchr(
            b"labdnwETSWPOVL!<>A\0".as_ptr() as *const ::core::ffi::c_char,
            *cp.offset(0isize) as ::core::ffi::c_int,
        ) as *const ::core::ffi::c_char)
            .is_null()
            && format_is_end(*cp.offset(1isize)) != 0
        {
            format_add_modifier(
                &raw mut list,
                count,
                cp,
                1 as size_t,
                ::core::ptr::null_mut::<*mut ::core::ffi::c_char>(),
                0 as ::core::ffi::c_int,
            );
            cp = cp.offset(1);
        } else if (memcmp(
            b"||\0".as_ptr() as *const ::core::ffi::c_char as *const ::core::ffi::c_void,
            cp as *const ::core::ffi::c_void,
            2 as size_t,
        ) == 0 as ::core::ffi::c_int
            || memcmp(
                b"&&\0".as_ptr() as *const ::core::ffi::c_char as *const ::core::ffi::c_void,
                cp as *const ::core::ffi::c_void,
                2 as size_t,
            ) == 0 as ::core::ffi::c_int
            || memcmp(
                b"!!\0".as_ptr() as *const ::core::ffi::c_char as *const ::core::ffi::c_void,
                cp as *const ::core::ffi::c_void,
                2 as size_t,
            ) == 0 as ::core::ffi::c_int
            || memcmp(
                b"!=\0".as_ptr() as *const ::core::ffi::c_char as *const ::core::ffi::c_void,
                cp as *const ::core::ffi::c_void,
                2 as size_t,
            ) == 0 as ::core::ffi::c_int
            || memcmp(
                b"==\0".as_ptr() as *const ::core::ffi::c_char as *const ::core::ffi::c_void,
                cp as *const ::core::ffi::c_void,
                2 as size_t,
            ) == 0 as ::core::ffi::c_int
            || memcmp(
                b"<=\0".as_ptr() as *const ::core::ffi::c_char as *const ::core::ffi::c_void,
                cp as *const ::core::ffi::c_void,
                2 as size_t,
            ) == 0 as ::core::ffi::c_int
            || memcmp(
                b">=\0".as_ptr() as *const ::core::ffi::c_char as *const ::core::ffi::c_void,
                cp as *const ::core::ffi::c_void,
                2 as size_t,
            ) == 0 as ::core::ffi::c_int)
            && format_is_end(*cp.offset(2isize)) != 0
        {
            format_add_modifier(
                &raw mut list,
                count,
                cp,
                2 as size_t,
                ::core::ptr::null_mut::<*mut ::core::ffi::c_char>(),
                0 as ::core::ffi::c_int,
            );
            cp = cp.offset(2 as ::core::ffi::c_int as isize);
        } else {
            if (strchr(
                b"ImCLNPSOVst=pReqWcA\0".as_ptr() as *const ::core::ffi::c_char,
                *cp.offset(0isize) as ::core::ffi::c_int,
            ) as *const ::core::ffi::c_char)
                .is_null()
            {
                break;
            }
            c = *cp.offset(0isize);
            if format_is_end(*cp.offset(1isize)) != 0 {
                format_add_modifier(
                    &raw mut list,
                    count,
                    cp,
                    1 as size_t,
                    ::core::ptr::null_mut::<*mut ::core::ffi::c_char>(),
                    0 as ::core::ffi::c_int,
                );
                cp = cp.offset(1);
            } else {
                argv = ::core::ptr::null_mut::<*mut ::core::ffi::c_char>();
                argc = 0 as ::core::ffi::c_int;
                if *(*__ctype_b_loc()).offset(*cp.offset(1isize) as u_char as ::core::ffi::c_int as isize)
                    as ::core::ffi::c_int
                    & C2Rust_Unnamed::_ISpunct.0 as ::core::ffi::c_int as ::core::ffi::c_ushort
                        as ::core::ffi::c_int
                    == 0
                    || *cp.offset(1isize) as ::core::ffi::c_int == '-' as ::core::ffi::c_int
                {
                    end = format_skip1(
                        es,
                        cp.offset(1 as ::core::ffi::c_int as isize),
                        b":;\0".as_ptr() as *const ::core::ffi::c_char,
                    );
                    if end.is_null() {
                        break;
                    }
                    argv = xcalloc(1 as size_t, ::core::mem::size_of::<*mut ::core::ffi::c_char>())
                        as *mut *mut ::core::ffi::c_char;
                    value = format_unescape(
                        es,
                        cp.offset(1 as ::core::ffi::c_int as isize),
                        end.offset_from(cp.offset(1 as ::core::ffi::c_int as isize)) as size_t,
                    );
                    *argv.offset(0isize) = format_expand1(es, value);
                    free(value as *mut ::core::ffi::c_void);
                    argc = 1 as ::core::ffi::c_int;
                    format_add_modifier(&raw mut list, count, &raw mut c, 1 as size_t, argv, argc);
                    cp = end;
                } else {
                    last[0usize] = *cp.offset(1isize);
                    cp = cp.offset(1);
                    loop {
                        if *cp.offset(0isize) as ::core::ffi::c_int == last[0usize] as ::core::ffi::c_int
                            && format_is_end(*cp.offset(1isize)) != 0
                        {
                            cp = cp.offset(1);
                            break;
                        } else {
                            end = format_skip1(
                                es,
                                cp.offset(1 as ::core::ffi::c_int as isize),
                                &raw mut last as *mut ::core::ffi::c_char,
                            );
                            if end.is_null() {
                                break;
                            }
                            cp = cp.offset(1);
                            argv = xreallocarray(
                                argv as *mut ::core::ffi::c_void,
                                (argc + 1 as ::core::ffi::c_int) as size_t,
                                ::core::mem::size_of::<*mut ::core::ffi::c_char>(),
                            ) as *mut *mut ::core::ffi::c_char;
                            value = format_unescape(es, cp, end.offset_from(cp) as size_t);
                            let c2rust_fresh25 = argc;
                            argc += 1;
                            *argv.offset(c2rust_fresh25 as isize) = format_expand1(es, value);
                            free(value as *mut ::core::ffi::c_void);
                            cp = end;
                            if format_is_end(*cp.offset(0isize)) != 0 {
                                break;
                            }
                        }
                    }
                    format_add_modifier(&raw mut list, count, &raw mut c, 1 as size_t, argv, argc);
                }
            }
        }
    }
    if *cp as ::core::ffi::c_int != ':' as ::core::ffi::c_int {
        format_free_modifiers(list, *count);
        *count = 0 as u_int;
        return ::core::ptr::null_mut::<format_modifier>();
    }
    *s = cp.offset(1 as ::core::ffi::c_int as isize);
    return list;
}
unsafe extern "C" fn format_match_fuzzy(
    mut pattern: *const ::core::ffi::c_char,
    mut text: *const ::core::ffi::c_char,
    mut positions: ::core::ffi::c_int,
) -> *mut ::core::ffi::c_char {
    let mut buffer = Vec::new();
    let mut bs: *mut bitstr_t = ::core::ptr::null_mut::<bitstr_t>();
    let mut i: u_int = 0;
    let mut width: u_int = 0;
    width = format_width(text);
    if width == 0 as u_int {
        width = 1 as u_int;
    }
    bs = fuzzy_match(pattern, text, width, ::core::ptr::null_mut::<u_int>());
    if bs.is_null() {
        return xstrdup(if positions != 0 {
            b"\0".as_ptr() as *const ::core::ffi::c_char
        } else {
            b"0\0".as_ptr() as *const ::core::ffi::c_char
        });
    }
    if positions == 0 {
        free(bs as *mut ::core::ffi::c_void);
        return xstrdup(b"1\0".as_ptr() as *const ::core::ffi::c_char);
    }
    i = 0 as u_int;
    while i < width {
        if *bs.offset((i >> 3 as ::core::ffi::c_int) as isize) as ::core::ffi::c_int
            & (1 as ::core::ffi::c_int) << (i & 0x7 as u_int)
            != 0
        {
            if !buffer.is_empty() {
                buffer.push(b',');
            }
            append_decimal(&mut buffer, i);
        }
        i = i.wrapping_add(1);
    }
    free(bs as *mut ::core::ffi::c_void);
    return format_bytes(&buffer);
}
unsafe extern "C" fn format_match(
    mut fm: *mut format_modifier,
    mut pattern: *const ::core::ffi::c_char,
    mut text: *const ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let mut s: *const ::core::ffi::c_char = b"\0".as_ptr() as *const ::core::ffi::c_char;
    let mut r: regex_t = regex_t {
        buffer: ::core::ptr::null_mut::<re_dfa_t>(),
        allocated: 0,
        used: 0,
        syntax: 0,
        fastmap: ::core::ptr::null_mut::<::core::ffi::c_char>(),
        translate: ::core::ptr::null_mut::<::core::ffi::c_uchar>(),
        re_nsub: 0,
        can_be_null_regs_allocated_fastmap_accurate_no_sub_not_bol_not_eol_newline_anchor: [0; 1],
        c2rust_padding: [0; 7],
    };
    let mut flags: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    if (*fm).argc >= 1 as ::core::ffi::c_int {
        s = *(*fm)
            .argv
            .offset(0isize);
    }
    if !(strchr(s, 'p' as ::core::ffi::c_int) as *const ::core::ffi::c_char).is_null() {
        return format_match_fuzzy(pattern, text, 1 as ::core::ffi::c_int);
    }
    if !(strchr(s, 'z' as ::core::ffi::c_int) as *const ::core::ffi::c_char).is_null() {
        return format_match_fuzzy(pattern, text, 0 as ::core::ffi::c_int);
    }
    if (strchr(s, 'r' as ::core::ffi::c_int) as *const ::core::ffi::c_char).is_null() {
        if !(strchr(s, 'i' as ::core::ffi::c_int) as *const ::core::ffi::c_char).is_null() {
            flags |= FNM_CASEFOLD;
        }
        if fnmatch(pattern, text, flags) != 0 as ::core::ffi::c_int {
            return xstrdup(b"0\0".as_ptr() as *const ::core::ffi::c_char);
        }
    } else {
        flags = REG_EXTENDED | REG_NOSUB;
        if !(strchr(s, 'i' as ::core::ffi::c_int) as *const ::core::ffi::c_char).is_null() {
            flags |= REG_ICASE;
        }
        if regcomp(&raw mut r, pattern, flags) != 0 as ::core::ffi::c_int {
            return xstrdup(b"0\0".as_ptr() as *const ::core::ffi::c_char);
        }
        if regexec(&raw mut r, text, 0 as size_t, ::core::ptr::null_mut::<regmatch_t>(), 0 as ::core::ffi::c_int)
            != 0 as ::core::ffi::c_int
        {
            regfree(&raw mut r);
            return xstrdup(b"0\0".as_ptr() as *const ::core::ffi::c_char);
        }
        regfree(&raw mut r);
    }
    return xstrdup(b"1\0".as_ptr() as *const ::core::ffi::c_char);
}
unsafe extern "C" fn format_sub(
    mut fm: *mut format_modifier,
    mut text: *const ::core::ffi::c_char,
    mut pattern: *const ::core::ffi::c_char,
    mut with: *const ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let mut value: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut flags: ::core::ffi::c_int = REG_EXTENDED;
    if (*fm).argc >= 3 as ::core::ffi::c_int
        && !strchr(
            *(*fm)
                .argv
                .offset(2isize),
            'i' as ::core::ffi::c_int,
        )
        .is_null()
    {
        flags |= REG_ICASE;
    }
    value = regsub(pattern, with, text, flags);
    if value.is_null() {
        return xstrdup(text);
    }
    return value;
}
unsafe extern "C" fn format_search(
    mut fm: *mut format_modifier,
    mut wp: *mut window_pane,
    mut s: *const ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let mut ignore: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut regex: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut value: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    if (*fm).argc >= 1 as ::core::ffi::c_int {
        if !strchr(
            *(*fm)
                .argv
                .offset(0isize),
            'i' as ::core::ffi::c_int,
        )
        .is_null()
        {
            ignore = 1 as ::core::ffi::c_int;
        }
        if !strchr(
            *(*fm)
                .argv
                .offset(0isize),
            'r' as ::core::ffi::c_int,
        )
        .is_null()
        {
            regex = 1 as ::core::ffi::c_int;
        }
    }
    xasprintf(
        &raw mut value,
        b"%u\0".as_ptr() as *const ::core::ffi::c_char,
        window_pane_search(wp, s, regex, ignore),
    );
    return value;
}
unsafe extern "C" fn format_bool_op_1(
    mut es: *mut format_expand_state,
    mut fmt: *const ::core::ffi::c_char,
    mut not: ::core::ffi::c_int,
) -> *mut ::core::ffi::c_char {
    let mut result: ::core::ffi::c_int = 0;
    let mut expanded: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    expanded = format_expand1(es, fmt);
    result = format_true(expanded);
    if not != 0 {
        result = (result == 0) as ::core::ffi::c_int;
    }
    free(expanded as *mut ::core::ffi::c_void);
    return xstrdup(if result != 0 {
        b"1\0".as_ptr() as *const ::core::ffi::c_char
    } else {
        b"0\0".as_ptr() as *const ::core::ffi::c_char
    });
}
unsafe extern "C" fn format_bool_op_n(
    mut es: *mut format_expand_state,
    mut fmt: *const ::core::ffi::c_char,
    mut and: ::core::ffi::c_int,
) -> *mut ::core::ffi::c_char {
    let mut result: ::core::ffi::c_int = 0;
    let mut cp1: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut cp2: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut raw: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut expanded: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    result = if and != 0 {
        1 as ::core::ffi::c_int
    } else {
        0 as ::core::ffi::c_int
    };
    cp1 = fmt;
    while if and != 0 {
        result
    } else {
        (result == 0) as ::core::ffi::c_int
    } != 0
    {
        cp2 = format_skip1(es, cp1, b",\0".as_ptr() as *const ::core::ffi::c_char);
        if cp2.is_null() {
            raw = xstrdup(cp1);
        } else {
            raw = xstrndup(cp1, cp2.offset_from(cp1) as size_t);
        }
        expanded = format_expand1(es, raw);
        free(raw as *mut ::core::ffi::c_void);
        format_log(es, b"format_bool_op_n\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            message.bytes(b"operator ");
            message.c_str(if and != 0 {
                b"&&\0".as_ptr() as *const ::core::ffi::c_char
            } else {
                b"||\0".as_ptr() as *const ::core::ffi::c_char
            });
            message.bytes(b" has operand: ");
            message.c_str(expanded);
        });
        if and != 0 {
            result = (result != 0 && format_true(expanded) != 0) as ::core::ffi::c_int;
        } else {
            result = (result != 0 || format_true(expanded) != 0) as ::core::ffi::c_int;
        }
        free(expanded as *mut ::core::ffi::c_void);
        if cp2.is_null() {
            break;
        }
        cp1 = cp2.offset(1 as ::core::ffi::c_int as isize);
    }
    return xstrdup(if result != 0 {
        b"1\0".as_ptr() as *const ::core::ffi::c_char
    } else {
        b"0\0".as_ptr() as *const ::core::ffi::c_char
    });
}
unsafe extern "C" fn format_session_name(
    mut es: *mut format_expand_state,
    mut fmt: *const ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let mut name: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    name = format_expand1(es, fmt);
    s = sessions_first();
    while !s.is_null() {
        if strcmp((*s).name, name) == 0 as ::core::ffi::c_int {
            free(name as *mut ::core::ffi::c_void);
            return xstrdup(b"1\0".as_ptr() as *const ::core::ffi::c_char);
        }
        s = sessions_next(s);
    }
    free(name as *mut ::core::ffi::c_void);
    return xstrdup(b"0\0".as_ptr() as *const ::core::ffi::c_char);
}
unsafe extern "C" fn format_loop_sessions(
    mut es: *mut format_expand_state,
    mut fmt: *const ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let mut sc: *mut sort_criteria = &raw mut sort_crit;
    let mut ft: *mut format_tree = (*es).ft;
    let mut c: *mut client = (*ft).client;
    let mut item: *mut cmdq_item = (*ft).item;
    let mut nft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut next: format_expand_state = format_expand_state {
        ft: ::core::ptr::null_mut::<format_tree>(),
        r#loop: 0,
        start_time: 0,
        flags: 0,
        time: 0,
        tm: tm {
            tm_sec: 0,
            tm_min: 0,
            tm_hour: 0,
            tm_mday: 0,
            tm_mon: 0,
            tm_year: 0,
            tm_wday: 0,
            tm_yday: 0,
            tm_isdst: 0,
            tm_gmtoff: 0,
            tm_zone: ::core::ptr::null::<::core::ffi::c_char>(),
        },
    };
    let mut all: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut active: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut r#use: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut expanded: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut buffer = Vec::new();
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    let mut l: *mut *mut session = ::core::ptr::null_mut::<*mut session>();
    let mut i: ::core::ffi::c_int = 0;
    let mut n: ::core::ffi::c_int = 0;
    if format_choose(es, fmt, &raw mut all, &raw mut active, 0 as ::core::ffi::c_int) != 0 as ::core::ffi::c_int
    {
        all = xstrdup(fmt);
        active = ::core::ptr::null_mut::<::core::ffi::c_char>();
    }
    l = sort_get_sessions(&raw mut n as *mut u_int, sc);
    i = 0 as ::core::ffi::c_int;
    while i < n {
        s = *l.offset(i as isize);
        format_log(es, b"format_loop_sessions\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            write!(
                message,
                "session loop: ${}",
                (*s).id
                    .get()
            )
        });
        if !active.is_null()
            && !(*ft)
                .c
                .is_null()
            && !(*(*ft).c)
                .session
                .is_null()
            && (*s).id == (*(*(*ft).c).session).id
        {
            r#use = active;
        } else {
            r#use = all;
        }
        nft = format_create_child(ft, c, item, FORMAT_NONE, (*ft).flags);
        format_add(nft, b"loop_index\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            write!(message, "{i}")
        });
        format_add(nft, b"loop_last_flag\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            write!(message, "{}", (i == n - 1 as ::core::ffi::c_int) as ::core::ffi::c_int)
        });
        format_defaults(
            nft,
            (*ft).c,
            s,
            ::core::ptr::null_mut::<winlink>(),
            ::core::ptr::null_mut::<window_pane>(),
        );
        format_copy_state(&raw mut next, es, 0 as ::core::ffi::c_int);
        next.ft = nft;
        expanded = format_expand1(&raw mut next, r#use);
        format_free(next.ft);
        append_c_string_bytes(&mut buffer, expanded);
        free(expanded as *mut ::core::ffi::c_void);
        i += 1;
    }
    free(active as *mut ::core::ffi::c_void);
    free(all as *mut ::core::ffi::c_void);
    return format_bytes(&buffer);
}
unsafe extern "C" fn format_window_name(
    mut es: *mut format_expand_state,
    mut fmt: *const ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let mut ft: *mut format_tree = (*es).ft;
    let mut name: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    if (*ft)
        .s
        .is_null()
    {
        format_log(es, b"format_window_name\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            message.bytes(b"window name but no session")
        });
        return ::core::ptr::null_mut::<::core::ffi::c_char>();
    }
    name = format_expand1(es, fmt);
    wl = winlinks_first(&raw mut (*(*ft).s).windows);
    while !wl.is_null() {
        if strcmp((*(*wl).window).name, name) == 0 as ::core::ffi::c_int {
            free(name as *mut ::core::ffi::c_void);
            return xstrdup(b"1\0".as_ptr() as *const ::core::ffi::c_char);
        }
        wl = winlinks_next(wl);
    }
    free(name as *mut ::core::ffi::c_void);
    return xstrdup(b"0\0".as_ptr() as *const ::core::ffi::c_char);
}
unsafe extern "C" fn format_add_window_neighbour(
    mut nft: *mut format_tree,
    mut wl: *mut winlink,
    mut s: *mut session,
    mut prefix: *const ::core::ffi::c_char,
) {
    let mut o: *mut OptionEntry = ::core::ptr::null_mut::<OptionEntry>();
    let mut oname: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut key: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut prefixed: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    xasprintf(&raw mut key, b"%s_window_index\0".as_ptr() as *const ::core::ffi::c_char, prefix);
    format_add(nft, key, |message| write!(message, "{}", (*wl).idx as u32));
    free(key as *mut ::core::ffi::c_void);
    xasprintf(&raw mut key, b"%s_window_active\0".as_ptr() as *const ::core::ffi::c_char, prefix);
    format_add(nft, key, |message| write!(message, "{}", (wl == (*s).curw) as ::core::ffi::c_int));
    free(key as *mut ::core::ffi::c_void);
    o = options_first((*(*wl).window).options);
    while !o.is_null() {
        oname = options_name(o);
        if *oname as ::core::ffi::c_int == '@' as ::core::ffi::c_int {
            xasprintf(&raw mut prefixed, b"%s_%s\0".as_ptr() as *const ::core::ffi::c_char, prefix, oname);
            let oval = options_to_string(o, ::core::ptr::null::<::core::ffi::c_char>(), 1 as ::core::ffi::c_int);
            format_add(nft, prefixed, |message| message.bytes(oval.as_bytes()));
            free(prefixed as *mut ::core::ffi::c_void);
        }
        o = options_next(o);
    }
}
unsafe extern "C" fn format_loop_windows(
    mut es: *mut format_expand_state,
    mut fmt: *const ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let mut sc: *mut sort_criteria = &raw mut sort_crit;
    let mut ft: *mut format_tree = (*es).ft;
    let mut c: *mut client = (*ft).client;
    let mut s: *mut session = (*ft).s;
    let mut item: *mut cmdq_item = (*ft).item;
    let mut nft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut next: format_expand_state = format_expand_state {
        ft: ::core::ptr::null_mut::<format_tree>(),
        r#loop: 0,
        start_time: 0,
        flags: 0,
        time: 0,
        tm: tm {
            tm_sec: 0,
            tm_min: 0,
            tm_hour: 0,
            tm_mday: 0,
            tm_mon: 0,
            tm_year: 0,
            tm_wday: 0,
            tm_yday: 0,
            tm_isdst: 0,
            tm_gmtoff: 0,
            tm_zone: ::core::ptr::null::<::core::ffi::c_char>(),
        },
    };
    let mut all: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut active: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut r#use: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut expanded: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut buffer = Vec::new();
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut l: *mut *mut winlink = ::core::ptr::null_mut::<*mut winlink>();
    let mut w: *mut window = ::core::ptr::null_mut::<window>();
    let mut i: ::core::ffi::c_int = 0;
    let mut n: ::core::ffi::c_int = 0;
    if s.is_null() {
        format_log(es, b"format_loop_windows\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            message.bytes(b"window loop but no session")
        });
        return ::core::ptr::null_mut::<::core::ffi::c_char>();
    }
    if format_choose(es, fmt, &raw mut all, &raw mut active, 0 as ::core::ffi::c_int) != 0 as ::core::ffi::c_int
    {
        all = xstrdup(fmt);
        active = ::core::ptr::null_mut::<::core::ffi::c_char>();
    }
    l = sort_get_winlinks_session(s, &raw mut n as *mut u_int, sc);
    i = 0 as ::core::ffi::c_int;
    while i < n {
        wl = *l.offset(i as isize);
        w = (*wl).window;
        format_log(es, b"format_loop_windows\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            // `%u` reinterprets the signed window index.
            write!(
                message,
                "window loop: {} @{}",
                (*wl).idx as u32,
                (*w).id
                    .get()
            );
        });
        if !active.is_null() && wl == (*s).curw {
            r#use = active;
        } else {
            r#use = all;
        }
        nft = format_create_child(
            ft,
            c,
            item,
            (FORMAT_WINDOW
                | (*w)
                    .id
                    .get()) as ::core::ffi::c_int,
            (*ft).flags,
        ) as *mut format_tree;
        format_add(nft, b"loop_index\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            write!(message, "{i}")
        });
        format_add(nft, b"loop_last_flag\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            write!(message, "{}", (i == n - 1 as ::core::ffi::c_int) as ::core::ffi::c_int)
        });
        if i > 0 as ::core::ffi::c_int && *l.offset((i - 1 as ::core::ffi::c_int) as isize) == (*s).curw {
            format_add(nft, b"window_after_active\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                message.bytes(b"1")
            });
        } else {
            format_add(nft, b"window_after_active\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                message.bytes(b"0")
            });
        }
        if (i + 1 as ::core::ffi::c_int) < n && *l.offset((i + 1 as ::core::ffi::c_int) as isize) == (*s).curw {
            format_add(nft, b"window_before_active\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                message.bytes(b"1")
            });
        } else {
            format_add(nft, b"window_before_active\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                message.bytes(b"0")
            });
        }
        if (i + 1 as ::core::ffi::c_int) < n {
            format_add_window_neighbour(
                nft,
                *l.offset((i + 1 as ::core::ffi::c_int) as isize),
                s,
                b"next\0".as_ptr() as *const ::core::ffi::c_char,
            );
        }
        if i > 0 as ::core::ffi::c_int {
            format_add_window_neighbour(
                nft,
                *l.offset((i - 1 as ::core::ffi::c_int) as isize),
                s,
                b"prev\0".as_ptr() as *const ::core::ffi::c_char,
            );
        }
        format_defaults(nft, (*ft).c, s, wl, ::core::ptr::null_mut::<window_pane>());
        format_copy_state(&raw mut next, es, 0 as ::core::ffi::c_int);
        next.ft = nft;
        expanded = format_expand1(&raw mut next, r#use);
        format_free(nft);
        append_c_string_bytes(&mut buffer, expanded);
        free(expanded as *mut ::core::ffi::c_void);
        i += 1;
    }
    free(active as *mut ::core::ffi::c_void);
    free(all as *mut ::core::ffi::c_void);
    return format_bytes(&buffer);
}
unsafe extern "C" fn format_loop_panes(
    mut es: *mut format_expand_state,
    mut fmt: *const ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let mut sc: *mut sort_criteria = &raw mut sort_crit;
    let mut ft: *mut format_tree = (*es).ft;
    let mut c: *mut client = (*ft).client;
    let mut item: *mut cmdq_item = (*ft).item;
    let mut nft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut next: format_expand_state = format_expand_state {
        ft: ::core::ptr::null_mut::<format_tree>(),
        r#loop: 0,
        start_time: 0,
        flags: 0,
        time: 0,
        tm: tm {
            tm_sec: 0,
            tm_min: 0,
            tm_hour: 0,
            tm_mday: 0,
            tm_mon: 0,
            tm_year: 0,
            tm_wday: 0,
            tm_yday: 0,
            tm_isdst: 0,
            tm_gmtoff: 0,
            tm_zone: ::core::ptr::null::<::core::ffi::c_char>(),
        },
    };
    let mut all: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut active: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut r#use: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut expanded: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut buffer = Vec::new();
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut l: *mut *mut window_pane = ::core::ptr::null_mut::<*mut window_pane>();
    let mut i: ::core::ffi::c_int = 0;
    let mut n: ::core::ffi::c_int = 0;
    if (*ft)
        .w
        .is_null()
    {
        format_log(es, b"format_loop_panes\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            message.bytes(b"pane loop but no window")
        });
        return ::core::ptr::null_mut::<::core::ffi::c_char>();
    }
    if format_choose(es, fmt, &raw mut all, &raw mut active, 0 as ::core::ffi::c_int) != 0 as ::core::ffi::c_int
    {
        all = xstrdup(fmt);
        active = ::core::ptr::null_mut::<::core::ffi::c_char>();
    }
    l = sort_get_panes_window((*ft).w, &raw mut n as *mut u_int, sc);
    i = 0 as ::core::ffi::c_int;
    while i < n {
        wp = *l.offset(i as isize);
        format_log(es, b"format_loop_panes\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            write!(
                message,
                "pane loop: %{}",
                (*wp)
                    .id
                    .get()
            )
        });
        if !active.is_null() && wp == (*(*ft).w).active {
            r#use = active;
        } else {
            r#use = all;
        }
        nft = format_create_child(
            ft,
            c,
            item,
            (FORMAT_PANE
                | (*wp)
                    .id
                    .get()) as ::core::ffi::c_int,
            (*ft).flags,
        ) as *mut format_tree;
        format_add(nft, b"loop_index\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            write!(message, "{i}")
        });
        format_add(nft, b"loop_last_flag\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            write!(message, "{}", (i == n - 1 as ::core::ffi::c_int) as ::core::ffi::c_int)
        });
        format_defaults(nft, (*ft).c, (*ft).s, (*ft).wl, wp);
        format_copy_state(&raw mut next, es, 0 as ::core::ffi::c_int);
        next.ft = nft;
        expanded = format_expand1(&raw mut next, r#use);
        format_free(nft);
        append_c_string_bytes(&mut buffer, expanded);
        free(expanded as *mut ::core::ffi::c_void);
        i += 1;
    }
    free(active as *mut ::core::ffi::c_void);
    free(all as *mut ::core::ffi::c_void);
    return format_bytes(&buffer);
}
unsafe extern "C" fn format_loop_add_option(
    mut es: *mut format_expand_state,
    mut fmt: *const ::core::ffi::c_char,
    buffer: &mut Vec<u8>,
    mut o: *mut OptionEntry,
    mut n: u_int,
    mut i: u_int,
) {
    let mut ft: *mut format_tree = (*es).ft;
    let mut nft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut next: format_expand_state = format_expand_state {
        ft: ::core::ptr::null_mut::<format_tree>(),
        r#loop: 0,
        start_time: 0,
        flags: 0,
        time: 0,
        tm: tm {
            tm_sec: 0,
            tm_min: 0,
            tm_hour: 0,
            tm_mday: 0,
            tm_mon: 0,
            tm_year: 0,
            tm_wday: 0,
            tm_yday: 0,
            tm_isdst: 0,
            tm_gmtoff: 0,
            tm_zone: ::core::ptr::null::<::core::ffi::c_char>(),
        },
    };
    let mut oe: *const OptionDef = options_table_entry(o);
    let mut name: *const ::core::ffi::c_char = options_name(o);
    let mut expanded: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut is_array: ::core::ffi::c_int = options_is_array(o);
    format_log(es, b"format_loop_add_option\0".as_ptr() as *const ::core::ffi::c_char, |message| {
        message.bytes(b"option loop: ");
        message.c_str(name);
    });
    nft = format_create_child(ft, (*ft).client, (*ft).item, FORMAT_NONE, (*ft).flags);
    format_add(nft, b"option_name\0".as_ptr() as *const ::core::ffi::c_char, |message| message.c_str(name));
    let s = options_to_string(o, ::core::ptr::null::<::core::ffi::c_char>(), 0 as ::core::ffi::c_int);
    format_add(nft, b"option_value\0".as_ptr() as *const ::core::ffi::c_char, |message| {
        message.bytes(s.as_bytes())
    });
    format_add(nft, b"option_is_array\0".as_ptr() as *const ::core::ffi::c_char, |message| {
        write!(message, "{is_array}")
    });
    format_add(nft, b"option_array_key\0".as_ptr() as *const ::core::ffi::c_char, |message| message.bytes(b""));
    format_add(nft, b"option_array_index\0".as_ptr() as *const ::core::ffi::c_char, |message| {
        message.bytes(b"")
    });
    format_add(nft, b"option_array_first\0".as_ptr() as *const ::core::ffi::c_char, |message| {
        write!(message, "{is_array}")
    });
    format_add(nft, b"option_array_last\0".as_ptr() as *const ::core::ffi::c_char, |message| {
        write!(message, "{is_array}")
    });
    format_add(nft, b"option_array_count\0".as_ptr() as *const ::core::ffi::c_char, |message| {
        write!(message, "{n}")
    });
    if !oe.is_null()
        && (*oe)
            .flags
            .contains(OptionFlags::HOOK)
    {
        format_add(nft, b"option_is_hook\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            message.bytes(b"1")
        });
    } else {
        format_add(nft, b"option_is_hook\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            message.bytes(b"0")
        });
    }
    format_add(nft, b"option_is_user\0".as_ptr() as *const ::core::ffi::c_char, |message| {
        write!(message, "{}", oe.is_null() as ::core::ffi::c_int)
    });
    if options_next(o).is_null() {
        format_add(nft, b"loop_last_flag\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            message.bytes(b"1")
        });
    } else {
        format_add(nft, b"loop_last_flag\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            message.bytes(b"0")
        });
    }
    format_add(nft, b"loop_index\0".as_ptr() as *const ::core::ffi::c_char, |message| write!(message, "{i}"));
    format_defaults(nft, (*ft).c, (*ft).s, (*ft).wl, (*ft).wp);
    format_copy_state(&raw mut next, es, 0 as ::core::ffi::c_int);
    next.ft = nft;
    expanded = format_expand1(&raw mut next, fmt);
    format_free(nft);
    append_c_string_bytes(buffer, expanded);
    free(expanded as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn format_loop_add_array_item(
    mut es: *mut format_expand_state,
    mut fmt: *const ::core::ffi::c_char,
    buffer: &mut Vec<u8>,
    mut o: *mut OptionEntry,
    mut a: *mut OptionArrayItem,
    mut n: ::core::ffi::c_int,
    mut i: u_int,
) {
    let mut ft: *mut format_tree = (*es).ft;
    let mut nft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut next: format_expand_state = format_expand_state {
        ft: ::core::ptr::null_mut::<format_tree>(),
        r#loop: 0,
        start_time: 0,
        flags: 0,
        time: 0,
        tm: tm {
            tm_sec: 0,
            tm_min: 0,
            tm_hour: 0,
            tm_mday: 0,
            tm_mon: 0,
            tm_year: 0,
            tm_wday: 0,
            tm_yday: 0,
            tm_isdst: 0,
            tm_gmtoff: 0,
            tm_zone: ::core::ptr::null::<::core::ffi::c_char>(),
        },
    };
    let mut oe: *const OptionDef = options_table_entry(o);
    let mut name: *const ::core::ffi::c_char = options_name(o);
    let mut array_key: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut expanded: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    array_key = options_array_item_key(a);
    format_log(es, b"format_loop_add_array_item\0".as_ptr() as *const ::core::ffi::c_char, |message| {
        message.bytes(b"option loop: ");
        message.c_str(name);
        message.bytes(b"[");
        message.c_str(array_key);
        message.bytes(b"]");
    });
    nft = format_create_child(ft, (*ft).client, (*ft).item, FORMAT_NONE, (*ft).flags);
    format_add(nft, b"option_name\0".as_ptr() as *const ::core::ffi::c_char, |message| message.c_str(name));
    let s = options_to_string(o, array_key, 0 as ::core::ffi::c_int);
    format_add(nft, b"option_value\0".as_ptr() as *const ::core::ffi::c_char, |message| {
        message.bytes(s.as_bytes())
    });
    format_add(nft, b"option_is_array\0".as_ptr() as *const ::core::ffi::c_char, |message| message.bytes(b"1"));
    format_add(nft, b"option_array_key\0".as_ptr() as *const ::core::ffi::c_char, |message| {
        message.c_str(array_key)
    });
    format_add(nft, b"option_array_index\0".as_ptr() as *const ::core::ffi::c_char, |message| {
        message.c_str(array_key)
    });
    if std::ptr::addr_eq(a, options_array_first(o)) {
        format_add(nft, b"option_array_first\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            message.bytes(b"1")
        });
    } else {
        format_add(nft, b"option_array_first\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            message.bytes(b"0")
        });
    }
    if options_array_next(a).is_null() {
        format_add(nft, b"option_array_last\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            message.bytes(b"1")
        });
    } else {
        format_add(nft, b"option_array_last\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            message.bytes(b"0")
        });
    }
    format_add(nft, b"option_array_count\0".as_ptr() as *const ::core::ffi::c_char, |message| {
        write!(message, "{}", n as u32)
    });
    if !oe.is_null()
        && (*oe)
            .flags
            .contains(OptionFlags::HOOK)
    {
        format_add(nft, b"option_is_hook\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            message.bytes(b"1")
        });
    } else {
        format_add(nft, b"option_is_hook\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            message.bytes(b"0")
        });
    }
    format_add(nft, b"option_is_user\0".as_ptr() as *const ::core::ffi::c_char, |message| {
        write!(message, "{}", oe.is_null() as ::core::ffi::c_int)
    });
    if options_array_next(a).is_null() && options_next(o).is_null() {
        format_add(nft, b"loop_last_flag\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            message.bytes(b"1")
        });
    } else {
        format_add(nft, b"loop_last_flag\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            message.bytes(b"0")
        });
    }
    format_add(nft, b"loop_index\0".as_ptr() as *const ::core::ffi::c_char, |message| write!(message, "{i}"));
    format_defaults(nft, (*ft).c, (*ft).s, (*ft).wl, (*ft).wp);
    format_copy_state(&raw mut next, es, 0 as ::core::ffi::c_int);
    next.ft = nft;
    expanded = format_expand1(&raw mut next, fmt);
    format_free(nft);
    append_c_string_bytes(buffer, expanded);
    free(expanded as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn format_loop_options(
    mut es: *mut format_expand_state,
    mut fmt: *const ::core::ffi::c_char,
    mut flags: *const ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let mut ft: *mut format_tree = (*es).ft;
    let mut oo: *mut OptionStore = ::core::ptr::null_mut::<OptionStore>();
    let mut o: *mut OptionEntry = ::core::ptr::null_mut::<OptionEntry>();
    let mut a: *mut OptionArrayItem = ::core::ptr::null_mut::<OptionArrayItem>();
    let mut buffer = Vec::new();
    let mut i: u_int = 0 as u_int;
    let mut n: u_int = 0;
    let mut global: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    if flags.is_null() || *flags as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
        flags = b"s\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if !(strchr(flags, 'v' as ::core::ffi::c_int) as *const ::core::ffi::c_char).is_null() {
        oo = global_options;
    } else {
        if !(strchr(flags, 'g' as ::core::ffi::c_int) as *const ::core::ffi::c_char).is_null() {
            global = 1 as ::core::ffi::c_int;
        }
        if !(strchr(flags, 'w' as ::core::ffi::c_int) as *const ::core::ffi::c_char).is_null() {
            if global != 0 {
                oo = global_w_options;
            } else if !(*ft)
                .w
                .is_null()
            {
                oo = (*(*ft).w).options;
            }
        } else if !(strchr(flags, 's' as ::core::ffi::c_int) as *const ::core::ffi::c_char).is_null() {
            if global != 0 {
                oo = global_s_options;
            } else if !(*ft)
                .s
                .is_null()
            {
                oo = (*(*ft).s).options;
            }
        } else if !(strchr(flags, 'p' as ::core::ffi::c_int) as *const ::core::ffi::c_char).is_null() {
            if global == 0 {
                if !(*ft)
                    .wp
                    .is_null()
                {
                    oo = (*(*ft).wp).options;
                }
            }
        } else if global != 0 {
            oo = global_s_options;
        }
    }
    if oo.is_null() {
        return xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
    }
    o = options_first(oo);
    while !o.is_null() {
        n = 0 as u_int;
        if options_is_array(o) != 0 {
            a = options_array_first(o);
            while !a.is_null() {
                n = n.wrapping_add(1);
                a = options_array_next(a);
            }
        }
        if options_is_array(o) == 0 || n == 0 as u_int {
            format_loop_add_option(es, fmt, &mut buffer, o, n, i);
            i = i.wrapping_add(1);
            o = options_next(o);
        } else {
            a = options_array_first(o);
            while !a.is_null() {
                format_loop_add_array_item(es, fmt, &mut buffer, o, a, n as ::core::ffi::c_int, i);
                i = i.wrapping_add(1);
                a = options_array_next(a);
            }
            o = options_next(o);
        }
    }
    return format_bytes(&buffer);
}
unsafe extern "C" fn format_loop_environ(
    mut es: *mut format_expand_state,
    mut fmt: *const ::core::ffi::c_char,
    mut flags: *const ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let mut ft: *mut format_tree = (*es).ft;
    let mut nft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut c: *mut client = (*ft).client;
    let mut item: *mut cmdq_item = (*ft).item;
    let mut next: format_expand_state = format_expand_state {
        ft: ::core::ptr::null_mut::<format_tree>(),
        r#loop: 0,
        start_time: 0,
        flags: 0,
        time: 0,
        tm: tm {
            tm_sec: 0,
            tm_min: 0,
            tm_hour: 0,
            tm_mday: 0,
            tm_mon: 0,
            tm_year: 0,
            tm_wday: 0,
            tm_yday: 0,
            tm_isdst: 0,
            tm_gmtoff: 0,
            tm_zone: ::core::ptr::null::<::core::ffi::c_char>(),
        },
    };
    let mut env: *mut Environment = ::core::ptr::null_mut::<Environment>();
    let mut expanded: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut buffer = Vec::new();
    let mut i: u_int = 0 as u_int;
    if flags.is_null()
        || *flags as ::core::ffi::c_int == '\0' as ::core::ffi::c_int
        || strcmp(flags, b"s\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int
    {
        if !(*ft)
            .s
            .is_null()
        {
            env = (*(*ft).s).environ;
        }
    } else if strcmp(flags, b"g\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int {
        env = global_environ;
    } else if strcmp(flags, b"c\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int {
        if !(*ft)
            .client
            .is_null()
        {
            env = (*(*ft).client).environ;
        }
    }
    if env.is_null() {
        return xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
    }
    let entries = environment::entries(env);
    let entry_count = entries.len();
    for envent in entries {
        format_log(es, b"format_loop_environ\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            message.bytes(b"environment loop: ");
            message.bytes(
                envent
                    .name()
                    .to_bytes(),
            );
        });
        nft = format_create_child(ft, c, item, FORMAT_NONE, (*ft).flags);
        format_add(nft, b"environ_name\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            message.bytes(
                envent
                    .name()
                    .to_bytes(),
            )
        });
        match envent.value() {
            EnvironmentValue::Cleared => {
                format_add(nft, b"environ_value\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                    message.bytes(b"")
                });
            }
            EnvironmentValue::Value(value) => {
                format_add(nft, b"environ_value\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                    message.bytes(value.to_bytes())
                });
            }
        }
        if envent.is_hidden() {
            format_add(nft, b"environ_hidden\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                message.bytes(b"1")
            });
        } else {
            format_add(nft, b"environ_hidden\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                message.bytes(b"0")
            });
        }
        format_add(nft, b"environ_removed\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            write!(message, "{}", matches!(envent.value(), EnvironmentValue::Cleared) as ::core::ffi::c_int)
        });
        if i as usize + 1 == entry_count {
            format_add(nft, b"loop_last_flag\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                message.bytes(b"1")
            });
        } else {
            format_add(nft, b"loop_last_flag\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                message.bytes(b"0")
            });
        }
        format_add(nft, b"loop_index\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            write!(message, "{i}")
        });
        format_defaults(nft, (*ft).c, (*ft).s, (*ft).wl, (*ft).wp);
        format_copy_state(&raw mut next, es, 0 as ::core::ffi::c_int);
        next.ft = nft;
        expanded = format_expand1(&raw mut next, fmt);
        format_free(nft);
        append_c_string_bytes(&mut buffer, expanded);
        free(expanded as *mut ::core::ffi::c_void);
        i = i.wrapping_add(1);
    }
    return format_bytes(&buffer);
}
unsafe extern "C" fn format_loop_clients(
    mut es: *mut format_expand_state,
    mut fmt: *const ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let mut sc: *mut sort_criteria = &raw mut sort_crit;
    let mut ft: *mut format_tree = (*es).ft;
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    let mut l: *mut *mut client = ::core::ptr::null_mut::<*mut client>();
    let mut item: *mut cmdq_item = (*ft).item;
    let mut nft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut next: format_expand_state = format_expand_state {
        ft: ::core::ptr::null_mut::<format_tree>(),
        r#loop: 0,
        start_time: 0,
        flags: 0,
        time: 0,
        tm: tm {
            tm_sec: 0,
            tm_min: 0,
            tm_hour: 0,
            tm_mday: 0,
            tm_mon: 0,
            tm_year: 0,
            tm_wday: 0,
            tm_yday: 0,
            tm_isdst: 0,
            tm_gmtoff: 0,
            tm_zone: ::core::ptr::null::<::core::ffi::c_char>(),
        },
    };
    let mut expanded: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut buffer = Vec::new();
    let mut i: ::core::ffi::c_int = 0;
    let mut n: ::core::ffi::c_int = 0;
    l = sort_get_clients(&raw mut n as *mut u_int, sc);
    i = 0 as ::core::ffi::c_int;
    while i < n {
        c = *l.offset(i as isize);
        format_log(es, b"format_loop_clients\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            message.bytes(b"client loop: ");
            message.c_str((*c).name);
        });
        nft = format_create_child(ft, c, item, 0 as ::core::ffi::c_int, (*ft).flags);
        format_add(nft, b"loop_index\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            write!(message, "{i}")
        });
        format_add(nft, b"loop_last_flag\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            write!(message, "{}", (i == n - 1 as ::core::ffi::c_int) as ::core::ffi::c_int)
        });
        format_defaults(nft, c, (*ft).s, (*ft).wl, (*ft).wp);
        format_copy_state(&raw mut next, es, 0 as ::core::ffi::c_int);
        next.ft = nft;
        expanded = format_expand1(&raw mut next, fmt);
        format_free(nft);
        append_c_string_bytes(&mut buffer, expanded);
        free(expanded as *mut ::core::ffi::c_void);
        i += 1;
    }
    return format_bytes(&buffer);
}
unsafe extern "C" fn format_replace_expression(
    mut mexp: *mut format_modifier,
    mut es: *mut format_expand_state,
    mut copy: *const ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let mut argc: ::core::ffi::c_int = (*mexp).argc;
    let mut errstr: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut endch: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut value: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut left: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut right: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut use_fp: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut prec: u_int = 0 as u_int;
    let mut mleft: ::core::ffi::c_double = 0.;
    let mut mright: ::core::ffi::c_double = 0.;
    let mut result: ::core::ffi::c_double = 0.;
    let mut operator: C2Rust_Unnamed_44 = C2Rust_Unnamed_44::ADD;
    '_fail: {
        if strcmp(
            *(*mexp)
                .argv
                .offset(0isize),
            b"+\0".as_ptr() as *const ::core::ffi::c_char,
        ) == 0 as ::core::ffi::c_int
        {
            operator = C2Rust_Unnamed_44::ADD;
        } else if strcmp(
            *(*mexp)
                .argv
                .offset(0isize),
            b"-\0".as_ptr() as *const ::core::ffi::c_char,
        ) == 0 as ::core::ffi::c_int
        {
            operator = C2Rust_Unnamed_44::SUBTRACT;
        } else if strcmp(
            *(*mexp)
                .argv
                .offset(0isize),
            b"*\0".as_ptr() as *const ::core::ffi::c_char,
        ) == 0 as ::core::ffi::c_int
        {
            operator = C2Rust_Unnamed_44::MULTIPLY;
        } else if strcmp(
            *(*mexp)
                .argv
                .offset(0isize),
            b"/\0".as_ptr() as *const ::core::ffi::c_char,
        ) == 0 as ::core::ffi::c_int
        {
            operator = C2Rust_Unnamed_44::DIVIDE;
        } else if strcmp(
            *(*mexp)
                .argv
                .offset(0isize),
            b"%\0".as_ptr() as *const ::core::ffi::c_char,
        ) == 0 as ::core::ffi::c_int
            || strcmp(
                *(*mexp)
                    .argv
                    .offset(0isize),
                b"m\0".as_ptr() as *const ::core::ffi::c_char,
            ) == 0 as ::core::ffi::c_int
        {
            operator = C2Rust_Unnamed_44::MODULUS;
        } else if strcmp(
            *(*mexp)
                .argv
                .offset(0isize),
            b"==\0".as_ptr() as *const ::core::ffi::c_char,
        ) == 0 as ::core::ffi::c_int
        {
            operator = C2Rust_Unnamed_44::EQUAL;
        } else if strcmp(
            *(*mexp)
                .argv
                .offset(0isize),
            b"!=\0".as_ptr() as *const ::core::ffi::c_char,
        ) == 0 as ::core::ffi::c_int
        {
            operator = C2Rust_Unnamed_44::NOT_EQUAL;
        } else if strcmp(
            *(*mexp)
                .argv
                .offset(0isize),
            b">\0".as_ptr() as *const ::core::ffi::c_char,
        ) == 0 as ::core::ffi::c_int
        {
            operator = C2Rust_Unnamed_44::GREATER_THAN;
        } else if strcmp(
            *(*mexp)
                .argv
                .offset(0isize),
            b"<\0".as_ptr() as *const ::core::ffi::c_char,
        ) == 0 as ::core::ffi::c_int
        {
            operator = C2Rust_Unnamed_44::LESS_THAN;
        } else if strcmp(
            *(*mexp)
                .argv
                .offset(0isize),
            b">=\0".as_ptr() as *const ::core::ffi::c_char,
        ) == 0 as ::core::ffi::c_int
        {
            operator = C2Rust_Unnamed_44::GREATER_THAN_EQUAL;
        } else if strcmp(
            *(*mexp)
                .argv
                .offset(0isize),
            b"<=\0".as_ptr() as *const ::core::ffi::c_char,
        ) == 0 as ::core::ffi::c_int
        {
            operator = C2Rust_Unnamed_44::LESS_THAN_EQUAL;
        } else {
            format_log(es, b"format_replace_expression\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                message.bytes(b"expression has no valid operator: '");
                message.c_str(
                    *(*mexp)
                        .argv
                        .offset(0isize),
                );
                message.bytes(b"'");
            });
            break '_fail;
        }
        if argc >= 2 as ::core::ffi::c_int
            && !strchr(
                *(*mexp)
                    .argv
                    .offset(1isize),
                'f' as ::core::ffi::c_int,
            )
            .is_null()
        {
            use_fp = 1 as ::core::ffi::c_int;
            prec = 2 as u_int;
        }
        if argc >= 3 as ::core::ffi::c_int {
            prec = strtonum(
                *(*mexp)
                    .argv
                    .offset(2isize),
                -(FORMAT_MAX_PRECISION as ::core::ffi::c_longlong),
                FORMAT_MAX_PRECISION as ::core::ffi::c_longlong,
                &raw mut errstr,
            ) as u_int;
            if !errstr.is_null() {
                format_log(
                    es,
                    b"format_replace_expression\0".as_ptr() as *const ::core::ffi::c_char,
                    |message| {
                        message.bytes(b"expression precision ");
                        message.c_str(errstr);
                        message.bytes(b": ");
                        message.c_str(
                            *(*mexp)
                                .argv
                                .offset(2isize),
                        );
                    },
                );
                break '_fail;
            }
        }
        if format_choose(es, copy, &raw mut left, &raw mut right, 1 as ::core::ffi::c_int)
            != 0 as ::core::ffi::c_int
        {
            format_log(es, b"format_replace_expression\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                message.bytes(b"expression syntax error")
            });
        } else {
            mleft = strtod(left, &raw mut endch);
            if *endch as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
                format_log(
                    es,
                    b"format_replace_expression\0".as_ptr() as *const ::core::ffi::c_char,
                    |message| {
                        message.bytes(b"expression left side is invalid: ");
                        message.c_str(left);
                    },
                );
            } else {
                mright = strtod(right, &raw mut endch);
                if *endch as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
                    format_log(
                        es,
                        b"format_replace_expression\0".as_ptr() as *const ::core::ffi::c_char,
                        |message| {
                            message.bytes(b"expression right side is invalid: ");
                            message.c_str(right);
                        },
                    );
                } else {
                    if use_fp == 0 {
                        mleft = mleft as ::core::ffi::c_longlong as ::core::ffi::c_double;
                        mright = mright as ::core::ffi::c_longlong as ::core::ffi::c_double;
                    }
                    format_log(
                        es,
                        b"format_replace_expression\0".as_ptr() as *const ::core::ffi::c_char,
                        |message| {
                            message.bytes(b"expression left side is: ");
                            append_fixed_float(message, prec, mleft);
                        },
                    );
                    format_log(
                        es,
                        b"format_replace_expression\0".as_ptr() as *const ::core::ffi::c_char,
                        |message| {
                            message.bytes(b"expression right side is: ");
                            append_fixed_float(message, prec, mright);
                        },
                    );
                    match operator {
                        C2Rust_Unnamed_44::ADD => {
                            result = mleft + mright;
                        }
                        C2Rust_Unnamed_44::SUBTRACT => {
                            result = mleft - mright;
                        }
                        C2Rust_Unnamed_44::MULTIPLY => {
                            result = mleft * mright;
                        }
                        C2Rust_Unnamed_44::DIVIDE => {
                            result = mleft / mright;
                        }
                        C2Rust_Unnamed_44::MODULUS => {
                            // f64 `%` is C `fmod`: truncated quotient, sign of the dividend.
                            result = mleft % mright;
                        }
                        C2Rust_Unnamed_44::EQUAL => {
                            result = ((mleft - mright).abs() < 1e-9f64) as ::core::ffi::c_int
                                as ::core::ffi::c_double;
                        }
                        C2Rust_Unnamed_44::NOT_EQUAL => {
                            result = ((mleft - mright).abs() > 1e-9f64) as ::core::ffi::c_int
                                as ::core::ffi::c_double;
                        }
                        C2Rust_Unnamed_44::GREATER_THAN => {
                            result = (mleft > mright) as ::core::ffi::c_int as ::core::ffi::c_double;
                        }
                        C2Rust_Unnamed_44::GREATER_THAN_EQUAL => {
                            result = (mleft >= mright) as ::core::ffi::c_int as ::core::ffi::c_double;
                        }
                        C2Rust_Unnamed_44::LESS_THAN => {
                            result = (mleft < mright) as ::core::ffi::c_int as ::core::ffi::c_double;
                        }
                        C2Rust_Unnamed_44::LESS_THAN_EQUAL => {
                            result = (mleft <= mright) as ::core::ffi::c_int as ::core::ffi::c_double;
                        }
                        _ => {}
                    }
                    if use_fp != 0 {
                        xasprintf(
                            &raw mut value,
                            b"%.*f\0".as_ptr() as *const ::core::ffi::c_char,
                            prec,
                            result,
                        );
                    } else {
                        xasprintf(
                            &raw mut value,
                            b"%.*f\0".as_ptr() as *const ::core::ffi::c_char,
                            prec,
                            result as ::core::ffi::c_longlong as ::core::ffi::c_double,
                        );
                    }
                    format_log(
                        es,
                        b"format_replace_expression\0".as_ptr() as *const ::core::ffi::c_char,
                        |message| {
                            message.bytes(b"expression result is ");
                            message.c_str(value);
                        },
                    );
                    free(right as *mut ::core::ffi::c_void);
                    free(left as *mut ::core::ffi::c_void);
                    return value;
                }
            }
        }
    }
    free(right as *mut ::core::ffi::c_void);
    free(left as *mut ::core::ffi::c_void);
    return ::core::ptr::null_mut::<::core::ffi::c_char>();
}
pub(crate) unsafe fn format_handle_cycle_due(c: *mut client, due: DueDeadline) {
    let key = (*c)
        .model_key
        .expect("client missing model key");
    assert_eq!(due.owner, DeadlineOwner::Client(key), "format cycle deadline owner changed");
    assert_eq!(due.kind, DeadlineKind::ClientFormatCycle, "format cycle deadline kind changed");
    if (*c)
        .message_string
        .is_none()
        && (*c)
            .prompt
            .is_null()
    {
        (*c).flags |= CLIENT_REDRAWSTATUS as uint64_t;
    }
}
unsafe extern "C" fn format_cycle_start_timer(mut c: *mut client) {
    let core = (*c)
        .core_handle
        .expect("client missing core handle");
    let key = (*c)
        .model_key
        .expect("client missing model key");
    let owner = DeadlineOwner::Client(key);
    if !core.is_armed(owner, DeadlineKind::ClientFormatCycle) {
        core.try_arm(
            owner,
            DeadlineKind::ClientFormatCycle,
            (*c).format_cycle_deadline_order
                .expect("client missing format cycle deadline order"),
            Instant::now() + Duration::from_millis(FORMAT_CYCLE_PERIOD as u64),
        )
        .unwrap_or_else(|_| {
            fatalx(
                b"format cycle deadline registration failed\0"
                    .as_ptr()
                    .cast(),
            )
        });
    }
}
unsafe extern "C" fn format_cycle(
    mut es: *mut format_expand_state,
    mut frames: *const ::core::ffi::c_char,
    mut count: u_int,
) -> *mut ::core::ffi::c_char {
    let mut ft: *mut format_tree = (*es).ft;
    let mut start: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut end: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut cp: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut n: u_int = 0;
    let mut index: u_int = 0;
    let mut i: u_int = 0;
    if (*ft).flags & FORMAT_STATUS == 0 || (*es).flags & FORMAT_EXPAND_NOCYCLE != 0 {
        return xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
    }
    if *frames as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
        return xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
    }
    n = 1 as u_int;
    cp = frames;
    while *cp as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
        if *cp as ::core::ffi::c_int == ',' as ::core::ffi::c_int {
            n = n.wrapping_add(1);
        }
        cp = cp.offset(1);
    }
    index = (*es)
        .start_time
        .wrapping_div(count.wrapping_mul(FORMAT_CYCLE_PERIOD as u_int) as uint64_t)
        .wrapping_rem(n as uint64_t) as u_int;
    if n > 1 as u_int
        && !(*ft)
            .client
            .is_null()
    {
        format_cycle_start_timer((*ft).client);
    }
    start = frames;
    i = 0 as u_int;
    while i < index {
        start = (strchr(start, ',' as ::core::ffi::c_int) as *const ::core::ffi::c_char)
            .offset(1 as ::core::ffi::c_int as isize);
        i = i.wrapping_add(1);
    }
    end = strchr(start, ',' as ::core::ffi::c_int) as *const ::core::ffi::c_char;
    if end.is_null() {
        end = start.offset(strlen(start) as isize);
    }
    return xstrndup(start, end.offset_from(start) as size_t);
}
unsafe extern "C" fn format_replace(
    mut es: *mut format_expand_state,
    mut key: *const ::core::ffi::c_char,
    mut keylen: size_t,
    mut buf: *mut *mut ::core::ffi::c_char,
    mut len: *mut size_t,
    mut off: *mut size_t,
) -> ::core::ffi::c_int {
    let mut sc: *mut sort_criteria = &raw mut sort_crit;
    let mut ft: *mut format_tree = (*es).ft;
    let mut wp: *mut window_pane = (*ft).wp;
    let mut errstr: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut copy: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut cp: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut cp2: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut marker: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut time_format: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut copy0: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut condition: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut found: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut new: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut value: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut left: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut right: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut valuelen: size_t = 0;
    let mut modifiers: uint64_t = 0 as uint64_t;
    let mut limit: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut width: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut j: ::core::ffi::c_int = 0;
    let mut c: ::core::ffi::c_int = 0;
    let mut list: *mut format_modifier = ::core::ptr::null_mut::<format_modifier>();
    let mut cmp: *mut format_modifier = ::core::ptr::null_mut::<format_modifier>();
    let mut search: *mut format_modifier = ::core::ptr::null_mut::<format_modifier>();
    let mut sub: *mut *mut format_modifier = ::core::ptr::null_mut::<*mut format_modifier>();
    let mut mexp: *mut format_modifier = ::core::ptr::null_mut::<format_modifier>();
    let mut fm: *mut format_modifier = ::core::ptr::null_mut::<format_modifier>();
    let mut bool_op_n: *mut format_modifier = ::core::ptr::null_mut::<format_modifier>();
    let mut cycle_count: u_int = 1 as u_int;
    let mut i: u_int = 0;
    let mut count: u_int = 0;
    let mut nsub: u_int = 0 as u_int;
    let mut nrep: u_int = 0;
    let mut check: u_int = 0 as u_int;
    let mut loop_flags: *const ::core::ffi::c_char = b"\0".as_ptr() as *const ::core::ffi::c_char;
    let mut next: format_expand_state = format_expand_state {
        ft: ::core::ptr::null_mut::<format_tree>(),
        r#loop: 0,
        start_time: 0,
        flags: 0,
        time: 0,
        tm: tm {
            tm_sec: 0,
            tm_min: 0,
            tm_hour: 0,
            tm_mday: 0,
            tm_mon: 0,
            tm_year: 0,
            tm_wday: 0,
            tm_yday: 0,
            tm_isdst: 0,
            tm_gmtoff: 0,
            tm_zone: ::core::ptr::null::<::core::ffi::c_char>(),
        },
    };
    (*sc).order = sort_order::SORT_ORDER;
    (*sc).reversed = 0 as ::core::ffi::c_int;
    copy0 = xstrndup(key, keylen);
    copy = copy0;
    list = format_build_modifiers(es, &raw mut copy, &raw mut count);
    i = 0 as u_int;
    while i < count {
        fm = list.offset(i as isize);
        if format_logging(ft) != 0 {
            format_log(es, b"format_replace\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                write!(message, "modifier {i} is ");
                message.c_str(&raw mut (*fm).modifier as *mut ::core::ffi::c_char);
            });
            j = 0 as ::core::ffi::c_int;
            while j < (*fm).argc {
                format_log(es, b"format_replace\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                    write!(message, "modifier {i} argument {j}: ");
                    message.c_str(
                        *(*fm)
                            .argv
                            .offset(j as isize),
                    );
                });
                j += 1;
            }
        }
        if (*fm).size == 1 as u_int {
            match (*fm).modifier[0usize] as ::core::ffi::c_int {
                109 | 60 | 62 => {
                    cmp = fm;
                }
                33 => {
                    modifiers |= FORMAT_NOT as uint64_t;
                }
                67 => {
                    search = fm;
                }
                115 => {
                    if (*fm).argc >= 2 as ::core::ffi::c_int {
                        sub = xreallocarray(
                            sub as *mut ::core::ffi::c_void,
                            nsub.wrapping_add(1 as u_int) as size_t,
                            ::core::mem::size_of::<*mut format_modifier>(),
                        ) as *mut *mut format_modifier;
                        let c2rust_fresh16 = nsub;
                        nsub = nsub.wrapping_add(1);
                        *sub.offset(c2rust_fresh16 as isize) = fm;
                    }
                }
                61 => {
                    if (*fm).argc >= 1 as ::core::ffi::c_int {
                        limit = strtonum(
                            *(*fm)
                                .argv
                                .offset(0isize),
                            -(FORMAT_MAX_WIDTH as ::core::ffi::c_longlong),
                            FORMAT_MAX_WIDTH as ::core::ffi::c_longlong,
                            &raw mut errstr,
                        ) as ::core::ffi::c_int;
                        if !errstr.is_null() {
                            limit = 0 as ::core::ffi::c_int;
                        }
                        if (*fm).argc >= 2 as ::core::ffi::c_int
                            && !(*(*fm)
                                .argv
                                .offset(1isize))
                            .is_null()
                        {
                            marker = *(*fm)
                                .argv
                                .offset(1isize);
                        }
                    }
                }
                112 => {
                    if (*fm).argc >= 1 as ::core::ffi::c_int {
                        width = strtonum(
                            *(*fm)
                                .argv
                                .offset(0isize),
                            -(FORMAT_MAX_WIDTH as ::core::ffi::c_longlong),
                            FORMAT_MAX_WIDTH as ::core::ffi::c_longlong,
                            &raw mut errstr,
                        ) as ::core::ffi::c_int;
                        if !errstr.is_null() {
                            width = 0 as ::core::ffi::c_int;
                        }
                    }
                }
                65 => {
                    modifiers = (modifiers as ::core::ffi::c_ulonglong | FORMAT_CYCLE) as uint64_t;
                    if (*fm).argc >= 1 as ::core::ffi::c_int {
                        cycle_count = strtonum(
                            *(*fm)
                                .argv
                                .offset(0isize),
                            1 as ::core::ffi::c_longlong,
                            100 as ::core::ffi::c_longlong,
                            &raw mut errstr,
                        ) as u_int;
                        if !errstr.is_null() {
                            cycle_count = 1 as u_int;
                        }
                    }
                }
                119 => {
                    modifiers |= FORMAT_WIDTH as uint64_t;
                }
                101 => {
                    if !((*fm).argc < 1 as ::core::ffi::c_int || (*fm).argc > 3 as ::core::ffi::c_int) {
                        mexp = fm;
                    }
                }
                108 => {
                    modifiers |= FORMAT_LITERAL as uint64_t;
                }
                97 => {
                    modifiers |= FORMAT_CHARACTER as uint64_t;
                }
                98 => {
                    modifiers |= FORMAT_BASENAME as uint64_t;
                }
                99 => {
                    modifiers |= FORMAT_COLOUR as uint64_t;
                    if (*fm).argc >= 1 as ::core::ffi::c_int {
                        if !strchr(
                            *(*fm)
                                .argv
                                .offset(0isize),
                            'f' as ::core::ffi::c_int,
                        )
                        .is_null()
                        {
                            modifiers |= FORMAT_COLOUR_ESC_FG as uint64_t;
                        }
                        if !strchr(
                            *(*fm)
                                .argv
                                .offset(0isize),
                            'b' as ::core::ffi::c_int,
                        )
                        .is_null()
                        {
                            modifiers |= FORMAT_COLOUR_ESC_BG as uint64_t;
                        }
                    }
                }
                100 => {
                    modifiers |= FORMAT_DIRNAME as uint64_t;
                }
                110 => {
                    modifiers |= FORMAT_LENGTH as uint64_t;
                }
                73 => {
                    if (*fm).argc >= 1 as ::core::ffi::c_int {
                        if !strchr(
                            *(*fm)
                                .argv
                                .offset(0isize),
                            'f' as ::core::ffi::c_int,
                        )
                        .is_null()
                        {
                            modifiers |= FORMAT_CLIENT_TERMFEAT as uint64_t;
                        }
                        if !strchr(
                            *(*fm)
                                .argv
                                .offset(0isize),
                            'c' as ::core::ffi::c_int,
                        )
                        .is_null()
                        {
                            modifiers |= FORMAT_CLIENT_TERMCAP as uint64_t;
                        }
                        if !strchr(
                            *(*fm)
                                .argv
                                .offset(0isize),
                            'e' as ::core::ffi::c_int,
                        )
                        .is_null()
                        {
                            modifiers |= FORMAT_CLIENT_ENVIRON as uint64_t;
                        }
                    }
                }
                116 => {
                    modifiers |= FORMAT_TIMESTRING as uint64_t;
                    if (*fm).argc >= 1 as ::core::ffi::c_int {
                        if !strchr(
                            *(*fm)
                                .argv
                                .offset(0isize),
                            'p' as ::core::ffi::c_int,
                        )
                        .is_null()
                        {
                            modifiers |= FORMAT_PRETTY as uint64_t;
                        } else if !strchr(
                            *(*fm)
                                .argv
                                .offset(0isize),
                            'r' as ::core::ffi::c_int,
                        )
                        .is_null()
                        {
                            modifiers |= FORMAT_RELATIVE as uint64_t;
                        } else if !strchr(
                            *(*fm)
                                .argv
                                .offset(0isize),
                            'd' as ::core::ffi::c_int,
                        )
                        .is_null()
                        {
                            modifiers = (modifiers as ::core::ffi::c_ulonglong | FORMAT_DIFFERENCE) as uint64_t;
                        } else if (*fm).argc >= 2 as ::core::ffi::c_int
                            && !strchr(
                                *(*fm)
                                    .argv
                                    .offset(0isize),
                                'f' as ::core::ffi::c_int,
                            )
                            .is_null()
                        {
                            free(time_format as *mut ::core::ffi::c_void);
                            time_format = format_strip(
                                es,
                                *(*fm)
                                    .argv
                                    .offset(1isize),
                            );
                        }
                    }
                }
                113 => {
                    if (*fm).argc < 1 as ::core::ffi::c_int {
                        modifiers |= FORMAT_QUOTE_SHELL as uint64_t;
                    } else if !strchr(
                        *(*fm)
                            .argv
                            .offset(0isize),
                        's' as ::core::ffi::c_int,
                    )
                    .is_null()
                    {
                        modifiers |= FORMAT_QUOTE_SHELL_SQ as uint64_t;
                    } else if !strchr(
                        *(*fm)
                            .argv
                            .offset(0isize),
                        'e' as ::core::ffi::c_int,
                    )
                    .is_null()
                        || !strchr(
                            *(*fm)
                                .argv
                                .offset(0isize),
                            'h' as ::core::ffi::c_int,
                        )
                        .is_null()
                    {
                        modifiers |= FORMAT_QUOTE_STYLE as uint64_t;
                    } else if !strchr(
                        *(*fm)
                            .argv
                            .offset(0isize),
                        'a' as ::core::ffi::c_int,
                    )
                    .is_null()
                    {
                        modifiers |= FORMAT_QUOTE_ARGUMENTS as uint64_t;
                    }
                }
                69 => {
                    modifiers |= FORMAT_EXPAND as uint64_t;
                }
                84 => {
                    modifiers |= FORMAT_EXPANDTIME as uint64_t;
                }
                78 => {
                    if (*fm).argc < 1 as ::core::ffi::c_int
                        || !strchr(
                            *(*fm)
                                .argv
                                .offset(0isize),
                            'w' as ::core::ffi::c_int,
                        )
                        .is_null()
                    {
                        modifiers |= FORMAT_WINDOW_NAME as uint64_t;
                    } else if !strchr(
                        *(*fm)
                            .argv
                            .offset(0isize),
                        's' as ::core::ffi::c_int,
                    )
                    .is_null()
                    {
                        modifiers |= FORMAT_SESSION_NAME as uint64_t;
                    }
                }
                83 => {
                    modifiers |= FORMAT_SESSIONS as uint64_t;
                    if (*fm).argc < 1 as ::core::ffi::c_int {
                        (*sc).order = sort_order::SORT_INDEX;
                        (*sc).reversed = 0 as ::core::ffi::c_int;
                    } else {
                        if !strchr(
                            *(*fm)
                                .argv
                                .offset(0isize),
                            'i' as ::core::ffi::c_int,
                        )
                        .is_null()
                        {
                            (*sc).order = sort_order::SORT_INDEX;
                        } else if !strchr(
                            *(*fm)
                                .argv
                                .offset(0isize),
                            'n' as ::core::ffi::c_int,
                        )
                        .is_null()
                        {
                            (*sc).order = sort_order::SORT_NAME;
                        } else if !strchr(
                            *(*fm)
                                .argv
                                .offset(0isize),
                            't' as ::core::ffi::c_int,
                        )
                        .is_null()
                        {
                            (*sc).order = sort_order::SORT_ACTIVITY;
                        } else {
                            (*sc).order = sort_order::SORT_INDEX;
                        }
                        if !strchr(
                            *(*fm)
                                .argv
                                .offset(0isize),
                            'r' as ::core::ffi::c_int,
                        )
                        .is_null()
                        {
                            (*sc).reversed = 1 as ::core::ffi::c_int;
                        } else {
                            (*sc).reversed = 0 as ::core::ffi::c_int;
                        }
                    }
                }
                87 => {
                    modifiers |= FORMAT_WINDOWS as uint64_t;
                    if (*fm).argc < 1 as ::core::ffi::c_int {
                        (*sc).order = sort_order::SORT_ORDER;
                        (*sc).reversed = 0 as ::core::ffi::c_int;
                    } else {
                        if !strchr(
                            *(*fm)
                                .argv
                                .offset(0isize),
                            'i' as ::core::ffi::c_int,
                        )
                        .is_null()
                        {
                            (*sc).order = sort_order::SORT_ORDER;
                        } else if !strchr(
                            *(*fm)
                                .argv
                                .offset(0isize),
                            'n' as ::core::ffi::c_int,
                        )
                        .is_null()
                        {
                            (*sc).order = sort_order::SORT_NAME;
                        } else if !strchr(
                            *(*fm)
                                .argv
                                .offset(0isize),
                            't' as ::core::ffi::c_int,
                        )
                        .is_null()
                        {
                            (*sc).order = sort_order::SORT_ACTIVITY;
                        } else {
                            (*sc).order = sort_order::SORT_ORDER;
                        }
                        if !strchr(
                            *(*fm)
                                .argv
                                .offset(0isize),
                            'r' as ::core::ffi::c_int,
                        )
                        .is_null()
                        {
                            (*sc).reversed = 1 as ::core::ffi::c_int;
                        } else {
                            (*sc).reversed = 0 as ::core::ffi::c_int;
                        }
                    }
                }
                80 => {
                    modifiers |= FORMAT_PANES as uint64_t;
                    (*sc).order = sort_order::SORT_CREATION;
                    if (*fm).argc < 1 as ::core::ffi::c_int {
                        (*sc).reversed = 0 as ::core::ffi::c_int;
                    } else {
                        if !strchr(
                            *(*fm)
                                .argv
                                .offset(0isize),
                            'i' as ::core::ffi::c_int,
                        )
                        .is_null()
                        {
                            (*sc).order = sort_order::SORT_INDEX;
                        } else if !strchr(
                            *(*fm)
                                .argv
                                .offset(0isize),
                            'z' as ::core::ffi::c_int,
                        )
                        .is_null()
                        {
                            (*sc).order = sort_order::SORT_Z;
                        } else {
                            (*sc).order = sort_order::SORT_CREATION;
                        }
                        if !strchr(
                            *(*fm)
                                .argv
                                .offset(0isize),
                            'r' as ::core::ffi::c_int,
                        )
                        .is_null()
                        {
                            (*sc).reversed = 1 as ::core::ffi::c_int;
                        } else {
                            (*sc).reversed = 0 as ::core::ffi::c_int;
                        }
                    }
                }
                79 => {
                    modifiers |= FORMAT_OPTIONS as uint64_t;
                    if (*fm).argc == 1 as ::core::ffi::c_int {
                        loop_flags = *(*fm)
                            .argv
                            .offset(0isize);
                    }
                }
                86 => {
                    modifiers = (modifiers as ::core::ffi::c_ulonglong | FORMAT_ENVIRON) as uint64_t;
                    if (*fm).argc == 1 as ::core::ffi::c_int {
                        loop_flags = *(*fm)
                            .argv
                            .offset(0isize);
                    }
                }
                76 => {
                    modifiers |= FORMAT_CLIENTS as uint64_t;
                    if (*fm).argc < 1 as ::core::ffi::c_int {
                        (*sc).order = sort_order::SORT_ORDER;
                        (*sc).reversed = 0 as ::core::ffi::c_int;
                    } else {
                        if !strchr(
                            *(*fm)
                                .argv
                                .offset(0isize),
                            'i' as ::core::ffi::c_int,
                        )
                        .is_null()
                        {
                            (*sc).order = sort_order::SORT_ORDER;
                        } else if !strchr(
                            *(*fm)
                                .argv
                                .offset(0isize),
                            'n' as ::core::ffi::c_int,
                        )
                        .is_null()
                        {
                            (*sc).order = sort_order::SORT_NAME;
                        } else if !strchr(
                            *(*fm)
                                .argv
                                .offset(0isize),
                            't' as ::core::ffi::c_int,
                        )
                        .is_null()
                        {
                            (*sc).order = sort_order::SORT_ACTIVITY;
                        } else {
                            (*sc).order = sort_order::SORT_ORDER;
                        }
                        if !strchr(
                            *(*fm)
                                .argv
                                .offset(0isize),
                            'r' as ::core::ffi::c_int,
                        )
                        .is_null()
                        {
                            (*sc).reversed = 1 as ::core::ffi::c_int;
                        } else {
                            (*sc).reversed = 0 as ::core::ffi::c_int;
                        }
                    }
                }
                82 => {
                    modifiers |= FORMAT_REPEAT as uint64_t;
                }
                _ => {}
            }
        } else if (*fm).size == 2 as u_int {
            if strcmp(
                &raw mut (*fm).modifier as *mut ::core::ffi::c_char,
                b"||\0".as_ptr() as *const ::core::ffi::c_char,
            ) == 0 as ::core::ffi::c_int
                || strcmp(
                    &raw mut (*fm).modifier as *mut ::core::ffi::c_char,
                    b"&&\0".as_ptr() as *const ::core::ffi::c_char,
                ) == 0 as ::core::ffi::c_int
            {
                bool_op_n = fm;
            } else if strcmp(
                &raw mut (*fm).modifier as *mut ::core::ffi::c_char,
                b"!!\0".as_ptr() as *const ::core::ffi::c_char,
            ) == 0 as ::core::ffi::c_int
            {
                modifiers |= FORMAT_NOT_NOT as uint64_t;
            } else if strcmp(
                &raw mut (*fm).modifier as *mut ::core::ffi::c_char,
                b"==\0".as_ptr() as *const ::core::ffi::c_char,
            ) == 0 as ::core::ffi::c_int
                || strcmp(
                    &raw mut (*fm).modifier as *mut ::core::ffi::c_char,
                    b"!=\0".as_ptr() as *const ::core::ffi::c_char,
                ) == 0 as ::core::ffi::c_int
                || strcmp(
                    &raw mut (*fm).modifier as *mut ::core::ffi::c_char,
                    b">=\0".as_ptr() as *const ::core::ffi::c_char,
                ) == 0 as ::core::ffi::c_int
                || strcmp(
                    &raw mut (*fm).modifier as *mut ::core::ffi::c_char,
                    b"<=\0".as_ptr() as *const ::core::ffi::c_char,
                ) == 0 as ::core::ffi::c_int
            {
                cmp = fm;
            }
        }
        i = i.wrapping_add(1);
    }
    '_done: {
        if modifiers & FORMAT_CLIENT_TERMCAP as uint64_t != 0
            || modifiers & FORMAT_CLIENT_TERMFEAT as uint64_t != 0
            || modifiers & FORMAT_CLIENT_ENVIRON as uint64_t != 0
        {
            if (*ft)
                .c
                .is_null()
                || (*(*ft).c)
                    .tty
                    .term
                    .is_null()
                || (*(*ft).c).flags & CLIENT_UNATTACHEDFLAGS as uint64_t != 0
            {
                value = xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
            } else {
                if modifiers & FORMAT_CLIENT_TERMCAP as uint64_t != 0 {
                    if tty_term_has_name(
                        &*(*(*ft).c)
                            .tty
                            .term,
                        CStr::from_ptr(copy).to_bytes(),
                    ) {
                        value = xstrdup(b"1\0".as_ptr() as *const ::core::ffi::c_char);
                    } else {
                        value = xstrdup(b"0\0".as_ptr() as *const ::core::ffi::c_char);
                    }
                }
                if modifiers & FORMAT_CLIENT_TERMFEAT as uint64_t != 0 {
                    if tty_feature_present(
                        &*(*(*ft).c)
                            .tty
                            .term,
                        CStr::from_ptr(copy).to_bytes(),
                    ) {
                        value = xstrdup(b"1\0".as_ptr() as *const ::core::ffi::c_char);
                    } else {
                        value = xstrdup(b"0\0".as_ptr() as *const ::core::ffi::c_char);
                    }
                }
                if modifiers & FORMAT_CLIENT_ENVIRON as uint64_t != 0 {
                    value = match environment::find_entry((*(*ft).c).environ, copy) {
                        Some(envent) => match envent.value() {
                            EnvironmentValue::Value(environ_value) => xstrdup(environ_value.as_ptr()),
                            EnvironmentValue::Cleared => xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char),
                        },
                        None => xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char),
                    };
                }
            }
        } else if modifiers as ::core::ffi::c_ulonglong & FORMAT_CYCLE != 0 {
            value = format_cycle(es, copy, cycle_count);
            format_log(es, b"format_replace\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                message.bytes(b"cycle '");
                message.c_str(copy);
                message.bytes(b"' is: ");
                message.c_str(value);
            });
        } else if modifiers & FORMAT_LITERAL as uint64_t != 0 {
            format_log(es, b"format_replace\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                message.bytes(b"literal string is '");
                message.c_str(copy);
                message.bytes(b"'");
            });
            value = format_unescape(es, copy, strlen(copy));
        } else if modifiers & FORMAT_CHARACTER as uint64_t != 0 {
            new = format_expand1(es, copy);
            c = strtonum(new, 32 as ::core::ffi::c_longlong, 126 as ::core::ffi::c_longlong, &raw mut errstr)
                as ::core::ffi::c_int;
            if !errstr.is_null() {
                value = xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
            } else {
                xasprintf(&raw mut value, b"%c\0".as_ptr() as *const ::core::ffi::c_char, c);
            }
            free(new as *mut ::core::ffi::c_void);
        } else if modifiers & FORMAT_COLOUR as uint64_t != 0 {
            new = format_expand1(es, copy);
            if modifiers & (FORMAT_COLOUR_ESC_FG | FORMAT_COLOUR_ESC_BG) as uint64_t != 0 {
                if strcasecmp(new, b"none\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int {
                    value = xstrdup(b"\x1B[0m\0".as_ptr() as *const ::core::ffi::c_char);
                } else {
                    let background = modifiers & FORMAT_COLOUR_ESC_BG as uint64_t != 0;
                    let escape = Colour::try_from(CStr::from_ptr(new).to_bytes())
                        .ok()
                        .and_then(|colour| colour_toescape((*ft).c, colour, background))
                        .unwrap_or_default();
                    value = xstrndup(
                        escape
                            .as_ptr()
                            .cast(),
                        escape.len(),
                    );
                }
            } else {
                let colour = Colour::try_from(CStr::from_ptr(new).to_bytes()).ok();
                match colour.and_then(Colour::to_rgb) {
                    None => value = xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char),
                    Some((red, green, blue)) => {
                        xasprintf(
                            &raw mut value,
                            b"%02x%02x%02x\0".as_ptr() as *const ::core::ffi::c_char,
                            ::core::ffi::c_uint::from(red),
                            ::core::ffi::c_uint::from(green),
                            ::core::ffi::c_uint::from(blue),
                        );
                    }
                }
            }
            free(new as *mut ::core::ffi::c_void);
        } else {
            '_fail: {
                if modifiers & FORMAT_SESSIONS as uint64_t != 0 {
                    value = format_loop_sessions(es, copy);
                    if !value.is_null() {
                        break '_done;
                    }
                } else if modifiers & FORMAT_WINDOWS as uint64_t != 0 {
                    value = format_loop_windows(es, copy);
                    if !value.is_null() {
                        break '_done;
                    }
                } else if modifiers & FORMAT_PANES as uint64_t != 0 {
                    value = format_loop_panes(es, copy);
                    if !value.is_null() {
                        break '_done;
                    }
                } else if modifiers & FORMAT_CLIENTS as uint64_t != 0 {
                    value = format_loop_clients(es, copy);
                    if !value.is_null() {
                        break '_done;
                    }
                } else if modifiers & FORMAT_OPTIONS as uint64_t != 0 {
                    value = format_loop_options(es, copy, loop_flags);
                    if !value.is_null() {
                        break '_done;
                    }
                } else if modifiers as ::core::ffi::c_ulonglong & FORMAT_ENVIRON != 0 {
                    value = format_loop_environ(es, copy, loop_flags);
                    if !value.is_null() {
                        break '_done;
                    }
                } else if modifiers & FORMAT_WINDOW_NAME as uint64_t != 0 {
                    value = format_window_name(es, copy);
                    if !value.is_null() {
                        break '_done;
                    }
                } else if modifiers & FORMAT_SESSION_NAME as uint64_t != 0 {
                    value = format_session_name(es, copy);
                    if !value.is_null() {
                        break '_done;
                    }
                } else if !search.is_null() {
                    new = format_expand1(es, copy);
                    if wp.is_null() {
                        format_log(es, b"format_replace\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                            message.bytes(b"search '");
                            message.c_str(new);
                            message.bytes(b"' but no pane");
                        });
                        value = xstrdup(b"0\0".as_ptr() as *const ::core::ffi::c_char);
                    } else {
                        format_log(es, b"format_replace\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                            message.bytes(b"search '");
                            message.c_str(new);
                            write!(
                                message,
                                "' pane %{}",
                                (*wp)
                                    .id
                                    .get()
                            );
                        });
                        value = format_search(search, wp, new);
                    }
                    free(new as *mut ::core::ffi::c_void);
                    break '_done;
                } else if modifiers & FORMAT_REPEAT as uint64_t != 0 {
                    if format_choose(es, copy, &raw mut left, &raw mut right, 1 as ::core::ffi::c_int)
                        != 0 as ::core::ffi::c_int
                    {
                        format_log(es, b"format_replace\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                            message.bytes(b"repeat syntax error: ");
                            message.c_str(copy);
                        });
                    } else {
                        nrep = strtonum(
                            right,
                            1 as ::core::ffi::c_longlong,
                            FORMAT_MAX_REPEAT as ::core::ffi::c_longlong,
                            &raw mut errstr,
                        ) as u_int;
                        's_1226: {
                            if !errstr.is_null() {
                                value = xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
                            } else {
                                value = xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
                                i = 0 as u_int;
                                loop {
                                    if i >= nrep {
                                        break 's_1226;
                                    }
                                    if format_check_time(es, &raw mut check) == 0 {
                                        free(right as *mut ::core::ffi::c_void);
                                        free(left as *mut ::core::ffi::c_void);
                                        free(value as *mut ::core::ffi::c_void);
                                        break '_fail;
                                    } else {
                                        xasprintf(
                                            &raw mut new,
                                            b"%s%s\0".as_ptr() as *const ::core::ffi::c_char,
                                            value,
                                            left,
                                        );
                                        free(value as *mut ::core::ffi::c_void);
                                        value = new;
                                        i = i.wrapping_add(1);
                                    }
                                }
                            }
                        }
                        free(right as *mut ::core::ffi::c_void);
                        free(left as *mut ::core::ffi::c_void);
                        break '_done;
                    }
                } else if modifiers & FORMAT_NOT as uint64_t != 0 {
                    value = format_bool_op_1(es, copy, 1 as ::core::ffi::c_int);
                    break '_done;
                } else if modifiers & FORMAT_NOT_NOT as uint64_t != 0 {
                    value = format_bool_op_1(es, copy, 0 as ::core::ffi::c_int);
                    break '_done;
                } else if !bool_op_n.is_null() {
                    if strcmp(
                        &raw mut (*bool_op_n).modifier as *mut ::core::ffi::c_char,
                        b"||\0".as_ptr() as *const ::core::ffi::c_char,
                    ) == 0 as ::core::ffi::c_int
                    {
                        value = format_bool_op_n(es, copy, 0 as ::core::ffi::c_int);
                    } else if strcmp(
                        &raw mut (*bool_op_n).modifier as *mut ::core::ffi::c_char,
                        b"&&\0".as_ptr() as *const ::core::ffi::c_char,
                    ) == 0 as ::core::ffi::c_int
                    {
                        value = format_bool_op_n(es, copy, 1 as ::core::ffi::c_int);
                    }
                    break '_done;
                } else if !cmp.is_null() {
                    if format_choose(es, copy, &raw mut left, &raw mut right, 1 as ::core::ffi::c_int)
                        != 0 as ::core::ffi::c_int
                    {
                        format_log(es, b"format_replace\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                            message.bytes(b"compare ");
                            message.c_str(&raw mut (*cmp).modifier as *mut ::core::ffi::c_char);
                            message.bytes(b" syntax error: ");
                            message.c_str(copy);
                        });
                    } else {
                        format_log(es, b"format_replace\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                            message.bytes(b"compare ");
                            message.c_str(&raw mut (*cmp).modifier as *mut ::core::ffi::c_char);
                            message.bytes(b" left is: ");
                            message.c_str(left);
                        });
                        format_log(es, b"format_replace\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                            message.bytes(b"compare ");
                            message.c_str(&raw mut (*cmp).modifier as *mut ::core::ffi::c_char);
                            message.bytes(b" right is: ");
                            message.c_str(right);
                        });
                        if strcmp(
                            &raw mut (*cmp).modifier as *mut ::core::ffi::c_char,
                            b"==\0".as_ptr() as *const ::core::ffi::c_char,
                        ) == 0 as ::core::ffi::c_int
                        {
                            if strcmp(left, right) == 0 as ::core::ffi::c_int {
                                value = xstrdup(b"1\0".as_ptr() as *const ::core::ffi::c_char);
                            } else {
                                value = xstrdup(b"0\0".as_ptr() as *const ::core::ffi::c_char);
                            }
                        } else if strcmp(
                            &raw mut (*cmp).modifier as *mut ::core::ffi::c_char,
                            b"!=\0".as_ptr() as *const ::core::ffi::c_char,
                        ) == 0 as ::core::ffi::c_int
                        {
                            if strcmp(left, right) != 0 as ::core::ffi::c_int {
                                value = xstrdup(b"1\0".as_ptr() as *const ::core::ffi::c_char);
                            } else {
                                value = xstrdup(b"0\0".as_ptr() as *const ::core::ffi::c_char);
                            }
                        } else if strcmp(
                            &raw mut (*cmp).modifier as *mut ::core::ffi::c_char,
                            b"<\0".as_ptr() as *const ::core::ffi::c_char,
                        ) == 0 as ::core::ffi::c_int
                        {
                            if strcmp(left, right) < 0 as ::core::ffi::c_int {
                                value = xstrdup(b"1\0".as_ptr() as *const ::core::ffi::c_char);
                            } else {
                                value = xstrdup(b"0\0".as_ptr() as *const ::core::ffi::c_char);
                            }
                        } else if strcmp(
                            &raw mut (*cmp).modifier as *mut ::core::ffi::c_char,
                            b">\0".as_ptr() as *const ::core::ffi::c_char,
                        ) == 0 as ::core::ffi::c_int
                        {
                            if strcmp(left, right) > 0 as ::core::ffi::c_int {
                                value = xstrdup(b"1\0".as_ptr() as *const ::core::ffi::c_char);
                            } else {
                                value = xstrdup(b"0\0".as_ptr() as *const ::core::ffi::c_char);
                            }
                        } else if strcmp(
                            &raw mut (*cmp).modifier as *mut ::core::ffi::c_char,
                            b"<=\0".as_ptr() as *const ::core::ffi::c_char,
                        ) == 0 as ::core::ffi::c_int
                        {
                            if strcmp(left, right) <= 0 as ::core::ffi::c_int {
                                value = xstrdup(b"1\0".as_ptr() as *const ::core::ffi::c_char);
                            } else {
                                value = xstrdup(b"0\0".as_ptr() as *const ::core::ffi::c_char);
                            }
                        } else if strcmp(
                            &raw mut (*cmp).modifier as *mut ::core::ffi::c_char,
                            b">=\0".as_ptr() as *const ::core::ffi::c_char,
                        ) == 0 as ::core::ffi::c_int
                        {
                            if strcmp(left, right) >= 0 as ::core::ffi::c_int {
                                value = xstrdup(b"1\0".as_ptr() as *const ::core::ffi::c_char);
                            } else {
                                value = xstrdup(b"0\0".as_ptr() as *const ::core::ffi::c_char);
                            }
                        } else if strcmp(
                            &raw mut (*cmp).modifier as *mut ::core::ffi::c_char,
                            b"m\0".as_ptr() as *const ::core::ffi::c_char,
                        ) == 0 as ::core::ffi::c_int
                        {
                            value = format_match(cmp, left, right);
                        }
                        free(right as *mut ::core::ffi::c_void);
                        free(left as *mut ::core::ffi::c_void);
                        break '_done;
                    }
                } else {
                    if *copy as ::core::ffi::c_int == '?' as ::core::ffi::c_int {
                        cp = copy.offset(1 as ::core::ffi::c_int as isize);
                        loop {
                            cp2 = format_skip1(es, cp, b",\0".as_ptr() as *const ::core::ffi::c_char);
                            if cp2.is_null() {
                                format_log(
                                    es,
                                    b"format_replace\0".as_ptr() as *const ::core::ffi::c_char,
                                    |message| {
                                        message.bytes(b"no condition matched in '");
                                        message.c_str(copy.offset(1 as ::core::ffi::c_int as isize));
                                        message.bytes(b"'; using last arg");
                                    },
                                );
                                value = format_expand1(es, cp);
                                break;
                            } else {
                                condition = xstrndup(cp, cp2.offset_from(cp) as size_t);
                                format_log(
                                    es,
                                    b"format_replace\0".as_ptr() as *const ::core::ffi::c_char,
                                    |message| {
                                        message.bytes(b"condition is: ");
                                        message.c_str(condition);
                                    },
                                );
                                found = format_find(ft, condition, modifiers, time_format);
                                if found.is_null() {
                                    found = format_expand1(es, condition);
                                    if strcmp(found, condition) == 0 as ::core::ffi::c_int {
                                        free(found as *mut ::core::ffi::c_void);
                                        found = xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
                                        format_log(
                                            es,
                                            b"format_replace\0".as_ptr() as *const ::core::ffi::c_char,
                                            |message| {
                                                message.bytes(b"condition '");
                                                message.c_str(condition);
                                                message.bytes(b"' not found; assuming false");
                                            },
                                        );
                                    }
                                } else {
                                    format_log(
                                        es,
                                        b"format_replace\0".as_ptr() as *const ::core::ffi::c_char,
                                        |message| {
                                            message.bytes(b"condition '");
                                            message.c_str(condition);
                                            message.bytes(b"' found: ");
                                            message.c_str(found);
                                        },
                                    );
                                }
                                cp = cp2.offset(1 as ::core::ffi::c_int as isize);
                                cp2 = format_skip1(es, cp, b",\0".as_ptr() as *const ::core::ffi::c_char);
                                if format_true(found) != 0 {
                                    format_log(
                                        es,
                                        b"format_replace\0".as_ptr() as *const ::core::ffi::c_char,
                                        |message| {
                                            message.bytes(b"condition '");
                                            message.c_str(condition);
                                            message.bytes(b"' is true");
                                        },
                                    );
                                    if cp2.is_null() {
                                        value = format_expand1(es, cp);
                                    } else {
                                        right = xstrndup(cp, cp2.offset_from(cp) as size_t);
                                        value = format_expand1(es, right);
                                        free(right as *mut ::core::ffi::c_void);
                                    }
                                    free(condition as *mut ::core::ffi::c_void);
                                    free(found as *mut ::core::ffi::c_void);
                                    break;
                                } else {
                                    format_log(
                                        es,
                                        b"format_replace\0".as_ptr() as *const ::core::ffi::c_char,
                                        |message| {
                                            message.bytes(b"condition '");
                                            message.c_str(condition);
                                            message.bytes(b"' is false");
                                        },
                                    );
                                    free(condition as *mut ::core::ffi::c_void);
                                    free(found as *mut ::core::ffi::c_void);
                                    if cp2.is_null() {
                                        format_log(
                                            es,
                                            b"format_replace\0".as_ptr() as *const ::core::ffi::c_char,
                                            |message| {
                                                message.bytes(b"no condition matched in '");
                                                message.c_str(copy.offset(1 as ::core::ffi::c_int as isize));
                                                message.bytes(b"'; using empty string");
                                            },
                                        );
                                        value = xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
                                        break;
                                    } else {
                                        cp = cp2.offset(1 as ::core::ffi::c_int as isize);
                                    }
                                }
                            }
                        }
                    } else if !mexp.is_null() {
                        value = format_replace_expression(mexp, es, copy);
                        if value.is_null() {
                            value = xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
                        }
                    } else if !(strstr(copy, b"#{\0".as_ptr() as *const ::core::ffi::c_char)
                        as *const ::core::ffi::c_char)
                        .is_null()
                    {
                        format_log(es, b"format_replace\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                            message.bytes(b"expanding inner format '");
                            message.c_str(copy);
                            message.bytes(b"'");
                        });
                        value = format_expand1(es, copy);
                    } else {
                        value = format_find(ft, copy, modifiers, time_format);
                        if value.is_null() {
                            format_log(
                                es,
                                b"format_replace\0".as_ptr() as *const ::core::ffi::c_char,
                                |message| {
                                    message.bytes(b"format '");
                                    message.c_str(copy);
                                    message.bytes(b"' not found");
                                },
                            );
                            value = xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
                        } else {
                            format_log(
                                es,
                                b"format_replace\0".as_ptr() as *const ::core::ffi::c_char,
                                |message| {
                                    message.bytes(b"format '");
                                    message.c_str(copy);
                                    message.bytes(b"' found: ");
                                    message.c_str(value);
                                },
                            );
                        }
                    }
                    break '_done;
                }
            }
            format_log(es, b"format_replace\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                message.bytes(b"failed ");
                message.c_str(copy0);
            });
            free(sub as *mut ::core::ffi::c_void);
            format_free_modifiers(list, count);
            free(copy0 as *mut ::core::ffi::c_void);
            free(time_format as *mut ::core::ffi::c_void);
            return -1 as ::core::ffi::c_int;
        }
    }
    if modifiers & FORMAT_EXPAND as uint64_t != 0 {
        new = format_expand1(es, value);
        free(value as *mut ::core::ffi::c_void);
        value = new;
    } else if modifiers & FORMAT_EXPANDTIME as uint64_t != 0 {
        format_copy_state(&raw mut next, es, FORMAT_EXPAND_TIME);
        new = format_expand1(&raw mut next, value);
        free(value as *mut ::core::ffi::c_void);
        value = new;
    }
    i = 0 as u_int;
    while i < nsub {
        left = format_expand1(
            es,
            *(**sub.offset(i as isize))
                .argv
                .offset(0isize),
        );
        right = format_expand1(
            es,
            *(**sub.offset(i as isize))
                .argv
                .offset(1isize),
        );
        new = format_sub(*sub.offset(i as isize), value, left, right);
        format_log(es, b"format_replace\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            message.bytes(b"substitute '");
            message.c_str(left);
            message.bytes(b"' to '");
            message.c_str(right);
            message.bytes(b"': ");
            message.c_str(new);
        });
        free(value as *mut ::core::ffi::c_void);
        value = new;
        free(right as *mut ::core::ffi::c_void);
        free(left as *mut ::core::ffi::c_void);
        i = i.wrapping_add(1);
    }
    if limit > 0 as ::core::ffi::c_int {
        new = format_trim_left(value, limit as u_int);
        if !marker.is_null() && strcmp(new, value) != 0 as ::core::ffi::c_int {
            free(value as *mut ::core::ffi::c_void);
            xasprintf(&raw mut value, b"%s%s\0".as_ptr() as *const ::core::ffi::c_char, new, marker);
            free(new as *mut ::core::ffi::c_void);
        } else {
            free(value as *mut ::core::ffi::c_void);
            value = new;
        }
        format_log(es, b"format_replace\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            write!(message, "applied length limit {limit}: ");
            message.c_str(value);
        });
    } else if limit < 0 as ::core::ffi::c_int {
        new = format_trim_right(value, -limit as u_int);
        if !marker.is_null() && strcmp(new, value) != 0 as ::core::ffi::c_int {
            free(value as *mut ::core::ffi::c_void);
            xasprintf(&raw mut value, b"%s%s\0".as_ptr() as *const ::core::ffi::c_char, marker, new);
            free(new as *mut ::core::ffi::c_void);
        } else {
            free(value as *mut ::core::ffi::c_void);
            value = new;
        }
        format_log(es, b"format_replace\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            write!(message, "applied length limit {limit}: ");
            message.c_str(value);
        });
    }
    if width > 0 as ::core::ffi::c_int {
        new = utf8_padcstr(value, width as u_int);
        free(value as *mut ::core::ffi::c_void);
        value = new;
        format_log(es, b"format_replace\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            write!(message, "applied padding width {width}: ");
            message.c_str(value);
        });
    } else if width < 0 as ::core::ffi::c_int {
        new = utf8_rpadcstr(value, -width as u_int);
        free(value as *mut ::core::ffi::c_void);
        value = new;
        format_log(es, b"format_replace\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            write!(message, "applied padding width {width}: ");
            message.c_str(value);
        });
    }
    if modifiers & FORMAT_LENGTH as uint64_t != 0 {
        xasprintf(&raw mut new, b"%zu\0".as_ptr() as *const ::core::ffi::c_char, strlen(value));
        free(value as *mut ::core::ffi::c_void);
        value = new;
        format_log(es, b"format_replace\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            message.bytes(b"replacing with length: ");
            message.c_str(new);
        });
    }
    if modifiers & FORMAT_WIDTH as uint64_t != 0 {
        xasprintf(&raw mut new, b"%u\0".as_ptr() as *const ::core::ffi::c_char, format_width(value));
        free(value as *mut ::core::ffi::c_void);
        value = new;
        format_log(es, b"format_replace\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            message.bytes(b"replacing with width: ");
            message.c_str(new);
        });
    }
    valuelen = strlen(value);
    while (*len).wrapping_sub(*off) < valuelen.wrapping_add(1 as size_t) {
        *buf = xreallocarray(*buf as *mut ::core::ffi::c_void, 2 as size_t, *len) as *mut ::core::ffi::c_char;
        *len = (*len).wrapping_mul(2 as size_t);
    }
    memcpy(
        (*buf).offset(*off as isize) as *mut ::core::ffi::c_void,
        value as *const ::core::ffi::c_void,
        valuelen,
    );
    *off = (*off).wrapping_add(valuelen);
    format_log(es, b"format_replace\0".as_ptr() as *const ::core::ffi::c_char, |message| {
        message.bytes(b"replaced '");
        message.c_str(copy0);
        message.bytes(b"' with '");
        message.c_str(value);
        message.bytes(b"'");
    });
    free(value as *mut ::core::ffi::c_void);
    free(sub as *mut ::core::ffi::c_void);
    format_free_modifiers(list, count);
    free(copy0 as *mut ::core::ffi::c_void);
    free(time_format as *mut ::core::ffi::c_void);
    return 0 as ::core::ffi::c_int;
}
unsafe extern "C" fn format_expand1(
    mut es: *mut format_expand_state,
    mut fmt: *const ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let mut ft: *mut format_tree = (*es).ft;
    let mut buf: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut out: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut name: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut ptr: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut s: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut style_end: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut off: size_t = 0;
    let mut len: size_t = 0;
    let mut n: size_t = 0;
    let mut outlen: size_t = 0;
    let mut ch: ::core::ffi::c_int = 0;
    let mut brackets: ::core::ffi::c_int = 0;
    let mut expanded: [::core::ffi::c_char; 8192] = [0; 8192];
    if fmt.is_null()
        || *fmt as ::core::ffi::c_int == '\0' as ::core::ffi::c_int
        || format_check_time(es, ::core::ptr::null_mut::<u_int>()) == 0
    {
        return xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
    }
    if (*es).r#loop == FORMAT_LOOP_LIMIT as u_int {
        format_log(es, b"format_expand1\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            // `%u` reinterprets the signed loop-limit constant.
            write!(message, "reached loop limit ({})", FORMAT_LOOP_LIMIT as u32);
        });
        return xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
    }
    (*es).r#loop = (*es)
        .r#loop
        .wrapping_add(1);
    format_log(es, b"format_expand1\0".as_ptr() as *const ::core::ffi::c_char, |message| {
        message.bytes(b"expanding format: ");
        message.c_str(fmt);
    });
    if (*es).flags & FORMAT_EXPAND_TIME != 0
        && !(strchr(fmt, '%' as ::core::ffi::c_int) as *const ::core::ffi::c_char).is_null()
    {
        if (*es).time == 0 as time_t {
            (*es).time = time(::core::ptr::null_mut::<time_t>());
            localtime_r(&raw mut (*es).time, &raw mut (*es).tm);
        }
        if format_strftime(
            &raw mut expanded as *mut ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 8192]>(),
            fmt,
            &raw mut (*es).tm,
        ) == 0 as size_t
        {
            format_log(es, b"format_expand1\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                message.bytes(b"format is too long")
            });
            return xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
        }
        if format_logging(ft) != 0
            && strcmp(&raw mut expanded as *mut ::core::ffi::c_char, fmt) != 0 as ::core::ffi::c_int
        {
            format_log(es, b"format_expand1\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                message.bytes(b"after time expanded: ");
                message.c_str(&raw mut expanded as *mut ::core::ffi::c_char);
            });
        }
        fmt = &raw mut expanded as *mut ::core::ffi::c_char;
    }
    len = 64 as size_t;
    buf = xmalloc(len) as *mut ::core::ffi::c_char;
    off = 0 as size_t;
    while *fmt as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
        if *fmt as ::core::ffi::c_int != '#' as ::core::ffi::c_int {
            while len.wrapping_sub(off) < 2 as size_t {
                buf =
                    xreallocarray(buf as *mut ::core::ffi::c_void, 2 as size_t, len) as *mut ::core::ffi::c_char;
                len = len.wrapping_mul(2 as size_t);
            }
            let c2rust_fresh10 = fmt;
            fmt = fmt.offset(1);
            let c2rust_fresh11 = off;
            off = off.wrapping_add(1);
            *buf.offset(c2rust_fresh11 as isize) = *c2rust_fresh10;
        } else {
            fmt = fmt.offset(1);
            if *fmt as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
                break;
            }
            let c2rust_fresh12 = fmt;
            fmt = fmt.offset(1);
            ch = *c2rust_fresh12 as u_char as ::core::ffi::c_int;
            match ch {
                40 => {
                    brackets = 1 as ::core::ffi::c_int;
                    ptr = fmt;
                    while *ptr as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
                        if *ptr as ::core::ffi::c_int == '(' as ::core::ffi::c_int {
                            brackets += 1;
                        }
                        if *ptr as ::core::ffi::c_int == ')' as ::core::ffi::c_int && {
                            brackets -= 1;
                            brackets == 0 as ::core::ffi::c_int
                        } {
                            break;
                        }
                        ptr = ptr.offset(1);
                    }
                    if *ptr as ::core::ffi::c_int != ')' as ::core::ffi::c_int
                        || brackets != 0 as ::core::ffi::c_int
                    {
                        break;
                    }
                    n = ptr.offset_from(fmt) as size_t;
                    name = xstrndup(fmt, n);
                    format_log(es, b"format_expand1\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                        message.bytes(b"found #(): ");
                        message.c_str(name);
                    });
                    if (*ft).flags & FORMAT_NOJOBS != 0 || (*es).flags & FORMAT_EXPAND_NOJOBS != 0 {
                        out = xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
                        format_log(es, b"format_expand1\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                            message.bytes(b"#() is disabled")
                        });
                    } else {
                        out = format_job_get(es, name);
                        format_log(es, b"format_expand1\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                            message.bytes(b"#() result: ");
                            message.c_str(out);
                        });
                    }
                    free(name as *mut ::core::ffi::c_void);
                    outlen = strlen(out);
                    while len.wrapping_sub(off) < outlen.wrapping_add(1 as size_t) {
                        buf = xreallocarray(buf as *mut ::core::ffi::c_void, 2 as size_t, len)
                            as *mut ::core::ffi::c_char;
                        len = len.wrapping_mul(2 as size_t);
                    }
                    memcpy(
                        buf.offset(off as isize) as *mut ::core::ffi::c_void,
                        out as *const ::core::ffi::c_void,
                        outlen,
                    );
                    off = off.wrapping_add(outlen);
                    free(out as *mut ::core::ffi::c_void);
                    fmt = fmt.offset(n.wrapping_add(1 as size_t) as isize);
                    continue;
                }
                123 => {
                    ptr = format_skip1(
                        es,
                        (fmt as *mut ::core::ffi::c_char).offset(-(2 as ::core::ffi::c_int as isize)),
                        b"}\0".as_ptr() as *const ::core::ffi::c_char,
                    );
                    if ptr.is_null() {
                        break;
                    }
                    n = ptr.offset_from(fmt) as size_t;
                    format_log(es, b"format_expand1\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                        message.bytes(b"found #{}: ");
                        message.c_str_precision(fmt, n as ::core::ffi::c_int);
                    });
                    if format_replace(es, fmt, n, &raw mut buf, &raw mut len, &raw mut off)
                        != 0 as ::core::ffi::c_int
                    {
                        break;
                    }
                    fmt = fmt.offset(n.wrapping_add(1 as size_t) as isize);
                    continue;
                }
                91 | 35 => {
                    ptr = fmt.offset(-((ch == '[' as ::core::ffi::c_int) as ::core::ffi::c_int as isize));
                    n = (2 as ::core::ffi::c_int - (ch == '[' as ::core::ffi::c_int) as ::core::ffi::c_int)
                        as size_t;
                    while *ptr as ::core::ffi::c_int == '#' as ::core::ffi::c_int {
                        ptr = ptr.offset(1);
                        n = n.wrapping_add(1);
                    }
                    if *ptr as ::core::ffi::c_int == '[' as ::core::ffi::c_int {
                        style_end = format_skip1(
                            es,
                            fmt.offset(-(2 as ::core::ffi::c_int as isize)),
                            b"]\0".as_ptr() as *const ::core::ffi::c_char,
                        );
                        format_log(es, b"format_expand1\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                            write!(message, "found #*{n}[")
                        });
                        while len.wrapping_sub(off) < n.wrapping_add(2 as size_t) {
                            buf = xreallocarray(buf as *mut ::core::ffi::c_void, 2 as size_t, len)
                                as *mut ::core::ffi::c_char;
                            len = len.wrapping_mul(2 as size_t);
                        }
                        memcpy(
                            buf.offset(off as isize) as *mut ::core::ffi::c_void,
                            fmt.offset(-(2 as ::core::ffi::c_int as isize)) as *const ::core::ffi::c_void,
                            n.wrapping_add(1 as size_t),
                        );
                        off = off.wrapping_add(n.wrapping_add(1 as size_t));
                        fmt = ptr.offset(1 as ::core::ffi::c_int as isize);
                        continue;
                    }
                }
                125 | 44 => {}
                _ => {
                    s = ::core::ptr::null::<::core::ffi::c_char>();
                    if fmt > style_end {
                        if ch >= 'A' as ::core::ffi::c_int && ch <= 'Z' as ::core::ffi::c_int {
                            s = format_upper[(ch - 'A' as ::core::ffi::c_int) as usize];
                        } else if ch >= 'a' as ::core::ffi::c_int && ch <= 'z' as ::core::ffi::c_int {
                            s = format_lower[(ch - 'a' as ::core::ffi::c_int) as usize];
                        }
                    }
                    if s.is_null() {
                        while len.wrapping_sub(off) < 3 as size_t {
                            buf = xreallocarray(buf as *mut ::core::ffi::c_void, 2 as size_t, len)
                                as *mut ::core::ffi::c_char;
                            len = len.wrapping_mul(2 as size_t);
                        }
                        let c2rust_fresh14 = off;
                        off = off.wrapping_add(1);
                        *buf.offset(c2rust_fresh14 as isize) = '#' as ::core::ffi::c_char;
                        let c2rust_fresh15 = off;
                        off = off.wrapping_add(1);
                        *buf.offset(c2rust_fresh15 as isize) = ch as ::core::ffi::c_char;
                        continue;
                    } else {
                        n = strlen(s);
                        format_log(es, b"format_expand1\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                            message.bytes(b"found #");
                            message.narrow_char(ch);
                            message.bytes(b": ");
                            message.c_str(s);
                        });
                        if format_replace(es, s, n, &raw mut buf, &raw mut len, &raw mut off)
                            != 0 as ::core::ffi::c_int
                        {
                            break;
                        } else {
                            continue;
                        }
                    }
                }
            }
            format_log(es, b"format_expand1\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                message.bytes(b"found #");
                message.narrow_char(ch);
            });
            while len.wrapping_sub(off) < 2 as size_t {
                buf =
                    xreallocarray(buf as *mut ::core::ffi::c_void, 2 as size_t, len) as *mut ::core::ffi::c_char;
                len = len.wrapping_mul(2 as size_t);
            }
            let c2rust_fresh13 = off;
            off = off.wrapping_add(1);
            *buf.offset(c2rust_fresh13 as isize) = ch as ::core::ffi::c_char;
        }
    }
    *buf.offset(off as isize) = '\0' as ::core::ffi::c_char;
    format_log(es, b"format_expand1\0".as_ptr() as *const ::core::ffi::c_char, |message| {
        message.bytes(b"result is: ");
        message.c_str(buf);
    });
    (*es).r#loop = (*es)
        .r#loop
        .wrapping_sub(1);
    return buf;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn format_expand_time(
    mut ft: *mut format_tree,
    mut fmt: *const ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let mut es: format_expand_state = format_expand_state {
        ft: ::core::ptr::null_mut::<format_tree>(),
        r#loop: 0,
        start_time: 0,
        flags: 0,
        time: 0,
        tm: tm {
            tm_sec: 0,
            tm_min: 0,
            tm_hour: 0,
            tm_mday: 0,
            tm_mon: 0,
            tm_year: 0,
            tm_wday: 0,
            tm_yday: 0,
            tm_isdst: 0,
            tm_gmtoff: 0,
            tm_zone: ::core::ptr::null::<::core::ffi::c_char>(),
        },
    };
    memset(
        &raw mut es as *mut ::core::ffi::c_void,
        0 as ::core::ffi::c_int,
        ::core::mem::size_of::<format_expand_state>(),
    );
    es.ft = ft;
    es.flags = FORMAT_EXPAND_TIME;
    es.start_time = get_timer();
    return format_expand1(&raw mut es, fmt);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn format_expand(
    mut ft: *mut format_tree,
    mut fmt: *const ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let mut es: format_expand_state = format_expand_state {
        ft: ::core::ptr::null_mut::<format_tree>(),
        r#loop: 0,
        start_time: 0,
        flags: 0,
        time: 0,
        tm: tm {
            tm_sec: 0,
            tm_min: 0,
            tm_hour: 0,
            tm_mday: 0,
            tm_mon: 0,
            tm_year: 0,
            tm_wday: 0,
            tm_yday: 0,
            tm_isdst: 0,
            tm_gmtoff: 0,
            tm_zone: ::core::ptr::null::<::core::ffi::c_char>(),
        },
    };
    memset(
        &raw mut es as *mut ::core::ffi::c_void,
        0 as ::core::ffi::c_int,
        ::core::mem::size_of::<format_expand_state>(),
    );
    es.ft = ft;
    es.flags = 0 as ::core::ffi::c_int;
    es.start_time = get_timer();
    return format_expand1(&raw mut es, fmt);
}
pub unsafe fn format_single(
    core: CoreHandle,
    item: *mut cmdq_item,
    fmt: *const ::core::ffi::c_char,
    c: *mut client,
    s: *mut session,
    wl: *mut winlink,
    wp: *mut window_pane,
) -> *mut ::core::ffi::c_char {
    let ft = format_create_defaults(core, item, c, s, wl, wp);
    let expanded = format_expand(ft, fmt);
    format_free(ft);
    expanded
}

pub unsafe fn format_single_no_jobs(
    item: *mut cmdq_item,
    fmt: *const ::core::ffi::c_char,
    c: *mut client,
    s: *mut session,
    wl: *mut winlink,
    wp: *mut window_pane,
) -> *mut ::core::ffi::c_char {
    let ft = format_create_defaults_no_jobs(item, c, s, wl, wp);
    let expanded = format_expand(ft, fmt);
    format_free(ft);
    expanded
}

pub unsafe fn format_single_from_state(
    core: CoreHandle,
    item: *mut cmdq_item,
    fmt: *const ::core::ffi::c_char,
    c: *mut client,
    fs: *mut cmd_find_state,
) -> *mut ::core::ffi::c_char {
    format_single(core, item, fmt, c, (*fs).s, (*fs).wl, (*fs).wp)
}

pub unsafe fn format_single_from_state_no_jobs(
    item: *mut cmdq_item,
    fmt: *const ::core::ffi::c_char,
    c: *mut client,
    fs: *mut cmd_find_state,
) -> *mut ::core::ffi::c_char {
    format_single_no_jobs(item, fmt, c, (*fs).s, (*fs).wl, (*fs).wp)
}

pub unsafe fn format_single_from_target(
    core: CoreHandle,
    item: *mut cmdq_item,
    fmt: *const ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let tc = cmdq_get_target_client(item);
    format_single_from_state(core, item, fmt, tc, cmdq_get_target(item))
}

pub unsafe fn format_single_from_target_no_jobs(
    item: *mut cmdq_item,
    fmt: *const ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let tc = cmdq_get_target_client(item);
    format_single_from_state_no_jobs(item, fmt, tc, cmdq_get_target(item))
}

unsafe fn format_create_defaults_with_context(
    context: FormatContext,
    item: *mut cmdq_item,
    c: *mut client,
    s: *mut session,
    wl: *mut winlink,
    wp: *mut window_pane,
) -> *mut format_tree {
    let tree_client = if item.is_null() {
        ::core::ptr::null_mut()
    } else {
        cmdq_get_client(item)
    };
    let ft = format_create_with_context(context, tree_client, item, FORMAT_NONE, 0);
    format_defaults(ft, c, s, wl, wp);
    ft
}

pub unsafe fn format_create_defaults(
    core: CoreHandle,
    item: *mut cmdq_item,
    c: *mut client,
    s: *mut session,
    wl: *mut winlink,
    wp: *mut window_pane,
) -> *mut format_tree {
    format_create_defaults_with_context(FormatContext::Jobs(core), item, c, s, wl, wp)
}

pub unsafe fn format_create_defaults_no_jobs(
    item: *mut cmdq_item,
    c: *mut client,
    s: *mut session,
    wl: *mut winlink,
    wp: *mut window_pane,
) -> *mut format_tree {
    format_create_defaults_with_context(FormatContext::NoJobs, item, c, s, wl, wp)
}

pub unsafe fn format_create_from_state(
    core: CoreHandle,
    item: *mut cmdq_item,
    c: *mut client,
    fs: *mut cmd_find_state,
) -> *mut format_tree {
    format_create_defaults(core, item, c, (*fs).s, (*fs).wl, (*fs).wp)
}

pub unsafe fn format_create_from_state_no_jobs(
    item: *mut cmdq_item,
    c: *mut client,
    fs: *mut cmd_find_state,
) -> *mut format_tree {
    format_create_defaults_no_jobs(item, c, (*fs).s, (*fs).wl, (*fs).wp)
}

pub unsafe fn format_create_from_target(core: CoreHandle, item: *mut cmdq_item) -> *mut format_tree {
    let tc = cmdq_get_target_client(item);
    format_create_from_state(core, item, tc, cmdq_get_target(item))
}

pub unsafe fn format_create_from_target_no_jobs(item: *mut cmdq_item) -> *mut format_tree {
    let tc = cmdq_get_target_client(item);
    format_create_from_state_no_jobs(item, tc, cmdq_get_target(item))
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn format_defaults(
    mut ft: *mut format_tree,
    mut c: *mut client,
    mut s: *mut session,
    mut wl: *mut winlink,
    mut wp: *mut window_pane,
) {
    let mut pb: *mut paste_buffer = ::core::ptr::null_mut::<paste_buffer>();
    if !c.is_null()
        && !(*c)
            .name
            .is_null()
    {
        log_debug(
            b"%s: c=%s\0".as_ptr() as *const ::core::ffi::c_char,
            b"format_defaults\0".as_ptr() as *const ::core::ffi::c_char,
            (*c).name,
        );
    } else {
        log_debug(
            b"%s: c=none\0".as_ptr() as *const ::core::ffi::c_char,
            b"format_defaults\0".as_ptr() as *const ::core::ffi::c_char,
        );
    }
    if !s.is_null() {
        log_debug(
            b"%s: s=$%u\0".as_ptr() as *const ::core::ffi::c_char,
            b"format_defaults\0".as_ptr() as *const ::core::ffi::c_char,
            (*s).id
                .get(),
        );
    } else {
        log_debug(
            b"%s: s=none\0".as_ptr() as *const ::core::ffi::c_char,
            b"format_defaults\0".as_ptr() as *const ::core::ffi::c_char,
        );
    }
    if !wl.is_null() {
        log_debug(
            b"%s: wl=%u\0".as_ptr() as *const ::core::ffi::c_char,
            b"format_defaults\0".as_ptr() as *const ::core::ffi::c_char,
            (*wl).idx,
        );
    } else {
        log_debug(
            b"%s: wl=none\0".as_ptr() as *const ::core::ffi::c_char,
            b"format_defaults\0".as_ptr() as *const ::core::ffi::c_char,
        );
    }
    if !wp.is_null() {
        log_debug(
            b"%s: wp=%%%u\0".as_ptr() as *const ::core::ffi::c_char,
            b"format_defaults\0".as_ptr() as *const ::core::ffi::c_char,
            (*wp)
                .id
                .get(),
        );
    } else {
        log_debug(
            b"%s: wp=none\0".as_ptr() as *const ::core::ffi::c_char,
            b"format_defaults\0".as_ptr() as *const ::core::ffi::c_char,
        );
    }
    if !c.is_null() && !s.is_null() && (*c).session != s {
        log_debug(
            b"%s: session does not match\0".as_ptr() as *const ::core::ffi::c_char,
            b"format_defaults\0".as_ptr() as *const ::core::ffi::c_char,
        );
    }
    if !wp.is_null() {
        (*ft).r#type = format_type::FORMAT_TYPE_PANE;
    } else if !wl.is_null() {
        (*ft).r#type = format_type::FORMAT_TYPE_WINDOW;
    } else if !s.is_null() {
        (*ft).r#type = format_type::FORMAT_TYPE_SESSION;
    } else {
        (*ft).r#type = format_type::FORMAT_TYPE_UNKNOWN;
    }
    if s.is_null() && !c.is_null() {
        s = (*c).session;
    }
    if wl.is_null() && !s.is_null() {
        wl = (*s).curw;
    }
    if wp.is_null() && !wl.is_null() {
        wp = (*(*wl).window).active;
    }
    if !c.is_null() {
        format_defaults_client(ft, c);
    }
    if !s.is_null() {
        format_defaults_session(ft, s);
    }
    if !wl.is_null() {
        format_defaults_winlink(ft, wl);
    }
    if !wp.is_null() {
        format_defaults_pane(ft, wp);
    }
    pb = paste_get_top(::core::ptr::null_mut::<*mut ::core::ffi::c_char>());
    if !pb.is_null() {
        format_defaults_paste_buffer(ft, pb);
    }
}
unsafe extern "C" fn format_defaults_session(mut ft: *mut format_tree, mut s: *mut session) {
    (*ft).s = s;
}
unsafe extern "C" fn format_defaults_client(mut ft: *mut format_tree, mut c: *mut client) {
    if (*ft)
        .s
        .is_null()
    {
        (*ft).s = (*c).session;
    }
    (*ft).c = c;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn format_defaults_window(mut ft: *mut format_tree, mut w: *mut window) {
    (*ft).w = w;
}
unsafe extern "C" fn format_defaults_winlink(mut ft: *mut format_tree, mut wl: *mut winlink) {
    if (*ft)
        .w
        .is_null()
    {
        format_defaults_window(ft, (*wl).window);
    }
    (*ft).wl = wl;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn format_defaults_pane(mut ft: *mut format_tree, mut wp: *mut window_pane) {
    let mut wme: *mut window_mode_entry = ::core::ptr::null_mut::<window_mode_entry>();
    if (*ft)
        .w
        .is_null()
    {
        format_defaults_window(ft, (*wp).window);
    }
    (*ft).wp = wp;
    wme = (*wp)
        .modes
        .tqh_first;
    if !wme.is_null()
        && (*(*wme).mode)
            .formats
            .is_some()
    {
        (*(*wme).mode)
            .formats
            .expect("non-null function pointer")(wme, ft);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn format_defaults_paste_buffer(mut ft: *mut format_tree, mut pb: *mut paste_buffer) {
    (*ft).pb = pb;
}
unsafe extern "C" fn format_is_word_separator(
    mut ws: *const ::core::ffi::c_char,
    mut gc: *const Cell,
) -> ::core::ffi::c_int {
    if utf8_cstrhas(ws, &raw const (*gc).character) != 0 {
        return 1 as ::core::ffi::c_int;
    }
    if (*gc)
        .flags
        .contains(CellFlags::TAB)
    {
        return 1 as ::core::ffi::c_int;
    }
    return ((*gc)
        .character
        .len() as ::core::ffi::c_int
        == 1 as ::core::ffi::c_int
        && (*gc)
            .character
            .first_byte() as ::core::ffi::c_int
            == ' ' as ::core::ffi::c_int) as ::core::ffi::c_int;
}
/// The scratch array the two grid walks below filled cell by cell, and the walk
/// `utf8_tocstr` then made over it.
///
/// C kept whole `Utf8Char` cells and only turned them into bytes at the end,
/// where that second walk stopped at the first cell whose `size` was 0: the
/// terminator slot written past the last cell, but equally a collected cell
/// that carries no bytes of its own. Appending each cell's bytes as it arrives
/// keeps that rule at the step which decides it, and leaves one buffer where C
/// grew two.
struct GridCells {
    bytes: Vec<u8>,
    /// Cells collected, not bytes: C produced a value as soon as one cell had
    /// been appended, including a cell that contributed nothing.
    collected: usize,
    /// Set by the first zero-size cell, which ends `utf8_tocstr`'s walk. Later
    /// cells are still collected, but none of their bytes are visible.
    ended: bool,
}

impl GridCells {
    fn new() -> Self {
        Self {
            bytes: Vec::new(),
            collected: 0,
            ended: false,
        }
    }

    /// Appends one cell.
    ///
    /// A refused growth still ends the process under `xreallocarray`'s own
    /// diagnostic rather than aborting inside the allocator. The size reported
    /// is this buffer's: the bytes are owned here now, so neither the cell array
    /// nor `utf8_tocstr`'s second buffer is allocated any more.
    fn push(&mut self, data: &Utf8Char) {
        self.collected += 1;
        if self.ended {
            return;
        }
        if data.is_empty() {
            self.ended = true;
            return;
        }

        let appended = data.as_bytes();
        if self
            .bytes
            .try_reserve(appended.len())
            .is_err()
        {
            // `errno` is the refused allocation's, as it was when `reallocarray`
            // returned NULL under C.
            unsafe {
                fatal(
                    c"xreallocarray: allocating %zu bytes".as_ptr(),
                    (self
                        .bytes
                        .len()
                        + appended.len()) as size_t,
                );
            }
        }
        self.bytes
            .extend_from_slice(appended);
    }

    /// The collected value, or nothing when the walk reached no cell at all.
    /// That is how C told a missing word or line from an empty one, so a walk
    /// that collected only zero-size cells still has a value.
    ///
    /// The bytes are already owned here. What remains is the terminated copy
    /// `utf8_tocstr` finished with `xreallocarray`, cut at the first NUL the way
    /// a C string reader stops. That failure is not `xvasprintf`: this value was
    /// not composed by a format callback.
    fn into_value(self) -> Option<CString> {
        if self.collected == 0 {
            return None;
        }
        Some(reallocated_value(self.bytes))
    }
}

/// The word at given coordinates: the cells around them that no word separator
/// interrupts, following a wrapped line in either direction.
pub unsafe fn format_grid_word(gd: *mut Grid, mut x: u_int, mut y: u_int) -> Option<CString> {
    let mut gc = Cell::default();
    let ws = options_get_string(global_s_options, c"word-separators".as_ptr());
    let mut gl: *const Line;

    // Step 1: walk back to the separator in front of the word. Reaching the
    // start of the text instead leaves `found` unset, so the collecting walk
    // starts on the current cell rather than after it.
    let mut found = false;
    loop {
        grid_get_cell(gd, x, y, &raw mut gc);
        if !gc
            .flags
            .contains(CellFlags::PADDING)
            && format_is_word_separator(ws, &raw mut gc) != 0
        {
            found = true;
            break;
        }
        if x == 0 as u_int {
            if y == 0 as u_int {
                break;
            }
            gl = grid_peek_line(gd, y - 1);
            if !(*gl)
                .flags
                .contains(LineFlags::WRAPPED)
            {
                break;
            }
            y -= 1;
            x = grid_line_length(gd, y);
            if x == 0 as u_int {
                break;
            }
        }
        x -= 1;
    }

    // Step 2: collect forward until the next separator or the end of the
    // wrapped line. Padding cells belong to the character before them, so they
    // are stepped over rather than collected.
    let mut cells = GridCells::new();
    loop {
        if found {
            let end = grid_line_length(gd, y);
            if end == 0 as u_int || x == end - 1 {
                if y == (*gd).history_size + (*gd).height - 1 {
                    break;
                }
                gl = grid_peek_line(gd, y);
                if !(*gl)
                    .flags
                    .contains(LineFlags::WRAPPED)
                {
                    break;
                }
                y += 1;
                x = 0 as u_int;
            } else {
                x += 1;
            }
        }
        found = true;

        grid_get_cell(gd, x, y, &raw mut gc);
        if gc
            .flags
            .contains(CellFlags::PADDING)
        {
            continue;
        }
        if format_is_word_separator(ws, &raw mut gc) != 0 {
            break;
        }
        cells.push(&gc.character);
    }
    cells.into_value()
}

/// The line at the given coordinate, up to its last used cell.
pub unsafe fn format_grid_line(gd: *mut Grid, y: u_int) -> Option<CString> {
    let mut gc = Cell::default();
    let mut cells = GridCells::new();

    let mut x = 0 as u_int;
    while x < grid_line_length(gd, y) {
        grid_get_cell(gd, x, y, &raw mut gc);
        if !gc
            .flags
            .contains(CellFlags::PADDING)
        {
            if gc
                .flags
                .contains(CellFlags::TAB)
            {
                // A tab reads back as the tab itself, not as the spacing the
                // cell holds.
                let mut tab = Cell::default().character;
                utf8_set(&raw mut tab, '\t' as u_char);
                cells.push(&tab);
            } else {
                cells.push(&gc.character);
            }
        }
        x += 1;
    }
    cells.into_value()
}

/// The hyperlink at given coordinates, or nothing when the cell carries none.
pub unsafe fn format_grid_hyperlink(gd: *mut Grid, mut x: u_int, y: u_int, s: *mut Screen) -> Option<CString> {
    let mut gc = Cell::default();

    // A padding cell continues the character to its left, which is the cell
    // that carries the link.
    loop {
        grid_get_cell(gd, x, y, &raw mut gc);
        if !gc
            .flags
            .contains(CellFlags::PADDING)
        {
            break;
        }
        if x == 0 as u_int {
            return None;
        }
        x -= 1;
    }

    let links = (*s)
        .hyperlinks
        .as_mut()?;
    let hyperlink = hyperlinks_get(links, gc.link?)?;
    Some(copied_hyperlink(
        hyperlink
            .uri()
            .as_ptr(),
    ))
}

/// The URI `xstrdup` used to return.
///
/// A refused copy ends under that diagnostic. [`copied_value`] reports
/// `xvasprintf`, which is the callback helper, not this site.
///
/// # Safety
/// `uri` must point at a NUL-terminated string valid for this call.
unsafe fn copied_hyperlink(uri: *const ::core::ffi::c_char) -> CString {
    let bytes = CStr::from_ptr(uri).to_bytes_with_nul();
    let mut owned = Vec::new();
    if owned
        .try_reserve_exact(bytes.len())
        .is_err()
    {
        fatal(c"xstrdup".as_ptr());
    }
    owned.extend_from_slice(bytes);
    CString::from_vec_with_nul(owned).expect("the copy kept its single trailing NUL")
}

pub const PANE_MINIMUM: ::core::ffi::c_int = 1 as ::core::ffi::c_int;

pub const WINDOW_PANE_NO_MODE: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const PANE_ZOOMED: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const PANE_INPUTOFF: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const PANE_STATUSREADY: ::core::ffi::c_int = 0x200 as ::core::ffi::c_int;
pub const PANE_STATUSDRAWN: ::core::ffi::c_int = 0x400 as ::core::ffi::c_int;
pub const PANE_UNSEENCHANGES: ::core::ffi::c_int = 0x4000 as ::core::ffi::c_int;
pub const PANE_CMDRUNNING: ::core::ffi::c_int = 0x20000 as ::core::ffi::c_int;
pub const WINDOW_ZOOMED: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const WINLINK_BELL: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const WINLINK_ACTIVITY: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const WINLINK_SILENCE: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const WINLINK_ALERTFLAGS: ::core::ffi::c_int = WINLINK_BELL | WINLINK_ACTIVITY | WINLINK_SILENCE;
pub const WINDOW_SIZE_MANUAL: ::core::ffi::c_int = 2 as ::core::ffi::c_int;
pub const PANE_STATUS_TOP: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const PANE_STATUS_BOTTOM: ::core::ffi::c_int = 2 as ::core::ffi::c_int;
pub const PANE_SCROLLBARS_ALWAYS: ::core::ffi::c_int = 2 as ::core::ffi::c_int;
pub const LAYOUT_CELL_FLOATING: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const CLIENT_EXIT: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const CLIENT_REDRAWSTATUS: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const CLIENT_SUSPENDED: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const CLIENT_DEAD: ::core::ffi::c_int = 0x200 as ::core::ffi::c_int;
pub const CLIENT_READONLY: ::core::ffi::c_int = 0x800 as ::core::ffi::c_int;
pub const CLIENT_CONTROL: ::core::ffi::c_int = 0x2000 as ::core::ffi::c_int;
pub const CLIENT_UTF8: ::core::ffi::c_int = 0x10000 as ::core::ffi::c_int;
pub const CLIENT_CONTROL_NEWLAYOUTS: ::core::ffi::c_ulonglong = 0x800000000 as ::core::ffi::c_ulonglong;
pub const CLIENT_UNATTACHEDFLAGS: ::core::ffi::c_int = CLIENT_DEAD | CLIENT_SUSPENDED | CLIENT_EXIT;
pub const FORMAT_STATUS: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const FORMAT_FORCE: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const FORMAT_NOJOBS: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const FORMAT_VERBOSE: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const FORMAT_NONE: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const FORMAT_PANE: ::core::ffi::c_uint = 0x80000000 as ::core::ffi::c_uint;
pub const FORMAT_WINDOW: ::core::ffi::c_uint = 0x40000000 as ::core::ffi::c_uint;
pub const JOB_NOWAIT: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const LAYOUT_CUSTOM_OLD_FORMAT: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scratch_builders_preserve_raw_bytes_and_order() {
        let raw = [b'a', 0xff, b'b', 0];
        let mut buffer = vec![b'x', b','];

        unsafe {
            append_c_string_bytes(
                &mut buffer,
                raw.as_ptr()
                    .cast(),
            );
        }
        buffer.push(b',');
        append_decimal(&mut buffer, 42);

        assert_eq!(buffer, [b'x', b',', b'a', 0xff, b'b', b',', b'4', b'2']);
    }

    #[test]
    fn format_byte_boundary_adds_one_terminator_and_preserves_empty_semantics() {
        unsafe {
            let value = format_bytes(&[b'a', 0xff, b'b']);
            assert_eq!(CStr::from_ptr(value).to_bytes_with_nul(), &[b'a', 0xff, b'b', 0]);
            free(value.cast());

            let empty = format_bytes(&[]);
            assert_eq!(CStr::from_ptr(empty).to_bytes_with_nul(), &[0]);
            free(empty.cast());

            // The list callbacks report an empty join as no key at all.
            assert!(nonempty_value(&[]).is_none());
            assert_eq!(
                nonempty_value(&[b'a', 0xff]).as_deref(),
                Some(CStr::from_bytes_with_nul(&[b'a', 0xff, 0]).unwrap())
            );
        }
    }

    mod allocation {
        //! Exit behaviour of [`super::super::format_add`] when the new value cannot be allocated.
        //!
        //! The value is built in full before the entry is touched, so a refused
        //! reservation ends the process the way `xvasprintf` did and leaves any value
        //! already stored under that key in place. That is a process-level fact: each
        //! case re-runs this test binary as a child under the shared allocation
        //! interposer, which refuses exactly the one reservation under test.

        use crate::app::log::{log_add_level, log_open};
        use crate::platform::alloc_failure_harness::{
            arm_interposer, assert_timestamped_fatal, child_log, compile_interposer, new_run_root, run_child,
        };

        use super::super::*;

        /// Bytes the child's new value carries. Odd and unused by the other allocation
        /// harnesses so no unrelated reservation matches it.
        const MESSAGE_SIZE: usize = 6187;

        const CHILD_ENV: &str = "SOMA_FORMAT_ADD_ALLOC_FAILURE_CHILD";
        const CHILD_TEST: &str = "format::tests::allocation::allocation_failure_child";
        const LOG_PREFIX: &str = "tmux-format-add-allocation-";
        const PROCEEDED: &str = "proceeded";
        const KEY: &[u8] = b"kept\0";
        const EXISTING: &[u8] = b"default\0";

        #[test]
        fn value_allocation_failure_exits_like_fatal() {
            prove_fatal("format-add-value", MESSAGE_SIZE, "fatal: Cannot allocate memory: xvasprintf");
        }

        /// `try_build_c_string` copies the assembled bytes into a second buffer. That
        /// reservation is a different allocation from the ByteWriter itself.
        #[test]
        fn terminated_buffer_allocation_failure_exits_like_fatal() {
            prove_fatal("format-add-terminated", MESSAGE_SIZE + 1, "fatal: Cannot allocate memory: xvasprintf");
        }

        #[test]
        fn adding_succeeds_without_the_injected_failure() {
            let run_root = new_run_root("format-add-proceeds");

            let output = run_child(&run_root, CHILD_ENV, CHILD_TEST, MESSAGE_SIZE, None);
            let log = child_log(&run_root, LOG_PREFIX);

            assert_eq!(
                output
                    .status
                    .code(),
                Some(0),
                "proceeds child did not finish normally: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
            assert!(
                !log.contains("fatal:"),
                "proceeds child reported a fatal without an injected failure:\n{log}",
            );
            assert!(
                run_root
                    .join(PROCEEDED)
                    .is_file(),
                "proceeds child never finished format_add",
            );

            std::fs::remove_dir_all(&run_root).expect("failed to clean format-add allocation directory");
        }

        fn prove_fatal(case: &str, fail_size: usize, expected_fatal: &str) {
            let run_root = new_run_root(case);
            let preload = compile_interposer(&run_root);

            let output = run_child(&run_root, CHILD_ENV, CHILD_TEST, fail_size, Some(&preload));
            let log = child_log(&run_root, LOG_PREFIX);

            assert_eq!(
                output
                    .status
                    .code(),
                Some(1),
                "{case} refused allocation did not exit like fatal: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(
                !stderr.contains("memory allocation of"),
                "{case} aborted in the allocator instead of exiting like fatal:\n{stderr}",
            );
            assert_timestamped_fatal(&log, expected_fatal);
            assert!(
                !run_root
                    .join(PROCEEDED)
                    .exists(),
                "{case} finished format_add after a refused allocation",
            );

            std::fs::remove_dir_all(&run_root).expect("failed to clean format-add allocation directory");
        }

        #[test]
        fn allocation_failure_child() {
            if std::env::var_os(CHILD_ENV).is_none() {
                return;
            }
            unsafe {
                log_add_level();
                log_open(c"format-add-allocation".as_ptr());
            }

            let mut text = Vec::with_capacity(2 * MESSAGE_SIZE);
            text.resize(MESSAGE_SIZE, b'x');

            unsafe {
                let ft = format_create_no_jobs(::core::ptr::null_mut(), ::core::ptr::null_mut(), 0, 0);
                format_add(
                    ft,
                    KEY.as_ptr()
                        .cast(),
                    |message| {
                        message.c_str(
                            EXISTING
                                .as_ptr()
                                .cast(),
                        )
                    },
                );
                arm_interposer();
                format_add(
                    ft,
                    KEY.as_ptr()
                        .cast(),
                    |message| message.bytes(&text),
                );
                format_free(ft);
            }

            std::fs::write(PROCEEDED, b"1").expect("failed to record format-add allocation progress");
        }
    }

    mod entry {
        //! Ownership and read order of the entries a caller adds to a format tree.
        //!
        //! These entries used to be `malloc` blocks in a btree with C-owned
        //! key and value strings; they are now owned by the tree itself. The checks
        //! here are the behaviour that had to survive that move: the raw byte order of
        //! the keys, which producer wins when a key is added twice, when a lazy
        //! callback runs and what its result caches as, and which entries `format_each`
        //! and `format_merge` are allowed to see.

        use core::ffi::c_char;
        use core::sync::atomic::{AtomicUsize, Ordering};
        use std::ffi::{CStr, CString};
        use std::sync::Once;

        use super::super::*;

        /// One entry exactly as the tree stores it: raw key bytes, the value if one is
        /// resolved, the timestamp, and whether a lazy callback is still attached.
        type Stored = (Vec<u8>, Option<Vec<u8>>, time_t, bool);

        /// One `(key, value)` pair as `format_each` reported it. A value C passed as
        /// NULL stays apart from an empty string.
        type Reported = (Vec<u8>, Option<Vec<u8>>);

        /// A lazy value together with the number of times a tree has asked for it.
        ///
        /// A [`StringCallback`] carries no argument, so each test that counts its
        /// callback needs its own source and its own shim below.
        struct LazySource {
            calls: AtomicUsize,
            /// `None` is the callback that yields no value at all.
            value: Option<&'static CStr>,
        }

        impl LazySource {
            const fn new(value: Option<&'static CStr>) -> Self {
                Self {
                    calls: AtomicUsize::new(0),
                    value,
                }
            }

            /// Produces the value a real callback would return.
            fn produce(&self) -> Option<CString> {
                self.calls
                    .fetch_add(1, Ordering::SeqCst);
                self.value
                    .map(CString::from)
            }

            fn calls(&self) -> usize {
                self.calls
                    .load(Ordering::SeqCst)
            }
        }

        static STRING_SOURCE: LazySource = LazySource::new(Some(c"lazy value"));
        static NULL_SOURCE: LazySource = LazySource::new(None);
        static EMPTY_SOURCE: LazySource = LazySource::new(Some(c""));
        /// Its own source, so the test that counts `STRING_SOURCE` is not disturbed by
        /// this one running beside it.
        static EACH_SOURCE: LazySource = LazySource::new(Some(c"lazy value"));
        static MERGE_SOURCE: LazySource = LazySource::new(Some(c"never merged"));
        static REPLACED_SOURCE: LazySource = LazySource::new(Some(c"replaced"));

        unsafe fn string_source_cb(_ft: *mut format_tree) -> Option<CString> {
            STRING_SOURCE.produce()
        }

        unsafe fn null_source_cb(_ft: *mut format_tree) -> Option<CString> {
            NULL_SOURCE.produce()
        }

        unsafe fn empty_source_cb(_ft: *mut format_tree) -> Option<CString> {
            EMPTY_SOURCE.produce()
        }

        unsafe fn each_source_cb(_ft: *mut format_tree) -> Option<CString> {
            EACH_SOURCE.produce()
        }

        unsafe fn merge_source_cb(_ft: *mut format_tree) -> Option<CString> {
            MERGE_SOURCE.produce()
        }

        unsafe fn replaced_source_cb(_ft: *mut format_tree) -> Option<CString> {
            REPLACED_SOURCE.produce()
        }

        /// Walks the whole tree and keeps every pair in the order it was reported.
        unsafe fn collect(ft: *mut format_tree) -> Vec<Reported> {
            let mut collected: Vec<Reported> = Vec::new();
            unsafe {
                format_each(ft, |key, value| {
                    collected.push((
                        key.to_bytes()
                            .to_vec(),
                        value.map(|value| {
                            value
                                .to_bytes()
                                .to_vec()
                        }),
                    ));
                });
            }
            collected
        }

        /// Makes the builtin table safe to run against a bare tree.
        ///
        /// The table runs before the tree's own entries and reads server globals
        /// directly. `socket_path` is the only one a tree with no client, session or
        /// window still reaches, and a running server always had it set by the time any
        /// format was expanded.
        ///
        /// Nothing else is installed here on purpose: the option sets and the
        /// environment are owned by scoped guards in other modules, and leaving one of
        /// them behind would break them. A single-key read, which consults those, is
        /// covered by the upstream regression suite against a real server instead.
        fn arm_builtin_table() {
            static ARMED: Once = Once::new();
            ARMED.call_once(|| unsafe {
                crate::app::tmux::socket_path = c"/nonexistent/soma-format-entry-tests".as_ptr();
            });
        }

        /// A tree with no client, session, window or item, so nothing but the entries
        /// under test can answer a read.
        unsafe fn tree() -> *mut format_tree {
            unsafe { format_create_no_jobs(::core::ptr::null_mut(), ::core::ptr::null_mut(), 0, 0) }
        }

        unsafe fn stored(ft: *mut format_tree) -> Vec<Stored> {
            unsafe { &(*ft).entries }
                .iter()
                .map(|entry| {
                    (
                        entry
                            .key
                            .as_bytes()
                            .to_vec(),
                        entry
                            .value
                            .as_ref()
                            .map(|value| {
                                value
                                    .as_bytes()
                                    .to_vec()
                            }),
                        entry.time,
                        entry
                            .cb
                            .is_some(),
                    )
                })
                .collect()
        }

        /// Adds a plain string value through the entry point the callers use.
        unsafe fn add_value(ft: *mut format_tree, key: &[u8], value: &[u8]) {
            unsafe {
                format_add(
                    ft,
                    key.as_ptr()
                        .cast::<c_char>(),
                    |message| {
                        message.c_str(
                            value
                                .as_ptr()
                                .cast::<c_char>(),
                        )
                    },
                )
            };
        }

        unsafe fn add_time(ft: *mut format_tree, key: &[u8], seconds: time_t) {
            unsafe {
                format_add_time(
                    ft,
                    key.as_ptr()
                        .cast::<c_char>(),
                    seconds,
                )
            };
        }

        unsafe fn add_lazy(ft: *mut format_tree, key: &[u8], cb: StringCallback) {
            unsafe {
                format_add_cb(
                    ft,
                    key.as_ptr()
                        .cast::<c_char>(),
                    cb,
                )
            };
        }

        /// `strcmp` ordered the C tree by unsigned bytes, so a key is neither folded
        /// nor required to be UTF-8, and a byte above 0x7f sorts last.
        #[test]
        fn entries_are_ordered_by_raw_key_bytes() {
            unsafe {
                let ft = tree();
                add_value(ft, b"beta\0", b"2\0");
                add_value(ft, b"\x80high\0", b"3\0");
                add_value(ft, b"Beta\0", b"1\0");
                add_value(ft, b"alpha\0", b"0\0");

                let keys: Vec<Vec<u8>> = stored(ft)
                    .into_iter()
                    .map(|entry| entry.0)
                    .collect();
                assert_eq!(
                    keys,
                    vec![b"Beta".to_vec(), b"alpha".to_vec(), b"beta".to_vec(), b"\x80high".to_vec(),]
                );
                format_free(ft);
            }
        }

        /// A value is kept as the bytes it arrived as, including bytes that are not
        /// valid UTF-8.
        #[test]
        fn a_value_keeps_its_raw_bytes() {
            unsafe {
                let ft = tree();
                add_value(ft, b"raw\0", b"\xff\xfe ok\0");

                assert_eq!(stored(ft), vec![(b"raw".to_vec(), Some(b"\xff\xfe ok".to_vec()), 0, false)]);
                format_free(ft);
            }
        }

        /// A lazy value is computed on the first read and cached, so the callback runs
        /// once however often the tree is read.
        #[test]
        fn a_lazy_entry_is_computed_once_and_cached() {
            unsafe {
                let ft = tree();
                add_lazy(ft, b"lazy\0", string_source_cb);
                assert_eq!(
                    stored(ft),
                    vec![(b"lazy".to_vec(), None, 0, true)],
                    "adding must not compute the value"
                );
                assert_eq!(STRING_SOURCE.calls(), 0);

                format_entry_resolve(ft, 0);
                format_entry_resolve(ft, 0);

                assert_eq!(STRING_SOURCE.calls(), 1);
                assert_eq!(
                    stored(ft),
                    vec![(b"lazy".to_vec(), Some(b"lazy value".to_vec()), 0, true)],
                    "the callback stays attached, the cache answers"
                );
                format_free(ft);
            }
        }

        /// A callback that yields NULL caches the empty string, which is what stops it
        /// from running again.
        #[test]
        fn a_null_lazy_result_caches_as_the_empty_string() {
            unsafe {
                let ft = tree();
                add_lazy(ft, b"empty\0", null_source_cb);

                format_entry_resolve(ft, 0);
                format_entry_resolve(ft, 0);

                assert_eq!(NULL_SOURCE.calls(), 1);
                assert_eq!(stored(ft), vec![(b"empty".to_vec(), Some(Vec::new()), 0, true)]);
                format_free(ft);
            }
        }

        /// Adding a key twice replaces the whole entry, whichever producer is on each
        /// side: no value, timestamp or cached lazy result survives the replacement.
        #[test]
        fn adding_a_key_twice_replaces_every_part_of_the_entry() {
            unsafe {
                let ft = tree();

                add_lazy(ft, b"key\0", replaced_source_cb);
                format_entry_resolve(ft, 0);
                assert_eq!(REPLACED_SOURCE.calls(), 1);
                add_value(ft, b"key\0", b"plain\0");
                assert_eq!(
                    stored(ft),
                    vec![(b"key".to_vec(), Some(b"plain".to_vec()), 0, false)],
                    "a value drops both the callback and its cached result"
                );

                add_time(ft, b"key\0", 1234);
                assert_eq!(
                    stored(ft),
                    vec![(b"key".to_vec(), None, 1234, false)],
                    "a timestamp drops the value"
                );

                add_lazy(ft, b"key\0", replaced_source_cb);
                assert_eq!(
                    stored(ft),
                    vec![(b"key".to_vec(), None, 0, true)],
                    "a lazy entry drops the timestamp"
                );
                assert_eq!(REPLACED_SOURCE.calls(), 1, "replacing must not compute");

                format_free(ft);
            }
        }

        /// A timestamp of zero is stored as it arrived. It is historically dangerous —
        /// every later read takes the value branch and finds no value at all — but
        /// normalising it here would change behaviour, so it is frozen instead.
        #[test]
        fn a_zero_timestamp_is_stored_without_a_value() {
            unsafe {
                let ft = tree();
                add_time(ft, b"never\0", 0);

                assert_eq!(stored(ft), vec![(b"never".to_vec(), None, 0, false)]);
                format_free(ft);
            }
        }

        /// Only values already resolved to a string move between trees: an unresolved
        /// callback is not computed for the merge, and a timestamp does not travel.
        #[test]
        fn merge_copies_only_resolved_values() {
            unsafe {
                let from = tree();
                add_value(from, b"copied\0", b"yes\0");
                add_lazy(from, b"lazy\0", merge_source_cb);
                add_time(from, b"stamp\0", 99);
                add_time(from, b"zero\0", 0);

                let ft = tree();
                format_merge(ft, from);

                assert_eq!(stored(ft), vec![(b"copied".to_vec(), Some(b"yes".to_vec()), 0, false)]);
                assert_eq!(MERGE_SOURCE.calls(), 0);
                assert_eq!(stored(from).len(), 4, "the source tree is only read by a merge");

                format_free(ft);
                format_free(from);
            }
        }

        /// `format_each` reports the builtin table first and the tree's own entries
        /// after it, in key order. A key both segments carry is reported twice, and the
        /// tree's entry never replaces the builtin one.
        #[test]
        fn each_reports_the_builtin_table_before_the_tree_entries() {
            arm_builtin_table();
            unsafe {
                let ft = tree();
                add_value(ft, b"host\0", b"mine\0");
                add_value(ft, b"zzz_own\0", b"last\0");
                add_lazy(ft, b"aaa_lazy\0", each_source_cb);

                let collected = collect(ft);

                let own = collected
                    .iter()
                    .position(|(key, _)| key == b"aaa_lazy")
                    .expect("the tree's own segment must be reported");
                let builtin_host = collected
                    .iter()
                    .position(|(key, _)| key == b"host")
                    .expect("the builtin table must be reported");
                assert!(builtin_host < own, "the builtin table comes before the tree's entries");
                assert_ne!(
                    collected[builtin_host].1,
                    Some(b"mine".to_vec()),
                    "a tree entry must not replace the builtin value"
                );
                assert_eq!(
                    collected[own..],
                    [
                        (b"aaa_lazy".to_vec(), Some(b"lazy value".to_vec())),
                        (b"host".to_vec(), Some(b"mine".to_vec())),
                        (b"zzz_own".to_vec(), Some(b"last".to_vec())),
                    ]
                );

                format_free(ft);
            }
        }

        /// A zero timestamp reaches the `format_each` callback as NULL, the way the C
        /// entry with no value did.
        #[test]
        fn each_reports_a_valueless_entry_as_null() {
            arm_builtin_table();
            unsafe {
                let ft = tree();
                add_time(ft, b"zzz_never\0", 0);
                add_time(ft, b"zzz_stamp\0", 4242);

                let collected = collect(ft);

                let own = collected
                    .iter()
                    .position(|(key, _)| key == b"zzz_never")
                    .expect("the tree's own segment must be reported");
                assert_eq!(
                    collected[own..],
                    [(b"zzz_never".to_vec(), None), (b"zzz_stamp".to_vec(), Some(b"4242".to_vec())),]
                );

                format_free(ft);
            }
        }

        /// A callback that yields an empty value is a value, not an absence: it caches
        /// and it reaches `format_each` as an empty string rather than as NULL.
        #[test]
        fn an_empty_lazy_result_is_a_value_and_still_runs_once() {
            arm_builtin_table();
            unsafe {
                let ft = tree();
                add_lazy(ft, b"zzz_empty\0", empty_source_cb);

                let mut collected = collect(ft);
                collected.extend(collect(ft));

                assert_eq!(EMPTY_SOURCE.calls(), 1);
                assert_eq!(
                    collected
                        .iter()
                        .filter(|(key, _)| key == b"zzz_empty")
                        .collect::<Vec<_>>(),
                    vec![&(b"zzz_empty".to_vec(), Some(Vec::new())), &(b"zzz_empty".to_vec(), Some(Vec::new())),]
                );
                format_free(ft);
            }
        }

        /// A builtin timestamp of zero is still a timestamp for `format_each`, which
        /// prints it as `0` the way C printed the seconds of its `timeval`.
        #[test]
        fn each_reports_a_zero_builtin_timestamp_as_zero() {
            arm_builtin_table();
            unsafe {
                assert_eq!(
                    (&raw const start_time)
                        .read()
                        .tv_sec,
                    0,
                    "no server has set the start time"
                );

                let ft = tree();
                let collected = collect(ft);

                assert!(
                    collected.contains(&(b"start_time".to_vec(), Some(b"0".to_vec()))),
                    "a zero builtin timestamp is reported, not skipped"
                );
                format_free(ft);
            }
        }

        /// A builtin that answers nothing is absent from the read, so the tree's own
        /// entry under the same key is the only one reported. This is the precedence a
        /// single-key read relies on to stop before the environment.
        #[test]
        fn a_builtin_that_answers_nothing_reports_only_the_tree_entry() {
            arm_builtin_table();
            unsafe {
                let ft = tree();
                // No pane is attached, so `pane_title` is a builtin with no answer.
                add_value(ft, b"pane_title\0", b"mine\0");

                let collected = collect(ft);

                assert_eq!(
                    collected
                        .iter()
                        .filter(|(key, _)| key == b"pane_title")
                        .collect::<Vec<_>>(),
                    vec![&(b"pane_title".to_vec(), Some(b"mine".to_vec()))],
                    "the builtin contributes nothing and the tree entry stands alone"
                );
                format_free(ft);
            }
        }

        /// An ordinary string builtin answers with its own value.
        #[test]
        fn an_ordinary_string_builtin_reports_its_value() {
            arm_builtin_table();
            unsafe {
                let ft = tree();

                let collected = collect(ft);

                assert!(
                    collected.contains(&(
                        b"socket_path".to_vec(),
                        Some(
                            c"/nonexistent/soma-format-entry-tests"
                                .to_bytes()
                                .to_vec()
                        ),
                    ))
                );
                format_free(ft);
            }
        }

        /// A bounded byte field has no terminator of its own: the length is the bound,
        /// and an embedded NUL still ends the value the way `%.*s` did.
        #[test]
        fn a_bounded_field_stops_at_its_length_or_at_an_embedded_nul() {
            // 32 bytes of grid cell storage, of which only the first three are the
            // character; the rest is whatever the previous cell left behind.
            let mut data = [0xffu8; 32];
            data[..3].copy_from_slice(&[0xe2, 0x82, 0xac]);
            assert_eq!(bounded_value(&data, 3).as_bytes(), &[0xe2, 0x82, 0xac]);

            let mut truncated = [0xffu8; 32];
            truncated[..3].copy_from_slice(b"a\0b");
            assert_eq!(bounded_value(&truncated, 3).as_bytes(), b"a");

            assert_eq!(bounded_value(&data, 0).as_bytes(), b"");
        }
    }

    mod grid_allocation {
        //! Exit behaviour of the grid string producers when one reservation is refused.
        //!
        //! [`super::super::format_grid_line`] and [`super::super::format_grid_hyperlink`] used to end
        //! the process under `xreallocarray` or `xstrdup`. A refused allocation still
        //! has to do that: exit 1, with that allocator's diagnostic, rather than abort
        //! inside the allocator or return no value and drop bytes already collected.
        //! Each case re-runs this binary as a child under the shared allocation
        //! interposer, which refuses exactly one reservation after the grid, the
        //! session options and the hyperlinks have already been built.

        use std::ffi::CString;
        use std::sync::MutexGuard;

        use crate::app::log::{log_add_level, log_open};
        use crate::app::server::tests::message::global_options_guard;
        use crate::app::tmux::global_s_options;
        use crate::config::options::{options_create, options_default, options_free, options_search};
        use crate::platform::alloc_failure_harness::{
            arm_interposer, assert_timestamped_fatal, child_log, compile_interposer, new_run_root, run_child,
        };
        use crate::terminal::grid::{grid_create, grid_default_cell, grid_destroy, grid_set_cell};
        use crate::terminal::hyperlinks::{Hyperlinks, hyperlinks_put};

        use super::super::*;

        /// One-byte cells in the line whose growth is refused. The 2049th cell is the
        /// step where an empty `Vec<u8>` next asks the allocator for a whole new
        /// capacity; that capacity is the reservation the interposer refuses, and it is
        /// not the byte count the diagnostic quotes.
        const LINE_CELLS: usize = 2049;

        /// The terminated copy of that line. No embedded NUL, so this is the native
        /// buffer plus the terminator, not a second copy of the old cell array.
        const FINAL_FAIL_SIZE: usize = LINE_CELLS + 1;

        /// A URI short enough for `hyperlinks_put` and odd enough that its copy is not
        /// the line's reservation. The refused size is that copy, NUL included.
        const URI_LEN: usize = 997;
        const HYPERLINK_FAIL_SIZE: usize = URI_LEN + 1;

        const CHILD_ENV: &str = "SOMA_FORMAT_GRID_ALLOC_FAILURE_CHILD";
        const LINE_CHILD: &str = "format::tests::grid_allocation::line_allocation_child";
        const HYPERLINK_CHILD: &str = "format::tests::grid_allocation::hyperlink_allocation_child";
        const LOG_PREFIX: &str = "tmux-format-grid-allocation-";
        const PROCEEDED: &str = "proceeded";
        const VALUE: &str = "value";

        #[test]
        fn a_refused_grid_growth_exits_like_fatal() {
            let (fail_size, logical) = line_growth_reservation();
            prove_fatal(
                "format-grid-growth",
                LINE_CHILD,
                fail_size,
                &format!("fatal: Cannot allocate memory: xreallocarray: allocating {logical} bytes"),
            );
        }

        #[test]
        fn a_refused_grid_cstring_exits_like_fatal() {
            prove_fatal(
                "format-grid-cstring",
                LINE_CHILD,
                FINAL_FAIL_SIZE,
                &format!("fatal: Cannot allocate memory: xreallocarray: allocating {FINAL_FAIL_SIZE} bytes"),
            );
        }

        #[test]
        fn a_refused_hyperlink_copy_exits_like_fatal() {
            prove_fatal(
                "format-grid-hyperlink",
                HYPERLINK_CHILD,
                HYPERLINK_FAIL_SIZE,
                "fatal: Cannot allocate memory: xstrdup",
            );
        }

        /// The same children and the same payloads, with nothing refused. The line
        /// keeps its raw byte, and a zero-size cell or an embedded NUL still ends the
        /// value without removing it.
        #[test]
        fn grid_producers_proceed_without_the_injected_failure() {
            prove_proceeds("format-grid-line-proceeds", LINE_CHILD, line_bytes());
            prove_proceeds("format-grid-hyperlink-proceeds", HYPERLINK_CHILD, vec![b'h'; URI_LEN]);
        }

        fn prove_fatal(case: &str, child_test: &str, fail_size: usize, expected_fatal: &str) {
            let run_root = new_run_root(case);
            let preload = compile_interposer(&run_root);

            let output = run_child(&run_root, CHILD_ENV, child_test, fail_size, Some(&preload));
            let log = child_log(&run_root, LOG_PREFIX);

            assert_eq!(
                output
                    .status
                    .code(),
                Some(1),
                "{case} refused allocation did not exit like fatal: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(
                !stderr.contains("memory allocation of"),
                "{case} aborted in the allocator instead of exiting like fatal:\n{stderr}",
            );
            assert_timestamped_fatal(&log, expected_fatal);
            assert!(
                !run_root
                    .join(PROCEEDED)
                    .exists(),
                "{case} finished the producer after a refused allocation",
            );
            assert!(
                !run_root
                    .join(VALUE)
                    .exists(),
                "{case} returned a value after a refused allocation",
            );

            std::fs::remove_dir_all(&run_root).expect("failed to clean grid allocation directory");
        }

        fn prove_proceeds(case: &str, child_test: &str, expected: Vec<u8>) {
            let run_root = new_run_root(case);

            let output = run_child(&run_root, CHILD_ENV, child_test, 0, None);
            let log = child_log(&run_root, LOG_PREFIX);

            assert_eq!(
                output
                    .status
                    .code(),
                Some(0),
                "{case} child did not finish normally: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
            assert!(
                !log.contains("fatal:"),
                "{case} child reported a fatal without an injected failure:\n{log}",
            );
            assert!(
                run_root
                    .join(PROCEEDED)
                    .is_file(),
                "{case} child never finished the producer",
            );
            let value = std::fs::read(run_root.join(VALUE)).expect("failed to read produced value");
            assert_eq!(value, expected, "{case} dropped or rewrote the produced bytes");

            std::fs::remove_dir_all(&run_root).expect("failed to clean grid allocation directory");
        }

        /// The allocator's reservation at the last growth of [`line_bytes`], and the
        /// byte count `xreallocarray`'s diagnostic quotes there. The two differ because
        /// the buffer reserves a whole capacity.
        fn line_growth_reservation() -> (usize, usize) {
            let mut probe = Vec::<u8>::new();
            let mut malloc_size = 0;
            let mut logical = 0;
            for _ in 0..LINE_CELLS {
                let before = probe.capacity();
                probe
                    .try_reserve(1)
                    .expect("probe reserve for the line growth");
                if probe.capacity() != before {
                    malloc_size = probe.capacity();
                    logical = probe.len() + 1;
                }
                probe.push(b'a');
            }
            assert_ne!(
                malloc_size, FINAL_FAIL_SIZE,
                "the growth reservation is the same size as the final copy",
            );
            assert_ne!(
                malloc_size, HYPERLINK_FAIL_SIZE,
                "the growth reservation is the same size as the hyperlink copy",
            );
            (malloc_size, logical)
        }

        fn line_bytes() -> Vec<u8> {
            let mut bytes = vec![b'a'; LINE_CELLS - 1];
            bytes.push(0xff);
            bytes
        }

        #[test]
        fn line_allocation_child() {
            if std::env::var_os(CHILD_ENV).is_none() {
                return;
            }
            open_child_log();
            let _prepared = Prepared::new();

            let gd = unsafe { grid_create(LINE_CELLS as u_int, 1, 0) };
            for (x, byte) in line_bytes()
                .into_iter()
                .enumerate()
            {
                put_cell(gd, x as u_int, &[byte], 1);
            }
            // The screen's links are not read here. Building them first keeps their
            // allocations off the reservation under test.
            let links = unsafe { Hyperlinks::new() };

            arm_interposer();
            let value = unsafe { format_grid_line(gd, 0) };
            let bytes = value
                .expect("a line of cells has a value")
                .into_bytes();
            assert_eq!(bytes, line_bytes(), "the line producer dropped raw bytes");
            std::fs::write(VALUE, &bytes).expect("failed to record the line value");

            assert_size_zero_sentinel_and_first_nul();

            drop(links);
            unsafe { grid_destroy(gd) };
            std::fs::write(PROCEEDED, b"1").expect("failed to record line progress");
        }

        #[test]
        fn hyperlink_allocation_child() {
            if std::env::var_os(CHILD_ENV).is_none() {
                return;
            }
            open_child_log();
            let _prepared = Prepared::new();

            let gd = unsafe { grid_create(4, 1, 0) };
            let mut screen = Screen::default();
            let uri = CString::new(vec![b'h'; URI_LEN]).expect("the URI has no NUL");
            unsafe {
                screen.hyperlinks = Some(Hyperlinks::new());
                let inner = hyperlinks_put(screen.hyperlinks_ptr(), uri.as_ptr(), c"id".as_ptr());
                assert!(inner.is_some(), "hyperlinks_put rejected the URI");
                let mut gc = grid_default_cell;
                gc.character
                    .set_bytes(b"a");
                gc.link = inner;
                grid_set_cell(gd, 0, 0, &raw const gc);
            }

            arm_interposer();
            let value = unsafe { format_grid_hyperlink(gd, 0, 0, &raw mut screen) };
            let bytes = value
                .expect("the linked cell has a hyperlink")
                .into_bytes();
            assert_eq!(bytes, vec![b'h'; URI_LEN], "the hyperlink copy dropped bytes");
            std::fs::write(VALUE, &bytes).expect("failed to record the hyperlink");

            drop(screen);
            unsafe { grid_destroy(gd) };
            std::fs::write(PROCEEDED, b"1").expect("failed to record hyperlink progress");
        }

        fn assert_size_zero_sentinel_and_first_nul() {
            let gd = unsafe { grid_create(8, 1, 0) };
            put_cell(gd, 0, b"", 2);
            put_cell(gd, 1, b"c", 1);
            let leading = unsafe { format_grid_line(gd, 0) };
            assert_eq!(
                leading.map(|value| value.into_bytes()),
                Some(Vec::new()),
                "a leading zero-size cell removed the value",
            );
            unsafe { grid_destroy(gd) };

            let gd = unsafe { grid_create(8, 1, 0) };
            put_cell(gd, 0, b"a", 1);
            put_cell(gd, 1, b"b", 1);
            put_cell(gd, 2, b"\0", 1);
            put_cell(gd, 3, b"d", 1);
            let cut = unsafe { format_grid_line(gd, 0) };
            assert_eq!(
                cut.map(|value| value.into_bytes()),
                Some(b"ab".to_vec()),
                "an embedded NUL did not end what a reader sees",
            );
            unsafe { grid_destroy(gd) };
        }

        fn put_cell(gd: *mut Grid, x: u_int, bytes: &[u8], width: u_char) {
            unsafe {
                let mut gc = grid_default_cell;
                gc.character = Utf8Char::from_parts(bytes, width);
                grid_set_cell(gd, x, 0, &raw const gc);
            }
        }

        fn open_child_log() {
            unsafe {
                log_add_level();
                log_open(c"format-grid-allocation".as_ptr());
            }
        }

        struct Prepared {
            _options: MutexGuard<'static, ()>,
        }

        impl Prepared {
            fn new() -> Self {
                let guard = global_options_guard();
                unsafe {
                    assert!(global_s_options.is_null(), "another test left session options behind",);
                    global_s_options = options_create(::core::ptr::null_mut());
                    let entry = options_search(c"word-separators".as_ptr());
                    assert!(!entry.is_null(), "word-separators is not a known option");
                    assert!(
                        !options_default(global_s_options, entry).is_null(),
                        "word-separators has no default",
                    );
                }
                Self {
                    _options: guard,
                }
            }
        }

        impl Drop for Prepared {
            fn drop(&mut self) {
                unsafe {
                    options_free(global_s_options);
                    global_s_options = ::core::ptr::null_mut();
                }
            }
        }
    }

    mod grid_value {
        //! What the three grid producers extract, as raw bytes, out of a real grid.
        //!
        //! [`super::super::format_grid_word`], [`super::super::format_grid_line`] and
        //! [`super::super::format_grid_hyperlink`] used to hand out a C allocation the caller
        //! freed; they now return the value itself. The extraction rules are the
        //! user-visible contract of the fixed C baseline, so they are compared here as
        //! the bytes a reader of the format value sees: word separators, padding,
        //! tab cells, wrapped lines, the difference between an absent value and an
        //! empty one, and the two ways a cell ends the value early.
        //!
        //! `format_grid_word` reads `word-separators` from the process-global session
        //! options, so every case takes the canonical
        //! [`crate::app::server::tests::message::global_options_guard`].

        use std::sync::MutexGuard;

        use crate::app::server::tests::message::global_options_guard;
        use crate::app::tmux::global_s_options;
        use crate::config::options::{options_create, options_default, options_free, options_search};
        use crate::terminal::grid::{
            CellFlags, LineFlags, grid_create, grid_default_cell, grid_destroy, grid_set_cell, grid_set_padding,
            grid_set_tab,
        };
        use crate::terminal::hyperlinks::{Hyperlinks, hyperlinks_put};

        use super::super::*;

        /// A grid, plus the session options the word producer reads its separators
        /// from. Both are process-global, so the guard is held for the whole case.
        struct GridFixture {
            gd: *mut Grid,
            _options: MutexGuard<'static, ()>,
        }

        impl GridFixture {
            fn new(sx: u_int, sy: u_int) -> Self {
                let guard = global_options_guard();
                unsafe {
                    assert!(global_s_options.is_null(), "another test left session options behind",);
                    global_s_options = options_create(::core::ptr::null_mut());
                    let entry = options_search(c"word-separators".as_ptr());
                    assert!(!entry.is_null(), "word-separators is not a known option");
                    assert!(
                        !options_default(global_s_options, entry).is_null(),
                        "word-separators has no default",
                    );
                    Self {
                        gd: grid_create(sx, sy, 0 as u_int),
                        _options: guard,
                    }
                }
            }

            /// Writes `text`'s bytes one per cell, as a run of plain single-width
            /// characters.
            fn write(&self, x: u_int, y: u_int, text: &[u8]) {
                for (offset, byte) in text
                    .iter()
                    .enumerate()
                {
                    self.put(x + offset as u_int, y, &[*byte], 1, CellFlags::empty());
                }
            }

            /// Writes one cell holding `bytes` as one character of `width` columns.
            fn put(&self, x: u_int, y: u_int, bytes: &[u8], width: u_char, flags: CellFlags) {
                unsafe {
                    let mut gc = grid_default_cell;
                    gc.character = Utf8Char::from_parts(bytes, width);
                    gc.flags
                        .insert(flags);
                    grid_set_cell(self.gd, x, y, &raw const gc);
                }
            }

            fn wrap(&self, y: u_int) {
                unsafe {
                    let gl = grid_get_line(self.gd, y);
                    (*gl)
                        .flags
                        .insert(LineFlags::WRAPPED);
                }
            }

            fn word(&self, x: u_int, y: u_int) -> Option<Vec<u8>> {
                unsafe { format_grid_word(self.gd, x, y).map(|value| value.into_bytes()) }
            }

            fn line(&self, y: u_int) -> Option<Vec<u8>> {
                unsafe { format_grid_line(self.gd, y).map(|value| value.into_bytes()) }
            }
        }

        impl Drop for GridFixture {
            fn drop(&mut self) {
                unsafe {
                    grid_destroy(self.gd);
                    options_free(global_s_options);
                    global_s_options = ::core::ptr::null_mut();
                }
            }
        }

        // -- words -----------------------------------------------------------------

        #[test]
        fn a_word_is_the_run_of_cells_around_the_coordinate() {
            let grid = GridFixture::new(20, 2);
            grid.write(0, 0, b"one two three");

            assert_eq!(grid.word(5, 0), Some(b"two".to_vec()));
            assert_eq!(grid.word(0, 0), Some(b"one".to_vec()));
        }

        /// The separators are `word-separators`' own default set, plus the space and
        /// tab `format_is_word_separator` adds.
        #[test]
        fn a_word_stops_at_a_separator() {
            let grid = GridFixture::new(20, 2);
            grid.write(0, 0, b"ab-cd ef");

            assert_eq!(grid.word(1, 0), Some(b"ab".to_vec()));
            assert_eq!(grid.word(4, 0), Some(b"cd".to_vec()));
        }

        /// Starting on a separator, C walked forward to the word behind it rather than
        /// reporting nothing.
        #[test]
        fn a_coordinate_on_a_separator_reads_the_word_after_it() {
            let grid = GridFixture::new(20, 2);
            grid.write(0, 0, b"ab-cd");

            assert_eq!(grid.word(2, 0), Some(b"cd".to_vec()));
        }

        #[test]
        fn a_word_on_an_empty_grid_has_no_value() {
            let grid = GridFixture::new(20, 2);

            assert_eq!(grid.word(0, 0), None);
        }

        /// A wide character owns the padding cell behind it: the bytes are collected
        /// once, from the cell that holds them.
        #[test]
        fn a_word_keeps_wide_and_combining_bytes_once() {
            let grid = GridFixture::new(20, 2);
            grid.put(0, 0, "你".as_bytes(), 2, CellFlags::empty());
            unsafe { grid_set_padding(grid.gd, 1, 0, Colour::Default) };
            grid.put(2, 0, "e\u{301}".as_bytes(), 1, CellFlags::empty());

            assert_eq!(
                grid.word(0, 0),
                Some(
                    "你e\u{301}"
                        .as_bytes()
                        .to_vec()
                )
            );
            assert_eq!(
                grid.word(1, 0),
                Some(
                    "你e\u{301}"
                        .as_bytes()
                        .to_vec()
                )
            );
        }

        /// A word runs through a wrapped line in both directions, which is why the
        /// coordinate in the middle of it reports the whole word.
        #[test]
        fn a_word_follows_a_wrapped_line() {
            let grid = GridFixture::new(4, 3);
            grid.write(0, 0, b"abcd");
            grid.wrap(0);
            grid.write(0, 1, b"ef g");

            assert_eq!(grid.word(2, 0), Some(b"abcdef".to_vec()));
            assert_eq!(grid.word(0, 1), Some(b"abcdef".to_vec()));
        }

        #[test]
        fn a_word_does_not_cross_an_unwrapped_line() {
            let grid = GridFixture::new(4, 3);
            grid.write(0, 0, b"abcd");
            grid.write(0, 1, b"ef");

            assert_eq!(grid.word(0, 1), Some(b"ef".to_vec()));
        }

        // -- lines -----------------------------------------------------------------

        #[test]
        fn a_line_is_read_up_to_its_last_used_cell() {
            let grid = GridFixture::new(20, 2);
            grid.write(0, 0, b"a b c");

            assert_eq!(grid.line(0), Some(b"a b c".to_vec()));
        }

        /// C returned nothing at all for a line with no cells, which keeps the key
        /// absent rather than empty.
        #[test]
        fn an_empty_line_has_no_value() {
            let grid = GridFixture::new(20, 2);

            assert_eq!(grid.line(0), None);
        }

        #[test]
        fn a_line_skips_padding_cells() {
            let grid = GridFixture::new(20, 2);
            grid.put(0, 0, "你".as_bytes(), 2, CellFlags::empty());
            unsafe { grid_set_padding(grid.gd, 1, 0, Colour::Default) };
            grid.put(2, 0, b"x", 1, CellFlags::empty());

            assert_eq!(
                grid.line(0),
                Some(
                    "你x"
                        .as_bytes()
                        .to_vec()
                )
            );
        }

        /// A tab cell holds the spaces it covers, but the line reads back the tab
        /// itself, whatever its width.
        #[test]
        fn a_line_reads_a_tab_cell_as_one_tab() {
            let grid = GridFixture::new(20, 2);
            grid.write(0, 0, b"a");
            unsafe {
                let mut gc = grid_default_cell;
                grid_set_tab(&mut gc, 4);
                grid_set_cell(grid.gd, 1, 0, &raw const gc);
                // The columns a tab covers are its padding, as they are on a screen.
                for x in 2..5 {
                    grid_set_padding(grid.gd, x, 0, Colour::Default);
                }
            }
            grid.write(5, 0, b"b");

            assert_eq!(grid.line(0), Some(b"a\tb".to_vec()));
        }

        // -- the two ways a cell ends the value -------------------------------------

        /// `utf8_tocstr` walked the collected cells until one had size 0, so such a
        /// cell ends the value. The value is still present: cells were collected.
        #[test]
        fn a_zero_size_cell_ends_the_value_without_removing_it() {
            let grid = GridFixture::new(20, 2);
            grid.write(0, 0, b"ab");
            grid.put(2, 0, b"", 2, CellFlags::empty());
            grid.write(3, 0, b"cd");

            assert_eq!(grid.line(0), Some(b"ab".to_vec()));
            assert_eq!(grid.word(0, 0), Some(b"ab".to_vec()));
        }

        #[test]
        fn a_leading_zero_size_cell_leaves_an_empty_value_rather_than_none() {
            let grid = GridFixture::new(20, 2);
            grid.put(0, 0, b"", 2, CellFlags::empty());
            grid.write(1, 0, b"cd");

            assert_eq!(grid.line(0), Some(Vec::new()));
            assert_eq!(grid.word(0, 0), Some(Vec::new()));
        }

        /// A NUL byte is a cell's own content, not a terminator for the walk, but
        /// every reader of the value is a C string reader and stops there.
        #[test]
        fn a_nul_byte_cell_ends_what_a_reader_sees() {
            let grid = GridFixture::new(20, 2);
            grid.write(0, 0, b"ab");
            grid.put(2, 0, b"\0", 1, CellFlags::empty());
            grid.write(3, 0, b"cd");

            assert_eq!(grid.line(0), Some(b"ab".to_vec()));
            assert_eq!(grid.word(0, 0), Some(b"ab".to_vec()));
        }

        // -- hyperlinks -------------------------------------------------------------

        /// A screen holding one link, and the cell at the origin carrying it.
        fn with_linked_cell(body: impl FnOnce(&GridFixture, *mut Screen)) {
            let grid = GridFixture::new(20, 2);
            unsafe {
                let mut s = Screen::default();
                s.hyperlinks = Some(Hyperlinks::new());

                let inner =
                    hyperlinks_put(s.hyperlinks_ptr(), c"https://example.invalid/".as_ptr(), c"id".as_ptr());
                let mut gc = grid_default_cell;
                gc.character
                    .set_bytes(b"a");
                gc.link = inner;
                grid_set_cell(grid.gd, 0, 0, &raw const gc);

                body(&grid, &raw mut s);
            }
        }

        #[test]
        fn a_hyperlink_is_read_from_the_cell_that_carries_it() {
            with_linked_cell(|grid, s| {
                let uri = unsafe { format_grid_hyperlink(grid.gd, 0, 0, s) };
                assert_eq!(uri.as_deref(), Some(c"https://example.invalid/"));
            });
        }

        /// Padding belongs to the character to its left, so the link is found there.
        #[test]
        fn a_hyperlink_is_read_through_padding() {
            with_linked_cell(|grid, s| {
                unsafe { grid_set_padding(grid.gd, 1, 0, Colour::Default) };
                let uri = unsafe { format_grid_hyperlink(grid.gd, 1, 0, s) };
                assert_eq!(uri.as_deref(), Some(c"https://example.invalid/"));
            });
        }

        #[test]
        fn a_cell_without_a_link_has_no_hyperlink() {
            with_linked_cell(|grid, s| {
                let uri = unsafe { format_grid_hyperlink(grid.gd, 5, 0, s) };
                assert!(uri.is_none(), "an unlinked cell produced a hyperlink");
            });
        }

        #[test]
        fn a_screen_without_hyperlinks_has_no_hyperlink() {
            let grid = GridFixture::new(20, 2);
            grid.write(0, 0, b"a");
            unsafe {
                let mut s = Screen::default();
                let uri = format_grid_hyperlink(grid.gd, 0, 0, &raw mut s);
                assert!(uri.is_none(), "a screen with no links produced one");
            }
        }
    }

    mod job {
        use super::super::{
            FormatJobState, OwnedFormatBytes, format_job, format_job_closed_for_key, format_shutdown_jobs,
            retire_format_job,
        };
        use crate::app::core::CoreState;
        use crate::app::driver::{RoleDriver, run_role};
        use crate::environment::{environ_create, environ_free};
        use crate::mux::model::{FormatJobKey, FormatJobScope};
        use crate::platform::libc_bindings::{__errno_location, ECHILD, WNOHANG, waitpid};
        use crate::process::job::{JOB_NOWAIT, JobHandle, job, job_run};
        use std::path::Path;
        use std::process::Command;
        use std::time::Duration;
        use tokio::time::{Instant, sleep, timeout};

        const ACTIVE_SHUTDOWN_CHILD_ENV: &str = "SOMA_WP8_FORMAT_SHUTDOWN_CHILD";
        const ACTIVE_SHUTDOWN_CHILD_TEST: &str =
            "format::tests::job::active_format_shutdown_fences_job_and_releases_owner_child";

        fn insert_job(core: crate::app::core::CoreHandle, state: FormatJobState) -> FormatJobKey {
            let job = Box::new(format_job::for_test(core, state));
            let key = unsafe {
                match core.with_registry(|registry| {
                    registry.try_insert_format_job(FormatJobScope::Role, 7, b"printf old".to_vec(), job)
                }) {
                    Ok(key) => key,
                    Err(_) => panic!("format job fixture insertion failed"),
                }
            };
            unsafe {
                core.with_registry(|registry| {
                    registry
                        .format_job_mut(key)
                        .expect("inserted format job disappeared")
                        .key = Some(key);
                });
            }
            key
        }

        fn fake_job_handle() -> JobHandle {
            JobHandle::new(std::ptr::dangling_mut::<job>())
        }

        fn run_isolated_child(environment: &str, test: &str) {
            let root = Path::new(env!("CARGO_MANIFEST_DIR"));
            let executable = std::env::current_exe().expect("missing unit-test executable");
            let status = Command::new("/usr/bin/timeout")
                .args([
                    "--signal=TERM",
                    "--kill-after=2s",
                    "10s",
                    "/usr/bin/bwrap",
                    "--unshare-all",
                    "--die-with-parent",
                    "--new-session",
                    "--ro-bind",
                    "/",
                    "/",
                    "--tmpfs",
                    "/tmp",
                    "--proc",
                    "/proc",
                    "--dev",
                    "/dev",
                    "--clearenv",
                    "--setenv",
                    "PATH",
                    "/bin:/usr/bin",
                    "--setenv",
                    environment,
                    "1",
                    "--chdir",
                ])
                .arg(root)
                .arg(executable)
                .args(["--exact", test, "--nocapture", "--test-threads=1"])
                .status()
                .expect("failed to launch isolated format shutdown child");
            assert!(status.success(), "isolated format shutdown child failed: {status}");
        }

        #[test]
        fn forced_restart_waits_for_closed_and_requeues_latest_expansion() {
            let owner = Box::new(CoreState::new());
            let core = owner.handle();
            let key = insert_job(core, FormatJobState::ClosingForRestart(fake_job_handle()));

            unsafe {
                core.with_registry(|registry| {
                    registry
                        .format_job_mut(key)
                        .expect("format job disappeared before close")
                        .expanded = OwnedFormatBytes::from_payload(b"printf newest");
                });
                assert!(!core.has_pending_format_start());

                format_job_closed_for_key(core, key);

                assert!(core.has_pending_format_start());
                core.with_registry(|registry| {
                    let job = registry
                        .format_job(key)
                        .expect("restart owner disappeared");
                    assert!(matches!(job.state, FormatJobState::Queued(_)));
                    assert_eq!(
                        job.expanded
                            .payload(),
                        b"printf newest"
                    );
                });
            }
        }

        #[test]
        fn retirement_detaches_index_before_stale_ticket_and_releases_owner_once() {
            let owner = Box::new(CoreState::new());
            let core = owner.handle();
            let key = insert_job(core, FormatJobState::Idle);
            let request = unsafe {
                core.try_enqueue_format_start(key)
                    .expect("format start fixture enqueue failed")
            };
            unsafe {
                core.with_registry(|registry| {
                    registry
                        .format_job_mut(key)
                        .expect("format job disappeared before queue")
                        .state = FormatJobState::Queued(request);
                });

                retire_format_job(core, key);

                core.with_registry(|registry| {
                    assert!(
                        registry
                            .format_job_key(FormatJobScope::Role, 7, b"printf old")
                            .is_none()
                    );
                    assert!(
                        registry
                            .format_job(key)
                            .is_none()
                    );
                });
                assert!(core.has_pending_format_start(), "stale tickets stay queued for cutoff accounting");

                format_job_closed_for_key(core, key);
                core.with_registry(|registry| {
                    assert!(
                        registry
                            .format_job(key)
                            .is_none()
                    )
                });
            }
        }

        #[test]
        fn active_retirement_keeps_owner_until_closed_then_releases_once() {
            let owner = Box::new(CoreState::new());
            let core = owner.handle();
            let key = insert_job(core, FormatJobState::Retiring(Some(fake_job_handle())));

            unsafe {
                core.with_registry(|registry| registry.detach_format_job_index(key));
                core.with_registry(|registry| {
                    assert!(
                        registry
                            .format_job_key(FormatJobScope::Role, 7, b"printf old")
                            .is_none()
                    );
                    assert!(
                        registry
                            .format_job(key)
                            .is_some()
                    );
                });

                format_job_closed_for_key(core, key);
                core.with_registry(|registry| {
                    assert!(
                        registry
                            .format_job(key)
                            .is_none()
                    )
                });

                format_job_closed_for_key(core, key);
                core.with_registry(|registry| {
                    assert!(
                        registry
                            .format_job(key)
                            .is_none()
                    )
                });
            }
        }

        #[test]
        fn shutdown_closed_callback_never_restarts_and_releases_owner() {
            let owner = Box::new(CoreState::new());
            let core = owner.handle();
            let key = insert_job(core, FormatJobState::ClosingForRestart(fake_job_handle()));

            unsafe {
                core.begin_shutdown();
                format_job_closed_for_key(core, key);
                assert!(!core.has_pending_format_start());
                core.with_registry(|registry| {
                    assert!(
                        registry
                            .format_job(key)
                            .is_none()
                    );
                    assert_eq!(
                        registry
                            .format_job_keys_all()
                            .count(),
                        0
                    );
                });
            }
        }

        #[test]
        fn shutdown_removes_already_unindexed_retiring_owner() {
            let owner = Box::new(CoreState::new());
            let core = owner.handle();
            let key = insert_job(core, FormatJobState::Retiring(None));

            unsafe {
                core.with_registry(|registry| registry.detach_format_job_index(key));
                format_shutdown_jobs(core);
                core.with_registry(|registry| {
                    assert_eq!(
                        registry
                            .format_job_keys_all()
                            .count(),
                        0
                    )
                });
            }
        }

        #[test]
        fn active_format_shutdown_fences_job_and_releases_owner() {
            run_isolated_child(ACTIVE_SHUTDOWN_CHILD_ENV, ACTIVE_SHUTDOWN_CHILD_TEST);
        }

        #[test]
        fn active_format_shutdown_fences_job_and_releases_owner_child() {
            if std::env::var_os(ACTIVE_SHUTDOWN_CHILD_ENV).is_none() {
                return;
            }

            unsafe {
                let environment = environ_create();
                crate::app::tmux::global_environ = environment;
                crate::app::tmux::socket_path = c"/tmp/soma-format-job-test".as_ptr();
                crate::config::cfg::cfg_finished = 0;
                run_role(|| async {
                    let mut driver = RoleDriver::start().expect("failed to start format shutdown driver");
                    let core = driver
                        .io_context()
                        .core_handle();
                    let key = insert_job(core, FormatJobState::Idle);
                    let owner = core.with_registry(|registry| {
                        registry
                            .format_job_mut(key)
                            .expect("format owner disappeared") as *mut format_job
                    });
                    let process = job_run(
                        &mut driver.io_context(),
                        c"sleep 30".as_ptr(),
                        0,
                        std::ptr::null_mut(),
                        std::ptr::null_mut(),
                        std::ptr::null_mut(),
                        std::ptr::null(),
                        Some(super::super::format_job_update),
                        Some(super::super::format_job_complete),
                        Some(super::super::format_job_closed),
                        owner.cast(),
                        JOB_NOWAIT,
                        -1,
                        -1,
                    );
                    assert!(!process.is_null(), "active format job did not start");
                    let pid = (*process).pid;
                    core.with_registry(|registry| {
                        registry
                            .format_job_mut(key)
                            .expect("format owner disappeared before shutdown")
                            .state = FormatJobState::Running(JobHandle::new(process));
                    });

                    timeout(Duration::from_secs(3), driver.close_pending_owners())
                        .await
                        .expect("format owner shutdown exceeded test deadline")
                        .expect("format owner shutdown failed");
                    core.with_registry(|registry| {
                        assert_eq!(
                            registry
                                .format_job_keys_all()
                                .count(),
                            0
                        );
                    });

                    let reap_deadline = Instant::now() + Duration::from_secs(2);
                    let mut status = 0;
                    loop {
                        let reaped = waitpid(pid, &raw mut status, WNOHANG);
                        if reaped == pid || (reaped == -1 && *__errno_location() == ECHILD) {
                            break;
                        }
                        assert_eq!(reaped, 0, "format child reap failed");
                        assert!(Instant::now() < reap_deadline, "format child did not exit after close");
                        sleep(Duration::from_millis(10)).await;
                    }

                    driver
                        .shutdown()
                        .await
                        .expect("format shutdown driver failed");
                })
                .expect("failed to create format shutdown runtime");
                crate::app::tmux::global_environ = std::ptr::null_mut();
                environ_free(environment);
            }
        }
    }

    mod log {
        //! Message shapes and allocation failure of [`super::super::format_log`].
        //!
        //! The helper replaced a C varargs `xvasprintf`, so the checks are whether the
        //! builder emits the same bytes, whether a disabled log skips the builder, and
        //! whether a refused reservation ends the process the way `fatal` did.

        use core::cell::Cell;
        use core::ffi::{c_char, c_int};
        use std::ffi::{CStr, CString};
        use std::mem::zeroed;

        use crate::app::log::{log_add_level, log_get_level, log_open};
        use crate::platform::alloc_failure_harness::{
            arm_interposer, assert_timestamped_fatal, child_log, compile_interposer, new_run_root, run_child,
        };
        use crate::platform::bytes::{c_string_bytes, try_build_bytes, try_build_c_string};
        use crate::platform::libc_bindings::snprintf;

        use super::super::*;

        /// Bytes the child's message carries. Odd and unused by the other allocation
        /// harnesses so no unrelated reservation matches it.
        const MESSAGE_SIZE: usize = 6181;

        const CHILD_ENV: &str = "SOMA_FORMAT_LOG_ALLOC_FAILURE_CHILD";
        const CHILD_TEST: &str = "format::tests::log::allocation_failure_child";
        const LOG_PREFIX: &str = "tmux-format-log-allocation-";
        const PROCEEDED: &str = "proceeded";

        macro_rules! c_reference {
            ($format:expr $(, $argument:expr)* $(,)?) => {{
                let mut buffer = [0 as c_char; 512];
                let written = unsafe {
                    snprintf(
                        buffer.as_mut_ptr(),
                        buffer.len(),
                        $format.as_ptr().cast::<c_char>()
                        $(, $argument)*
                    )
                };
                assert!(
                    written >= 0 && (written as usize) < buffer.len(),
                    "C reference did not fit in the test buffer"
                );
                unsafe { CStr::from_ptr(buffer.as_ptr()) }.to_bytes().to_vec()
            }};
        }

        fn built(build: impl FnOnce(&mut crate::platform::bytes::ByteWriter)) -> Vec<u8> {
            let message = try_build_bytes(build).expect("message must fit");
            c_string_bytes(&message).to_vec()
        }

        unsafe fn with_expand_state(flags: c_int, body: impl FnOnce(*mut format_expand_state)) {
            let ft = format_create_no_jobs(::core::ptr::null_mut(), ::core::ptr::null_mut(), 0, flags);
            let mut es: format_expand_state = zeroed();
            es.ft = ft;
            body(&raw mut es);
            format_free(ft);
        }

        /// `format_log1` evaluated its arguments and then returned without formatting
        /// them. The closure must not run either, including side effects.
        #[test]
        fn logging_disabled_does_not_run_the_builder() {
            assert_eq!(unsafe { log_get_level() }, 0, "another test left logging enabled");
            let called = Cell::new(false);
            unsafe {
                with_expand_state(0, |es| {
                    format_log(es, c"format_log".as_ptr(), |_| called.set(true));
                });
            }
            assert!(!called.get(), "a disabled log still ran the message builder");
        }

        #[test]
        fn verbose_flag_runs_the_builder_without_a_cmdq_item() {
            let called = Cell::new(false);
            unsafe {
                with_expand_state(FORMAT_VERBOSE, |es| {
                    format_log(es, c"format_log".as_ptr(), |message| {
                        called.set(true);
                        message.bytes(b"hi");
                    });
                });
            }
            assert!(called.get(), "FORMAT_VERBOSE must still assemble the message");
        }

        #[test]
        fn raw_bytes_and_first_nul_match_c() {
            let value = CString::new(b"caf\xe9 \xff".as_slice()).unwrap();
            let native = built(|writer| unsafe {
                writer.bytes(b"format '");
                writer.c_str(value.as_ptr());
                writer.bytes(b"' found: ");
                writer.c_str(value.as_ptr());
            });
            assert_eq!(native, c_reference!(b"format '%s' found: %s\0", value.as_ptr(), value.as_ptr()));

            let terminated = try_build_c_string(|writer| {
                writer.bytes(b"head");
                writer.narrow_char(0);
                writer.bytes(b"tail");
            })
            .expect("message must fit");
            assert_eq!(terminated, b"head\0");
        }

        #[test]
        fn literal_percent_numeric_and_precision_match_c() {
            let id = 7u32;
            let idx = -1 as c_int;
            let limit = -3 as c_int;
            let n: usize = 4;
            let ch = b'H' as c_int;
            let text = CString::new("host").unwrap();
            let spaces = CString::new("          ").unwrap();

            let percent = built(|writer| write!(writer, "pane loop: %{id}"));
            assert_eq!(percent, c_reference!(b"pane loop: %%%u\0", id));

            let unsigned = built(|writer| {
                write!(writer, "window loop: {} @{}", idx as u32, id);
            });
            assert_eq!(unsigned, c_reference!(b"window loop: %u @%u\0", idx as u32, id));

            let signed = built(|writer| {
                write!(writer, "applied length limit {limit}: ");
                unsafe { writer.c_str(text.as_ptr()) };
            });
            assert_eq!(signed, c_reference!(b"applied length limit %d: %s\0", limit, text.as_ptr()));

            let size = built(|writer| write!(writer, "found #*{n}["));
            assert_eq!(size, c_reference!(b"found #*%zu[\0", n));

            let narrow = built(|writer| {
                writer.bytes(b"found #");
                writer.narrow_char(ch);
                writer.bytes(b": ");
                unsafe { writer.c_str(text.as_ptr()) };
            });
            assert_eq!(narrow, c_reference!(b"found #%c: %s\0", ch, text.as_ptr()));

            for precision in [0, 3, 10, 20, -1] {
                let native = built(|writer| unsafe {
                    writer.bytes(b"#");
                    writer.c_str_precision(spaces.as_ptr(), precision);
                    writer.c_str(text.as_ptr());
                });
                assert_eq!(
                    native,
                    c_reference!(b"#%.*s%s\0", precision, spaces.as_ptr(), text.as_ptr()),
                    "precision {precision}"
                );
            }

            let key = CString::new("inner{key}").unwrap();
            let precision_arg = built(|writer| unsafe {
                writer.bytes(b"found #{}: ");
                writer.c_str_precision(key.as_ptr(), n as c_int);
            });
            assert_eq!(precision_arg, c_reference!(b"found #{}: %.*s\0", n as c_int, key.as_ptr()));
        }

        #[test]
        fn fixed_float_appender_matches_c_snprintf() {
            let mut values = vec![
                0.0,
                -0.0,
                0.5,
                -0.5,
                1.5,
                -1.5,
                2.5,
                -2.5,
                1.25,
                -1.25,
                f64::from_bits(1),
                f64::from_bits(1 | (1 << 63)),
                f64::from_bits(0x000f_ffff_ffff_ffff),
                f64::MIN_POSITIVE,
                f64::EPSILON,
                f64::MAX,
                f64::MIN,
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::from_bits(0x7ff8_0000_0000_0000),
                f64::from_bits(0xfff8_0000_0000_0000),
                f64::from_bits(0x7ff0_0000_0000_0001),
                f64::from_bits(0xfff0_0000_0000_0001),
            ];

            let mut bits = 0x4d59_5df4_d0f3_3173u64;
            let mut random_finite = 0;
            while random_finite < 512 {
                bits = bits
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                let value = f64::from_bits(bits);
                if value.is_finite() {
                    values.push(value);
                    random_finite += 1;
                }
            }

            for precision in [-100, -1, 0, 1, 2, 6, 100] {
                for &value in &values {
                    let native = built(|writer| {
                        append_fixed_float(writer, precision as u_int, value);
                    });
                    let reference = c_reference!(b"%.*f\0", precision, value);
                    assert_eq!(native, reference, "precision {precision}, value bits {:#018x}", value.to_bits(),);
                }
            }
        }

        #[test]
        fn message_allocation_failure_exits_like_fatal() {
            prove_fatal("format-log-message", MESSAGE_SIZE, "fatal: Cannot allocate memory: xvasprintf");
        }

        /// `try_build_c_string` copies the assembled bytes into a second buffer. That
        /// reservation is a different allocation from the ByteWriter itself.
        #[test]
        fn terminated_buffer_allocation_failure_exits_like_fatal() {
            prove_fatal("format-log-terminated", MESSAGE_SIZE + 1, "fatal: Cannot allocate memory: xvasprintf");
        }

        #[test]
        fn logging_succeeds_without_the_injected_failure() {
            let run_root = new_run_root("format-log-proceeds");

            let output = run_child(&run_root, CHILD_ENV, CHILD_TEST, MESSAGE_SIZE, None);
            let log = child_log(&run_root, LOG_PREFIX);

            assert_eq!(
                output
                    .status
                    .code(),
                Some(0),
                "proceeds child did not finish normally: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
            assert!(
                !log.contains("fatal:"),
                "proceeds child reported a fatal without an injected failure:\n{log}",
            );
            assert!(
                run_root
                    .join(PROCEEDED)
                    .is_file(),
                "proceeds child never finished format_log",
            );

            std::fs::remove_dir_all(&run_root).expect("failed to clean format-log allocation directory");
        }

        fn prove_fatal(case: &str, fail_size: usize, expected_fatal: &str) {
            let run_root = new_run_root(case);
            let preload = compile_interposer(&run_root);

            let output = run_child(&run_root, CHILD_ENV, CHILD_TEST, fail_size, Some(&preload));
            let log = child_log(&run_root, LOG_PREFIX);

            assert_eq!(
                output
                    .status
                    .code(),
                Some(1),
                "{case} refused allocation did not exit like fatal: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(
                !stderr.contains("memory allocation of"),
                "{case} aborted in the allocator instead of exiting like fatal:\n{stderr}",
            );
            assert_timestamped_fatal(&log, expected_fatal);
            assert!(
                !run_root
                    .join(PROCEEDED)
                    .exists(),
                "{case} finished format_log after a refused allocation",
            );

            std::fs::remove_dir_all(&run_root).expect("failed to clean format-log allocation directory");
        }

        #[test]
        fn allocation_failure_child() {
            if std::env::var_os(CHILD_ENV).is_none() {
                return;
            }
            unsafe {
                log_add_level();
                log_open(c"format-log-allocation".as_ptr());
            }

            let mut text = Vec::with_capacity(2 * MESSAGE_SIZE);
            text.resize(MESSAGE_SIZE, b'x');

            unsafe {
                with_expand_state(FORMAT_VERBOSE, |es| {
                    arm_interposer();
                    format_log(es, c"format_log".as_ptr(), |message| message.bytes(&text));
                });
            }

            std::fs::write(PROCEEDED, b"1").expect("failed to record format-log allocation progress");
        }
    }

    mod scratch {
        //! What the two list callbacks join, and how they end when a growth is refused.
        //!
        //! `pane_start_command_list` and `config_files` used to grow a C scratch buffer
        //! per item. The joined bytes, the separators and the trailing-comma rule are
        //! the user-visible contract of the fixed C baseline, so they are compared as
        //! raw bytes here, including arguments and file names no UTF-8 reader would
        //! accept.
        //!
        //! A refused growth ends the process, so those cases re-run this binary as a
        //! child under the shared [`crate::platform::alloc_failure_harness`]: it refuses
        //! exactly the size C's `xrealloc` asked for at that step, and the child's log
        //! shows whether the process still ended under C's own diagnostic.

        use std::ffi::{CStr, CString};
        use std::mem::MaybeUninit;

        use crate::app::log::{log_add_level, log_open};
        use crate::platform::alloc_failure_harness::{
            arm_interposer, assert_timestamped_fatal, child_log, compile_interposer, new_run_root, run_child,
        };

        use super::super::*;

        const CHILD_ENV: &str = "SOMA_FORMAT_SCRATCH_ALLOC_FAILURE_CHILD";
        const LOG_PREFIX: &str = "tmux-format-scratch-allocation-";
        const PROCEEDED: &str = "proceeded";

        /// A single config file name. Its growth asks for a size no other allocation
        /// harness in this crate uses, so nothing else can match by accident.
        const CONFIG_NAME_LEN: usize = 7349;
        /// What C asked for at that step: the name, its comma and the terminator.
        const CONFIG_FAIL_SIZE: usize = CONFIG_NAME_LEN + 2;

        /// The second pane argument, quoted into `ARGUMENT_LEN + 2` bytes.
        const ARGUMENT_LEN: usize = 7350;
        /// What C asked for at that step: `'a'`, the separating space, the quoted
        /// argument and the terminator.
        const ARGUMENT_FAIL_SIZE: usize = 3 + 1 + (ARGUMENT_LEN + 2) + 1;

        // -- the joined bytes ------------------------------------------------------

        #[test]
        fn a_pane_without_a_start_command_has_no_value() {
            unsafe {
                let ft = format_create_no_jobs(::core::ptr::null_mut(), ::core::ptr::null_mut(), 0, 0);
                let value = format_cb_start_command_list(ft);
                format_free(ft);
                assert!(value.is_none(), "a tree without a pane produced a value");
            }
        }

        /// C returned an empty string rather than nothing, so the key stays present.
        #[test]
        fn a_pane_with_no_arguments_joins_to_an_empty_value() {
            assert_eq!(start_command_list(&[]), Some(Vec::new()));
        }

        #[test]
        fn arguments_are_quoted_and_separated_by_one_space() {
            assert_eq!(start_command_list(&[b"a"]), Some(b"'a'".to_vec()));
            assert_eq!(start_command_list(&[b"a", b"b c", b""]), Some(b"'a' 'b c' ''".to_vec()),);
        }

        /// The quoting rules are C's and unchanged: an apostrophe closes the quoting,
        /// escapes itself and reopens it, and every other byte is copied as it is.
        #[test]
        fn arguments_keep_their_raw_bytes_inside_the_quoting() {
            assert_eq!(start_command_list(&[b"it's"]), Some(br"'it'\''s'".to_vec()));
            assert_eq!(start_command_list(&[br"a\b"]), Some(br"'a\b'".to_vec()));
            assert_eq!(start_command_list(&[b"one\ntwo", b"\xff\xfe"]), Some(b"'one\ntwo' '\xff\xfe'".to_vec()),);
        }

        #[test]
        fn no_config_file_joins_to_an_empty_value() {
            if !isolated_config_case("format::tests::scratch::no_config_file_joins_to_an_empty_value") {
                return;
            }
            assert_eq!(config_files(&[]), Some(Vec::new()));
        }

        #[test]
        fn config_files_are_separated_by_a_comma_without_a_trailing_one() {
            if !isolated_config_case(
                "format::tests::scratch::config_files_are_separated_by_a_comma_without_a_trailing_one",
            ) {
                return;
            }
            assert_eq!(config_files(&[b"/etc/tmux.conf"]), Some(b"/etc/tmux.conf".to_vec()),);
            assert_eq!(
                config_files(&[b"/etc/tmux.conf", b"/home/.tmux.conf"]),
                Some(b"/etc/tmux.conf,/home/.tmux.conf".to_vec()),
            );
        }

        /// A name may be empty, hold a comma of its own or not be UTF-8 at all. C only
        /// joined bytes, so none of that is normalised away and the comma stays
        /// ambiguous.
        #[test]
        fn config_file_names_keep_their_raw_bytes() {
            if !isolated_config_case("format::tests::scratch::config_file_names_keep_their_raw_bytes") {
                return;
            }
            assert_eq!(config_files(&[b""]), Some(Vec::new()));
            assert_eq!(config_files(&[b"", b"/a"]), Some(b",/a".to_vec()));
            assert_eq!(config_files(&[b"/a,b", b"/c"]), Some(b"/a,b,/c".to_vec()));
            assert_eq!(config_files(&[b"/etc/\xff\xfe.conf"]), Some(b"/etc/\xff\xfe.conf".to_vec()),);
        }

        // -- a refused growth ------------------------------------------------------

        #[test]
        fn a_refused_config_file_growth_exits_like_fatal() {
            prove_fatal(
                "format-scratch-config-files",
                "format::tests::scratch::config_files_allocation_child",
                CONFIG_FAIL_SIZE,
            );
        }

        #[test]
        fn a_refused_config_file_final_conversion_exits_like_fatal() {
            prove_fatal(
                "format-scratch-config-final",
                "format::tests::scratch::config_files_allocation_child",
                CONFIG_NAME_LEN + 1,
            );
        }

        /// The separator is part of the size C asked for, so failing the second
        /// argument's growth also pins that accounting.
        #[test]
        fn a_refused_argument_growth_exits_like_fatal() {
            prove_fatal(
                "format-scratch-start-command-list",
                "format::tests::scratch::start_command_list_allocation_child",
                ARGUMENT_FAIL_SIZE,
            );
        }

        #[test]
        fn joining_succeeds_without_the_injected_failure() {
            let run_root = new_run_root("format-scratch-proceeds");

            let output = run_child(
                &run_root,
                CHILD_ENV,
                "format::tests::scratch::config_files_allocation_child",
                CONFIG_FAIL_SIZE,
                None,
            );
            let log = child_log(&run_root, LOG_PREFIX);

            assert_eq!(
                output
                    .status
                    .code(),
                Some(0),
                "proceeds child did not finish normally: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
            assert!(
                !log.contains("fatal:"),
                "proceeds child reported a fatal without an injected failure:\n{log}",
            );
            assert!(
                run_root
                    .join(PROCEEDED)
                    .is_file(),
                "proceeds child never finished joining",
            );

            std::fs::remove_dir_all(&run_root).expect("failed to clean format scratch directory");
        }

        fn prove_fatal(case: &str, child_test: &str, fail_size: usize) {
            let run_root = new_run_root(case);
            let preload = compile_interposer(&run_root);

            let output = run_child(&run_root, CHILD_ENV, child_test, fail_size, Some(&preload));
            let log = child_log(&run_root, LOG_PREFIX);

            assert_eq!(
                output
                    .status
                    .code(),
                Some(1),
                "{case} refused growth did not exit like fatal: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(
                !stderr.contains("memory allocation of"),
                "{case} aborted in the allocator instead of exiting like fatal:\n{stderr}",
            );
            assert_timestamped_fatal(
                &log,
                &format!("fatal: Cannot allocate memory: xreallocarray: allocating {fail_size} bytes"),
            );
            assert!(
                !run_root
                    .join(PROCEEDED)
                    .exists(),
                "{case} finished joining after a refused growth",
            );

            std::fs::remove_dir_all(&run_root).expect("failed to clean format scratch directory");
        }

        #[test]
        fn config_files_allocation_child() {
            if std::env::var_os(CHILD_ENV).is_none() {
                return;
            }
            open_child_log();

            let name = vec![b'x'; CONFIG_NAME_LEN];
            let value = config_files_armed(&[&name]);
            assert_eq!(
                value
                    .as_deref()
                    .map(CStr::to_bytes),
                Some(name.as_slice()),
                "the child joined something other than its one file name",
            );

            mark_proceeded();
        }

        #[test]
        fn start_command_list_allocation_child() {
            if std::env::var_os(CHILD_ENV).is_none() {
                return;
            }
            open_child_log();

            let argument = vec![b'x'; ARGUMENT_LEN];
            let value = start_command_list_armed(&[b"a", &argument]);
            assert!(value.is_some(), "the child joined no value for two arguments",);

            mark_proceeded();
        }

        // -- fixtures --------------------------------------------------------------

        // Other modules walk the builtin table without acquiring a fixture lock. Run
        // config-list fixtures alone so those readers cannot see temporary pointers.
        fn isolated_config_case(test: &str) -> bool {
            if std::env::var_os(CHILD_ENV).is_some() {
                return true;
            }
            let run_root = new_run_root(
                test.rsplit("::")
                    .next()
                    .expect("named test"),
            );
            let output = run_child(&run_root, CHILD_ENV, test, 0, None);
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(
                output
                    .status
                    .success()
                    && stdout.contains("1 passed;"),
                "isolated config case {test} failed: {}\nstdout:\n{stdout}\nstderr:\n{}",
                output.status,
                String::from_utf8_lossy(&output.stderr),
            );
            std::fs::remove_dir_all(run_root).expect("failed to clean config fixture directory");
            false
        }

        fn config_files(names: &[&[u8]]) -> Option<Vec<u8>> {
            joined_bytes(read_config_files(names, false))
        }

        fn config_files_armed(names: &[&[u8]]) -> Option<CString> {
            read_config_files(names, true)
        }

        /// Publishes `names` as the config file list for one read of the callback, then
        /// puts the list back.
        fn read_config_files(names: &[&[u8]], arm: bool) -> Option<CString> {
            assert!(std::env::var_os(CHILD_ENV).is_some(), "config fixture requires an isolated child",);

            let owned: Vec<CString> = names
                .iter()
                .map(|name| c_string(name))
                .collect();
            let mut table: Vec<*mut ::core::ffi::c_char> = owned
                .iter()
                .map(|name| {
                    name.as_ptr()
                        .cast_mut()
                })
                .collect();

            unsafe {
                cfg_files = table.as_mut_ptr();
                cfg_nfiles = table.len() as u_int;
                let value = with_tree(|ft| {
                    // Armed as late as possible, so only the callback's own growth can
                    // match the refused size.
                    if arm {
                        arm_interposer();
                    }
                    format_cb_config_files(ft)
                });
                cfg_files = ::core::ptr::null_mut();
                cfg_nfiles = 0;
                value
            }
        }

        fn start_command_list(arguments: &[&[u8]]) -> Option<Vec<u8>> {
            joined_bytes(read_start_command_list(arguments, false))
        }

        fn start_command_list_armed(arguments: &[&[u8]]) -> Option<CString> {
            read_start_command_list(arguments, true)
        }

        fn read_start_command_list(arguments: &[&[u8]], arm: bool) -> Option<CString> {
            let owned: Vec<CString> = arguments
                .iter()
                .map(|argument| c_string(argument))
                .collect();
            let mut argv: Vec<*mut ::core::ffi::c_char> = owned
                .iter()
                .map(|argument| {
                    argument
                        .as_ptr()
                        .cast_mut()
                })
                .collect();

            // Only the two fields the callback reads are written. Dropping the
            // MaybeUninit allocation releases storage without dropping a partial pane.
            let mut storage = Box::new(MaybeUninit::<window_pane>::uninit());
            let wp = storage
                .as_mut_ptr()
                .cast::<window_pane>();
            unsafe {
                ::core::ptr::write(&raw mut (*wp).argc, argv.len() as ::core::ffi::c_int);
                ::core::ptr::write(&raw mut (*wp).argv, argv.as_mut_ptr());
                let value = with_tree(|ft| {
                    (*ft).wp = wp;
                    // Armed as late as possible, so only the callback's own growth can
                    // match the refused size.
                    if arm {
                        arm_interposer();
                    }
                    format_cb_start_command_list(ft)
                });
                value
            }
        }

        /// One tree for one callback read. The tree has no client, item or jobs: these
        /// two callbacks read nothing else from it.
        unsafe fn with_tree(read: impl FnOnce(*mut format_tree) -> Option<CString>) -> Option<CString> {
            let ft = format_create_no_jobs(::core::ptr::null_mut(), ::core::ptr::null_mut(), 0, 0);
            let value = read(ft);
            format_free(ft);
            value
        }

        fn joined_bytes(value: Option<CString>) -> Option<Vec<u8>> {
            value.map(|value| value.into_bytes())
        }

        fn c_string(bytes: &[u8]) -> CString {
            CString::new(bytes).expect("test names and arguments carry no NUL")
        }

        fn open_child_log() {
            unsafe {
                log_add_level();
                log_open(c"format-scratch-allocation".as_ptr());
            }
        }

        fn mark_proceeded() {
            std::fs::write(PROCEEDED, b"1").expect("failed to record format scratch progress");
        }
    }
}
