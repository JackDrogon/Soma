pub mod draw;
pub mod fuzzy;
pub mod json;
pub mod regsub;

use crate::app::core::{CoreHandle, FormatStartRequest, StartRequestId};
use crate::app::log::{LogBytes, fatal, fatalx, log_debug, log_get_level};
use crate::app::paste::{
    paste_buffer, paste_buffer_created, paste_buffer_data, paste_buffer_name, paste_get_top, paste_make_sample,
};
use crate::app::server::{clients as server_clients, marked_pane_state, server_check_marked};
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
use crate::command::cmd::{cmd_mouse_at, cmd_mouse_pane, cmd_stringify_argv};
pub use crate::command::cmd_find::cmd_find_state;
use crate::command::cmd_queue::{
    cmdq_get_client, cmdq_get_event, cmdq_get_target, cmdq_get_target_client, cmdq_merge_formats, cmdq_print_fmt,
};
use crate::environment::Environment;
use crate::mux::layout_custom::layout_dump;
use crate::mux::session::{
    next_session_id, session_alive, session_group, session_group_attached_count, session_group_contains,
    session_group_count, session_groups_first, session_groups_next, sessions_first, sessions_next,
};
use crate::platform::libc_bindings::{
    __xpg_basename, ctime_r, dirname, fnmatch, free, gethostname, getpid, getpwuid, getuid, localtime_r,
    regcomp, regexec, regfree, strcasecmp, strchr, strcmp, strcspn, strftime, strlcat, strlen, strstr, strtod,
    time,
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
use std::sync::OnceLock;
use std::{mem, ptr};

pub use crate::command::cmd_queue::cmdq_item;
pub use crate::format::draw::style_range;
use crate::format::draw::{format_trim_left, format_trim_right, format_width};
use crate::format::fuzzy::fuzzy_match;
use crate::format::regsub::regsub;
use crate::mux::names::parse_window_name;
pub use crate::mux::session::session;
use crate::mux::window::PaneFlags;

pub use crate::mux::window::window_mode_entry;
pub use crate::mux::window::{window, window_pane, winlink};
use crate::mux::window::{
    window_count_panes, window_get_pane_status, window_pane_fd, window_pane_get_pane_status, window_pane_index,
    window_pane_is_floating, window_pane_last_first, window_pane_mode, window_pane_pipe_fd,
    window_pane_printable_flags, window_pane_scrollbar_reserve, window_pane_search, window_pane_zindex,
    window_printable_flags, window_winlinks_first, window_winlinks_next, winlink_count, winlink_find_by_window,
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
    OptionArrayItem, OptionEntry, OptionStore, options_array_first, options_array_next, options_first,
    options_is_array, options_next, options_parse_get, options_to_string,
};

use crate::config::cfg::{cfg_files, cfg_nfiles};
use crate::mux::model::{
    FormatJobKey, FormatJobScope, ModelRegistry, PaneKey, SessionKey, WinLinkKey, WindowKey,
};
use crate::platform::bytes::{ByteWriter, build_c_string_or_fatal, c_string_bytes};
use crate::platform::compat::strtonum::strtonum_bytes;
use crate::platform::osdep_linux::{osdep_get_cwd, osdep_get_name};
use crate::platform::xmalloc::{xasprintf, xmemdup, xsnprintf, xstrdup, xstrndup};
pub use crate::process::job::job;
use crate::process::job::{JobCallbacks, JobHandle, job_free, job_run, job_take_lines, job_take_output};
use crate::runtime::deadline::{DeadlineKind, DeadlineOwner, DueDeadline};
use bstr::{BStr, BString, ByteSlice};
use std::time::Duration;
use tokio::time::Instant;

pub use crate::platform::libc_bindings::bitstr_t;
pub use crate::platform::libc_bindings::{passwd, regex_t, tm};

pub struct format_tree {
    context: FormatContext,
    pub r#type: format_type,
    pub c: *mut client,
    model: Option<CoreHandle>,
    session: Option<SessionKey>,
    winlink: Option<WinLinkKey>,
    window: Option<WindowKey>,
    pane: Option<PaneKey>,
    pub pb: *mut paste_buffer,
    pub item: *mut cmdq_item,
    pub client: *mut client,
    pub flags: i32,
    pub tag: u32,
    pub m: MouseEvent,
    /// Entries added to this tree, ordered by raw key bytes and owned by it.
    /// Private, so every read and write goes through the helpers that keep the
    /// order.
    entries: Vec<FormatEntry>,
}

impl format_tree {
    fn lookup_model<K, T>(&self, key: Option<K>, find: impl FnOnce(&ModelRegistry, K) -> Option<&T>) -> *mut T {
        let (Some(model), Some(key)) = (self.model, key) else {
            return ptr::null_mut();
        };
        // SAFETY: format trees are only read on the server role thread while
        // its driver owns the core; the lookup does not retain the reference.
        unsafe {
            model.with_registry(|registry| match find(registry, key) {
                Some(object) => ptr::from_ref(object).cast_mut(),
                None => ptr::null_mut(),
            })
        }
    }

    /// Returns the target session, or null after it leaves the registry.
    pub fn session(&self) -> *mut session {
        self.lookup_model(self.session, ModelRegistry::session)
    }

    /// Records the target session without retaining its address.
    pub fn set_session(&mut self, session: Option<&session>) {
        self.session = None;
        if let Some(session) = session {
            self.session = session.key;
            self.model = session.model;
        }
    }

    /// Returns the target winlink, or null after it leaves the registry.
    pub fn winlink(&self) -> *mut winlink {
        self.lookup_model(self.winlink, ModelRegistry::winlink)
    }

    /// Records the target winlink without retaining its address.
    pub fn set_winlink(&mut self, winlink: Option<&winlink>) {
        self.winlink = None;
        if let Some(winlink) = winlink {
            self.winlink = winlink.key;
            self.model = Some(winlink.model);
        }
    }

    /// Returns the target window storage, including storage retained by panes.
    pub fn window(&self) -> *mut window {
        self.lookup_model(self.window, ModelRegistry::window_storage)
    }

    /// Records the target window without retaining its address.
    pub fn set_window(&mut self, window: Option<&window>) {
        self.window = None;
        if let Some(window) = window {
            self.window = window.key;
            self.model = window.model;
        }
    }

    /// Returns the target pane, or null after it leaves the registry.
    pub fn pane(&self) -> *mut window_pane {
        self.lookup_model(self.pane, ModelRegistry::pane)
    }

    /// Records the target pane without retaining its address.
    pub fn set_pane(&mut self, pane: Option<&window_pane>) {
        self.pane = None;
        if let Some(pane) = pane {
            self.pane = pane.key;
            self.model = pane.model;
        }
    }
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
    time: i64,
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
type TimeCallback = unsafe fn(*mut format_tree) -> Option<i64>;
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
    last: i64,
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
            ptr::null_mut(),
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
struct format_modifier {
    name: BString,
    args: Vec<BString>,
}

impl format_modifier {
    fn argument(&self, index: usize) -> &[u8] {
        &self.args[index]
    }
}
#[derive(Copy, Clone)]
pub struct format_expand_state {
    pub ft: *mut format_tree,
    pub r#loop: u32,
    pub start_time: u64,
    pub flags: i32,
    pub time: i64,
    pub tm: tm,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum ArithmeticOperator {
    Add,
    Subtract,
    Multiply,
    Divide,
    Modulus,
    Equal,
    NotEqual,
    GreaterThan,
    GreaterThanEqual,
    LessThan,
    LessThanEqual,
}
pub use crate::platform::libc_bindings::{FNM_CASEFOLD, INT64_MAX, REG_EXTENDED, REG_ICASE, REG_NOSUB};
pub const FORMAT_MAX_WIDTH: i32 = 10000 as i32;
pub const FORMAT_MAX_REPEAT: i32 = 10000 as i32;
pub const FORMAT_MAX_PRECISION: i32 = 100 as i32;
pub const FORMAT_TIMESTRING: i32 = 0x1 as i32;
pub const FORMAT_BASENAME: i32 = 0x2 as i32;
pub const FORMAT_DIRNAME: i32 = 0x4 as i32;
pub const FORMAT_QUOTE_SHELL: i32 = 0x8 as i32;
pub const FORMAT_LITERAL: i32 = 0x10 as i32;
pub const FORMAT_EXPAND: i32 = 0x20 as i32;
pub const FORMAT_EXPANDTIME: i32 = 0x40 as i32;
pub const FORMAT_SESSIONS: i32 = 0x80 as i32;
pub const FORMAT_WINDOWS: i32 = 0x100 as i32;
pub const FORMAT_PANES: i32 = 0x200 as i32;
pub const FORMAT_PRETTY: i32 = 0x400 as i32;
pub const FORMAT_LENGTH: i32 = 0x800 as i32;
pub const FORMAT_WIDTH: i32 = 0x1000 as i32;
pub const FORMAT_QUOTE_STYLE: i32 = 0x2000 as i32;
pub const FORMAT_WINDOW_NAME: i32 = 0x4000 as i32;
pub const FORMAT_SESSION_NAME: i32 = 0x8000 as i32;
pub const FORMAT_CHARACTER: i32 = 0x10000 as i32;
pub const FORMAT_COLOUR: i32 = 0x20000 as i32;
pub const FORMAT_CLIENTS: i32 = 0x40000 as i32;
pub const FORMAT_NOT: i32 = 0x80000 as i32;
pub const FORMAT_NOT_NOT: i32 = 0x100000 as i32;
pub const FORMAT_REPEAT: i32 = 0x200000 as i32;
pub const FORMAT_QUOTE_ARGUMENTS: i32 = 0x400000 as i32;
pub const FORMAT_RELATIVE: i32 = 0x800000 as i32;
pub const FORMAT_CLIENT_TERMCAP: i32 = 0x1000000 as i32;
pub const FORMAT_CLIENT_TERMFEAT: i32 = 0x2000000 as i32;
pub const FORMAT_CLIENT_ENVIRON: i32 = 0x4000000 as i32;
pub const FORMAT_COLOUR_ESC_FG: i32 = 0x8000000 as i32;
pub const FORMAT_COLOUR_ESC_BG: i32 = 0x10000000 as i32;
pub const FORMAT_QUOTE_SHELL_SQ: i32 = 0x20000000 as i32;
pub const FORMAT_OPTIONS: i32 = 0x40000000 as i32;
pub const FORMAT_ENVIRON: u64 = 0x80000000 as u64;
pub const FORMAT_DIFFERENCE: u64 = 0x100000000 as u64;
pub const FORMAT_CYCLE: u64 = 0x200000000 as u64;
pub const FORMAT_LOOP_LIMIT: i32 = 100 as i32;
pub const FORMAT_TIME_LIMIT: i32 = 100 as i32;
pub const FORMAT_TIME_LOOP_CHECK: i32 = 10000 as i32;
pub const FORMAT_CYCLE_PERIOD: i32 = 100 as i32;
pub const FORMAT_EXPAND_TIME: i32 = 0x1 as i32;
pub const FORMAT_EXPAND_NOJOBS: i32 = 0x2 as i32;
pub const FORMAT_EXPAND_NOCYCLE: i32 = 0x4 as i32;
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

impl format_tree {
    /// Installs `key` with a value assembled by `build`.
    pub(crate) fn add(&mut self, key: &[u8], build: impl FnOnce(&mut ByteWriter)) {
        let value = build_c_string_or_fatal(build);
        self.set_entry(key, Some(value), 0, None);
    }

    /// Installs an owned byte value, preserving C's first-NUL boundary.
    pub(crate) fn add_owned(&mut self, key: &[u8], value: BString) {
        let value = literal_value(c_string_bytes(&value));
        self.set_entry(key, Some(value), 0, None);
    }

    /// Installs a timestamp that is formatted only when it is read.
    pub(crate) fn add_time(&mut self, key: &[u8], seconds: i64) {
        self.set_entry(key, None, seconds, None);
    }

    /// Installs a value produced on its first read.
    pub(crate) fn add_cb(&mut self, key: &[u8], callback: StringCallback) {
        self.set_entry(key, None, 0, Some(callback));
    }

    /// Returns an owned copy of a caller-added entry, resolving it if needed.
    pub(crate) fn get(&mut self, key: &[u8]) -> Option<BString> {
        let key = c_string_bytes(key);
        let Ok(at) = format_entry_position(&self.entries, key) else {
            return None;
        };
        let time = self.entries[at].time;
        if time != 0 {
            return Some(BString::from(seconds_value(time).into_bytes()));
        }

        self.resolve_entry(at);
        self.entries[at]
            .value
            .as_ref()
            .map(|value| BString::from(value.as_bytes()))
    }

    /// Installs one entry, replacing every producer previously stored at `key`.
    fn set_entry(&mut self, key: &[u8], value: Option<CString>, time: i64, callback: Option<StringCallback>) {
        let entry = FormatEntry {
            key: literal_value(key),
            value,
            time,
            cb: callback,
        };
        match format_entry_position(
            &self.entries,
            entry
                .key
                .as_bytes(),
        ) {
            Ok(at) => self.entries[at] = entry,
            Err(at) => {
                if self
                    .entries
                    .try_reserve(1)
                    .is_err()
                {
                    crate::fatalx!("format entry allocation failed");
                }
                self.entries
                    .insert(at, entry);
            }
        }
    }

    /// Computes and caches a lazy entry without borrowing it across the callback.
    fn resolve_entry(&mut self, at: usize) {
        let entry = &self.entries[at];
        if entry
            .value
            .is_some()
        {
            return;
        }
        let Some(callback) = entry.cb else {
            return;
        };

        let tree = ptr::from_mut(self);
        let value = BuiltinCallback::String(callback)
            .produce(tree)
            .unwrap_or_else(|| literal_value(b""));
        self.entries[at].value = Some(value);
    }
}
#[inline]
unsafe fn format_logging(tree: &format_tree) -> i32 {
    i32::from(log_get_level() != 0 || tree.flags & FORMAT_VERBOSE != 0)
}
unsafe fn format_log(
    es: *mut format_expand_state,
    from: *const ::core::ffi::c_char,
    build: impl FnOnce(&mut ByteWriter),
) {
    let ft: *mut format_tree = (*es).ft;
    const SPACES: &[u8; 10] = b"          ";
    if format_logging(&*ft) == 0 {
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
            // still read as a signed precision and still clamped by `SPACES`.
            message.bytes_precision(SPACES, (*es).r#loop as i32);
            message.bytes(s.as_bytes());
        });
    }
}

/// Appends one C `%.*f` value under the application's C numeric locale and
/// default round-to-nearest mode.
fn append_fixed_float(message: &mut ByteWriter, prec: u32, value: f64) {
    if value.is_nan() {
        if value.is_sign_negative() {
            message.bytes(b"-");
        }
        message.bytes(b"nan");
        return;
    }
    if value == f64::INFINITY {
        message.bytes(b"inf");
        return;
    }
    if value == f64::NEG_INFINITY {
        message.bytes(b"-inf");
        return;
    }

    let precision = prec as i32;
    let precision = if precision < 0 { 6 } else { precision as usize };
    write!(message, "{value:.precision$}");
}
fn format_copy_state(to: &mut format_expand_state, from: &format_expand_state, flags: i32) {
    *to = *from;
    to.flags |= flags;
}
unsafe fn format_job_update(
    job: *mut job,
    format_job: *mut format_job,
    _io: &mut crate::app::driver::IoContext<'_>,
) {
    let Some(line) = job_take_lines(job)
        .into_iter()
        .last()
    else {
        return;
    };
    let output = OwnedFormatBytes::from_payload(&line);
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
        output.as_ptr(),
    );
    (*format_job).updated = true;
    (*format_job).out = Some(output);
    let now = time(ptr::null_mut());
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

unsafe fn format_job_complete(
    job: *mut job,
    format_job: *mut format_job,
    _io: &mut crate::app::driver::IoContext<'_>,
) {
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
        .is_some_and(|&byte| byte != 0)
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

fn format_job_scope(client: Option<&client>) -> FormatJobScope {
    match client {
        Some(client) => {
            let key = client
                .model_key
                .expect("format client missing model key");
            FormatJobScope::Client(key)
        }
        None => FormatJobScope::Role,
    }
}

fn enqueue_format_start(core: CoreHandle, key: FormatJobKey) -> StartRequestId {
    // SAFETY: format jobs enqueue only on their live role thread, which owns
    // this queue and cannot overlap another access to it.
    let request = unsafe { core.try_enqueue_format_start(key) };
    request.unwrap_or_else(|_| crate::fatalx!("format start queue allocation failed"))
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
            format_job as *mut format_job,
        ))
    }) else {
        return;
    };
    let pointer = job_run(
        io,
        expanded,
        0,
        ptr::null_mut(),
        ptr::null_mut(),
        ptr::null_mut(),
        server_client_get_cwd(client, ptr::null_mut()),
        JobCallbacks {
            update: Some(Box::new(move |job, io| format_job_update(job, data, io))),
            complete: Some(Box::new(move |job, io| format_job_complete(job, data, io))),
            on_release: Some(Box::new(move || format_job_closed(data))),
        },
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

unsafe fn format_job_closed(format_job: *mut format_job) {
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
                format_job.last = time(ptr::null_mut());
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

unsafe fn format_job_get(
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
    let tree = &*ft;
    let client = tree
        .client
        .as_ref();
    let scope = format_job_scope(client);
    let command = OwnedFormatBytes::from_c(cmd);
    let command_key = command
        .payload()
        .to_vec();
    let mut next = *es;
    next.flags |= FORMAT_EXPAND_NOJOBS | FORMAT_EXPAND_NOCYCLE;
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

    let now = time(ptr::null_mut());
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
        format_job.client = ptr::null_mut();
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
    let now = time(ptr::null_mut());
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
unsafe fn format_strftime(
    mut s: *mut ::core::ffi::c_char,
    mut max: usize,
    mut fmt: *const ::core::ffi::c_char,
    mut tm: *const tm,
) -> usize {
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

fn append_decimal(buffer: &mut Vec<u8>, value: u32) {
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
    build_c_string_or_fatal(build)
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
fn id_value(prefix: char, id: u32) -> Option<CString> {
    Some(composed_value(|message| write!(message, "{prefix}{id}")))
}

/// A timestamp spelled the way both readers of a time spell it: C's `%lld` of
/// the seconds, with the microseconds dropped.
fn seconds_value(seconds: i64) -> CString {
    composed_value(|message| write!(message, "{}", seconds as i64))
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
                fatal(c"xreallocarray: allocating %zu bytes".as_ptr(), requested as usize);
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
            unsafe { fatal(c"xreallocarray: allocating %zu bytes".as_ptr(), size as usize) };
        }
        exact.extend_from_slice(&bytes);
        bytes = exact;
    }
    bytes.push(0);
    CString::from_vec_with_nul(bytes).expect("the value was cut at the first NUL")
}
unsafe fn format_cb_host(_ft: *mut format_tree) -> Option<CString> {
    let mut host: [::core::ffi::c_char; 65] = [0; 65];
    if gethostname(&raw mut host as *mut ::core::ffi::c_char, size_of::<[::core::ffi::c_char; 65]>()) != 0 as i32
    {
        return Some(literal_value(b""));
    }
    return Some(copied_value(&raw const host as *const ::core::ffi::c_char));
}
unsafe fn format_cb_host_short(_ft: *mut format_tree) -> Option<CString> {
    let mut host: [::core::ffi::c_char; 65] = [0; 65];
    let mut cp: *mut ::core::ffi::c_char = ptr::null_mut();
    if gethostname(&raw mut host as *mut ::core::ffi::c_char, size_of::<[::core::ffi::c_char; 65]>()) != 0 as i32
    {
        return Some(literal_value(b""));
    }
    cp = strchr(&raw mut host as *mut ::core::ffi::c_char, '.' as i32);
    if !cp.is_null() {
        *cp = '\0' as ::core::ffi::c_char;
    }
    return Some(copied_value(&raw const host as *const ::core::ffi::c_char));
}
unsafe fn format_cb_pid(_ft: *mut format_tree) -> Option<CString> {
    return number_value(getpid() as i64);
}
unsafe fn format_cb_session_attached_list(mut ft: *mut format_tree) -> Option<CString> {
    let mut s: *mut session = (*ft).session();
    let mut r#loop: *mut client = ptr::null_mut();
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
    let mut s: *mut session = (*ft).session();
    let mut wl: *mut winlink = ptr::null_mut();
    let mut alerts: [::core::ffi::c_char; 1024] = [0; 1024];
    let mut alerted: i32 = 0 as i32;
    if s.is_null() {
        return None;
    }
    *(&raw mut alerts as *mut ::core::ffi::c_char) = '\0' as ::core::ffi::c_char;
    wl = winlinks_first(&raw mut (*s).windows);
    while !wl.is_null() {
        if (*wl).flags & WINLINK_ALERTFLAGS != 0 as i32 {
            if !alerted & (*wl).flags & WINLINK_ACTIVITY != 0 {
                strlcat(
                    &raw mut alerts as *mut ::core::ffi::c_char,
                    b"#\0".as_ptr() as *const ::core::ffi::c_char,
                    size_of::<[::core::ffi::c_char; 1024]>(),
                );
                alerted |= WINLINK_ACTIVITY;
            }
            if !alerted & (*wl).flags & WINLINK_BELL != 0 {
                strlcat(
                    &raw mut alerts as *mut ::core::ffi::c_char,
                    b"!\0".as_ptr() as *const ::core::ffi::c_char,
                    size_of::<[::core::ffi::c_char; 1024]>(),
                );
                alerted |= WINLINK_BELL;
            }
            if !alerted & (*wl).flags & WINLINK_SILENCE != 0 {
                strlcat(
                    &raw mut alerts as *mut ::core::ffi::c_char,
                    b"~\0".as_ptr() as *const ::core::ffi::c_char,
                    size_of::<[::core::ffi::c_char; 1024]>(),
                );
                alerted |= WINLINK_SILENCE;
            }
        }
        wl = winlinks_next(wl);
    }
    return Some(copied_value(&raw const alerts as *const ::core::ffi::c_char));
}
unsafe fn format_cb_session_alerts(mut ft: *mut format_tree) -> Option<CString> {
    let mut s: *mut session = (*ft).session();
    let mut wl: *mut winlink = ptr::null_mut();
    let mut alerts: [::core::ffi::c_char; 1024] = [0; 1024];
    let mut tmp: [::core::ffi::c_char; 16] = [0; 16];
    if s.is_null() {
        return None;
    }
    *(&raw mut alerts as *mut ::core::ffi::c_char) = '\0' as ::core::ffi::c_char;
    wl = winlinks_first(&raw mut (*s).windows);
    while !wl.is_null() {
        if (*wl).flags & WINLINK_ALERTFLAGS != 0 as i32 {
            xsnprintf(
                &raw mut tmp as *mut ::core::ffi::c_char,
                size_of::<[::core::ffi::c_char; 16]>(),
                b"%u\0".as_ptr() as *const ::core::ffi::c_char,
                (*wl).idx,
            );
            if *(&raw mut alerts as *mut ::core::ffi::c_char) as i32 != '\0' as i32 {
                strlcat(
                    &raw mut alerts as *mut ::core::ffi::c_char,
                    b",\0".as_ptr() as *const ::core::ffi::c_char,
                    size_of::<[::core::ffi::c_char; 1024]>(),
                );
            }
            strlcat(
                &raw mut alerts as *mut ::core::ffi::c_char,
                &raw mut tmp as *mut ::core::ffi::c_char,
                size_of::<[::core::ffi::c_char; 1024]>(),
            );
            if (*wl).flags & WINLINK_ACTIVITY != 0 {
                strlcat(
                    &raw mut alerts as *mut ::core::ffi::c_char,
                    b"#\0".as_ptr() as *const ::core::ffi::c_char,
                    size_of::<[::core::ffi::c_char; 1024]>(),
                );
            }
            if (*wl).flags & WINLINK_BELL != 0 {
                strlcat(
                    &raw mut alerts as *mut ::core::ffi::c_char,
                    b"!\0".as_ptr() as *const ::core::ffi::c_char,
                    size_of::<[::core::ffi::c_char; 1024]>(),
                );
            }
            if (*wl).flags & WINLINK_SILENCE != 0 {
                strlcat(
                    &raw mut alerts as *mut ::core::ffi::c_char,
                    b"~\0".as_ptr() as *const ::core::ffi::c_char,
                    size_of::<[::core::ffi::c_char; 1024]>(),
                );
            }
        }
        wl = winlinks_next(wl);
    }
    return Some(copied_value(&raw const alerts as *const ::core::ffi::c_char));
}
unsafe fn format_cb_session_stack(mut ft: *mut format_tree) -> Option<CString> {
    let mut s: *mut session = (*ft).session();
    let mut result: [::core::ffi::c_char; 1024] = [0; 1024];
    let mut tmp: [::core::ffi::c_char; 16] = [0; 16];
    if s.is_null() {
        return None;
    }
    let session = &*s;
    let current_winlink = session.current();
    let current_winlink = &*current_winlink;
    xsnprintf(
        &raw mut result as *mut ::core::ffi::c_char,
        size_of::<[::core::ffi::c_char; 1024]>(),
        b"%u\0".as_ptr() as *const ::core::ffi::c_char,
        current_winlink.idx,
    );
    for &key in &session.lastw {
        let wl = crate::mux::window::winlink_pointer(
            session
                .model
                .expect("registered session must have a model"),
            key,
        );
        let winlink = &*wl;
        xsnprintf(
            &raw mut tmp as *mut ::core::ffi::c_char,
            size_of::<[::core::ffi::c_char; 16]>(),
            b"%u\0".as_ptr() as *const ::core::ffi::c_char,
            winlink.idx,
        );
        if *(&raw mut result as *mut ::core::ffi::c_char) as i32 != '\0' as i32 {
            strlcat(
                &raw mut result as *mut ::core::ffi::c_char,
                b",\0".as_ptr() as *const ::core::ffi::c_char,
                size_of::<[::core::ffi::c_char; 1024]>(),
            );
        }
        strlcat(
            &raw mut result as *mut ::core::ffi::c_char,
            &raw mut tmp as *mut ::core::ffi::c_char,
            size_of::<[::core::ffi::c_char; 1024]>(),
        );
    }
    return Some(copied_value(&raw const result as *const ::core::ffi::c_char));
}
unsafe fn format_cb_window_stack_index(mut ft: *mut format_tree) -> Option<CString> {
    let mut s: *mut session = ptr::null_mut();
    let mut idx: u32 = 0;
    let tree = &*ft;
    if tree
        .winlink()
        .is_null()
    {
        return None;
    }
    let winlink = tree.winlink();
    let winlink = &*winlink;
    s = winlink.session();
    let session = &*s;
    idx = 0 as u32;
    for &key in &session.lastw {
        idx = idx + 1;
        if Some(key) == winlink.key {
            return number_value(idx);
        }
    }
    return Some(literal_value(b"0"));
}
unsafe fn format_cb_window_linked_sessions_list(mut ft: *mut format_tree) -> Option<CString> {
    let mut w: *mut window = ptr::null_mut();
    let mut wl: *mut winlink = ptr::null_mut();
    let mut buffer = Vec::new();
    let tree = &*ft;
    if tree
        .winlink()
        .is_null()
    {
        return None;
    }
    let target_winlink = tree.winlink();
    let target_winlink = &*target_winlink;
    w = target_winlink.window();
    wl = window_winlinks_first(w);
    while !wl.is_null() {
        let winlink = &*wl;
        let session = winlink.session();
        let session = &*session;
        if !buffer.is_empty() {
            buffer.push(b',');
        }
        append_c_string_bytes(
            &mut buffer,
            session
                .name
                .as_ptr(),
        );
        wl = window_winlinks_next(w, wl);
    }
    return nonempty_value(&buffer);
}
unsafe fn format_cb_window_active_sessions(mut ft: *mut format_tree) -> Option<CString> {
    let mut w: *mut window = ptr::null_mut();
    let mut wl: *mut winlink = ptr::null_mut();
    let mut n: u32 = 0 as u32;
    let tree = &*ft;
    if tree
        .winlink()
        .is_null()
    {
        return None;
    }
    let target_winlink = tree.winlink();
    let target_winlink = &*target_winlink;
    w = target_winlink.window();
    wl = window_winlinks_first(w);
    while !wl.is_null() {
        let winlink = &*wl;
        let session = winlink.session();
        let session = &*session;
        if session.current() == wl {
            n = n + 1;
        }
        wl = window_winlinks_next(w, wl);
    }
    return number_value(n);
}
unsafe fn format_cb_window_active_sessions_list(mut ft: *mut format_tree) -> Option<CString> {
    let mut w: *mut window = ptr::null_mut();
    let mut wl: *mut winlink = ptr::null_mut();
    let mut buffer = Vec::new();
    let tree = &*ft;
    if tree
        .winlink()
        .is_null()
    {
        return None;
    }
    let target_winlink = tree.winlink();
    let target_winlink = &*target_winlink;
    w = target_winlink.window();
    wl = window_winlinks_first(w);
    while !wl.is_null() {
        let winlink = &*wl;
        let session = winlink.session();
        let session = &*session;
        if session.current() == wl {
            if !buffer.is_empty() {
                buffer.push(b',');
            }
            append_c_string_bytes(
                &mut buffer,
                session
                    .name
                    .as_ptr(),
            );
        }
        wl = window_winlinks_next(w, wl);
    }
    return nonempty_value(&buffer);
}
unsafe fn format_cb_window_active_clients(mut ft: *mut format_tree) -> Option<CString> {
    let mut w: *mut window = ptr::null_mut();
    let mut r#loop: *mut client = ptr::null_mut();
    let mut client_session: *mut session = ptr::null_mut();
    let mut n: u32 = 0 as u32;
    let tree = &*ft;
    if tree
        .winlink()
        .is_null()
    {
        return None;
    }
    let target_winlink = tree.winlink();
    let target_winlink = &*target_winlink;
    w = target_winlink.window();
    r#loop = server_clients.tqh_first;
    while !r#loop.is_null() {
        client_session = (*r#loop).session;
        if !client_session.is_null() {
            let session = &*client_session;
            let current_winlink = session.current();
            let current_winlink = &*current_winlink;
            if w == current_winlink.window() {
                n = n + 1;
            }
        }
        r#loop = (*r#loop)
            .entry
            .tqe_next;
    }
    return number_value(n);
}
unsafe fn format_cb_window_active_clients_list(mut ft: *mut format_tree) -> Option<CString> {
    let mut w: *mut window = ptr::null_mut();
    let mut r#loop: *mut client = ptr::null_mut();
    let mut client_session: *mut session = ptr::null_mut();
    let mut buffer = Vec::new();
    let tree = &*ft;
    if tree
        .winlink()
        .is_null()
    {
        return None;
    }
    let target_winlink = tree.winlink();
    let target_winlink = &*target_winlink;
    w = target_winlink.window();
    r#loop = server_clients.tqh_first;
    while !r#loop.is_null() {
        client_session = (*r#loop).session;
        if !client_session.is_null() {
            let session = &*client_session;
            let current_winlink = session.current();
            let current_winlink = &*current_winlink;
            if w == current_winlink.window() {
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
    let mut w: *mut window = (*ft).window();
    let mut flags: i32 = 0 as i32;
    if w.is_null() {
        return None;
    }
    // SAFETY: the format target owns this live window for the duration of the callback.
    let window = &mut *w;
    let root = match window.saved_layout_root() {
        Some(root) => Some(root),
        None => window.layout_root(),
    };
    if !c.is_null()
        && (*c).flags & CLIENT_CONTROL as u64 != 0
        && !(*c).flags as u64 & CLIENT_CONTROL_NEWLAYOUTS != 0
    {
        flags |= LAYOUT_CUSTOM_OLD_FORMAT;
    }
    return adopted_c_value(layout_dump(&mut window.layout, root, flags));
}
unsafe fn format_cb_window_visible_layout(mut ft: *mut format_tree) -> Option<CString> {
    let mut c: *mut client = (*ft).client;
    let mut w: *mut window = (*ft).window();
    let mut flags: i32 = 0 as i32;
    if w.is_null() {
        return None;
    }
    if !c.is_null()
        && (*c).flags & CLIENT_CONTROL as u64 != 0
        && !(*c).flags as u64 & CLIENT_CONTROL_NEWLAYOUTS != 0
    {
        flags |= LAYOUT_CUSTOM_OLD_FORMAT;
    }
    // SAFETY: the format target owns this live window for the duration of the callback.
    let window = &mut *w;
    let root = window.layout_root();
    return adopted_c_value(layout_dump(&mut window.layout, root, flags));
}
unsafe fn format_cb_start_command(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = (*ft).pane();
    if wp.is_null() {
        return None;
    }
    let mut arguments = (*wp).argv_pointers();
    adopted_c_value(cmd_stringify_argv(arguments.len() as i32, arguments.as_mut_ptr()))
}
unsafe fn format_cb_start_command_list(mut ft: *mut format_tree) -> Option<CString> {
    let pane = (*ft).pane();
    if pane.is_null() {
        return None;
    }
    Some(join_start_command_arguments(&(*pane).argv))
}

fn join_start_command_arguments(arguments: &[CString]) -> CString {
    if arguments.is_empty() {
        return literal_value(b"");
    }

    let mut joined = JoinedValue::new();
    for (i, argument) in arguments
        .iter()
        .enumerate()
    {
        // The quoting rules and the quoted copy's allocation both stay C's; the
        // copy is released before the next argument is quoted.
        let quoted = quote_shell_single(argument.as_bytes());
        let argument = quoted.as_slice();
        if i == 0 {
            joined.append(&[argument]);
        } else {
            joined.append(&[b" ".as_slice(), argument]);
        }
    }
    joined.into_c_string()
}
unsafe fn format_cb_start_path(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = (*ft).pane();
    if wp.is_null() {
        return None;
    }
    match (*wp)
        .cwd
        .as_ref()
    {
        Some(cwd) => Some(cwd.clone()),
        None => Some(literal_value(b"")),
    }
}
unsafe fn format_cb_current_command(mut ft: *mut format_tree) -> Option<CString> {
    let wp = (*ft).pane();
    if wp.is_null()
        || (*wp)
            .shell
            .is_none()
    {
        return None;
    }
    let process_name = adopted_c_value(osdep_get_name(
        window_pane_fd(wp).unwrap_or(-1),
        (*wp)
            .tty
            .as_ptr()
            .cast_mut(),
    ));
    let command = match process_name {
        Some(name)
            if !name
                .as_bytes()
                .is_empty() =>
        {
            name
        }
        _ => {
            let mut pointers = (*wp).argv_pointers();
            let arguments = adopted_c_value(cmd_stringify_argv(pointers.len() as i32, pointers.as_mut_ptr()));
            match arguments {
                Some(name)
                    if !name
                        .as_bytes()
                        .is_empty() =>
                {
                    name
                }
                _ => (*wp)
                    .shell
                    .as_ref()
                    .expect("pane shell present")
                    .clone(),
            }
        }
    };
    adopted_c_value(parse_window_name(command.as_c_str()))
}
unsafe fn format_cb_current_path(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = (*ft).pane();
    let mut cwd: *mut ::core::ffi::c_char = ptr::null_mut();
    if wp.is_null() {
        return None;
    }
    cwd = osdep_get_cwd(window_pane_fd(wp).unwrap_or(-1));
    if cwd.is_null() {
        return None;
    }
    // `osdep_get_cwd` hands back a borrowed static buffer, so there is nothing
    // to free here.
    return Some(copied_value(cwd));
}
unsafe fn format_cb_history_bytes(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = (*ft).pane();
    let mut gd: *mut Grid = ptr::null_mut();
    let mut size: usize = 0;
    if wp.is_null() {
        return None;
    }
    gd = (*wp)
        .base
        .grid;
    let lines = (*gd).history_size + (*gd).height;
    for row in 0..lines {
        let gl = grid_get_line(gd, row);
        size += (*gl).stored_cell_count() as usize * HISTORY_CELL_BYTES;
        size += (*gl).extended_cell_count() as usize * HISTORY_EXTENDED_CELL_BYTES;
    }
    size += lines as usize * HISTORY_LINE_BYTES;
    return number_value(size);
}
unsafe fn format_cb_history_all_bytes(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = (*ft).pane();
    let mut gd: *mut Grid = ptr::null_mut();
    if wp.is_null() {
        return None;
    }
    gd = (*wp)
        .base
        .grid;
    let lines = (*gd).history_size + (*gd).height;
    let mut cells = 0u32;
    let mut extended_cells = 0u32;
    for row in 0..lines {
        let gl = grid_get_line(gd, row);
        cells += (*gl).stored_cell_count();
        extended_cells += (*gl).extended_cell_count();
    }
    return Some(composed_value(|value| {
        write!(
            value,
            "{},{},{},{},{},{}",
            lines,
            (lines as usize) * HISTORY_LINE_BYTES,
            cells,
            (cells as usize) * HISTORY_CELL_BYTES,
            extended_cells,
            (extended_cells as usize) * HISTORY_EXTENDED_CELL_BYTES,
        )
    }));
}
unsafe fn format_cb_pane_tabs(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = (*ft).pane();
    let mut buffer = Vec::new();
    let mut i: u32 = 0;
    if wp.is_null() {
        return None;
    }
    let pane = &*wp;
    let grid = &*pane
        .base
        .grid;
    i = 0 as u32;
    while i < grid.width {
        if pane
            .base
            .tab_stops
            .contains(i)
        {
            if !buffer.is_empty() {
                buffer.push(b',');
            }
            append_decimal(&mut buffer, i);
        }
        i = i + 1;
    }
    return nonempty_value(&buffer);
}
unsafe fn format_cb_pane_fg(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = (*ft).pane();
    let mut gc: Cell = Cell::default();
    if wp.is_null() {
        return None;
    }
    tty_default_colours(&raw mut gc, wp, ptr::null_mut());
    return Some(
        gc.foreground
            .into(),
    );
}
unsafe fn format_cb_pane_flags(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .pane()
        .is_null()
    {
        return Some(copied_value(window_pane_printable_flags((*ft).pane())));
    }
    return None;
}
unsafe fn format_cb_pane_floating_flag(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = (*ft).pane();
    if !wp.is_null() {
        if window_pane_is_floating(wp) != 0 {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_pane_modal_flag(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = (*ft).pane();
    if !wp.is_null() {
        let pane = &*wp;
        let window = pane.window();
        let window = &*window;
        if wp == window.modal() {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_pane_bg(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = (*ft).pane();
    let mut gc: Cell = Cell::default();
    if wp.is_null() {
        return None;
    }
    tty_default_colours(&raw mut gc, wp, ptr::null_mut());
    return Some(
        gc.background
            .into(),
    );
}
unsafe fn format_cb_session_group_list(mut ft: *mut format_tree) -> Option<CString> {
    let mut s: *mut session = (*ft).session();
    let mut sg: *mut session_group = ptr::null_mut();
    let mut r#loop: *mut session = ptr::null_mut();
    let mut buffer = Vec::new();
    if s.is_null() {
        return None;
    }
    sg = session_group_contains(s);
    if sg.is_null() {
        return None;
    }
    r#loop = crate::mux::session::session_group_member(sg, 0);
    while !r#loop.is_null() {
        if !buffer.is_empty() {
            buffer.push(b',');
        }
        append_c_string_bytes(
            &mut buffer,
            (*r#loop)
                .name
                .as_ptr(),
        );
        r#loop = crate::mux::session::session_group_next_member(sg, r#loop);
    }
    return nonempty_value(&buffer);
}
unsafe fn format_cb_session_group_attached_list(mut ft: *mut format_tree) -> Option<CString> {
    let mut s: *mut session = (*ft).session();
    let mut client_session: *mut session = ptr::null_mut();
    let mut session_loop: *mut session = ptr::null_mut();
    let mut sg: *mut session_group = ptr::null_mut();
    let mut r#loop: *mut client = ptr::null_mut();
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
            session_loop = crate::mux::session::session_group_member(sg, 0);
            while !session_loop.is_null() {
                if session_loop == client_session {
                    if !buffer.is_empty() {
                        buffer.push(b',');
                    }
                    append_c_string_bytes(&mut buffer, (*r#loop).name);
                }
                session_loop = crate::mux::session::session_group_next_member(sg, session_loop);
            }
        }
        r#loop = (*r#loop)
            .entry
            .tqe_next;
    }
    return nonempty_value(&buffer);
}
unsafe fn format_cb_pane_in_mode(mut ft: *mut format_tree) -> Option<CString> {
    let wp: *mut window_pane = (*ft).pane();
    if wp.is_null() {
        return None;
    }
    return number_value(
        (*wp)
            .modes
            .len() as u32,
    );
}
unsafe fn format_cb_pane_at_top(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = (*ft).pane();
    let mut status: i32 = 0;
    let mut flag: i32 = 0;
    if wp.is_null() {
        return None;
    }
    status = window_pane_get_pane_status(wp);
    if status == PANE_STATUS_TOP {
        flag = ((*wp).yoff == 1 as i32) as i32;
    } else {
        flag = ((*wp).yoff == 0 as i32) as i32;
    }
    return number_value(flag);
}
unsafe fn format_cb_pane_at_bottom(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = (*ft).pane();
    let mut w: *mut window = ptr::null_mut();
    let mut status: i32 = 0;
    let mut flag: i32 = 0;
    if wp.is_null() {
        return None;
    }
    let pane = &*wp;
    w = pane.window();
    status = window_pane_get_pane_status(wp);
    let window = &*w;
    if status == PANE_STATUS_BOTTOM {
        flag = (pane.yoff + pane.sy as i32 == window.sy as i32 - 1 as i32) as i32;
    } else {
        flag = (pane.yoff + pane.sy as i32 == window.sy as i32) as i32;
    }
    return number_value(flag);
}
unsafe fn format_cb_cursor_character(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = (*ft).pane();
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
    let mut wp: *mut window_pane = (*ft).pane();
    if wp.is_null()
        || (*wp)
            .screen
            .is_null()
    {
        return None;
    }
    let pane = &*wp;
    let screen = &*pane.screen;
    if screen.cursor_colour != Colour::Unset {
        return Some(
            screen
                .cursor_colour
                .into(),
        );
    }
    return Some(
        screen
            .default_cursor_colour
            .into(),
    );
}
unsafe fn format_cb_mouse_word(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut gd: *mut Grid = ptr::null_mut();
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    if !(*ft)
        .m
        .valid
    {
        return None;
    }
    wp = cmd_mouse_pane(&raw mut (*ft).m, ptr::null_mut(), ptr::null_mut());
    if wp.is_null() {
        return None;
    }
    if cmd_mouse_at(wp, &raw mut (*ft).m, &raw mut x, &raw mut y, 0 as i32) != 0 as i32 {
        return None;
    }
    if !(*wp)
        .modes
        .is_empty()
    {
        if window_pane_mode(wp) != WINDOW_PANE_NO_MODE {
            return window_copy_get_word(wp, x, y);
        }
        return None;
    }
    gd = (*wp)
        .base
        .grid;
    return format_grid_word(gd, x, (*gd).history_size + y);
}
unsafe fn format_cb_mouse_hyperlink(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut gd: *mut Grid = ptr::null_mut();
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    if !(*ft)
        .m
        .valid
    {
        return None;
    }
    wp = cmd_mouse_pane(&raw mut (*ft).m, ptr::null_mut(), ptr::null_mut());
    if wp.is_null() {
        return None;
    }
    if cmd_mouse_at(wp, &raw mut (*ft).m, &raw mut x, &raw mut y, 0 as i32) != 0 as i32 {
        return None;
    }
    if !(*wp)
        .modes
        .is_empty()
    {
        if window_pane_mode(wp) != WINDOW_PANE_NO_MODE {
            return window_copy_get_hyperlink(wp, x, y);
        }
        return None;
    }
    gd = (*wp)
        .base
        .grid;
    return format_grid_hyperlink(gd, x, (*gd).history_size + y, (*wp).screen);
}
unsafe fn format_cb_mouse_line(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut gd: *mut Grid = ptr::null_mut();
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    if !(*ft)
        .m
        .valid
    {
        return None;
    }
    wp = cmd_mouse_pane(&raw mut (*ft).m, ptr::null_mut(), ptr::null_mut());
    if wp.is_null() {
        return None;
    }
    if cmd_mouse_at(wp, &raw mut (*ft).m, &raw mut x, &raw mut y, 0 as i32) != 0 as i32 {
        return None;
    }
    if !(*wp)
        .modes
        .is_empty()
    {
        if window_pane_mode(wp) != WINDOW_PANE_NO_MODE {
            return window_copy_get_line(wp, y);
        }
        return None;
    }
    gd = (*wp)
        .base
        .grid;
    return format_grid_line(gd, (*gd).history_size + y);
}
unsafe fn format_cb_mouse_status_line(mut ft: *mut format_tree) -> Option<CString> {
    let mut y: u32 = 0;
    let tree = &*ft;
    if !tree
        .m
        .valid
    {
        return None;
    }
    if tree
        .c
        .is_null()
    {
        return None;
    }
    let client = &*tree.c;
    if !client
        .tty
        .flags
        .contains(TtyFlags::STARTED)
    {
        return None;
    }
    if (*ft)
        .m
        .status_at
        == 0 as i32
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
        > 0 as i32
        && (*ft)
            .m
            .y
            >= (*ft)
                .m
                .status_at as u32
    {
        y = (*ft)
            .m
            .y
            - (*ft)
                .m
                .status_at as u32;
    } else {
        return None;
    }
    return number_value(y);
}
unsafe fn format_cb_mouse_status_range(mut ft: *mut format_tree) -> Option<CString> {
    let mut sr: *mut style_range = ptr::null_mut();
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    let tree = &*ft;
    if !tree
        .m
        .valid
    {
        return None;
    }
    if tree
        .c
        .is_null()
    {
        return None;
    }
    let client = &*tree.c;
    if !client
        .tty
        .flags
        .contains(TtyFlags::STARTED)
    {
        return None;
    }
    if (*ft)
        .m
        .status_at
        == 0 as i32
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
        > 0 as i32
        && (*ft)
            .m
            .y
            >= (*ft)
                .m
                .status_at as u32
    {
        x = (*ft)
            .m
            .x;
        y = (*ft)
            .m
            .y
            - (*ft)
                .m
                .status_at as u32;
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
    let tree = &*ft;
    if !tree
        .pane()
        .is_null()
    {
        let pane = tree.pane();
        let pane = &*pane;
        if pane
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
    let tree = &*ft;
    if !tree
        .pane()
        .is_null()
    {
        let pane = tree.pane();
        let pane = &*pane;
        return number_value(
            pane.base
                .saved_cursor_x,
        );
    }
    return None;
}
unsafe fn format_cb_alternate_saved_y(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .pane()
        .is_null()
    {
        let pane = tree.pane();
        let pane = &*pane;
        return number_value(
            pane.base
                .saved_cursor_y,
        );
    }
    return None;
}
unsafe fn format_cb_bracket_paste_flag(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .pane()
        .is_null()
    {
        let pane = tree.pane();
        let pane = &*pane;
        if pane
            .screen
            .is_null()
        {
            return None;
        }
        let screen = &*pane.screen;
        if screen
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
    let mut size: usize = 0;
    let mut s: *const ::core::ffi::c_char = ptr::null();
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
    let mut size: usize = 0;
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
    let tree = &*ft;
    if !tree
        .c
        .is_null()
    {
        let client = &*tree.c;
        if client
            .tty
            .flags
            .contains(TtyFlags::STARTED)
        {
            return number_value(
                client
                    .tty
                    .ypixel,
            );
        }
    }
    return None;
}
unsafe fn format_cb_client_cell_width(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .c
        .is_null()
    {
        let client = &*tree.c;
        if client
            .tty
            .flags
            .contains(TtyFlags::STARTED)
        {
            return number_value(
                client
                    .tty
                    .xpixel,
            );
        }
    }
    return None;
}
unsafe fn format_cb_client_colours(mut ft: *mut format_tree) -> Option<CString> {
    let mut term: *mut TermCaps = ptr::null_mut();
    let mut colours: u32 = 0;
    let tree = &*ft;
    if tree
        .c
        .is_null()
    {
        return None;
    }
    let client = &*tree.c;
    if !client
        .tty
        .flags
        .contains(TtyFlags::STARTED)
    {
        return None;
    }
    term = client
        .tty
        .term;
    if (*term)
        .flags
        .contains(TermFlags::RGB_COLOURS)
    {
        colours = 16777216 as i32 as u32;
    } else if (*term)
        .flags
        .contains(TermFlags::COLOURS_256)
    {
        colours = 256 as u32;
    } else {
        colours = tty_term_number(term, tty_code_code::TTYC_COLORS) as u32;
        if colours < 8 as u32 {
            colours = 2 as u32;
        } else if colours < 16 as u32 {
            colours = 8 as u32;
        } else {
            colours = 16 as u32;
        }
    }
    return number_value(colours);
}
unsafe fn format_cb_client_control_mode(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .c
        .is_null()
    {
        let client = &*tree.c;
        if client.flags & CLIENT_CONTROL as u64 != 0 {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_client_discarded(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .c
        .is_null()
    {
        let client = &*tree.c;
        return number_value(client.discarded);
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
    let tree = &*ft;
    if !tree
        .c
        .is_null()
    {
        let client = &*tree.c;
        if client
            .tty
            .flags
            .contains(TtyFlags::STARTED)
        {
            return number_value(
                client
                    .tty
                    .height,
            );
        }
    }
    return None;
}
unsafe fn format_cb_client_key_table(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .c
        .is_null()
    {
        let client = &*tree.c;
        let key_table = &*client.keytable;
        return Some(literal_value(key_table.name_bytes()));
    }
    return None;
}
unsafe fn format_cb_client_last_session(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if tree
        .c
        .is_null()
    {
        return None;
    }
    let client = &*tree.c;
    if !client
        .last_session
        .is_null()
        && session_alive(client.last_session) != 0
    {
        let last_session = &*client.last_session;
        return Some(
            last_session
                .name
                .clone(),
        );
    }
    return None;
}
unsafe fn format_cb_client_name(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .c
        .is_null()
    {
        let client = &*tree.c;
        return Some(copied_value(client.name));
    }
    return None;
}
unsafe fn format_cb_client_pid(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .c
        .is_null()
    {
        let client = &*tree.c;
        return number_value(client.pid as i64);
    }
    return None;
}
unsafe fn format_cb_client_prefix(mut ft: *mut format_tree) -> Option<CString> {
    let mut name: *const ::core::ffi::c_char = ptr::null();
    let tree = &*ft;
    if !tree
        .c
        .is_null()
    {
        let client = &*tree.c;
        let key_table = &*client.keytable;
        name = server_client_get_key_table(tree.c);
        if key_table.name_bytes() == owned_format_input(name).as_bytes() {
            return Some(literal_value(b"0"));
        }
        return Some(literal_value(b"1"));
    }
    return None;
}
unsafe fn format_cb_client_readonly(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .c
        .is_null()
    {
        let client = &*tree.c;
        if client.flags & CLIENT_READONLY as u64 != 0 {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_client_session(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if tree
        .c
        .is_null()
    {
        return None;
    }
    let client = &*tree.c;
    if !client
        .session
        .is_null()
    {
        let session = &*client.session;
        return Some(
            session
                .name
                .clone(),
        );
    }
    return None;
}
unsafe fn format_cb_client_termfeatures(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .c
        .is_null()
    {
        let client = &*tree.c;
        return Some(tty_get_features(client.term_features));
    }
    return None;
}
unsafe fn format_cb_client_termname(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .c
        .is_null()
    {
        let client = &*tree.c;
        return Some(copied_value(client.term_name));
    }
    return None;
}
unsafe fn format_cb_client_termtype(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .c
        .is_null()
    {
        let client = &*tree.c;
        if client
            .term_type
            .is_null()
        {
            return Some(literal_value(b""));
        }
        return Some(copied_value(client.term_type));
    }
    return None;
}
unsafe fn format_cb_client_tty(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .c
        .is_null()
    {
        let client = &*tree.c;
        return Some(copied_value(client.ttyname));
    }
    return None;
}
unsafe fn format_cb_client_uid(mut ft: *mut format_tree) -> Option<CString> {
    let mut uid: u32 = 0;
    let tree = &*ft;
    if !tree
        .c
        .is_null()
    {
        let client = &*tree.c;
        uid = proc_get_peer_uid(client.peer);
        if uid != -1 as i32 as u32 {
            return number_value(uid as i64);
        }
    }
    return None;
}
unsafe fn format_cb_client_user(mut ft: *mut format_tree) -> Option<CString> {
    let mut uid: u32 = 0;
    let mut pw: *mut passwd = ptr::null_mut();
    let tree = &mut *ft;
    if !tree
        .c
        .is_null()
    {
        let client = &mut *tree.c;
        if !client
            .user
            .is_null()
        {
            return Some(copied_value(client.user));
        }
        uid = proc_get_peer_uid(client.peer);
        if uid != -1 as i32 as u32 && {
            pw = getpwuid(uid);
            !pw.is_null()
        } {
            // The client keeps owning its own cached name; only a copy of it
            // leaves here.
            client.user = xstrdup((*pw).pw_name);
            return Some(copied_value(client.user));
        }
    }
    return None;
}
unsafe fn format_cb_client_utf8(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .c
        .is_null()
    {
        let client = &*tree.c;
        if client.flags & CLIENT_UTF8 as u64 != 0 {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_client_width(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .c
        .is_null()
    {
        let client = &*tree.c;
        return number_value(
            client
                .tty
                .width,
        );
    }
    return None;
}
unsafe fn format_cb_client_written(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .c
        .is_null()
    {
        let client = &*tree.c;
        return number_value(client.written);
    }
    return None;
}
unsafe fn format_cb_client_theme(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .c
        .is_null()
    {
        let client = &*tree.c;
        match client.theme {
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
    if cfg_nfiles == 0 as u32 {
        return Some(literal_value(b""));
    }

    let mut joined = JoinedValue::new();
    for i in 0 as u32..cfg_nfiles {
        let name = CStr::from_ptr(*cfg_files.offset(i as isize)).to_bytes();
        joined.append(&[name, b",".as_slice()]);
    }
    Some(joined.into_c_string_over_trailing_separator())
}
unsafe fn format_cb_cursor_flag(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .pane()
        .is_null()
    {
        let pane = tree.pane();
        let pane = &*pane;
        if pane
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
    let tree = &*ft;
    if !tree
        .pane()
        .is_null()
    {
        let pane = tree.pane();
        let pane = &*pane;
        if pane
            .screen
            .is_null()
        {
            return None;
        }
        let screen = &*pane.screen;
        match screen.cursor_style {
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
    let tree = &*ft;
    if !tree
        .pane()
        .is_null()
    {
        let pane = tree.pane();
        let pane = &*pane;
        if pane
            .screen
            .is_null()
        {
            return None;
        }
        let screen = &*pane.screen;
        if screen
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
    let tree = &*ft;
    if !tree
        .pane()
        .is_null()
    {
        let pane = tree.pane();
        let pane = &*pane;
        return number_value(
            pane.base
                .cursor_x,
        );
    }
    return None;
}
unsafe fn format_cb_cursor_y(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .pane()
        .is_null()
    {
        let pane = tree.pane();
        let pane = &*pane;
        return number_value(
            pane.base
                .cursor_y,
        );
    }
    return None;
}
unsafe fn format_cb_cursor_blinking(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .pane()
        .is_null()
    {
        let pane = tree.pane();
        let pane = &*pane;
        if pane
            .screen
            .is_null()
        {
            return None;
        }
        let screen = &*pane.screen;
        if screen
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
    let tree = &*ft;
    if !tree
        .pane()
        .is_null()
    {
        let pane = tree.pane();
        let pane = &*pane;
        let grid = &*pane
            .base
            .grid;
        return number_value(grid.scroll_added);
    }
    return None;
}
unsafe fn format_cb_history_collected(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = (*ft).pane();
    if !wp.is_null() {
        let pane = &*wp;
        let grid = &*pane
            .base
            .grid;
        return number_value(grid.scroll_collected);
    }
    return None;
}
unsafe fn format_cb_history_generation(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = (*ft).pane();
    if !wp.is_null() {
        let pane = &*wp;
        let grid = &*pane
            .base
            .grid;
        return number_value(grid.scroll_generation);
    }
    return None;
}
unsafe fn format_cb_history_limit(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .pane()
        .is_null()
    {
        let pane = tree.pane();
        let pane = &*pane;
        let grid = &*pane
            .base
            .grid;
        return number_value(grid.history_limit);
    }
    return None;
}
unsafe fn format_cb_history_size(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .pane()
        .is_null()
    {
        let pane = tree.pane();
        let pane = &*pane;
        let grid = &*pane
            .base
            .grid;
        return number_value(grid.history_size);
    }
    return None;
}
unsafe fn format_cb_insert_flag(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .pane()
        .is_null()
    {
        let pane = tree.pane();
        let pane = &*pane;
        if pane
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
    let tree = &*ft;
    if !tree
        .pane()
        .is_null()
    {
        let pane = tree.pane();
        let pane = &*pane;
        if pane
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
    let tree = &*ft;
    if !tree
        .pane()
        .is_null()
    {
        let pane = tree.pane();
        let pane = &*pane;
        if pane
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
    let tree = &*ft;
    if !tree
        .pane()
        .is_null()
    {
        let pane = tree.pane();
        let pane = &*pane;
        if pane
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
    let tree = &*ft;
    if !tree
        .pane()
        .is_null()
    {
        let pane = tree.pane();
        let pane = &*pane;
        if pane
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
    let tree = &*ft;
    if !tree
        .pane()
        .is_null()
    {
        let pane = tree.pane();
        let pane = &*pane;
        if pane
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
    let mut wp: *mut window_pane = ptr::null_mut();
    if (*ft)
        .m
        .valid
    {
        wp = cmd_mouse_pane(&raw mut (*ft).m, ptr::null_mut(), ptr::null_mut());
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
    let tree = &*ft;
    if !tree
        .pane()
        .is_null()
    {
        let pane = tree.pane();
        let pane = &*pane;
        if pane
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
    let tree = &*ft;
    if !tree
        .pane()
        .is_null()
    {
        let pane = tree.pane();
        let pane = &*pane;
        if pane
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
    let tree = &*ft;
    if !tree
        .pane()
        .is_null()
    {
        let pane = tree.pane();
        let pane = &*pane;
        if pane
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
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    if !(*ft)
        .m
        .valid
    {
        return None;
    }
    wp = cmd_mouse_pane(&raw mut (*ft).m, ptr::null_mut(), ptr::null_mut());
    if !wp.is_null() && cmd_mouse_at(wp, &raw mut (*ft).m, &raw mut x, &raw mut y, 0 as i32) == 0 as i32 {
        return number_value(x);
    }
    let tree = &*ft;
    if !tree
        .c
        .is_null()
    {
        let client = &*tree.c;
        if !client
            .tty
            .flags
            .contains(TtyFlags::STARTED)
        {
            return None;
        }
        if (*ft)
            .m
            .status_at
            == 0 as i32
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
            > 0 as i32
            && (*ft)
                .m
                .y
                >= (*ft)
                    .m
                    .status_at as u32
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
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    if !(*ft)
        .m
        .valid
    {
        return None;
    }
    wp = cmd_mouse_pane(&raw mut (*ft).m, ptr::null_mut(), ptr::null_mut());
    if !wp.is_null() && cmd_mouse_at(wp, &raw mut (*ft).m, &raw mut x, &raw mut y, 0 as i32) == 0 as i32 {
        return number_value(y);
    }
    let tree = &*ft;
    if !tree
        .c
        .is_null()
    {
        let client = &*tree.c;
        if !client
            .tty
            .flags
            .contains(TtyFlags::STARTED)
        {
            return None;
        }
        if (*ft)
            .m
            .status_at
            == 0 as i32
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
            > 0 as i32
            && (*ft)
                .m
                .y
                >= (*ft)
                    .m
                    .status_at as u32
        {
            return number_value(
                (*ft)
                    .m
                    .y
                    - (*ft)
                        .m
                        .status_at as u32,
            );
        }
    }
    return None;
}
unsafe fn format_cb_next_session_id(_ft: *mut format_tree) -> Option<CString> {
    return id_value('$', next_session_id);
}
unsafe fn format_cb_origin_flag(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .pane()
        .is_null()
    {
        let pane = tree.pane();
        let pane = &*pane;
        if pane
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
    let tree = &*ft;
    if !tree
        .pane()
        .is_null()
    {
        let pane = tree.pane();
        let pane = &*pane;
        if pane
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
    const TABLE: [(ScreenMode, u32); 14] = [
        (ScreenMode::CURSOR_KEYS, 1),
        (ScreenMode::ORIGIN, 6),
        (ScreenMode::WRAP, 7),
        (ScreenMode::CURSOR_BLINKING, 12),
        (ScreenMode::CURSOR, 25),
        (ScreenMode::MOUSE_STANDARD, 1000),
        (ScreenMode::MOUSE_BUTTON, 1002),
        (ScreenMode::MOUSE_ALL, 1003),
        (ScreenMode::FOCUS_EVENTS, 1004),
        (ScreenMode::MOUSE_UTF8, 1005),
        (ScreenMode::MOUSE_SGR, 1006),
        (ScreenMode::BRACKET_PASTE, 2004),
        (ScreenMode::SYNC, 2026),
        (ScreenMode::THEME_UPDATES, 2031),
    ];
    let tree = &*ft;
    if tree
        .pane()
        .is_null()
    {
        return None;
    }
    let pane = tree.pane();
    let pane = &*pane;
    let mode = pane
        .base
        .mode;

    let mut enabled = Vec::new();
    for (private_mode, number) in TABLE {
        if !mode.contains(private_mode) {
            continue;
        }
        // Blinking is only reported once the pane has actually been told which
        // way round it is; C skipped it otherwise.
        if private_mode == ScreenMode::CURSOR_BLINKING && !mode.contains(ScreenMode::CURSOR_BLINKING_SET) {
            continue;
        }
        if !enabled.is_empty() {
            enabled.push(b',');
        }
        append_decimal(&mut enabled, number);
    }
    // No mode set is still a value: C returned the empty string, not NULL.
    return Some(literal_value(&enabled));
}
unsafe fn format_cb_pane_active(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .pane()
        .is_null()
    {
        let pane = tree.pane();
        let pane = &*pane;
        let window = pane.window();
        let window = &*window;
        if tree.pane() == window.active() {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_pane_at_left(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .pane()
        .is_null()
    {
        let pane = tree.pane();
        let pane = &*pane;
        if pane.xoff == 0 as i32 {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_pane_at_right(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .pane()
        .is_null()
    {
        let pane = tree.pane();
        let pane = &*pane;
        let window = pane.window();
        let window = &*window;
        if pane.xoff + pane.sx as i32 == window.sx as i32 {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_pane_bottom(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = (*ft).pane();
    if !wp.is_null() {
        return number_value((*wp).yoff + (*wp).sy as i32 - 1 as i32);
    }
    return None;
}
unsafe fn format_cb_pane_dead(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = (*ft).pane();
    if !wp.is_null() {
        if window_pane_fd(wp).is_none()
            && (*wp)
                .flags
                .contains(PaneFlags::STATUSREADY)
        {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_pane_dead_signal(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = (*ft).pane();
    let mut name: *const ::core::ffi::c_char = ptr::null();
    if !wp.is_null() {
        if (*wp).flags.contains(PaneFlags::STATUSREADY)
            // C `WIFSIGNALED`: truncate to i8 so bit 7 of the 7-bit status becomes the sign.
            && (((*wp).status & 0x7f) + 1) as i8
                as i32
                >> 1 as i32
                > 0 as i32
        {
            name = sig2name((*wp).status & 0x7f as i32);
            return Some(copied_value(name));
        }
        return None;
    }
    return None;
}
unsafe fn format_cb_pane_dead_status(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = (*ft).pane();
    if !wp.is_null() {
        if (*wp)
            .flags
            .contains(PaneFlags::STATUSREADY)
            && (*wp).status & 0x7f as i32 == 0 as i32
        {
            return number_value(((*wp).status & 0xff00 as i32) >> 8 as i32);
        }
        return None;
    }
    return None;
}
unsafe fn format_cb_pane_dead_time(mut ft: *mut format_tree) -> Option<i64> {
    let mut wp: *mut window_pane = (*ft).pane();
    if !wp.is_null() {
        if (*wp)
            .flags
            .contains(PaneFlags::STATUSDRAWN)
        {
            return (*wp).dead_time;
        }
        return None;
    }
    return None;
}
unsafe fn format_cb_pane_last_output_time(mut ft: *mut format_tree) -> Option<i64> {
    let mut wp: *mut window_pane = (*ft).pane();
    if !wp.is_null() && (*wp).last_output_time != 0 as i64 {
        return Some((*wp).last_output_time);
    }
    return None;
}
unsafe fn format_cb_pane_output_generation(mut ft: *mut format_tree) -> Option<CString> {
    let mut value: u64 = 0;
    let tree = &*ft;
    if !tree
        .pane()
        .is_null()
    {
        let pane = tree.pane();
        let pane = &*pane;
        value = pane.output_generation as u64;
        return number_value(value);
    }
    return None;
}
unsafe fn format_cb_pane_last_prompt_time(mut ft: *mut format_tree) -> Option<i64> {
    let mut wp: *mut window_pane = (*ft).pane();
    if !wp.is_null() && (*wp).last_prompt_time != 0 as i64 {
        return Some((*wp).last_prompt_time);
    }
    return None;
}
unsafe fn format_cb_pane_command_start_time(mut ft: *mut format_tree) -> Option<i64> {
    let mut wp: *mut window_pane = (*ft).pane();
    if !wp.is_null() && (*wp).cmd_start_time != 0 as i64 {
        return Some((*wp).cmd_start_time);
    }
    return None;
}
unsafe fn format_cb_pane_command_end_time(mut ft: *mut format_tree) -> Option<i64> {
    let mut wp: *mut window_pane = (*ft).pane();
    if !wp.is_null() && (*wp).cmd_end_time != 0 as i64 {
        return Some((*wp).cmd_end_time);
    }
    return None;
}
unsafe fn format_cb_pane_command_running(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = (*ft).pane();
    if !wp.is_null() {
        return number_value(
            (*wp)
                .flags
                .contains(PaneFlags::CMDRUNNING) as i32,
        );
    }
    return None;
}
unsafe fn format_cb_pane_command_duration(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = (*ft).pane();
    let mut end: i64 = 0;
    if wp.is_null() || (*wp).cmd_start_time == 0 as i64 {
        return None;
    }
    if (*wp)
        .flags
        .contains(PaneFlags::CMDRUNNING)
    {
        end = time(ptr::null_mut());
    } else {
        end = (*wp).cmd_end_time;
    }
    if end < (*wp).cmd_start_time {
        end = (*wp).cmd_start_time;
    }
    return number_value((end - (*wp).cmd_start_time) as i64);
}
unsafe fn format_cb_pane_command_status(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = (*ft).pane();
    if !wp.is_null() && (*wp).cmd_status != -1 as i32 {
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
    let tree = &*ft;
    if !tree
        .pane()
        .is_null()
    {
        let pane = tree.pane();
        let pane = &*pane;
        return number_value(pane.sy);
    }
    return None;
}
unsafe fn format_cb_pane_id(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .pane()
        .is_null()
    {
        let pane = tree.pane();
        let pane = &*pane;
        return id_value(
            '%',
            pane.id
                .get(),
        );
    }
    return None;
}
unsafe fn format_cb_pane_index(mut ft: *mut format_tree) -> Option<CString> {
    let mut idx: u32 = 0;
    if !(*ft)
        .pane()
        .is_null()
        && window_pane_index((*ft).pane(), &raw mut idx) == 0 as i32
    {
        return number_value(idx);
    }
    return None;
}
unsafe fn format_cb_pane_input_off(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .pane()
        .is_null()
    {
        let pane = tree.pane();
        let pane = &*pane;
        if pane
            .flags
            .contains(PaneFlags::INPUTOFF)
        {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_pane_unseen_changes(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .pane()
        .is_null()
    {
        let pane = tree.pane();
        let pane = &*pane;
        if pane
            .flags
            .contains(PaneFlags::UNSEENCHANGES)
        {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_pane_key_mode(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .pane()
        .is_null()
    {
        let pane = tree.pane();
        let pane = &*pane;
        if pane
            .screen
            .is_null()
        {
            return None;
        }
        let screen = &*pane.screen;
        match screen.mode & ScreenMode::EXTENDED_KEY_MODES {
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
    let tree = &*ft;
    if !tree
        .pane()
        .is_null()
    {
        let pane = tree.pane();
        let pane = &*pane;
        if tree.pane() == window_pane_last_first(pane.window()) {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_pane_left(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .pane()
        .is_null()
    {
        let pane = tree.pane();
        let pane = &*pane;
        return number_value(pane.xoff);
    }
    return None;
}
unsafe fn format_cb_pane_marked(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .pane()
        .is_null()
    {
        if server_check_marked() != 0 && marked_pane_state().pane() == (*ft).pane() {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_pane_marked_set(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .pane()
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
    let mut wme: *mut window_mode_entry = ptr::null_mut();
    let tree = &*ft;
    if !tree
        .pane()
        .is_null()
    {
        let pane = tree.pane();
        let pane = &*pane;
        wme = pane.current_mode();
        if !wme.is_null() {
            return Some(copied_value(
                (*wme)
                    .mode
                    .name
                    .as_ptr(),
            ));
        }
        return None;
    }
    return None;
}
unsafe fn format_cb_pane_path(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .pane()
        .is_null()
    {
        let pane = tree.pane();
        let pane = &*pane;
        return Some(
            pane.base
                .path
                .clone()
                .unwrap_or_default(),
        );
    }
    return None;
}
unsafe fn format_cb_pane_pid(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .pane()
        .is_null()
        && window_pane_fd(tree.pane()).is_some()
    {
        let pane = tree.pane();
        let pane = &*pane;
        return number_value(pane.pid as i64);
    }
    return None;
}
unsafe fn format_cb_pane_pipe(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .pane()
        .is_null()
    {
        if window_pane_pipe_fd((*ft).pane()).is_some() {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_pane_pipe_pid(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .pane()
        .is_null()
        && window_pane_pipe_fd(tree.pane()).is_some()
    {
        let pane = tree.pane();
        let pane = &*pane;
        return number_value(
            pane.pipe_pid
                .expect("active pipe has a child")
                .as_raw() as i64,
        );
    }
    return None;
}
unsafe fn format_cb_pane_pb_progress(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .pane()
        .is_null()
    {
        let pane = tree.pane();
        let pane = &*pane;
        return number_value(
            pane.base
                .progress_bar
                .progress,
        );
    }
    return None;
}
unsafe fn format_cb_pane_pb_state(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .pane()
        .is_null()
    {
        let pane = tree.pane();
        let pane = &*pane;
        match pane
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
    let mut wp: *mut window_pane = (*ft).pane();
    if !wp.is_null() {
        return number_value((*wp).xoff + (*wp).sx as i32 - 1 as i32);
    }
    return None;
}
unsafe fn format_cb_pane_search_string(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .pane()
        .is_null()
    {
        let pane = tree.pane();
        let pane = &*pane;
        return Some(match &pane.searchstr {
            Some(search) => search.clone(),
            None => CString::default(),
        });
    }
    return None;
}
unsafe fn format_cb_pane_synchronized(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .pane()
        .is_null()
    {
        let pane = tree.pane();
        let pane = &*pane;
        // SAFETY: pane options stay live with the pane during this callback.
        let options = &mut *pane.options;
        if options.number(b"synchronize-panes") != 0 {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_pane_title(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .pane()
        .is_null()
    {
        let pane = tree.pane();
        let pane = &*pane;
        return Some(literal_value(
            &pane
                .base
                .title,
        ));
    }
    return None;
}
unsafe fn format_cb_pane_top(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .pane()
        .is_null()
    {
        let pane = tree.pane();
        let pane = &*pane;
        return number_value(pane.yoff);
    }
    return None;
}
unsafe fn format_cb_pane_tty(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .pane()
        .is_null()
    {
        let pane = tree.pane();
        let pane = &*pane;
        return Some(
            pane.tty
                .clone(),
        );
    }
    return None;
}
unsafe fn format_cb_pane_unzoomed_height(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = (*ft).pane();
    if wp.is_null() {
        return None;
    }
    let pane = &*wp;
    let window_pointer = pane.window();
    let window = &*window_pointer;
    let saved_cell = pane.saved_layout_cell();
    let cell = match saved_cell {
        Some(cell) => cell,
        None => pane.layout_cell()?,
    };
    let mut height = window
        .layout
        .geometry(cell)
        .sy;
    let floating = window
        .layout
        .is_floating(cell);
    let root = match window.saved_layout_root() {
        Some(root) => root,
        None => match window.layout_root() {
            Some(root) => root,
            None => return None,
        },
    };
    let status = if saved_cell == Some(cell) && !floating {
        window_get_pane_status(window_pointer)
    } else {
        window_pane_get_pane_status(wp)
    };
    if !floating
        && window
            .layout
            .add_horizontal_border(root, cell, status)
        && height > 1
    {
        height -= 1;
    }
    number_value(height)
}
unsafe fn format_cb_pane_unzoomed_width(mut ft: *mut format_tree) -> Option<CString> {
    let wp: *mut window_pane = (*ft).pane();
    if wp.is_null() {
        return None;
    }
    let mut sb_w: i32 = 0;
    let mut sb_pad: i32 = 0;
    let pane = &*wp;
    let window = pane.window();
    let window = &*window;
    let saved = pane.saved_layout_cell();
    let cell = match saved {
        Some(cell) => cell,
        None => pane.layout_cell()?,
    };
    let mut sx = window
        .layout
        .geometry(cell)
        .sx;
    if saved.is_some()
        && pane
            .base
            .saved_grid
            .is_none()
        && window.sb == PANE_SCROLLBARS_ALWAYS
        || saved.is_none() && window_pane_scrollbar_reserve(wp) != 0
    {
        sb_w = (*wp)
            .scrollbar_style
            .scrollbar_width();
        sb_pad = (*wp)
            .scrollbar_style
            .scrollbar_pad();
        if sb_w < 1 as i32 {
            sb_w = 1 as i32;
        }
        if sb_pad < 0 as i32 {
            sb_pad = 0 as i32;
        }
        if sx as i32 - sb_w - sb_pad < PANE_MINIMUM {
            sx = PANE_MINIMUM as u32;
        } else {
            sx = sx - (sb_w + sb_pad) as u32;
        }
    }
    return number_value(sx);
}
unsafe fn format_cb_pane_width(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .pane()
        .is_null()
    {
        let pane = tree.pane();
        let pane = &*pane;
        return number_value(pane.sx);
    }
    return None;
}
unsafe fn format_cb_pane_x(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .pane()
        .is_null()
    {
        let pane = tree.pane();
        let pane = &*pane;
        return number_value(pane.xoff);
    }
    return None;
}
unsafe fn format_cb_pane_y(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .pane()
        .is_null()
    {
        let pane = tree.pane();
        let pane = &*pane;
        return number_value(pane.yoff);
    }
    return None;
}
unsafe fn format_cb_pane_z(mut ft: *mut format_tree) -> Option<CString> {
    let mut idx: u32 = 0;
    if !(*ft)
        .pane()
        .is_null()
        && window_pane_zindex((*ft).pane(), &raw mut idx) == 0 as i32
    {
        return number_value(idx);
    }
    return None;
}
unsafe fn format_cb_pane_zoomed_flag(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = (*ft).pane();
    if !wp.is_null() {
        if (*wp)
            .flags
            .contains(PaneFlags::ZOOMED)
        {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_scroll_region_lower(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .pane()
        .is_null()
    {
        let pane = tree.pane();
        let pane = &*pane;
        return number_value(
            pane.base
                .scroll_lower,
        );
    }
    return None;
}
unsafe fn format_cb_scroll_region_upper(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .pane()
        .is_null()
    {
        let pane = tree.pane();
        let pane = &*pane;
        return number_value(
            pane.base
                .scroll_upper,
        );
    }
    return None;
}
unsafe fn format_cb_server_sessions(_ft: *mut format_tree) -> Option<CString> {
    let mut s: *mut session = ptr::null_mut();
    let mut n: u32 = 0 as u32;
    s = sessions_first();
    while !s.is_null() {
        n = n + 1;
        s = sessions_next(s);
    }
    return number_value(n);
}
unsafe fn format_cb_session_active(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if tree
        .session()
        .is_null()
        || tree
            .c
            .is_null()
    {
        return None;
    }
    let client = &*tree.c;
    if client.session == tree.session() {
        return Some(literal_value(b"1"));
    }
    return Some(literal_value(b"0"));
}
unsafe fn format_cb_session_activity_flag(mut ft: *mut format_tree) -> Option<CString> {
    let mut wl: *mut winlink = ptr::null_mut();
    let tree = &*ft;
    if !tree
        .session()
        .is_null()
    {
        let session = tree.session();
        let session = &mut *session;
        wl = winlinks_first(&raw mut session.windows);
        if !wl.is_null() {
            let winlink = tree.winlink();
            let winlink = &*winlink;
            if winlink.flags & WINLINK_ACTIVITY != 0 {
                return Some(literal_value(b"1"));
            }
            return Some(literal_value(b"0"));
        }
    }
    return None;
}
unsafe fn format_cb_session_bell_flag(mut ft: *mut format_tree) -> Option<CString> {
    let mut wl: *mut winlink = ptr::null_mut();
    let tree = &*ft;
    if !tree
        .session()
        .is_null()
    {
        let session = tree.session();
        let session = &mut *session;
        wl = winlinks_first(&raw mut session.windows);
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
    let mut wl: *mut winlink = ptr::null_mut();
    let tree = &*ft;
    if !tree
        .session()
        .is_null()
    {
        let session = tree.session();
        let session = &mut *session;
        wl = winlinks_first(&raw mut session.windows);
        if !wl.is_null() {
            let winlink = tree.winlink();
            let winlink = &*winlink;
            if winlink.flags & WINLINK_SILENCE != 0 {
                return Some(literal_value(b"1"));
            }
            return Some(literal_value(b"0"));
        }
    }
    return None;
}
unsafe fn format_cb_session_attached(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .session()
        .is_null()
    {
        let session = tree.session();
        let session = &*session;
        return number_value(session.attached);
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
    let mut sg: *mut session_group = ptr::null_mut();
    if !(*ft)
        .session()
        .is_null()
        && {
            sg = session_group_contains((*ft).session());
            !sg.is_null()
        }
    {
        return Some(copied_value(
            (*sg)
                .name
                .as_ptr(),
        ));
    }
    return None;
}
unsafe fn format_cb_session_group_attached(mut ft: *mut format_tree) -> Option<CString> {
    let mut sg: *mut session_group = ptr::null_mut();
    if !(*ft)
        .session()
        .is_null()
        && {
            sg = session_group_contains((*ft).session());
            !sg.is_null()
        }
    {
        return number_value(session_group_attached_count(sg));
    }
    return None;
}
unsafe fn format_cb_session_group_many_attached(mut ft: *mut format_tree) -> Option<CString> {
    let mut sg: *mut session_group = ptr::null_mut();
    if !(*ft)
        .session()
        .is_null()
        && {
            sg = session_group_contains((*ft).session());
            !sg.is_null()
        }
    {
        if session_group_attached_count(sg) > 1 as u32 {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_session_group_size(mut ft: *mut format_tree) -> Option<CString> {
    let mut sg: *mut session_group = ptr::null_mut();
    if !(*ft)
        .session()
        .is_null()
        && {
            sg = session_group_contains((*ft).session());
            !sg.is_null()
        }
    {
        return number_value(session_group_count(sg));
    }
    return None;
}
unsafe fn format_cb_session_grouped(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .session()
        .is_null()
    {
        if !session_group_contains((*ft).session()).is_null() {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_session_id(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .session()
        .is_null()
    {
        let session = tree.session();
        let session = &*session;
        return id_value(
            '$',
            session
                .id
                .get(),
        );
    }
    return None;
}
unsafe fn format_cb_session_many_attached(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .session()
        .is_null()
    {
        let session = tree.session();
        let session = &*session;
        if session.attached > 1 as u32 {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_session_marked(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .session()
        .is_null()
    {
        if server_check_marked() != 0 && marked_pane_state().session() == (*ft).session() {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_session_name(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .session()
        .is_null()
    {
        let session = tree.session();
        let session = &*session;
        return Some(
            session
                .name
                .clone(),
        );
    }
    return None;
}
unsafe fn format_cb_session_path(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .session()
        .is_null()
    {
        let session = tree.session();
        let session = &*session;
        return session
            .cwd
            .clone();
    }
    return None;
}
unsafe fn format_cb_session_windows(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .session()
        .is_null()
    {
        let session = tree.session();
        let session = &mut *session;
        return number_value(winlink_count(&raw mut session.windows));
    }
    return None;
}
unsafe fn format_cb_socket_path(_ft: *mut format_tree) -> Option<CString> {
    return Some(copied_value(socket_path));
}
unsafe fn format_cb_version(_ft: *mut format_tree) -> Option<CString> {
    return Some(copied_value(getversion()));
}
fn format_cb_sixel_support(_ft: *mut format_tree) -> Option<CString> {
    return Some(literal_value(b"0"));
}
unsafe fn format_cb_active_window_index(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .session()
        .is_null()
    {
        let session = tree.session();
        let session = &*session;
        let current_winlink = session.current();
        let current_winlink = &*current_winlink;
        return number_value(current_winlink.idx);
    }
    return None;
}
unsafe fn format_cb_last_window_index(mut ft: *mut format_tree) -> Option<CString> {
    let mut wl: *mut winlink = ptr::null_mut();
    let tree = &*ft;
    if !tree
        .session()
        .is_null()
    {
        let session = tree.session();
        let session = &mut *session;
        wl = winlinks_last(&raw mut session.windows);
        return number_value((*wl).idx);
    }
    return None;
}
unsafe fn format_cb_window_active(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .winlink()
        .is_null()
    {
        let winlink = tree.winlink();
        let winlink = &*winlink;
        let session = winlink.session();
        let session = &*session;
        if tree.winlink() == session.current() {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_window_activity_flag(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .winlink()
        .is_null()
    {
        let winlink = tree.winlink();
        let winlink = &*winlink;
        if winlink.flags & WINLINK_ACTIVITY != 0 {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_window_bell_flag(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .winlink()
        .is_null()
    {
        let winlink = tree.winlink();
        let winlink = &*winlink;
        if winlink.flags & WINLINK_BELL != 0 {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_window_bigger(mut ft: *mut format_tree) -> Option<CString> {
    let mut ox: u32 = 0;
    let mut oy: u32 = 0;
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    let tree = &*ft;
    if !tree
        .c
        .is_null()
    {
        let client = &mut *tree.c;
        if tty_window_offset(&raw mut client.tty, &raw mut ox, &raw mut oy, &raw mut sx, &raw mut sy) {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_window_cell_height(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .window()
        .is_null()
    {
        let window = tree.window();
        let window = &*window;
        return number_value(window.ypixel);
    }
    return None;
}
unsafe fn format_cb_window_cell_width(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .window()
        .is_null()
    {
        let window = tree.window();
        let window = &*window;
        return number_value(window.xpixel);
    }
    return None;
}
unsafe fn format_cb_window_end_flag(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .winlink()
        .is_null()
    {
        let winlink = tree.winlink();
        let winlink = &*winlink;
        let session = winlink.session();
        let session = &mut *session;
        if tree.winlink() == winlinks_last(&raw mut session.windows) {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_window_flags(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .winlink()
        .is_null()
    {
        return Some(copied_value(window_printable_flags((*ft).winlink(), 1 as i32)));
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
    let tree = &*ft;
    if !tree
        .window()
        .is_null()
    {
        let window = tree.window();
        let window = &*window;
        return number_value(window.sy);
    }
    return None;
}
unsafe fn format_cb_window_manual_height(mut ft: *mut format_tree) -> Option<CString> {
    let mut w: *mut window = (*ft).window();
    if w.is_null() {
        return None;
    }
    let window = &*w;
    // SAFETY: window options stay live with the window during this callback.
    let options = &mut *window.options;
    if options.number(b"window-size") != WINDOW_SIZE_MANUAL as i64 {
        return Some(literal_value(b""));
    }
    return Some(composed_value(|value| write!(value, "{}", window.manual_sy)));
}
unsafe fn format_cb_window_id(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .window()
        .is_null()
    {
        let window = tree.window();
        let window = &*window;
        return id_value(
            '@',
            window
                .id
                .get(),
        );
    }
    return None;
}
unsafe fn format_cb_window_index(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .winlink()
        .is_null()
    {
        let winlink = tree.winlink();
        let winlink = &*winlink;
        return number_value(winlink.idx);
    }
    return None;
}
unsafe fn format_cb_window_last_flag(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .winlink()
        .is_null()
    {
        let winlink = tree.winlink();
        let winlink = &*winlink;
        let session = winlink.session();
        let session = &*session;
        if tree.winlink() == session.last_link() {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_window_linked(mut ft: *mut format_tree) -> Option<CString> {
    let mut wl: *mut winlink = ptr::null_mut();
    let mut s: *mut session = ptr::null_mut();
    let mut found: i32 = 0 as i32;
    let tree = &*ft;
    if !tree
        .winlink()
        .is_null()
    {
        let target_winlink = tree.winlink();
        let target_winlink = &*target_winlink;
        let target_window = target_winlink.window();
        s = sessions_first();
        while !s.is_null() {
            wl = winlinks_first(&raw mut (*s).windows);
            while !wl.is_null() {
                let winlink = &*wl;
                if winlink.window() == target_window {
                    if found != 0 {
                        return Some(literal_value(b"1"));
                    }
                    found = 1 as i32;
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
    let mut w: *mut window = ptr::null_mut();
    let mut sg: *mut session_group = ptr::null_mut();
    let mut s: *mut session = ptr::null_mut();
    let mut n: u32 = 0 as u32;
    let tree = &*ft;
    if tree
        .winlink()
        .is_null()
    {
        return None;
    }
    let winlink = tree.winlink();
    let winlink = &*winlink;
    let session = winlink.session();
    let session = &*session;
    w = winlink.window();
    sg = session_groups_first(
        session
            .model
            .expect("registered session must have a model"),
    );
    while !sg.is_null() {
        s = crate::mux::session::session_group_member(sg, 0);
        if !winlink_find_by_window(&raw mut (*s).windows, w).is_null() {
            n = n + 1;
        }
        sg = session_groups_next(sg);
    }
    s = sessions_first();
    while !s.is_null() {
        if session_group_contains(s).is_null() {
            if !winlink_find_by_window(&raw mut (*s).windows, w).is_null() {
                n = n + 1;
            }
        }
        s = sessions_next(s);
    }
    return number_value(n);
}
unsafe fn format_cb_window_marked_flag(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .winlink()
        .is_null()
    {
        if server_check_marked() != 0 && marked_pane_state().winlink() == (*ft).winlink() {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_window_modal_pane(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if tree
        .window()
        .is_null()
    {
        return None;
    }
    let window = tree.window();
    let window = &*window;
    let modal_pane = window.modal();
    if !modal_pane.is_null() {
        let pane = &*modal_pane;
        return id_value(
            '%',
            pane.id
                .get(),
        );
    }
    return None;
}
unsafe fn format_cb_window_name(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .window()
        .is_null()
    {
        let window = tree.window();
        let window = &*window;
        return Some(copied_value(window.name));
    }
    return None;
}
unsafe fn format_cb_window_offset_x(mut ft: *mut format_tree) -> Option<CString> {
    let mut ox: u32 = 0;
    let mut oy: u32 = 0;
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    let tree = &*ft;
    if !tree
        .c
        .is_null()
    {
        let client = &mut *tree.c;
        if tty_window_offset(&raw mut client.tty, &raw mut ox, &raw mut oy, &raw mut sx, &raw mut sy) {
            return number_value(ox);
        }
        return None;
    }
    return None;
}
unsafe fn format_cb_window_offset_y(mut ft: *mut format_tree) -> Option<CString> {
    let mut ox: u32 = 0;
    let mut oy: u32 = 0;
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    let tree = &*ft;
    if !tree
        .c
        .is_null()
    {
        let client = &mut *tree.c;
        if tty_window_offset(&raw mut client.tty, &raw mut ox, &raw mut oy, &raw mut sx, &raw mut sy) {
            return number_value(oy);
        }
        return None;
    }
    return None;
}
unsafe fn format_cb_window_panes(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .window()
        .is_null()
    {
        return number_value(window_count_panes((*ft).window(), 1 as i32));
    }
    return None;
}
unsafe fn format_cb_window_raw_flags(mut ft: *mut format_tree) -> Option<CString> {
    if !(*ft)
        .winlink()
        .is_null()
    {
        return Some(copied_value(window_printable_flags((*ft).winlink(), 0 as i32)));
    }
    return None;
}
unsafe fn format_cb_window_silence_flag(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .winlink()
        .is_null()
    {
        let winlink = tree.winlink();
        let winlink = &*winlink;
        if winlink.flags & WINLINK_SILENCE != 0 {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_window_start_flag(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .winlink()
        .is_null()
    {
        let winlink = tree.winlink();
        let winlink = &*winlink;
        let session = winlink.session();
        let session = &mut *session;
        if tree.winlink() == winlinks_first(&raw mut session.windows) {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_window_width(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .window()
        .is_null()
    {
        let window = tree.window();
        let window = &*window;
        return number_value(window.sx);
    }
    return None;
}
unsafe fn format_cb_window_manual_width(mut ft: *mut format_tree) -> Option<CString> {
    let mut w: *mut window = (*ft).window();
    if w.is_null() {
        return None;
    }
    let window = &*w;
    // SAFETY: window options stay live with the window during this callback.
    let options = &mut *window.options;
    if options.number(b"window-size") != WINDOW_SIZE_MANUAL as i64 {
        return Some(literal_value(b""));
    }
    return Some(composed_value(|value| write!(value, "{}", window.manual_sx)));
}
unsafe fn format_cb_window_zoomed_flag(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .window()
        .is_null()
    {
        let window = tree.window();
        let window = &*window;
        if window.flags & WINDOW_ZOOMED != 0 {
            return Some(literal_value(b"1"));
        }
        return Some(literal_value(b"0"));
    }
    return None;
}
unsafe fn format_cb_wrap_flag(mut ft: *mut format_tree) -> Option<CString> {
    let tree = &*ft;
    if !tree
        .pane()
        .is_null()
    {
        let pane = tree.pane();
        let pane = &*pane;
        if pane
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
unsafe fn format_cb_buffer_created(mut ft: *mut format_tree) -> Option<i64> {
    if !(*ft)
        .pb
        .is_null()
    {
        return Some(paste_buffer_created((*ft).pb));
    }
    return None;
}
unsafe fn format_cb_client_activity(mut ft: *mut format_tree) -> Option<i64> {
    let tree = &*ft;
    if !tree
        .c
        .is_null()
    {
        let client = &*tree.c;
        return Some(
            client
                .activity_time
                .tv_sec as i64,
        );
    }
    return None;
}
unsafe fn format_cb_client_created(mut ft: *mut format_tree) -> Option<i64> {
    let tree = &*ft;
    if !tree
        .c
        .is_null()
    {
        let client = &*tree.c;
        return Some(
            client
                .creation_time
                .tv_sec as i64,
        );
    }
    return None;
}
unsafe fn format_cb_session_activity(mut ft: *mut format_tree) -> Option<i64> {
    let tree = &*ft;
    if !tree
        .session()
        .is_null()
    {
        let session = tree.session();
        let session = &*session;
        return Some(
            session
                .activity_time
                .tv_sec as i64,
        );
    }
    return None;
}
unsafe fn format_cb_session_created(mut ft: *mut format_tree) -> Option<i64> {
    let tree = &*ft;
    if !tree
        .session()
        .is_null()
    {
        let session = tree.session();
        let session = &*session;
        return Some(
            session
                .creation_time
                .tv_sec as i64,
        );
    }
    return None;
}
unsafe fn format_cb_session_last_attached(mut ft: *mut format_tree) -> Option<i64> {
    let tree = &*ft;
    if !tree
        .session()
        .is_null()
    {
        let session = tree.session();
        let session = &*session;
        return Some(
            session
                .last_attached_time
                .tv_sec as i64,
        );
    }
    return None;
}
unsafe fn format_cb_start_time(_ft: *mut format_tree) -> Option<i64> {
    return Some(start_time.tv_sec as i64);
}
unsafe fn format_cb_window_activity(mut ft: *mut format_tree) -> Option<i64> {
    let tree = &*ft;
    if !tree
        .window()
        .is_null()
    {
        let window = tree.window();
        let window = &*window;
        return Some(
            window
                .activity_time
                .tv_sec as i64,
        );
    }
    return None;
}
unsafe fn format_cb_buffer_mode_format(_ft: *mut format_tree) -> Option<CString> {
    return Some(copied_value(window_buffer_mode.default_format_ptr()));
}
unsafe fn format_cb_client_mode_format(_ft: *mut format_tree) -> Option<CString> {
    return Some(copied_value(window_client_mode.default_format_ptr()));
}
unsafe fn format_cb_tree_mode_format(_ft: *mut format_tree) -> Option<CString> {
    return Some(copied_value(window_tree_mode.default_format_ptr()));
}
unsafe fn format_cb_uid(_ft: *mut format_tree) -> Option<CString> {
    return number_value(getuid() as i64);
}
unsafe fn format_cb_user(_ft: *mut format_tree) -> Option<CString> {
    static CACHED: OnceLock<CString> = OnceLock::new();
    if let Some(value) = CACHED.get() {
        return Some(value.clone());
    }
    let pw = getpwuid(getuid());
    if pw.is_null() {
        return None;
    }
    let value = copied_value((*pw).pw_name);
    let _ = CACHED.set(value.clone());
    Some(value)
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

impl BuiltinCallback {
    fn produce(self, tree: *mut format_tree) -> Option<CString> {
        // SAFETY: callbacks are crate-owned and may read this live tree, but
        // callers hold no entry borrow while invoking them.
        unsafe {
            match self {
                Self::String(callback) => callback(tree),
                Self::Time(callback) => callback(tree).map(seconds_value),
            }
        }
    }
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
impl format_tree {
    /// Copies resolved caller-added values without evaluating other producers.
    pub(crate) fn merge(&mut self, from: &format_tree) {
        for entry in &from.entries {
            if let Some(value) = entry
                .value
                .as_ref()
            {
                self.add_owned(
                    entry
                        .key
                        .as_bytes(),
                    BString::from(value.as_bytes()),
                );
            }
        }
    }

    /// Visits builtins followed by caller-added entries in raw byte order.
    pub(crate) fn each(&mut self, mut visit: impl FnMut(&BStr, Option<&BStr>)) {
        let tree = ptr::from_mut(&mut *self);
        for entry in &FORMAT_TABLE {
            let produced = entry
                .callback
                .produce(tree);
            if let Some(value) = produced {
                visit(
                    BStr::new(
                        entry
                            .key
                            .to_bytes(),
                    ),
                    Some(BStr::new(value.as_bytes())),
                );
            }
        }

        let mut at = 0;
        while at
            < self
                .entries
                .len()
        {
            let time = self.entries[at].time;
            if time != 0 {
                let value = seconds_value(time);
                visit(
                    BStr::new(
                        self.entries[at]
                            .key
                            .as_bytes(),
                    ),
                    Some(BStr::new(value.as_bytes())),
                );
            } else {
                self.resolve_entry(at);
                let entry = &self.entries[at];
                let value = entry
                    .value
                    .as_ref()
                    .map(|value| BStr::new(value.as_bytes()));
                visit(
                    BStr::new(
                        entry
                            .key
                            .as_bytes(),
                    ),
                    value,
                );
            }
            at += 1;
        }
    }
}

pub unsafe fn format_merge(ft: *mut format_tree, from: *mut format_tree) {
    (&mut *ft).merge(&*from);
}
pub unsafe fn format_get_pane(mut ft: *mut format_tree) -> *mut window_pane {
    return (*ft).pane();
}
unsafe fn format_create_add_item(mut ft: *mut format_tree, mut item: *mut cmdq_item) {
    let mut event: *mut key_event = cmdq_get_event(item);
    let mut m: *mut MouseEvent = &raw mut (*event).m;
    cmdq_merge_formats(item, ft);
    (*ft).m = *m;
}
unsafe fn format_create_with_context(
    context: FormatContext,
    c: *mut client,
    item: *mut cmdq_item,
    tag: i32,
    flags: i32,
) -> *mut format_tree {
    let flags = if matches!(context, FormatContext::NoJobs) {
        flags | FORMAT_NOJOBS
    } else {
        flags
    };
    let mut owner = Box::new(format_tree {
        context,
        r#type: format_type::FORMAT_TYPE_UNKNOWN,
        c: ptr::null_mut(),
        model: None,
        session: None,
        winlink: None,
        window: None,
        pane: None,
        pb: ptr::null_mut(),
        item,
        client: ptr::null_mut(),
        flags,
        tag: tag as u32,
        m: mem::zeroed(),
        entries: Vec::new(),
    });
    let ft = (&mut *owner) as *mut format_tree;
    if !c.is_null() {
        (*ft).client = c;
        let tree = &*ft;
        let client = &mut *tree.client;
        client.references += 1;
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
    tag: i32,
    flags: i32,
) -> *mut format_tree {
    format_create_with_context(FormatContext::Jobs(core), c, item, tag, flags)
}

pub unsafe fn format_create_no_jobs(
    c: *mut client,
    item: *mut cmdq_item,
    tag: i32,
    flags: i32,
) -> *mut format_tree {
    format_create_with_context(FormatContext::NoJobs, c, item, tag, flags)
}

unsafe fn format_create_child(
    parent: *mut format_tree,
    c: *mut client,
    item: *mut cmdq_item,
    tag: i32,
    flags: i32,
) -> *mut format_tree {
    format_create_with_context((*parent).context, c, item, tag, flags)
}
pub unsafe fn format_free(mut ft: *mut format_tree) {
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
pub unsafe fn format_log_debug(ft: *mut format_tree, prefix: *const ::core::ffi::c_char) {
    if log_get_level() == 0 as i32 {
        return;
    }
    let prefix = copied_value(prefix);
    (&mut *ft).each(|key, value| {
        let value = value.map_or(b"(null)".as_slice(), AsRef::as_ref);
        crate::log_debug!("{}: {}={}", LogBytes(prefix.as_bytes()), LogBytes(key.as_ref()), LogBytes(value),);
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
    (&mut *ft).each(|key, value| {
        let key = literal_value(key.as_ref());
        let value = value.map(|value| literal_value(value.as_ref()));
        visit(&key, value.as_deref());
    });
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
    (&mut *ft).add(CStr::from_ptr(key).to_bytes(), build);
}

/// Installs a key with a value the caller already owns.
pub(crate) unsafe fn format_add_owned(ft: *mut format_tree, key: *const ::core::ffi::c_char, value: CString) {
    let key = copied_value(key);
    (&mut *ft).add_owned(key.as_bytes(), BString::from(value.into_bytes()));
}
/// Installs a key holding a timestamp, formatted only when something reads it.
pub(crate) unsafe fn format_add_time(ft: *mut format_tree, key: *const ::core::ffi::c_char, seconds: i64) {
    // A zero second count is kept as it arrives; C never read it as "no
    // timestamp" at this point either, and normalising it here would change
    // which branch every later read takes.
    let key = copied_value(key);
    (&mut *ft).add_time(key.as_bytes(), seconds);
}
/// Installs a key whose value is only computed if something reads it.
pub unsafe fn format_add_cb(ft: *mut format_tree, key: *const ::core::ffi::c_char, cb: StringCallback) {
    let key = copied_value(key);
    (&mut *ft).add_cb(key.as_bytes(), cb);
}
fn quote_shell(value: &[u8]) -> BString {
    const SPECIAL: &[u8] = b"|&;<>(){}$`\\\"'*?[# =%\n\t";

    let mut quoted = Vec::with_capacity(value.len() * 2);
    for &byte in value {
        if SPECIAL.contains(&byte) {
            quoted.push(b'\\');
        }
        quoted.push(byte);
    }
    quoted.into()
}

fn quote_shell_single(value: &[u8]) -> BString {
    let mut quoted = Vec::with_capacity(value.len() * 4 + 2);
    quoted.push(b'\'');
    for &byte in value {
        if byte == b'\'' {
            quoted.extend_from_slice(br"'\''");
        } else {
            quoted.push(byte);
        }
    }
    quoted.push(b'\'');
    quoted.into()
}

fn quote_style(value: &[u8]) -> BString {
    let mut quoted = Vec::with_capacity(value.len() * 2);
    for &byte in value {
        if byte == b'#' {
            quoted.push(b'#');
        }
        quoted.push(byte);
    }
    quoted.into()
}

unsafe fn owned_format_input(value: *const ::core::ffi::c_char) -> CString {
    if value.is_null() {
        literal_value(b"")
    } else {
        copied_value(value)
    }
}

pub unsafe fn format_pretty_time(mut t: i64, mut seconds: i32) -> *mut ::core::ffi::c_char {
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
        tm_zone: ptr::null(),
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
        tm_zone: ptr::null(),
    };
    let mut now: i64 = 0;
    let mut age: i64 = 0;
    let mut s: [::core::ffi::c_char; 9] = [0; 9];
    time(&raw mut now);
    if now < t {
        now = t;
    }
    age = now - t;
    localtime_r(&raw mut now, &raw mut now_tm);
    localtime_r(&raw mut t, &raw mut tm);
    if age < (24 as i32 * 3600 as i32) as i64 {
        if seconds != 0 {
            strftime(
                &raw mut s as *mut ::core::ffi::c_char,
                size_of::<[::core::ffi::c_char; 9]>(),
                b"%H:%M:%S\0".as_ptr() as *const ::core::ffi::c_char,
                &raw mut tm as *const tm,
            );
        } else {
            strftime(
                &raw mut s as *mut ::core::ffi::c_char,
                size_of::<[::core::ffi::c_char; 9]>(),
                b"%H:%M\0".as_ptr() as *const ::core::ffi::c_char,
                &raw mut tm as *const tm,
            );
        }
        return xstrdup(&raw mut s as *mut ::core::ffi::c_char);
    }
    if tm.tm_year == now_tm.tm_year && tm.tm_mon == now_tm.tm_mon
        || age < (28 as i32 * 24 as i32 * 3600 as i32) as i64
    {
        strftime(
            &raw mut s as *mut ::core::ffi::c_char,
            size_of::<[::core::ffi::c_char; 9]>(),
            b"%a%d\0".as_ptr() as *const ::core::ffi::c_char,
            &raw mut tm as *const tm,
        );
        return xstrdup(&raw mut s as *mut ::core::ffi::c_char);
    }
    if tm.tm_year == now_tm.tm_year && tm.tm_mon < now_tm.tm_mon
        || tm.tm_year == now_tm.tm_year - 1 as i32 && tm.tm_mon > now_tm.tm_mon
    {
        strftime(
            &raw mut s as *mut ::core::ffi::c_char,
            size_of::<[::core::ffi::c_char; 9]>(),
            b"%d%b\0".as_ptr() as *const ::core::ffi::c_char,
            &raw mut tm as *const tm,
        );
        return xstrdup(&raw mut s as *mut ::core::ffi::c_char);
    }
    strftime(
        &raw mut s as *mut ::core::ffi::c_char,
        size_of::<[::core::ffi::c_char; 9]>(),
        b"%h%y\0".as_ptr() as *const ::core::ffi::c_char,
        &raw mut tm as *const tm,
    );
    return xstrdup(&raw mut s as *mut ::core::ffi::c_char);
}
unsafe fn format_relative_time(mut t: i64) -> *mut ::core::ffi::c_char {
    let mut now: i64 = 0;
    let mut age: i64 = 0;
    let mut d: u32 = 0;
    let mut h: u32 = 0;
    let mut m: u32 = 0;
    let mut s: u32 = 0;
    let mut out: [::core::ffi::c_char; 32] = [0; 32];
    time(&raw mut now);
    if t > now {
        return ptr::null_mut();
    }
    if t == now {
        return xstrdup(b"0s\0".as_ptr() as *const ::core::ffi::c_char);
    }
    age = now - t;
    d = (age / 86400 as i64) as u32;
    h = (age % 86400 as i64 / 3600 as i64) as u32;
    m = (age % 3600 as i64 / 60 as i64) as u32;
    s = (age % 60 as i64) as u32;
    if d != 0 as u32 {
        if h != 0 as u32 {
            xsnprintf(
                &raw mut out as *mut ::core::ffi::c_char,
                size_of::<[::core::ffi::c_char; 32]>(),
                b"%ud%uh\0".as_ptr() as *const ::core::ffi::c_char,
                d,
                h,
            );
        } else {
            xsnprintf(
                &raw mut out as *mut ::core::ffi::c_char,
                size_of::<[::core::ffi::c_char; 32]>(),
                b"%ud\0".as_ptr() as *const ::core::ffi::c_char,
                d,
            );
        }
    } else if h != 0 as u32 {
        if m != 0 as u32 {
            xsnprintf(
                &raw mut out as *mut ::core::ffi::c_char,
                size_of::<[::core::ffi::c_char; 32]>(),
                b"%uh%um\0".as_ptr() as *const ::core::ffi::c_char,
                h,
                m,
            );
        } else {
            xsnprintf(
                &raw mut out as *mut ::core::ffi::c_char,
                size_of::<[::core::ffi::c_char; 32]>(),
                b"%uh\0".as_ptr() as *const ::core::ffi::c_char,
                h,
            );
        }
    } else if m != 0 as u32 {
        if s != 0 as u32 {
            xsnprintf(
                &raw mut out as *mut ::core::ffi::c_char,
                size_of::<[::core::ffi::c_char; 32]>(),
                b"%um%us\0".as_ptr() as *const ::core::ffi::c_char,
                m,
                s,
            );
        } else {
            xsnprintf(
                &raw mut out as *mut ::core::ffi::c_char,
                size_of::<[::core::ffi::c_char; 32]>(),
                b"%um\0".as_ptr() as *const ::core::ffi::c_char,
                m,
            );
        }
    } else {
        xsnprintf(
            &raw mut out as *mut ::core::ffi::c_char,
            size_of::<[::core::ffi::c_char; 32]>(),
            b"%us\0".as_ptr() as *const ::core::ffi::c_char,
            s,
        );
    }
    return xstrdup(&raw mut out as *mut ::core::ffi::c_char);
}
unsafe fn format_time_difference(mut t: i64) -> *mut ::core::ffi::c_char {
    let mut now: i64 = time(ptr::null_mut());
    let mut out: *mut ::core::ffi::c_char = ptr::null_mut();
    xasprintf(&raw mut out, b"%ld\0".as_ptr() as *const ::core::ffi::c_char, now - t);
    return out;
}
unsafe fn format_find(
    mut ft: *mut format_tree,
    mut key: *const ::core::ffi::c_char,
    mut modifiers: u64,
    mut time_format: *const ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let mut found: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut saved: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut s: [::core::ffi::c_char; 512] = [0; 512];
    let mut t: i64 = 0 as i64;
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
        tm_zone: ptr::null(),
    };
    let key_value = owned_format_input(key);
    let key_bytes = key_value.as_bytes();
    let mut option = options_parse_get(global_options, key, false);
    if option.is_none() {
        let tree = &*ft;
        if !tree
            .pane()
            .is_null()
        {
            let pane = tree.pane();
            let pane = &*pane;
            option = options_parse_get(pane.options, key, false);
        }
    }
    if option.is_none() {
        let tree = &*ft;
        if !tree
            .window()
            .is_null()
        {
            let window = tree.window();
            let window = &*window;
            option = options_parse_get(window.options, key, false);
        }
    }
    if option.is_none() {
        option = options_parse_get(global_w_options, key, false);
    }
    if option.is_none() {
        let tree = &*ft;
        if !tree
            .session()
            .is_null()
        {
            let session = tree.session();
            let session = &*session;
            option = options_parse_get(session.options, key, false);
        }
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
                .map_or(ptr::null(), CStr::as_ptr);
            let value = options_to_string(o, array_key, 1 as i32);
            found = xstrdup(value.as_ptr());
        } else {
            let builtin = format_table_get(key_bytes);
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
                        found = callback(ft).map_or(ptr::null_mut(), |value| xstrdup(value.as_ptr()));
                    }
                }
            } else {
                let tree = &mut *ft;
                if format_entry_position(&tree.entries, key_bytes).is_ok() {
                    found = match tree.get(key_bytes) {
                        Some(value) => format_bytes(&value),
                        None => ptr::null_mut(),
                    };
                } else {
                    if !modifiers & FORMAT_TIMESTRING as u64 != 0 {
                        let mut envent = None;
                        let tree = &mut *ft;
                        if !tree
                            .session()
                            .is_null()
                        {
                            let session = tree.session();
                            let session = &mut *session;
                            envent = session
                                .environ
                                .as_ref()
                                .find_bytes(key_bytes);
                        }
                        if envent.is_none() {
                            envent = (&*global_environ).find_bytes(key_bytes);
                        }
                        if let Some(envent) = envent {
                            if let Some(value) = envent.value_bytes() {
                                found = format_bytes(&value);
                                break '_found;
                            }
                        }
                    }
                    return ptr::null_mut();
                }
            }
        }
    }
    if modifiers & FORMAT_TIMESTRING as u64 != 0 {
        if t == 0 as i64 && !found.is_null() {
            let found_value = owned_format_input(found);
            t = match strtonum_bytes(found_value.as_bytes(), 0, INT64_MAX) {
                Ok(seconds) => seconds,
                Err(_) => 0,
            };
            free(found as *mut ::core::ffi::c_void);
        }
        if t == 0 as i64 {
            return ptr::null_mut();
        }
        if modifiers & FORMAT_RELATIVE as u64 != 0 {
            found = format_relative_time(t);
        } else if modifiers as u64 & FORMAT_DIFFERENCE != 0 {
            found = format_time_difference(t);
        } else if modifiers & FORMAT_PRETTY as u64 != 0 {
            found = format_pretty_time(t, 0 as i32);
        } else {
            if !time_format.is_null() {
                localtime_r(&raw mut t, &raw mut tm);
                format_strftime(
                    &raw mut s as *mut ::core::ffi::c_char,
                    size_of::<[::core::ffi::c_char; 512]>(),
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
    if t != 0 as i64 {
        xasprintf(&raw mut found, b"%lld\0".as_ptr() as *const ::core::ffi::c_char, t as i64);
    } else if found.is_null() {
        return ptr::null_mut();
    }
    if modifiers & FORMAT_BASENAME as u64 != 0 {
        saved = found;
        found = xstrdup(__xpg_basename(saved));
        free(saved as *mut ::core::ffi::c_void);
    }
    if modifiers & FORMAT_DIRNAME as u64 != 0 {
        saved = found;
        found = xstrdup(dirname(saved));
        free(saved as *mut ::core::ffi::c_void);
    }
    if modifiers & FORMAT_QUOTE_SHELL as u64 != 0 {
        saved = found;
        let saved_value = owned_format_input(saved);
        let quoted = quote_shell(saved_value.as_bytes());
        found = format_bytes(&quoted);
        free(saved as *mut ::core::ffi::c_void);
    }
    if modifiers & FORMAT_QUOTE_SHELL_SQ as u64 != 0 {
        saved = found;
        let saved_value = owned_format_input(saved);
        let quoted = quote_shell_single(saved_value.as_bytes());
        found = format_bytes(&quoted);
        free(saved as *mut ::core::ffi::c_void);
    }
    if modifiers & FORMAT_QUOTE_STYLE as u64 != 0 {
        saved = found;
        let saved_value = owned_format_input(saved);
        let quoted = quote_style(saved_value.as_bytes());
        found = format_bytes(&quoted);
        free(saved as *mut ::core::ffi::c_void);
    }
    if modifiers & FORMAT_QUOTE_ARGUMENTS as u64 != 0 {
        saved = found;
        found = args_escape(saved);
        free(saved as *mut ::core::ffi::c_void);
    }
    return found;
}
fn format_check_time(state: &mut format_expand_state, check: Option<&mut u32>) -> bool {
    if let Some(check) = check {
        *check += 1;
        if *check % FORMAT_TIME_LOOP_CHECK as u32 != 0 {
            return true;
        }
    }
    let now = get_timer();
    if now - state.start_time < FORMAT_TIME_LIMIT as u64 {
        return true;
    }
    let elapsed = now - state.start_time;
    // SAFETY: the expansion state carries its live tree for this synchronous log.
    unsafe {
        format_log(ptr::from_mut(state), c"format_check_time".as_ptr(), |message| {
            write!(message, "reached time limit ({elapsed})")
        });
    }
    false
}

fn expand_bytes(state: &mut format_expand_state, input: &[u8]) -> BString {
    // SAFETY: the state and its tree remain live for the synchronous expansion.
    unsafe { format_expand1_bytes(ptr::from_mut(state), input) }
}

fn format_unescape_bytes(state: &mut format_expand_state, input: &[u8]) -> BString {
    let mut output = Vec::with_capacity(input.len());
    let mut brackets = 0;
    let mut offset = 0;
    let mut check = 0;
    while offset < input.len() {
        if !format_check_time(state, Some(&mut check)) {
            return BString::default();
        }
        if input[offset..].starts_with(b"#{") {
            brackets += 1;
        }
        if brackets == 0
            && input[offset] == b'#'
            && input
                .get(offset + 1)
                .is_some_and(|byte| b",#{}:".contains(byte))
        {
            offset += 1;
            output.push(input[offset]);
        } else {
            if input[offset] == b'}' {
                brackets -= 1;
            }
            output.push(input[offset]);
        }
        offset += 1;
    }
    output.into()
}
fn format_strip_bytes(state: &mut format_expand_state, input: &[u8]) -> BString {
    let mut output = Vec::with_capacity(input.len());
    let mut brackets = 0;
    let mut offset = 0;
    let mut check = 0;
    while offset < input.len() {
        if !format_check_time(state, Some(&mut check)) {
            return BString::default();
        }
        if input[offset..].starts_with(b"#{") {
            brackets += 1;
        }
        if input[offset] == b'#'
            && input
                .get(offset + 1)
                .is_some_and(|byte| b",#{}:".contains(byte))
        {
            if brackets != 0 {
                output.push(input[offset]);
            }
        } else {
            if input[offset] == b'}' {
                brackets -= 1;
            }
            output.push(input[offset]);
        }
        offset += 1;
    }
    output.into()
}
fn format_skip_bytes(
    mut state: Option<&mut format_expand_state>,
    input: &[u8],
    mut offset: usize,
    end: &[u8],
) -> Option<usize> {
    let mut brackets = 0;
    let mut check = 0;
    while offset < input.len() {
        if let Some(state) = state.as_deref_mut()
            && !format_check_time(state, Some(&mut check))
        {
            return None;
        }
        if input[offset..].starts_with(b"#{") {
            brackets += 1;
        }
        if input[offset] == b'#'
            && input
                .get(offset + 1)
                .is_some_and(|byte| b",#{}:".contains(byte))
        {
            offset += 2;
            continue;
        }
        if input[offset] == b'}' {
            brackets -= 1;
        }
        if brackets == 0 && end.contains(&input[offset]) {
            return Some(offset);
        }
        offset += 1;
    }
    None
}
unsafe fn format_skip1(
    mut es: *mut format_expand_state,
    mut s: *const ::core::ffi::c_char,
    mut end: *const ::core::ffi::c_char,
) -> *const ::core::ffi::c_char {
    let mut brackets: i32 = 0 as i32;
    let mut check: u32 = 0 as u32;
    while *s as i32 != '\0' as i32 {
        if !es.is_null() && !format_check_time(&mut *es, Some(&mut check)) {
            return ptr::null();
        }
        if *s as i32 == '#' as i32 && *s.offset(1isize) as i32 == '{' as i32 {
            brackets += 1;
        }
        if *s as i32 == '#' as i32
            && *s.offset(1isize) as i32 != '\0' as i32
            && !(strchr(b",#{}:\0".as_ptr() as *const ::core::ffi::c_char, *s.offset(1isize) as i32)
                as *const ::core::ffi::c_char)
                .is_null()
        {
            s = s.offset(1);
        } else {
            if *s as i32 == '}' as i32 {
                brackets -= 1;
            }
            if !(strchr(end, *s as i32) as *const ::core::ffi::c_char).is_null() && brackets == 0 as i32 {
                break;
            }
        }
        s = s.offset(1);
    }
    if *s as i32 == '\0' as i32 {
        return ptr::null();
    }
    return s;
}
pub unsafe fn format_skip(
    mut s: *const ::core::ffi::c_char,
    mut end: *const ::core::ffi::c_char,
) -> *const ::core::ffi::c_char {
    return format_skip1(ptr::null_mut(), s, end);
}
unsafe fn format_choose(
    es: *mut format_expand_state,
    text: *const ::core::ffi::c_char,
    expand: bool,
) -> Option<(*mut ::core::ffi::c_char, *mut ::core::ffi::c_char)> {
    let separator = format_skip1(es, text, c",".as_ptr());
    if separator.is_null() {
        return None;
    }
    let left = xstrndup(text, separator.offset_from(text) as usize);
    let right = xstrdup(separator.add(1));
    if !expand {
        return Some((left, right));
    }
    let expanded_left = format_expand1(es, left);
    free(left.cast());
    let expanded_right = format_expand1(es, right);
    free(right.cast());
    Some((expanded_left, expanded_right))
}
/// Tests the byte value using tmux's format truth rule.
pub fn format_true_bytes(value: &[u8]) -> bool {
    let value = c_string_bytes(value);
    !value.is_empty() && value != b"0"
}

pub unsafe fn format_true(value: *const ::core::ffi::c_char) -> ::core::ffi::c_int {
    if value.is_null() {
        return 0;
    }
    let value = owned_format_input(value);
    i32::from(format_true_bytes(value.as_bytes()))
}
fn format_add_modifier(list: &mut Vec<format_modifier>, name: &[u8], args: Vec<BString>) {
    list.push(format_modifier {
        name: BString::from(name),
        args,
    });
}

fn format_build_modifiers(state: &mut format_expand_state, input: &[u8]) -> (Vec<format_modifier>, usize) {
    let mut offset = 0;
    let mut list = Vec::new();
    while offset < input.len() && input[offset] != b':' {
        if input[offset] == b';' {
            offset += 1;
        }
        if offset == input.len() {
            break;
        }
        let next_is_end = input
            .get(offset + 1)
            .is_some_and(|byte| matches!(byte, b';' | b':'));
        if b"labdnwETSWPOVL!<>A".contains(&input[offset]) && next_is_end {
            format_add_modifier(&mut list, &input[offset..offset + 1], Vec::new());
            offset += 1;
        } else if input
            .get(offset..offset + 2)
            .is_some_and(|name| matches!(name, b"||" | b"&&" | b"!!" | b"!=" | b"==" | b"<=" | b">="))
            && input
                .get(offset + 2)
                .is_some_and(|byte| matches!(byte, b';' | b':'))
        {
            format_add_modifier(&mut list, &input[offset..offset + 2], Vec::new());
            offset += 2;
        } else {
            if !b"ImCLNPSOVst=pReqWcA".contains(&input[offset]) {
                break;
            }
            let name = input[offset];
            if next_is_end {
                format_add_modifier(&mut list, &input[offset..offset + 1], Vec::new());
                offset += 1;
            } else {
                let mut args = Vec::new();
                // At the end of the text C read the terminating NUL: not punctuation, so the
                // unwrapped-argument search below finds no end and gives up.
                let delimiter = match input.get(offset + 1) {
                    Some(&byte) => byte,
                    None => 0,
                };
                if !delimiter.is_ascii_punctuation() || delimiter == b'-' {
                    let Some(end) = format_skip_bytes(Some(&mut *state), input, offset + 1, b":;") else {
                        break;
                    };
                    let value = format_unescape_bytes(state, &input[offset + 1..end]);
                    let expanded = expand_bytes(state, &value);
                    args.push(expanded);
                    format_add_modifier(&mut list, &[name], args);
                    offset = end;
                } else {
                    offset += 1;
                    loop {
                        if input[offset] == delimiter
                            && input
                                .get(offset + 1)
                                .is_some_and(|byte| matches!(byte, b';' | b':'))
                        {
                            offset += 1;
                            break;
                        }
                        let ends = [delimiter, b';', b':'];
                        let Some(end) = format_skip_bytes(Some(&mut *state), input, offset + 1, &ends) else {
                            break;
                        };
                        let value = format_unescape_bytes(state, &input[offset + 1..end]);
                        let expanded = expand_bytes(state, &value);
                        args.push(expanded);
                        offset = end;
                        if matches!(input[offset], b';' | b':') {
                            break;
                        }
                    }
                    format_add_modifier(&mut list, &[name], args);
                }
            }
        }
    }
    if input.get(offset) != Some(&b':') {
        return (Vec::new(), 0);
    }
    (list, offset + 1)
}
unsafe fn format_match_fuzzy(
    mut pattern: *const ::core::ffi::c_char,
    mut text: *const ::core::ffi::c_char,
    mut positions: i32,
) -> *mut ::core::ffi::c_char {
    let mut buffer = Vec::new();
    let mut bs: *mut bitstr_t = ptr::null_mut();
    let mut i: u32 = 0;
    let mut width: u32 = 0;
    width = format_width(text);
    if width == 0 as u32 {
        width = 1 as u32;
    }
    bs = fuzzy_match(pattern, text, width, ptr::null_mut());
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
    i = 0 as u32;
    while i < width {
        if *bs.offset((i >> 3 as i32) as isize) as i32 & (1 as i32) << (i & 0x7 as u32) != 0 {
            if !buffer.is_empty() {
                buffer.push(b',');
            }
            append_decimal(&mut buffer, i);
        }
        i = i + 1;
    }
    free(bs as *mut ::core::ffi::c_void);
    return format_bytes(&buffer);
}
unsafe fn format_match(
    mut fm: *mut format_modifier,
    mut pattern: *const ::core::ffi::c_char,
    mut text: *const ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let mut r: regex_t = regex_t {
        buffer: ptr::null_mut(),
        allocated: 0,
        used: 0,
        syntax: 0,
        fastmap: ptr::null_mut(),
        translate: ptr::null_mut(),
        re_nsub: 0,
        can_be_null_regs_allocated_fastmap_accurate_no_sub_not_bol_not_eol_newline_anchor: [0; 1],
        c2rust_padding: [0; 7],
    };
    let mut match_flags: i32 = 0;
    let modifier_flags = (&(*fm).args)
        .first()
        .map_or(b"".as_slice(), |flags| flags.as_slice());
    if modifier_flags.contains(&b'p') {
        return format_match_fuzzy(pattern, text, 1 as i32);
    }
    if modifier_flags.contains(&b'z') {
        return format_match_fuzzy(pattern, text, 0 as i32);
    }
    if !modifier_flags.contains(&b'r') {
        if modifier_flags.contains(&b'i') {
            match_flags |= FNM_CASEFOLD;
        }
        if fnmatch(pattern, text, match_flags) != 0 as i32 {
            return xstrdup(b"0\0".as_ptr() as *const ::core::ffi::c_char);
        }
    } else {
        match_flags = REG_EXTENDED | REG_NOSUB;
        if modifier_flags.contains(&b'i') {
            match_flags |= REG_ICASE;
        }
        if regcomp(&raw mut r, pattern, match_flags) != 0 as i32 {
            return xstrdup(b"0\0".as_ptr() as *const ::core::ffi::c_char);
        }
        if regexec(&raw mut r, text, 0 as usize, ptr::null_mut(), 0 as i32) != 0 as i32 {
            regfree(&raw mut r);
            return xstrdup(b"0\0".as_ptr() as *const ::core::ffi::c_char);
        }
        regfree(&raw mut r);
    }
    return xstrdup(b"1\0".as_ptr() as *const ::core::ffi::c_char);
}
unsafe fn format_sub(
    mut fm: *mut format_modifier,
    mut text: *const ::core::ffi::c_char,
    mut pattern: *const ::core::ffi::c_char,
    mut with: *const ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let mut value: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut flags: i32 = REG_EXTENDED;
    if (*fm)
        .args
        .len()
        >= 3
        && (*fm)
            .argument(2)
            .contains(&b'i')
    {
        flags |= REG_ICASE;
    }
    value = regsub(pattern, with, text, flags);
    if value.is_null() {
        return xstrdup(text);
    }
    return value;
}
unsafe fn format_search(
    mut fm: *mut format_modifier,
    mut wp: *mut window_pane,
    mut s: *const ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let mut ignore: i32 = 0 as i32;
    let mut regex: i32 = 0 as i32;
    let mut value: *mut ::core::ffi::c_char = ptr::null_mut();
    if !(*fm)
        .args
        .is_empty()
    {
        if (*fm)
            .argument(0)
            .contains(&b'i')
        {
            ignore = 1 as i32;
        }
        if (*fm)
            .argument(0)
            .contains(&b'r')
        {
            regex = 1 as i32;
        }
    }
    xasprintf(
        &raw mut value,
        b"%u\0".as_ptr() as *const ::core::ffi::c_char,
        window_pane_search(wp, s, regex, ignore),
    );
    return value;
}
unsafe fn format_bool_op_1(
    es: *mut format_expand_state,
    fmt: *const ::core::ffi::c_char,
    negate: bool,
) -> *mut ::core::ffi::c_char {
    let expanded = adopted_c_value(format_expand1(es, fmt)).expect("format expansion");
    let result = format_true_bytes(expanded.as_bytes()) ^ negate;
    xstrdup(if result { c"1".as_ptr() } else { c"0".as_ptr() })
}
unsafe fn format_bool_op_n(
    es: *mut format_expand_state,
    fmt: *const ::core::ffi::c_char,
    and: bool,
) -> *mut ::core::ffi::c_char {
    let mut result = and;
    let mut operand = fmt;
    while result == and {
        let separator = format_skip1(es, operand, c",".as_ptr());
        let raw = if separator.is_null() {
            copied_value(operand)
        } else {
            bounded_value(
                std::slice::from_raw_parts(operand.cast(), separator.offset_from(operand) as usize),
                separator.offset_from(operand) as usize,
            )
        };
        let expanded = adopted_c_value(format_expand1(es, raw.as_ptr())).expect("format expansion");
        format_log(es, b"format_bool_op_n\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            message.bytes(b"operator ");
            message.bytes(if and { b"&&" } else { b"||" });
            message.bytes(b" has operand: ");
            message.bytes(expanded.as_bytes());
        });
        result = format_true_bytes(expanded.as_bytes());
        if separator.is_null() {
            break;
        }
        operand = separator.add(1);
    }
    xstrdup(if result { c"1".as_ptr() } else { c"0".as_ptr() })
}
unsafe fn format_session_name(
    mut es: *mut format_expand_state,
    mut fmt: *const ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let mut name: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut s: *mut session = ptr::null_mut();
    name = format_expand1(es, fmt);
    s = sessions_first();
    while !s.is_null() {
        if strcmp(
            (*s).name
                .as_ptr(),
            name,
        ) == 0 as i32
        {
            free(name as *mut ::core::ffi::c_void);
            return xstrdup(b"1\0".as_ptr() as *const ::core::ffi::c_char);
        }
        s = sessions_next(s);
    }
    free(name as *mut ::core::ffi::c_void);
    return xstrdup(b"0\0".as_ptr() as *const ::core::ffi::c_char);
}
unsafe fn format_loop_sessions(
    mut es: *mut format_expand_state,
    mut fmt: *const ::core::ffi::c_char,
    sc: *mut sort_criteria,
) -> *mut ::core::ffi::c_char {
    let mut ft: *mut format_tree = (*es).ft;
    let mut c: *mut client = (*ft).client;
    let mut item: *mut cmdq_item = (*ft).item;
    let mut nft: *mut format_tree = ptr::null_mut();
    let mut next: format_expand_state = format_expand_state {
        ft: ptr::null_mut(),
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
            tm_zone: ptr::null(),
        },
    };
    let mut all: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut active: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut r#use: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut expanded: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut buffer = Vec::new();
    let mut s: *mut session = ptr::null_mut();
    let mut i: i32 = 0;
    (all, active) = match format_choose(es, fmt, false) {
        Some(choices) => choices,
        None => (xstrdup(fmt), ptr::null_mut()),
    };
    let sessions = sort_get_sessions(sc);
    let n = sessions.len() as i32;
    i = 0 as i32;
    while i < n {
        s = sessions[i as usize];
        format_log(es, b"format_loop_sessions\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            write!(
                message,
                "session loop: ${}",
                (*s).id
                    .get()
            )
        });
        let tree = &*ft;
        let active_session = if tree
            .c
            .is_null()
        {
            ptr::null_mut()
        } else {
            let client = &*tree.c;
            client.session
        };
        let is_active = if active_session.is_null() {
            false
        } else {
            let client_session = &*active_session;
            (*s).id == client_session.id
        };
        if !active.is_null() && is_active {
            r#use = active;
        } else {
            r#use = all;
        }
        nft = format_create_child(ft, c, item, FORMAT_NONE, (*ft).flags);
        {
            // SAFETY: `nft` is the live child tree owned by this loop iteration.
            let tree = &mut *nft;
            tree.add(b"loop_index", |message| write!(message, "{i}"));
            tree.add(b"loop_last_flag", |message| write!(message, "{}", (i == n - 1 as i32) as i32));
        }
        format_defaults(nft, (*ft).c, s, ptr::null_mut(), ptr::null_mut());
        format_copy_state(&mut next, &*es, 0);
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
unsafe fn format_window_name(
    mut es: *mut format_expand_state,
    mut fmt: *const ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let mut ft: *mut format_tree = (*es).ft;
    let mut name: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut wl: *mut winlink = ptr::null_mut();
    if (*ft)
        .session()
        .is_null()
    {
        format_log(es, b"format_window_name\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            message.bytes(b"window name but no session")
        });
        return ptr::null_mut();
    }
    name = format_expand1(es, fmt);
    let tree = &*ft;
    let session = tree.session();
    let session = &mut *session;
    wl = winlinks_first(&raw mut session.windows);
    while !wl.is_null() {
        let winlink = &*wl;
        let window = winlink.window();
        let window = &*window;
        if strcmp(window.name, name) == 0 as i32 {
            free(name as *mut ::core::ffi::c_void);
            return xstrdup(b"1\0".as_ptr() as *const ::core::ffi::c_char);
        }
        wl = winlinks_next(wl);
    }
    free(name as *mut ::core::ffi::c_void);
    return xstrdup(b"0\0".as_ptr() as *const ::core::ffi::c_char);
}
unsafe fn format_add_window_neighbour(nft: *mut format_tree, wl: *mut winlink, s: *mut session, prefix: &[u8]) {
    let winlink = &*wl;
    let session = &*s;
    let window = winlink.window();
    let window = &*window;
    // SAFETY: `nft` is the live child tree owned by the surrounding loop.
    let tree = &mut *nft;
    let mut key = prefix.to_vec();
    key.extend_from_slice(b"_window_index");
    tree.add(&key, |message| write!(message, "{}", winlink.idx as u32));
    key.truncate(prefix.len());
    key.extend_from_slice(b"_window_active");
    tree.add(&key, |message| write!(message, "{}", (wl == session.current()) as i32));

    let mut o = options_first(window.options);
    while !o.is_null() {
        let option_name = (&*o).name();
        if option_name.first() == Some(&b'@') {
            let mut prefixed = prefix.to_vec();
            prefixed.push(b'_');
            prefixed.extend_from_slice(&option_name);
            let oval = options_to_string(o, ptr::null(), 1 as i32);
            tree.add(&prefixed, |message| message.bytes(oval.as_bytes()));
        }
        o = options_next(o);
    }
}
unsafe fn format_loop_windows(
    mut es: *mut format_expand_state,
    mut fmt: *const ::core::ffi::c_char,
    sc: *mut sort_criteria,
) -> *mut ::core::ffi::c_char {
    let mut ft: *mut format_tree = (*es).ft;
    let mut c: *mut client = (*ft).client;
    let mut s: *mut session = (*ft).session();
    let mut item: *mut cmdq_item = (*ft).item;
    let mut nft: *mut format_tree = ptr::null_mut();
    let mut next: format_expand_state = format_expand_state {
        ft: ptr::null_mut(),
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
            tm_zone: ptr::null(),
        },
    };
    let mut all: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut active: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut r#use: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut expanded: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut buffer = Vec::new();
    let mut wl: *mut winlink = ptr::null_mut();
    let mut w: *mut window = ptr::null_mut();
    let mut i: i32 = 0;
    if s.is_null() {
        format_log(es, b"format_loop_windows\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            message.bytes(b"window loop but no session")
        });
        return ptr::null_mut();
    }
    (all, active) = match format_choose(es, fmt, false) {
        Some(choices) => choices,
        None => (xstrdup(fmt), ptr::null_mut()),
    };
    let winlinks = sort_get_winlinks_session(s, sc);
    let n = winlinks.len() as i32;
    i = 0 as i32;
    while i < n {
        wl = winlinks[i as usize];
        let winlink = &*wl;
        w = winlink.window();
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
        let session = &*s;
        if !active.is_null() && wl == session.current() {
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
                    .get()) as i32,
            (*ft).flags,
        ) as *mut format_tree;
        {
            // SAFETY: `nft` is the live child tree owned by this loop iteration.
            let tree = &mut *nft;
            tree.add(b"loop_index", |message| write!(message, "{i}"));
            tree.add(b"loop_last_flag", |message| write!(message, "{}", (i == n - 1 as i32) as i32));
            let session = &*s;
            tree.add(b"window_after_active", |message| {
                write!(message, "{}", (i > 0 && winlinks[(i - 1) as usize] == session.current()) as i32)
            });
            tree.add(b"window_before_active", |message| {
                write!(message, "{}", (i + 1 < n && winlinks[(i + 1) as usize] == session.current()) as i32)
            });
        }
        if (i + 1 as i32) < n {
            format_add_window_neighbour(nft, winlinks[(i + 1) as usize], s, b"next");
        }
        if i > 0 as i32 {
            format_add_window_neighbour(nft, winlinks[(i - 1) as usize], s, b"prev");
        }
        format_defaults(nft, (*ft).c, s, wl, ptr::null_mut());
        format_copy_state(&mut next, &*es, 0);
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
unsafe fn format_loop_panes(
    mut es: *mut format_expand_state,
    mut fmt: *const ::core::ffi::c_char,
    sc: *mut sort_criteria,
) -> *mut ::core::ffi::c_char {
    let mut ft: *mut format_tree = (*es).ft;
    let mut c: *mut client = (*ft).client;
    let mut item: *mut cmdq_item = (*ft).item;
    let mut nft: *mut format_tree = ptr::null_mut();
    let mut next: format_expand_state = format_expand_state {
        ft: ptr::null_mut(),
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
            tm_zone: ptr::null(),
        },
    };
    let mut all: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut active: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut r#use: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut expanded: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut buffer = Vec::new();
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut i: i32 = 0;
    if (*ft)
        .window()
        .is_null()
    {
        format_log(es, b"format_loop_panes\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            message.bytes(b"pane loop but no window")
        });
        return ptr::null_mut();
    }
    (all, active) = match format_choose(es, fmt, false) {
        Some(choices) => choices,
        None => (xstrdup(fmt), ptr::null_mut()),
    };
    let panes = sort_get_panes_window((*ft).window(), sc);
    let n = panes.len() as i32;
    i = 0 as i32;
    while i < n {
        wp = panes[i as usize];
        format_log(es, b"format_loop_panes\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            write!(
                message,
                "pane loop: %{}",
                (*wp)
                    .id
                    .get()
            )
        });
        let tree = &*ft;
        let window = tree.window();
        let window = &*window;
        if !active.is_null() && wp == window.active() {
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
                    .get()) as i32,
            (*ft).flags,
        ) as *mut format_tree;
        {
            // SAFETY: `nft` is the live child tree owned by this loop iteration.
            let tree = &mut *nft;
            tree.add(b"loop_index", |message| write!(message, "{i}"));
            tree.add(b"loop_last_flag", |message| write!(message, "{}", (i == n - 1 as i32) as i32));
        }
        format_defaults(nft, (*ft).c, (*ft).session(), (*ft).winlink(), wp);
        format_copy_state(&mut next, &*es, 0);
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
unsafe fn format_loop_add_option(
    mut es: *mut format_expand_state,
    mut fmt: *const ::core::ffi::c_char,
    buffer: &mut Vec<u8>,
    mut o: *mut OptionEntry,
    mut n: u32,
    mut i: u32,
) {
    let mut ft: *mut format_tree = (*es).ft;
    let mut nft: *mut format_tree = ptr::null_mut();
    let mut next: format_expand_state = format_expand_state {
        ft: ptr::null_mut(),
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
            tm_zone: ptr::null(),
        },
    };
    let oe: *const OptionDef = options_table_entry(o);
    // SAFETY: `o` remains live while the option loop owns its store.
    let name = (&*o).name();
    let mut expanded: *mut ::core::ffi::c_char = ptr::null_mut();
    let is_array: i32 = options_is_array(o);
    format_log(es, b"format_loop_add_option\0".as_ptr() as *const ::core::ffi::c_char, |message| {
        message.bytes(b"option loop: ");
        message.bytes(&name);
    });
    nft = format_create_child(ft, (*ft).client, (*ft).item, FORMAT_NONE, (*ft).flags);
    {
        // SAFETY: `nft` is the live child tree owned by this loop step.
        let tree = &mut *nft;
        tree.add(b"option_name", |message| message.bytes(&name));
        let value = options_to_string(o, ptr::null(), 0 as i32);
        tree.add(b"option_value", |message| message.bytes(value.as_bytes()));
        tree.add(b"option_is_array", |message| write!(message, "{is_array}"));
        tree.add(b"option_array_key", |message| message.bytes(b""));
        tree.add(b"option_array_index", |message| message.bytes(b""));
        tree.add(b"option_array_first", |message| write!(message, "{is_array}"));
        tree.add(b"option_array_last", |message| write!(message, "{is_array}"));
        tree.add(b"option_array_count", |message| write!(message, "{n}"));
        let is_hook = !oe.is_null()
            && (*oe)
                .flags
                .contains(OptionFlags::HOOK);
        tree.add(b"option_is_hook", |message| write!(message, "{}", is_hook as i32));
        tree.add(b"option_is_user", |message| write!(message, "{}", oe.is_null() as i32));
        tree.add(b"loop_last_flag", |message| write!(message, "{}", options_next(o).is_null() as i32));
        tree.add(b"loop_index", |message| write!(message, "{i}"));
    }
    format_defaults(nft, (*ft).c, (*ft).session(), (*ft).winlink(), (*ft).pane());
    format_copy_state(&mut next, &*es, 0);
    next.ft = nft;
    expanded = format_expand1(&raw mut next, fmt);
    format_free(nft);
    append_c_string_bytes(buffer, expanded);
    free(expanded as *mut ::core::ffi::c_void);
}
unsafe fn format_loop_add_array_item(
    mut es: *mut format_expand_state,
    mut fmt: *const ::core::ffi::c_char,
    buffer: &mut Vec<u8>,
    mut o: *mut OptionEntry,
    mut a: *mut OptionArrayItem,
    mut n: i32,
    mut i: u32,
) {
    let mut ft: *mut format_tree = (*es).ft;
    let mut nft: *mut format_tree = ptr::null_mut();
    let mut next: format_expand_state = format_expand_state {
        ft: ptr::null_mut(),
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
            tm_zone: ptr::null(),
        },
    };
    let oe: *const OptionDef = options_table_entry(o);
    // SAFETY: the option and item remain live while the option loop owns their store.
    let name = (&*o).name();
    let array_key = (&*a).key();
    let mut expanded: *mut ::core::ffi::c_char = ptr::null_mut();
    format_log(es, b"format_loop_add_array_item\0".as_ptr() as *const ::core::ffi::c_char, |message| {
        message.bytes(b"option loop: ");
        message.bytes(&name);
        message.bytes(b"[");
        message.bytes(&array_key);
        message.bytes(b"]");
    });
    nft = format_create_child(ft, (*ft).client, (*ft).item, FORMAT_NONE, (*ft).flags);
    {
        // SAFETY: `nft` is the live child tree owned by this loop step.
        let tree = &mut *nft;
        tree.add(b"option_name", |message| message.bytes(&name));
        let value = options_to_string(
            o,
            build_c_string_or_fatal(|message| message.bytes(&array_key)).as_ptr(),
            0 as i32,
        );
        tree.add(b"option_value", |message| message.bytes(value.as_bytes()));
        tree.add(b"option_is_array", |message| message.bytes(b"1"));
        tree.add(b"option_array_key", |message| message.bytes(&array_key));
        tree.add(b"option_array_index", |message| message.bytes(&array_key));
        tree.add(b"option_array_first", |message| {
            write!(message, "{}", ptr::addr_eq(a, options_array_first(o)) as i32)
        });
        tree.add(b"option_array_last", |message| write!(message, "{}", options_array_next(a).is_null() as i32));
        tree.add(b"option_array_count", |message| write!(message, "{}", n as u32));
        let is_hook = !oe.is_null()
            && (*oe)
                .flags
                .contains(OptionFlags::HOOK);
        tree.add(b"option_is_hook", |message| write!(message, "{}", is_hook as i32));
        tree.add(b"option_is_user", |message| write!(message, "{}", oe.is_null() as i32));
        let is_last = options_array_next(a).is_null() && options_next(o).is_null();
        tree.add(b"loop_last_flag", |message| write!(message, "{}", is_last as i32));
        tree.add(b"loop_index", |message| write!(message, "{i}"));
    }
    format_defaults(nft, (*ft).c, (*ft).session(), (*ft).winlink(), (*ft).pane());
    format_copy_state(&mut next, &*es, 0);
    next.ft = nft;
    expanded = format_expand1(&raw mut next, fmt);
    format_free(nft);
    append_c_string_bytes(buffer, expanded);
    free(expanded as *mut ::core::ffi::c_void);
}
unsafe fn format_loop_options(
    mut es: *mut format_expand_state,
    mut fmt: *const ::core::ffi::c_char,
    mut flags: *const ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let mut ft: *mut format_tree = (*es).ft;
    let mut oo: *mut OptionStore = ptr::null_mut();
    let mut o: *mut OptionEntry = ptr::null_mut();
    let mut a: *mut OptionArrayItem = ptr::null_mut();
    let mut buffer = Vec::new();
    let mut i: u32 = 0 as u32;
    let mut n: u32 = 0;
    let mut global: i32 = 0 as i32;
    if flags.is_null() || *flags as i32 == '\0' as i32 {
        flags = b"s\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if !(strchr(flags, 'v' as i32) as *const ::core::ffi::c_char).is_null() {
        oo = global_options;
    } else {
        if !(strchr(flags, 'g' as i32) as *const ::core::ffi::c_char).is_null() {
            global = 1 as i32;
        }
        if !(strchr(flags, 'w' as i32) as *const ::core::ffi::c_char).is_null() {
            if global != 0 {
                oo = global_w_options;
            } else {
                let tree = &*ft;
                if !tree
                    .window()
                    .is_null()
                {
                    let window = tree.window();
                    let window = &*window;
                    oo = window.options;
                }
            }
        } else if !(strchr(flags, 's' as i32) as *const ::core::ffi::c_char).is_null() {
            if global != 0 {
                oo = global_s_options;
            } else {
                let tree = &*ft;
                if !tree
                    .session()
                    .is_null()
                {
                    let session = tree.session();
                    let session = &*session;
                    oo = session.options;
                }
            }
        } else if !(strchr(flags, 'p' as i32) as *const ::core::ffi::c_char).is_null() {
            if global == 0 {
                let tree = &*ft;
                if !tree
                    .pane()
                    .is_null()
                {
                    let pane = tree.pane();
                    let pane = &*pane;
                    oo = pane.options;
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
        n = 0 as u32;
        if options_is_array(o) != 0 {
            a = options_array_first(o);
            while !a.is_null() {
                n = n + 1;
                a = options_array_next(a);
            }
        }
        if options_is_array(o) == 0 || n == 0 as u32 {
            format_loop_add_option(es, fmt, &mut buffer, o, n, i);
            i = i + 1;
            o = options_next(o);
        } else {
            a = options_array_first(o);
            while !a.is_null() {
                format_loop_add_array_item(es, fmt, &mut buffer, o, a, n as i32, i);
                i = i + 1;
                a = options_array_next(a);
            }
            o = options_next(o);
        }
    }
    return format_bytes(&buffer);
}
unsafe fn format_loop_environ(
    mut es: *mut format_expand_state,
    mut fmt: *const ::core::ffi::c_char,
    mut flags: *const ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let mut ft: *mut format_tree = (*es).ft;
    let mut nft: *mut format_tree = ptr::null_mut();
    let mut c: *mut client = (*ft).client;
    let mut item: *mut cmdq_item = (*ft).item;
    let mut next: format_expand_state = format_expand_state {
        ft: ptr::null_mut(),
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
            tm_zone: ptr::null(),
        },
    };
    let mut env: *mut Environment = ptr::null_mut();
    let mut expanded: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut buffer = Vec::new();
    if flags.is_null()
        || *flags as i32 == '\0' as i32
        || strcmp(flags, b"s\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32
    {
        let tree = &mut *ft;
        if !tree
            .session()
            .is_null()
        {
            let session = tree.session();
            let session = &mut *session;
            env = session
                .environ
                .as_mut();
        }
    } else if strcmp(flags, b"g\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
        env = global_environ;
    } else if strcmp(flags, b"c\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
        let tree = &*ft;
        if !tree
            .client
            .is_null()
        {
            let client = &*tree.client;
            env = client.environ;
        }
    }
    if env.is_null() {
        return xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
    }
    // SAFETY: `env` remains live for the synchronous environment loop.
    let entries = (&*env).entries_bytes();
    let entry_count = entries.len();
    for (i, envent) in entries.enumerate() {
        let name = envent.name_bytes();
        let value = envent.value_bytes();
        format_log(es, b"format_loop_environ\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            message.bytes(b"environment loop: ");
            message.bytes(name);
        });
        nft = format_create_child(ft, c, item, FORMAT_NONE, (*ft).flags);
        {
            // SAFETY: `nft` is the live child tree owned by this loop iteration.
            let tree = &mut *nft;
            tree.add(b"environ_name", |message| message.bytes(name));
            tree.add(b"environ_value", |message| match &value {
                Some(value) => message.bytes(value),
                None => message.bytes(b""),
            });
            tree.add(b"environ_hidden", |message| write!(message, "{}", envent.is_hidden() as i32));
            tree.add(b"environ_removed", |message| write!(message, "{}", value.is_none() as i32));
            tree.add(b"loop_last_flag", |message| write!(message, "{}", (i + 1 == entry_count) as i32));
            tree.add(b"loop_index", |message| write!(message, "{i}"));
        }
        format_defaults(nft, (*ft).c, (*ft).session(), (*ft).winlink(), (*ft).pane());
        format_copy_state(&mut next, &*es, 0);
        next.ft = nft;
        expanded = format_expand1(&raw mut next, fmt);
        format_free(nft);
        append_c_string_bytes(&mut buffer, expanded);
        free(expanded as *mut ::core::ffi::c_void);
    }
    return format_bytes(&buffer);
}
unsafe fn format_loop_clients(
    mut es: *mut format_expand_state,
    mut fmt: *const ::core::ffi::c_char,
    sc: *mut sort_criteria,
) -> *mut ::core::ffi::c_char {
    let mut ft: *mut format_tree = (*es).ft;
    let mut c: *mut client = ptr::null_mut();
    let mut item: *mut cmdq_item = (*ft).item;
    let mut nft: *mut format_tree = ptr::null_mut();
    let mut next: format_expand_state = format_expand_state {
        ft: ptr::null_mut(),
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
            tm_zone: ptr::null(),
        },
    };
    let mut expanded: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut buffer = Vec::new();
    let mut i: i32 = 0;
    let clients = sort_get_clients(sc);
    let n = clients.len() as i32;
    i = 0 as i32;
    while i < n {
        c = clients[i as usize];
        format_log(es, b"format_loop_clients\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            message.bytes(b"client loop: ");
            message.c_str((*c).name);
        });
        nft = format_create_child(ft, c, item, 0 as i32, (*ft).flags);
        {
            // SAFETY: `nft` is the live child tree owned by this loop iteration.
            let tree = &mut *nft;
            tree.add(b"loop_index", |message| write!(message, "{i}"));
            tree.add(b"loop_last_flag", |message| write!(message, "{}", (i == n - 1 as i32) as i32));
        }
        format_defaults(nft, c, (*ft).session(), (*ft).winlink(), (*ft).pane());
        format_copy_state(&mut next, &*es, 0);
        next.ft = nft;
        expanded = format_expand1(&raw mut next, fmt);
        format_free(nft);
        append_c_string_bytes(&mut buffer, expanded);
        free(expanded as *mut ::core::ffi::c_void);
        i += 1;
    }
    return format_bytes(&buffer);
}
unsafe fn format_replace_expression(
    mut mexp: *mut format_modifier,
    mut es: *mut format_expand_state,
    mut copy: *const ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let argc = (*mexp)
        .args
        .len();
    let mut endch: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut value: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut left: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut right: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut use_fp: i32 = 0 as i32;
    let mut prec: u32 = 0 as u32;
    let mut mleft: f64 = 0.;
    let mut mright: f64 = 0.;
    let mut result: f64 = 0.;
    '_fail: {
        let operator = match (&(*mexp).args)[0].as_bytes() {
            b"+" => ArithmeticOperator::Add,
            b"-" => ArithmeticOperator::Subtract,
            b"*" => ArithmeticOperator::Multiply,
            b"/" => ArithmeticOperator::Divide,
            b"%" | b"m" => ArithmeticOperator::Modulus,
            b"==" => ArithmeticOperator::Equal,
            b"!=" => ArithmeticOperator::NotEqual,
            b">" => ArithmeticOperator::GreaterThan,
            b"<" => ArithmeticOperator::LessThan,
            b">=" => ArithmeticOperator::GreaterThanEqual,
            b"<=" => ArithmeticOperator::LessThanEqual,
            _ => {
                format_log(
                    es,
                    b"format_replace_expression\0"
                        .as_ptr()
                        .cast(),
                    |message| {
                        message.bytes(b"expression has no valid operator: '");
                        message.bytes((*mexp).argument(0));
                        message.bytes(b"'");
                    },
                );
                break '_fail;
            }
        };
        if argc >= 2
            && (*mexp)
                .argument(1)
                .contains(&b'f')
        {
            use_fp = 1 as i32;
            prec = 2 as u32;
        }
        if argc >= 3 {
            prec = match strtonum_bytes(
                (*mexp).argument(2),
                -(FORMAT_MAX_PRECISION as i64),
                FORMAT_MAX_PRECISION as i64,
            ) {
                Ok(precision) => precision as u32,
                Err(error) => {
                    format_log(
                        es,
                        b"format_replace_expression\0".as_ptr() as *const ::core::ffi::c_char,
                        |message| {
                            message.bytes(b"expression precision ");
                            message.bytes(error.as_bytes());
                            message.bytes(b": ");
                            message.bytes((*mexp).argument(2));
                        },
                    );
                    break '_fail;
                }
            };
        }
        if let Some((chosen_left, chosen_right)) = format_choose(es, copy, true) {
            left = chosen_left;
            right = chosen_right;
            mleft = strtod(left, &raw mut endch);
            if *endch as i32 != '\0' as i32 {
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
                if *endch as i32 != '\0' as i32 {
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
                        mleft = mleft as i64 as f64;
                        mright = mright as i64 as f64;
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
                    result = match operator {
                        ArithmeticOperator::Add => mleft + mright,
                        ArithmeticOperator::Subtract => mleft - mright,
                        ArithmeticOperator::Multiply => mleft * mright,
                        ArithmeticOperator::Divide => mleft / mright,
                        ArithmeticOperator::Modulus => mleft % mright,
                        ArithmeticOperator::Equal => ((mleft - mright).abs() < 1e-9) as i32 as f64,
                        ArithmeticOperator::NotEqual => ((mleft - mright).abs() > 1e-9) as i32 as f64,
                        ArithmeticOperator::GreaterThan => (mleft > mright) as i32 as f64,
                        ArithmeticOperator::GreaterThanEqual => (mleft >= mright) as i32 as f64,
                        ArithmeticOperator::LessThan => (mleft < mright) as i32 as f64,
                        ArithmeticOperator::LessThanEqual => (mleft <= mright) as i32 as f64,
                    };
                    let displayed = if use_fp != 0 { result } else { result as i64 as f64 };
                    xasprintf(&raw mut value, c"%.*f".as_ptr(), prec, displayed);
                    format_log(es, c"format_replace_expression".as_ptr(), |message| {
                        message.bytes(b"expression result is ");
                        message.c_str(value);
                    });
                    free(right.cast());
                    free(left.cast());
                    return value;
                }
            }
        } else {
            format_log(es, b"format_replace_expression\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                message.bytes(b"expression syntax error")
            });
        }
    }
    free(right as *mut ::core::ffi::c_void);
    free(left as *mut ::core::ffi::c_void);
    return ptr::null_mut();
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
        (*c).flags |= CLIENT_REDRAWSTATUS as u64;
    }
}
unsafe fn format_cycle_start_timer(client: &mut client) {
    let core = client
        .core_handle
        .expect("client missing core handle");
    let key = client
        .model_key
        .expect("client missing model key");
    let owner = DeadlineOwner::Client(key);
    if !core.is_armed(owner, DeadlineKind::ClientFormatCycle) {
        core.try_arm(
            owner,
            DeadlineKind::ClientFormatCycle,
            client
                .format_cycle_deadline_order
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
unsafe fn format_cycle(
    mut es: *mut format_expand_state,
    mut frames: *const ::core::ffi::c_char,
    mut count: u32,
) -> *mut ::core::ffi::c_char {
    let mut ft: *mut format_tree = (*es).ft;
    let mut start: *const ::core::ffi::c_char = ptr::null();
    let mut end: *const ::core::ffi::c_char = ptr::null();
    let mut cp: *const ::core::ffi::c_char = ptr::null();
    let mut n: u32 = 0;
    let mut index: u32 = 0;
    let mut i: u32 = 0;
    if (*ft).flags & FORMAT_STATUS == 0 || (*es).flags & FORMAT_EXPAND_NOCYCLE != 0 {
        return xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
    }
    if *frames as i32 == '\0' as i32 {
        return xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
    }
    n = 1 as u32;
    cp = frames;
    while *cp as i32 != '\0' as i32 {
        if *cp as i32 == ',' as i32 {
            n = n + 1;
        }
        cp = cp.offset(1);
    }
    index = ((*es).start_time / (count * FORMAT_CYCLE_PERIOD as u32) as u64 % n as u64) as u32;
    if n > 1 as u32
        && !(*ft)
            .client
            .is_null()
    {
        format_cycle_start_timer(&mut *(*ft).client);
    }
    start = frames;
    i = 0 as u32;
    while i < index {
        start = (strchr(start, ',' as i32) as *const ::core::ffi::c_char).offset(1 as i32 as isize);
        i = i + 1;
    }
    end = strchr(start, ',' as i32) as *const ::core::ffi::c_char;
    if end.is_null() {
        end = start.offset(strlen(start) as isize);
    }
    return xstrndup(start, end.offset_from(start) as usize);
}
unsafe fn format_condition(
    es: *mut format_expand_state,
    ft: *mut format_tree,
    expression: *const ::core::ffi::c_char,
    modifiers: u64,
    time_format: *const ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let mut part = expression.add(1);
    loop {
        let separator = format_skip1(es, part, c",".as_ptr());
        if separator.is_null() {
            format_log(es, c"format_replace".as_ptr(), |message| {
                message.bytes(b"no condition matched in '");
                message.c_str(expression.add(1));
                message.bytes(b"'; using last arg");
            });
            return format_expand1(es, part);
        }

        let size = separator.offset_from(part) as usize;
        let condition = bounded_value(std::slice::from_raw_parts(part.cast(), size), size);
        format_log(es, c"format_replace".as_ptr(), |message| {
            message.bytes(b"condition is: ");
            message.bytes(condition.as_bytes());
        });
        let found = format_find(ft, condition.as_ptr(), modifiers, time_format);
        let found = if found.is_null() {
            let expanded = adopted_c_value(format_expand1(es, condition.as_ptr())).expect("format expansion");
            if expanded == condition {
                format_log(es, c"format_replace".as_ptr(), |message| {
                    message.bytes(b"condition '");
                    message.bytes(condition.as_bytes());
                    message.bytes(b"' not found; assuming false");
                });
                literal_value(b"")
            } else {
                expanded
            }
        } else {
            let found = adopted_c_value(found).expect("format value");
            format_log(es, c"format_replace".as_ptr(), |message| {
                message.bytes(b"condition '");
                message.bytes(condition.as_bytes());
                message.bytes(b"' found: ");
                message.bytes(found.as_bytes());
            });
            found
        };

        part = separator.add(1);
        let next = format_skip1(es, part, c",".as_ptr());
        if format_true_bytes(found.as_bytes()) {
            format_log(es, c"format_replace".as_ptr(), |message| {
                message.bytes(b"condition '");
                message.bytes(condition.as_bytes());
                message.bytes(b"' is true");
            });
            if next.is_null() {
                return format_expand1(es, part);
            }
            let size = next.offset_from(part) as usize;
            let selected = bounded_value(std::slice::from_raw_parts(part.cast(), size), size);
            return format_expand1(es, selected.as_ptr());
        }
        format_log(es, c"format_replace".as_ptr(), |message| {
            message.bytes(b"condition '");
            message.bytes(condition.as_bytes());
            message.bytes(b"' is false");
        });
        if next.is_null() {
            format_log(es, c"format_replace".as_ptr(), |message| {
                message.bytes(b"no condition matched in '");
                message.c_str(expression.add(1));
                message.bytes(b"'; using empty string");
            });
            return xstrdup(c"".as_ptr());
        }
        part = next.add(1);
    }
}

unsafe fn format_replace(
    es: *mut format_expand_state,
    key: *const ::core::ffi::c_char,
    keylen: usize,
    buffer: &mut Vec<u8>,
) -> i32 {
    let mut criteria = sort_criteria {
        order: sort_order::SORT_ORDER,
        reversed: 0,
        order_seq: ptr::null_mut(),
    };
    let sc = &raw mut criteria;
    let mut ft: *mut format_tree = (*es).ft;
    let mut wp: *mut window_pane = (*ft).pane();
    let mut copy: *const ::core::ffi::c_char = ptr::null();
    let mut marker: Option<BString> = None;
    let mut time_format: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut copy0: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut new: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut value: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut left: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut right: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut modifiers: u64 = 0 as u64;
    let mut limit: i32 = 0 as i32;
    let mut width: i32 = 0 as i32;
    let mut c: i32 = 0;
    let mut list: Vec<format_modifier>;
    let mut cmp: *mut format_modifier = ptr::null_mut();
    let mut search: *mut format_modifier = ptr::null_mut();
    let mut sub: Vec<*mut format_modifier> = Vec::new();
    let mut mexp: *mut format_modifier = ptr::null_mut();
    let mut fm: *mut format_modifier = ptr::null_mut();
    let mut bool_op_n: *mut format_modifier = ptr::null_mut();
    let mut cycle_count: u32 = 1 as u32;
    let mut i: u32 = 0;
    let mut nrep: u32 = 0;
    let mut check: u32 = 0 as u32;
    let mut loop_flags = BString::default();
    let mut next: format_expand_state = format_expand_state {
        ft: ptr::null_mut(),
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
            tm_zone: ptr::null(),
        },
    };
    let key_bytes = std::slice::from_raw_parts(key.cast(), keylen);
    let (built_modifiers, key_offset) = format_build_modifiers(&mut *es, key_bytes);
    list = built_modifiers;
    copy0 = xstrndup(key, keylen);
    copy = copy0.add(key_offset);
    for (index, modifier) in list
        .iter_mut()
        .enumerate()
    {
        fm = modifier as *mut format_modifier;
        if format_logging(&*ft) != 0 {
            format_log(es, b"format_replace\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                write!(message, "modifier {index} is ");
                message.bytes(&(*fm).name);
            });
            for (argument_index, argument) in (*fm)
                .args
                .iter()
                .enumerate()
            {
                format_log(es, b"format_replace\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                    write!(message, "modifier {index} argument {argument_index}: ");
                    message.bytes(argument);
                });
            }
        }
        if (*fm)
            .name
            .len()
            == 1
        {
            match (&(*fm).name)[0] as i32 {
                109 | 60 | 62 => {
                    cmp = fm;
                }
                33 => {
                    modifiers |= FORMAT_NOT as u64;
                }
                67 => {
                    search = fm;
                }
                115 => {
                    if (*fm)
                        .args
                        .len()
                        >= 2
                    {
                        sub.push(fm);
                    }
                }
                61 => {
                    if !(*fm)
                        .args
                        .is_empty()
                    {
                        limit = match strtonum_bytes(
                            (*fm).argument(0),
                            -(FORMAT_MAX_WIDTH as i64),
                            FORMAT_MAX_WIDTH as i64,
                        ) {
                            Ok(limit) => limit as i32,
                            Err(_) => 0,
                        };
                        if (*fm)
                            .args
                            .len()
                            >= 2
                        {
                            marker = Some(BString::from((*fm).argument(1)));
                        }
                    }
                }
                112 => {
                    if !(*fm)
                        .args
                        .is_empty()
                    {
                        width = match strtonum_bytes(
                            (*fm).argument(0),
                            -(FORMAT_MAX_WIDTH as i64),
                            FORMAT_MAX_WIDTH as i64,
                        ) {
                            Ok(width) => width as i32,
                            Err(_) => 0,
                        };
                    }
                }
                65 => {
                    modifiers = (modifiers as u64 | FORMAT_CYCLE) as u64;
                    if !(*fm)
                        .args
                        .is_empty()
                    {
                        cycle_count = match strtonum_bytes((*fm).argument(0), 1, 100) {
                            Ok(count) => count as u32,
                            Err(_) => 1,
                        };
                    }
                }
                119 => {
                    modifiers |= FORMAT_WIDTH as u64;
                }
                101 => {
                    if (1..=3).contains(
                        &(*fm)
                            .args
                            .len(),
                    ) {
                        mexp = fm;
                    }
                }
                108 => {
                    modifiers |= FORMAT_LITERAL as u64;
                }
                97 => {
                    modifiers |= FORMAT_CHARACTER as u64;
                }
                98 => {
                    modifiers |= FORMAT_BASENAME as u64;
                }
                99 => {
                    modifiers |= FORMAT_COLOUR as u64;
                    if let Some(flags) = (*fm)
                        .args
                        .first()
                    {
                        if flags
                            .as_bytes()
                            .contains(&b'f')
                        {
                            modifiers |= FORMAT_COLOUR_ESC_FG as u64;
                        }
                        if flags
                            .as_bytes()
                            .contains(&b'b')
                        {
                            modifiers |= FORMAT_COLOUR_ESC_BG as u64;
                        }
                    }
                }
                100 => {
                    modifiers |= FORMAT_DIRNAME as u64;
                }
                110 => {
                    modifiers |= FORMAT_LENGTH as u64;
                }
                73 => {
                    if let Some(flags) = (*fm)
                        .args
                        .first()
                    {
                        if flags
                            .as_bytes()
                            .contains(&b'f')
                        {
                            modifiers |= FORMAT_CLIENT_TERMFEAT as u64;
                        }
                        if flags
                            .as_bytes()
                            .contains(&b'c')
                        {
                            modifiers |= FORMAT_CLIENT_TERMCAP as u64;
                        }
                        if flags
                            .as_bytes()
                            .contains(&b'e')
                        {
                            modifiers |= FORMAT_CLIENT_ENVIRON as u64;
                        }
                    }
                }
                116 => {
                    modifiers |= FORMAT_TIMESTRING as u64;
                    if let Some(flags) = (*fm)
                        .args
                        .first()
                    {
                        if flags
                            .as_bytes()
                            .contains(&b'p')
                        {
                            modifiers |= FORMAT_PRETTY as u64;
                        } else if flags
                            .as_bytes()
                            .contains(&b'r')
                        {
                            modifiers |= FORMAT_RELATIVE as u64;
                        } else if flags
                            .as_bytes()
                            .contains(&b'd')
                        {
                            modifiers = (modifiers as u64 | FORMAT_DIFFERENCE) as u64;
                        } else if (*fm)
                            .args
                            .len()
                            >= 2
                            && flags
                                .as_bytes()
                                .contains(&b'f')
                        {
                            free(time_format as *mut ::core::ffi::c_void);
                            let stripped = format_strip_bytes(&mut *es, (&(*fm).args)[1].as_bytes());
                            time_format = format_bytes(&stripped);
                        }
                    }
                }
                113 => {
                    if (*fm)
                        .args
                        .is_empty()
                    {
                        modifiers |= FORMAT_QUOTE_SHELL as u64;
                    } else if modifier.args[0]
                        .as_bytes()
                        .contains(&b's')
                    {
                        modifiers |= FORMAT_QUOTE_SHELL_SQ as u64;
                    } else if modifier.args[0]
                        .as_bytes()
                        .contains(&b'e')
                        || modifier.args[0]
                            .as_bytes()
                            .contains(&b'h')
                    {
                        modifiers |= FORMAT_QUOTE_STYLE as u64;
                    } else if modifier.args[0]
                        .as_bytes()
                        .contains(&b'a')
                    {
                        modifiers |= FORMAT_QUOTE_ARGUMENTS as u64;
                    }
                }
                69 => {
                    modifiers |= FORMAT_EXPAND as u64;
                }
                84 => {
                    modifiers |= FORMAT_EXPANDTIME as u64;
                }
                78 => {
                    if modifier
                        .args
                        .is_empty()
                        || modifier.args[0]
                            .as_bytes()
                            .contains(&b'w')
                    {
                        modifiers |= FORMAT_WINDOW_NAME as u64;
                    } else if modifier.args[0]
                        .as_bytes()
                        .contains(&b's')
                    {
                        modifiers |= FORMAT_SESSION_NAME as u64;
                    }
                }
                83 => {
                    modifiers |= FORMAT_SESSIONS as u64;
                    if (*fm)
                        .args
                        .is_empty()
                    {
                        (*sc).order = sort_order::SORT_INDEX;
                        (*sc).reversed = 0 as i32;
                    } else {
                        let flags = modifier.args[0].as_bytes();
                        if flags.contains(&b'i') {
                            (*sc).order = sort_order::SORT_INDEX;
                        } else if flags.contains(&b'n') {
                            (*sc).order = sort_order::SORT_NAME;
                        } else if flags.contains(&b't') {
                            (*sc).order = sort_order::SORT_ACTIVITY;
                        } else {
                            (*sc).order = sort_order::SORT_INDEX;
                        }
                        (*sc).reversed = i32::from(flags.contains(&b'r'));
                    }
                }
                87 => {
                    modifiers |= FORMAT_WINDOWS as u64;
                    if (*fm)
                        .args
                        .is_empty()
                    {
                        (*sc).order = sort_order::SORT_ORDER;
                        (*sc).reversed = 0 as i32;
                    } else {
                        let flags = modifier.args[0].as_bytes();
                        if flags.contains(&b'i') {
                            (*sc).order = sort_order::SORT_ORDER;
                        } else if flags.contains(&b'n') {
                            (*sc).order = sort_order::SORT_NAME;
                        } else if flags.contains(&b't') {
                            (*sc).order = sort_order::SORT_ACTIVITY;
                        } else {
                            (*sc).order = sort_order::SORT_ORDER;
                        }
                        (*sc).reversed = i32::from(flags.contains(&b'r'));
                    }
                }
                80 => {
                    modifiers |= FORMAT_PANES as u64;
                    (*sc).order = sort_order::SORT_CREATION;
                    if (*fm)
                        .args
                        .is_empty()
                    {
                        (*sc).reversed = 0 as i32;
                    } else {
                        let flags = modifier.args[0].as_bytes();
                        if flags.contains(&b'i') {
                            (*sc).order = sort_order::SORT_INDEX;
                        } else if flags.contains(&b'z') {
                            (*sc).order = sort_order::SORT_Z;
                        } else {
                            (*sc).order = sort_order::SORT_CREATION;
                        }
                        (*sc).reversed = i32::from(flags.contains(&b'r'));
                    }
                }
                79 => {
                    modifiers |= FORMAT_OPTIONS as u64;
                    if (*fm)
                        .args
                        .len()
                        == 1
                    {
                        loop_flags = BString::from((*fm).argument(0));
                    }
                }
                86 => {
                    modifiers = (modifiers as u64 | FORMAT_ENVIRON) as u64;
                    if (*fm)
                        .args
                        .len()
                        == 1
                    {
                        loop_flags = BString::from((*fm).argument(0));
                    }
                }
                76 => {
                    modifiers |= FORMAT_CLIENTS as u64;
                    if (*fm)
                        .args
                        .is_empty()
                    {
                        (*sc).order = sort_order::SORT_ORDER;
                        (*sc).reversed = 0 as i32;
                    } else {
                        let flags = modifier.args[0].as_bytes();
                        if flags.contains(&b'i') {
                            (*sc).order = sort_order::SORT_ORDER;
                        } else if flags.contains(&b'n') {
                            (*sc).order = sort_order::SORT_NAME;
                        } else if flags.contains(&b't') {
                            (*sc).order = sort_order::SORT_ACTIVITY;
                        } else {
                            (*sc).order = sort_order::SORT_ORDER;
                        }
                        (*sc).reversed = i32::from(flags.contains(&b'r'));
                    }
                }
                82 => {
                    modifiers |= FORMAT_REPEAT as u64;
                }
                _ => {}
            }
        } else if (*fm)
            .name
            .len()
            == 2
        {
            if matches!(
                (*fm)
                    .name
                    .as_bytes(),
                b"||" | b"&&"
            ) {
                bool_op_n = fm;
            } else if (*fm).name == b"!!" {
                modifiers |= FORMAT_NOT_NOT as u64;
            } else if matches!(
                (*fm)
                    .name
                    .as_bytes(),
                b"==" | b"!=" | b">=" | b"<="
            ) {
                cmp = fm;
            }
        }
    }
    let loop_flags = literal_value(&loop_flags);
    '_done: {
        if modifiers & FORMAT_CLIENT_TERMCAP as u64 != 0
            || modifiers & FORMAT_CLIENT_TERMFEAT as u64 != 0
            || modifiers & FORMAT_CLIENT_ENVIRON as u64 != 0
        {
            let tree = &*ft;
            let client_pointer = tree.c;
            if client_pointer.is_null() {
                value = xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
            } else {
                let client = &*client_pointer;
                if client
                    .tty
                    .term
                    .is_null()
                    || client.flags & CLIENT_UNATTACHEDFLAGS as u64 != 0
                {
                    value = xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
                    break '_done;
                }
                let term = &*client
                    .tty
                    .term;
                if modifiers & FORMAT_CLIENT_TERMCAP as u64 != 0 {
                    if tty_term_has_name(term, CStr::from_ptr(copy).to_bytes()) {
                        value = xstrdup(b"1\0".as_ptr() as *const ::core::ffi::c_char);
                    } else {
                        value = xstrdup(b"0\0".as_ptr() as *const ::core::ffi::c_char);
                    }
                }
                if modifiers & FORMAT_CLIENT_TERMFEAT as u64 != 0 {
                    if tty_feature_present(term, CStr::from_ptr(copy).to_bytes()) {
                        value = xstrdup(b"1\0".as_ptr() as *const ::core::ffi::c_char);
                    } else {
                        value = xstrdup(b"0\0".as_ptr() as *const ::core::ffi::c_char);
                    }
                }
                if modifiers & FORMAT_CLIENT_ENVIRON as u64 != 0 {
                    let copy_value = owned_format_input(copy);
                    let environ_value = match (&*client.environ).find_bytes(copy_value.as_bytes()) {
                        Some(entry) => entry.value_bytes(),
                        None => None,
                    };
                    value = match environ_value {
                        Some(environ_value) => format_bytes(&environ_value),
                        None => xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char),
                    };
                }
            }
        } else if modifiers as u64 & FORMAT_CYCLE != 0 {
            value = format_cycle(es, copy, cycle_count);
            format_log(es, b"format_replace\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                message.bytes(b"cycle '");
                message.c_str(copy);
                message.bytes(b"' is: ");
                message.c_str(value);
            });
        } else if modifiers & FORMAT_LITERAL as u64 != 0 {
            format_log(es, b"format_replace\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                message.bytes(b"literal string is '");
                message.c_str(copy);
                message.bytes(b"'");
            });
            let literal_input = owned_format_input(copy);
            let literal = format_unescape_bytes(&mut *es, literal_input.as_bytes());
            value = format_bytes(&literal);
        } else if modifiers & FORMAT_CHARACTER as u64 != 0 {
            new = format_expand1(es, copy);
            let character_value = owned_format_input(new);
            match strtonum_bytes(character_value.as_bytes(), 32, 126) {
                Ok(character) => {
                    c = character as i32;
                    xasprintf(&raw mut value, b"%c\0".as_ptr() as *const ::core::ffi::c_char, c);
                }
                Err(_) => value = xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char),
            }
            free(new as *mut ::core::ffi::c_void);
        } else if modifiers & FORMAT_COLOUR as u64 != 0 {
            new = format_expand1(es, copy);
            if modifiers & (FORMAT_COLOUR_ESC_FG | FORMAT_COLOUR_ESC_BG) as u64 != 0 {
                if strcasecmp(new, b"none\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
                    value = xstrdup(b"\x1B[0m\0".as_ptr() as *const ::core::ffi::c_char);
                } else {
                    let background = modifiers & FORMAT_COLOUR_ESC_BG as u64 != 0;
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
                            u32::from(red),
                            u32::from(green),
                            u32::from(blue),
                        );
                    }
                }
            }
            free(new as *mut ::core::ffi::c_void);
        } else {
            '_fail: {
                if modifiers & FORMAT_SESSIONS as u64 != 0 {
                    value = format_loop_sessions(es, copy, sc);
                    if !value.is_null() {
                        break '_done;
                    }
                } else if modifiers & FORMAT_WINDOWS as u64 != 0 {
                    value = format_loop_windows(es, copy, sc);
                    if !value.is_null() {
                        break '_done;
                    }
                } else if modifiers & FORMAT_PANES as u64 != 0 {
                    value = format_loop_panes(es, copy, sc);
                    if !value.is_null() {
                        break '_done;
                    }
                } else if modifiers & FORMAT_CLIENTS as u64 != 0 {
                    value = format_loop_clients(es, copy, sc);
                    if !value.is_null() {
                        break '_done;
                    }
                } else if modifiers & FORMAT_OPTIONS as u64 != 0 {
                    value = format_loop_options(es, copy, loop_flags.as_ptr());
                    if !value.is_null() {
                        break '_done;
                    }
                } else if modifiers as u64 & FORMAT_ENVIRON != 0 {
                    value = format_loop_environ(es, copy, loop_flags.as_ptr());
                    if !value.is_null() {
                        break '_done;
                    }
                } else if modifiers & FORMAT_WINDOW_NAME as u64 != 0 {
                    value = format_window_name(es, copy);
                    if !value.is_null() {
                        break '_done;
                    }
                } else if modifiers & FORMAT_SESSION_NAME as u64 != 0 {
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
                } else if modifiers & FORMAT_REPEAT as u64 != 0 {
                    let Some((chosen_left, chosen_right)) = format_choose(es, copy, true) else {
                        format_log(es, b"format_replace\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                            message.bytes(b"repeat syntax error: ");
                            message.c_str(copy);
                        });
                        break '_fail;
                    };
                    left = chosen_left;
                    right = chosen_right;
                    's_1226: {
                        let repeat_value = owned_format_input(right);
                        match strtonum_bytes(repeat_value.as_bytes(), 1, FORMAT_MAX_REPEAT as i64) {
                            Err(_) => value = xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char),
                            Ok(repeat) => {
                                nrep = repeat as u32;
                                value = xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
                                i = 0 as u32;
                                loop {
                                    if i >= nrep {
                                        break 's_1226;
                                    }
                                    if !format_check_time(&mut *es, Some(&mut check)) {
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
                                        i = i + 1;
                                    }
                                }
                            }
                        }
                    }
                    free(right as *mut ::core::ffi::c_void);
                    free(left as *mut ::core::ffi::c_void);
                    break '_done;
                } else if modifiers & FORMAT_NOT as u64 != 0 {
                    value = format_bool_op_1(es, copy, true);
                    break '_done;
                } else if modifiers & FORMAT_NOT_NOT as u64 != 0 {
                    value = format_bool_op_1(es, copy, false);
                    break '_done;
                } else if !bool_op_n.is_null() {
                    if (*bool_op_n).name == b"||" {
                        value = format_bool_op_n(es, copy, false);
                    } else if (*bool_op_n).name == b"&&" {
                        value = format_bool_op_n(es, copy, true);
                    }
                    break '_done;
                } else if !cmp.is_null() {
                    let Some((chosen_left, chosen_right)) = format_choose(es, copy, true) else {
                        format_log(es, b"format_replace\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                            message.bytes(b"compare ");
                            message.bytes(&(*cmp).name);
                            message.bytes(b" syntax error: ");
                            message.c_str(copy);
                        });
                        break '_fail;
                    };
                    left = chosen_left;
                    right = chosen_right;
                    format_log(es, b"format_replace\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                        message.bytes(b"compare ");
                        message.bytes(&(*cmp).name);
                        message.bytes(b" left is: ");
                        message.c_str(left);
                    });
                    format_log(es, b"format_replace\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                        message.bytes(b"compare ");
                        message.bytes(&(*cmp).name);
                        message.bytes(b" right is: ");
                        message.c_str(right);
                    });
                    let name = &(*cmp).name;
                    if name == b"m" {
                        value = format_match(cmp, left, right);
                    } else {
                        let order = CStr::from_ptr(left).cmp(CStr::from_ptr(right));
                        let result = match name.as_bytes() {
                            b"==" => order.is_eq(),
                            b"!=" => order.is_ne(),
                            b"<" => order.is_lt(),
                            b">" => order.is_gt(),
                            b"<=" => order.is_le(),
                            b">=" => order.is_ge(),
                            _ => false,
                        };
                        value = xstrdup(if result { c"1".as_ptr() } else { c"0".as_ptr() });
                    }
                    free(right as *mut ::core::ffi::c_void);
                    free(left as *mut ::core::ffi::c_void);
                    break '_done;
                } else {
                    if *copy as i32 == '?' as i32 {
                        value = format_condition(es, ft, copy, modifiers, time_format);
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
            free(copy0 as *mut ::core::ffi::c_void);
            free(time_format as *mut ::core::ffi::c_void);
            return -1 as i32;
        }
    }
    if modifiers & FORMAT_EXPAND as u64 != 0 {
        new = format_expand1(es, value);
        free(value as *mut ::core::ffi::c_void);
        value = new;
    } else if modifiers & FORMAT_EXPANDTIME as u64 != 0 {
        format_copy_state(&mut next, &*es, FORMAT_EXPAND_TIME);
        new = format_expand1(&raw mut next, value);
        free(value as *mut ::core::ffi::c_void);
        value = new;
    }
    for &substitution in &sub {
        let expanded_left = format_expand1_bytes(es, (*substitution).argument(0));
        let expanded_right = format_expand1_bytes(es, (*substitution).argument(1));
        let left_argument = literal_value(&expanded_left);
        let right_argument = literal_value(&expanded_right);
        new = format_sub(substitution, value, left_argument.as_ptr(), right_argument.as_ptr());
        format_log(es, b"format_replace\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            message.bytes(b"substitute '");
            message.bytes(&expanded_left);
            message.bytes(b"' to '");
            message.bytes(&expanded_right);
            message.bytes(b"': ");
            message.c_str(new);
        });
        free(value as *mut ::core::ffi::c_void);
        value = new;
    }
    if limit > 0 as i32 {
        new = format_trim_left(value, limit as u32);
        if let Some(marker) = marker
            .as_ref()
            .filter(|_| strcmp(new, value) != 0)
        {
            free(value as *mut ::core::ffi::c_void);
            let mut marked = Vec::new();
            append_c_string_bytes(&mut marked, new);
            marked.extend_from_slice(marker);
            value = format_bytes(&marked);
            free(new as *mut ::core::ffi::c_void);
        } else {
            free(value as *mut ::core::ffi::c_void);
            value = new;
        }
        format_log(es, b"format_replace\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            write!(message, "applied length limit {limit}: ");
            message.c_str(value);
        });
    } else if limit < 0 as i32 {
        new = format_trim_right(value, -limit as u32);
        if let Some(marker) = marker
            .as_ref()
            .filter(|_| strcmp(new, value) != 0)
        {
            free(value as *mut ::core::ffi::c_void);
            let mut marked = marker.to_vec();
            append_c_string_bytes(&mut marked, new);
            value = format_bytes(&marked);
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
    if width != 0 {
        new = if width > 0 {
            utf8_padcstr(value, width as u32)
        } else {
            utf8_rpadcstr(value, -width as u32)
        };
        free(value as *mut ::core::ffi::c_void);
        value = new;
        format_log(es, b"format_replace\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            write!(message, "applied padding width {width}: ");
            message.c_str(value);
        });
    }
    if modifiers & FORMAT_LENGTH as u64 != 0 {
        xasprintf(&raw mut new, b"%zu\0".as_ptr() as *const ::core::ffi::c_char, strlen(value));
        free(value as *mut ::core::ffi::c_void);
        value = new;
        format_log(es, b"format_replace\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            message.bytes(b"replacing with length: ");
            message.c_str(new);
        });
    }
    if modifiers & FORMAT_WIDTH as u64 != 0 {
        xasprintf(&raw mut new, b"%u\0".as_ptr() as *const ::core::ffi::c_char, format_width(value));
        free(value as *mut ::core::ffi::c_void);
        value = new;
        format_log(es, b"format_replace\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            message.bytes(b"replacing with width: ");
            message.c_str(new);
        });
    }
    append_c_string_bytes(buffer, value);
    format_log(es, b"format_replace\0".as_ptr() as *const ::core::ffi::c_char, |message| {
        message.bytes(b"replaced '");
        message.c_str(copy0);
        message.bytes(b"' with '");
        message.c_str(value);
        message.bytes(b"'");
    });
    free(value as *mut ::core::ffi::c_void);
    free(copy0 as *mut ::core::ffi::c_void);
    free(time_format as *mut ::core::ffi::c_void);
    return 0 as i32;
}
fn format_alias(byte: u8) -> Option<&'static [u8]> {
    match byte {
        b'D' => Some(b"pane_id"),
        b'F' => Some(b"window_flags"),
        b'H' => Some(b"host"),
        b'I' => Some(b"window_index"),
        b'P' => Some(b"pane_index"),
        b'S' => Some(b"session_name"),
        b'T' => Some(b"pane_title"),
        b'W' => Some(b"window_name"),
        b'h' => Some(b"host_short"),
        _ => None,
    }
}

unsafe fn format_expand1_bytes(es: *mut format_expand_state, input: &[u8]) -> BString {
    let ft = (*es).ft;
    let input = c_string_bytes(input);
    if input.is_empty() || !format_check_time(&mut *es, None) {
        return BString::default();
    }
    if (*es).r#loop == FORMAT_LOOP_LIMIT as u32 {
        format_log(es, c"format_expand1".as_ptr(), |message| {
            write!(message, "reached loop limit ({})", FORMAT_LOOP_LIMIT as u32);
        });
        return BString::default();
    }

    (*es).r#loop += 1;
    format_log(es, c"format_expand1".as_ptr(), |message| {
        message.bytes(b"expanding format: ");
        message.bytes(input);
    });

    let mut time_expanded = [0 as ::core::ffi::c_char; 8192];
    let input = if (*es).flags & FORMAT_EXPAND_TIME != 0 && input.contains(&b'%') {
        if (*es).time == 0 {
            (*es).time = time(ptr::null_mut());
            localtime_r(&raw mut (*es).time, &raw mut (*es).tm);
        }
        let format = build_c_string_or_fatal(|message| message.bytes(input));
        if format_strftime(time_expanded.as_mut_ptr(), time_expanded.len(), format.as_ptr(), &raw mut (*es).tm)
            == 0
        {
            format_log(es, c"format_expand1".as_ptr(), |message| message.bytes(b"format is too long"));
            (*es).r#loop -= 1;
            return BString::default();
        }
        let expanded = std::slice::from_raw_parts(
            time_expanded
                .as_ptr()
                .cast(),
            time_expanded.len(),
        );
        let expanded = c_string_bytes(expanded);
        if format_logging(&*ft) != 0 && expanded != input {
            format_log(es, c"format_expand1".as_ptr(), |message| {
                message.bytes(b"after time expanded: ");
                message.bytes(expanded);
            });
        }
        expanded
    } else {
        input
    };

    let mut buffer = Vec::with_capacity(input.len());
    let mut offset = 0;
    let mut style_end = None;
    while offset < input.len() {
        if input[offset] != b'#' {
            buffer.push(input[offset]);
            offset += 1;
            continue;
        }
        offset += 1;
        if offset == input.len() {
            break;
        }

        let byte = input[offset];
        offset += 1;
        match byte {
            b'(' => {
                let command_start = offset;
                let mut brackets = 1;
                while offset < input.len() && brackets != 0 {
                    match input[offset] {
                        b'(' => brackets += 1,
                        b')' => brackets -= 1,
                        _ => {}
                    }
                    offset += 1;
                }
                if brackets != 0 {
                    break;
                }
                let command = &input[command_start..offset - 1];
                format_log(es, c"format_expand1".as_ptr(), |message| {
                    message.bytes(b"found #(): ");
                    message.bytes(command);
                });
                if (*ft).flags & FORMAT_NOJOBS == 0 && (*es).flags & FORMAT_EXPAND_NOJOBS == 0 {
                    let command = build_c_string_or_fatal(|message| message.bytes(command));
                    let output = format_job_get(es, command.as_ptr());
                    append_c_string_bytes(&mut buffer, output);
                    free(output.cast());
                } else {
                    format_log(es, c"format_expand1".as_ptr(), |message| message.bytes(b"#() is disabled"));
                }
                continue;
            }
            b'{' => {
                let Some(end) = format_skip_bytes(Some(&mut *es), input, offset - 2, b"}") else {
                    break;
                };
                let key = &input[offset..end];
                format_log(es, c"format_expand1".as_ptr(), |message| {
                    message.bytes(b"found #{}: ");
                    message.bytes(key);
                });
                let key = build_c_string_or_fatal(|message| message.bytes(key));
                if format_replace(
                    es,
                    key.as_ptr(),
                    key.as_bytes()
                        .len(),
                    &mut buffer,
                ) != 0
                {
                    break;
                }
                offset = end + 1;
                continue;
            }
            b'[' | b'#' => {
                let mut marker = offset - usize::from(byte == b'[');
                let mut marker_len = 2 - usize::from(byte == b'[');
                while input.get(marker) == Some(&b'#') {
                    marker += 1;
                    marker_len += 1;
                }
                if input.get(marker) == Some(&b'[') {
                    style_end = format_skip_bytes(Some(&mut *es), input, offset - 2, b"]");
                    format_log(es, c"format_expand1".as_ptr(), |message| {
                        write!(message, "found #*{marker_len}[")
                    });
                    buffer.extend_from_slice(&input[offset - 2..offset - 2 + marker_len + 1]);
                    offset = marker + 1;
                    continue;
                }
            }
            b'}' | b',' => {}
            _ => {
                let alias = style_end
                    .is_none_or(|end| offset > end)
                    .then(|| format_alias(byte))
                    .flatten();
                if let Some(alias) = alias {
                    format_log(es, c"format_expand1".as_ptr(), |message| {
                        message.bytes(b"found #");
                        message.bytes(&[byte]);
                        message.bytes(b": ");
                        message.bytes(alias);
                    });
                    let key = build_c_string_or_fatal(|message| message.bytes(alias));
                    if format_replace(es, key.as_ptr(), alias.len(), &mut buffer) != 0 {
                        break;
                    }
                    continue;
                }
                buffer.extend_from_slice(&[b'#', byte]);
                continue;
            }
        }
        format_log(es, c"format_expand1".as_ptr(), |message| {
            message.bytes(b"found #");
            message.bytes(&[byte]);
        });
        buffer.push(byte);
    }

    format_log(es, c"format_expand1".as_ptr(), |message| {
        message.bytes(b"result is: ");
        message.bytes(&buffer);
    });
    (*es).r#loop -= 1;
    buffer.into()
}

unsafe fn format_expand1(
    es: *mut format_expand_state,
    format: *const ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let format = owned_format_input(format);
    let expanded = format_expand1_bytes(es, format.as_bytes());
    format_bytes(&expanded)
}

impl format_tree {
    fn expand_with_flags(&mut self, format: &[u8], flags: i32) -> BString {
        // SAFETY: the state borrows this tree for the synchronous expansion and
        // callbacks follow the tree's existing reentry contract.
        unsafe {
            let mut state: format_expand_state = mem::zeroed();
            state.ft = self;
            state.flags = flags;
            state.start_time = get_timer();
            format_expand1_bytes(&raw mut state, format)
        }
    }

    /// Expands raw format bytes and owns the resulting bytes.
    pub fn expand(&mut self, format: &[u8]) -> BString {
        self.expand_with_flags(format, 0)
    }

    /// Expands raw format bytes after applying strftime substitutions.
    pub fn expand_time(&mut self, format: &[u8]) -> BString {
        self.expand_with_flags(format, FORMAT_EXPAND_TIME)
    }
}

pub unsafe fn format_expand_time(
    ft: *mut format_tree,
    fmt: *const ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let format = owned_format_input(fmt);
    let expanded = (&mut *ft).expand_time(format.as_bytes());
    format_bytes(&expanded)
}
pub unsafe fn format_expand(ft: *mut format_tree, fmt: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char {
    let format = owned_format_input(fmt);
    let expanded = (&mut *ft).expand(format.as_bytes());
    format_bytes(&expanded)
}

/// Expands one format against explicit target objects and owns the result.
pub unsafe fn format_single_bytes(
    core: CoreHandle,
    item: *mut cmdq_item,
    format: &[u8],
    client: *mut client,
    session: *mut session,
    winlink: *mut winlink,
    pane: *mut window_pane,
) -> BString {
    let tree = format_create_defaults(core, item, client, session, winlink, pane);
    let expanded = (&mut *tree).expand(format);
    format_free(tree);
    expanded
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
    let format = owned_format_input(fmt);
    let expanded = format_single_bytes(core, item, format.as_bytes(), c, s, wl, wp);
    format_bytes(&expanded)
}

/// Expands one format without jobs and owns the result.
pub unsafe fn format_single_no_jobs_bytes(
    item: *mut cmdq_item,
    format: &[u8],
    client: *mut client,
    session: *mut session,
    winlink: *mut winlink,
    pane: *mut window_pane,
) -> BString {
    let tree = format_create_defaults_no_jobs(item, client, session, winlink, pane);
    let expanded = (&mut *tree).expand(format);
    format_free(tree);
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
    let format = owned_format_input(fmt);
    let expanded = format_single_no_jobs_bytes(item, format.as_bytes(), c, s, wl, wp);
    format_bytes(&expanded)
}

/// Expands one format using a find state and owns the result.
pub unsafe fn format_single_from_state_bytes(
    core: CoreHandle,
    item: *mut cmdq_item,
    format: &[u8],
    client: *mut client,
    state: &cmd_find_state,
) -> BString {
    format_single_bytes(core, item, format, client, state.session(), state.winlink(), state.pane())
}

pub unsafe fn format_single_from_state(
    core: CoreHandle,
    item: *mut cmdq_item,
    fmt: *const ::core::ffi::c_char,
    c: *mut client,
    state: &cmd_find_state,
) -> *mut ::core::ffi::c_char {
    let format = owned_format_input(fmt);
    let expanded = format_single_from_state_bytes(core, item, format.as_bytes(), c, state);
    format_bytes(&expanded)
}

/// Expands one format using a find state without jobs and owns the result.
pub unsafe fn format_single_from_state_no_jobs_bytes(
    item: *mut cmdq_item,
    format: &[u8],
    client: *mut client,
    state: &cmd_find_state,
) -> BString {
    format_single_no_jobs_bytes(item, format, client, state.session(), state.winlink(), state.pane())
}

pub unsafe fn format_single_from_state_no_jobs(
    item: *mut cmdq_item,
    fmt: *const ::core::ffi::c_char,
    c: *mut client,
    state: &cmd_find_state,
) -> *mut ::core::ffi::c_char {
    let format = owned_format_input(fmt);
    let expanded = format_single_from_state_no_jobs_bytes(item, format.as_bytes(), c, state);
    format_bytes(&expanded)
}

/// Expands one format using the queue target and owns the result.
pub unsafe fn format_single_from_target_bytes(core: CoreHandle, item: *mut cmdq_item, format: &[u8]) -> BString {
    let target_client = cmdq_get_target_client(item);
    format_single_from_state_bytes(core, item, format, target_client, cmdq_get_target(item))
}

pub unsafe fn format_single_from_target(
    core: CoreHandle,
    item: *mut cmdq_item,
    fmt: *const ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let format = owned_format_input(fmt);
    let expanded = format_single_from_target_bytes(core, item, format.as_bytes());
    format_bytes(&expanded)
}

/// Expands one format using the queue target without jobs and owns the result.
pub unsafe fn format_single_from_target_no_jobs_bytes(item: *mut cmdq_item, format: &[u8]) -> BString {
    let target_client = cmdq_get_target_client(item);
    format_single_from_state_no_jobs_bytes(item, format, target_client, cmdq_get_target(item))
}

pub unsafe fn format_single_from_target_no_jobs(
    item: *mut cmdq_item,
    fmt: *const ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let format = owned_format_input(fmt);
    let expanded = format_single_from_target_no_jobs_bytes(item, format.as_bytes());
    format_bytes(&expanded)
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
        ptr::null_mut()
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
    state: &cmd_find_state,
) -> *mut format_tree {
    format_create_defaults(core, item, c, state.session(), state.winlink(), state.pane())
}

pub unsafe fn format_create_from_state_no_jobs(
    item: *mut cmdq_item,
    c: *mut client,
    state: &cmd_find_state,
) -> *mut format_tree {
    format_create_defaults_no_jobs(item, c, state.session(), state.winlink(), state.pane())
}

pub unsafe fn format_create_from_target(core: CoreHandle, item: *mut cmdq_item) -> *mut format_tree {
    let tc = cmdq_get_target_client(item);
    format_create_from_state(core, item, tc, cmdq_get_target(item))
}

pub unsafe fn format_create_from_target_no_jobs(item: *mut cmdq_item) -> *mut format_tree {
    let tc = cmdq_get_target_client(item);
    format_create_from_state_no_jobs(item, tc, cmdq_get_target(item))
}
pub unsafe fn format_defaults(
    mut ft: *mut format_tree,
    mut c: *mut client,
    mut s: *mut session,
    mut wl: *mut winlink,
    mut wp: *mut window_pane,
) {
    let mut pb: *mut paste_buffer = ptr::null_mut();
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
        let session = &*s;
        wl = session.current();
    }
    if wp.is_null() && !wl.is_null() {
        let winlink = &*wl;
        let window = winlink.window();
        let window = &*window;
        wp = window.active();
    }
    if !c.is_null() {
        format_defaults_client(
            &mut *ft,
            c,
            (*c).session
                .as_ref(),
        );
    }
    if !s.is_null() {
        format_defaults_session(&mut *ft, &*s);
    }
    if !wl.is_null() {
        format_defaults_winlink(ft, wl);
    }
    if !wp.is_null() {
        format_defaults_pane(ft, wp);
    }
    pb = paste_get_top(ptr::null_mut());
    if !pb.is_null() {
        format_defaults_paste_buffer(ft, pb);
    }
}
fn format_defaults_session(tree: &mut format_tree, session: &session) {
    tree.set_session(Some(session));
}
fn format_defaults_client(tree: &mut format_tree, client: *mut client, session: Option<&session>) {
    if tree
        .session()
        .is_null()
    {
        tree.set_session(session);
    }
    tree.c = client;
}
pub unsafe fn format_defaults_window(mut ft: *mut format_tree, mut w: *mut window) {
    (*ft).set_window(w.as_ref());
}
unsafe fn format_defaults_winlink(mut ft: *mut format_tree, mut wl: *mut winlink) {
    if (*ft)
        .window()
        .is_null()
    {
        let winlink = &*wl;
        format_defaults_window(ft, winlink.window());
    }
    (*ft).set_winlink(wl.as_ref());
}
pub unsafe fn format_defaults_pane(mut ft: *mut format_tree, mut wp: *mut window_pane) {
    let mut wme: *mut window_mode_entry = ptr::null_mut();
    if (*ft)
        .window()
        .is_null()
    {
        let pane = &*wp;
        format_defaults_window(ft, pane.window());
    }
    (*ft).set_pane(wp.as_ref());
    let pane = &*wp;
    wme = pane.current_mode();
    if !wme.is_null() {
        crate::mux::window::window_mode_call(wme, |mode| mode.formats(wme, ft));
    }
}
pub unsafe fn format_defaults_paste_buffer(mut ft: *mut format_tree, mut pb: *mut paste_buffer) {
    (*ft).pb = pb;
}
fn format_is_word_separator(word_separators: &[u8], cell: &Cell) -> bool {
    // SAFETY: the temporary is NUL-terminated for this call and `cell.character` is live.
    let listed = unsafe {
        utf8_cstrhas(
            build_c_string_or_fatal(|message| message.bytes(word_separators)).as_ptr(),
            ptr::from_ref(&cell.character),
        ) != 0
    };
    listed
        || cell
            .flags
            .contains(CellFlags::TAB)
        || cell
            .character
            .len()
            == 1
            && cell
                .character
                .first_byte()
                == b' '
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
                        + appended.len()) as usize,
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
pub unsafe fn format_grid_word(gd: *mut Grid, mut x: u32, mut y: u32) -> Option<CString> {
    let mut gc = Cell::default();
    // SAFETY: global session options are live while format callbacks run.
    let options = &mut *global_s_options;
    let word_separators = options.string(b"word-separators");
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
            && format_is_word_separator(&word_separators, &gc)
        {
            found = true;
            break;
        }
        if x == 0 as u32 {
            if y == 0 as u32 {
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
            if x == 0 as u32 {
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
            if end == 0 as u32 || x == end - 1 {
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
                x = 0 as u32;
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
        if format_is_word_separator(&word_separators, &gc) {
            break;
        }
        cells.push(&gc.character);
    }
    cells.into_value()
}

/// The line at the given coordinate, up to its last used cell.
pub unsafe fn format_grid_line(gd: *mut Grid, y: u32) -> Option<CString> {
    let mut gc = Cell::default();
    let mut cells = GridCells::new();

    let mut x = 0 as u32;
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
                utf8_set(&raw mut tab, '\t' as u8);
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
pub unsafe fn format_grid_hyperlink(gd: *mut Grid, mut x: u32, y: u32, s: *mut Screen) -> Option<CString> {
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
        if x == 0 as u32 {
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

pub const PANE_MINIMUM: i32 = 1 as i32;

pub const WINDOW_PANE_NO_MODE: i32 = 0 as i32;
pub const WINDOW_ZOOMED: i32 = 0x8 as i32;
pub const WINLINK_BELL: i32 = 0x1 as i32;
pub const WINLINK_ACTIVITY: i32 = 0x2 as i32;
pub const WINLINK_SILENCE: i32 = 0x4 as i32;
pub const WINLINK_ALERTFLAGS: i32 = WINLINK_BELL | WINLINK_ACTIVITY | WINLINK_SILENCE;
pub const WINDOW_SIZE_MANUAL: i32 = 2 as i32;
pub const PANE_STATUS_TOP: i32 = 1 as i32;
pub const PANE_STATUS_BOTTOM: i32 = 2 as i32;
pub const PANE_SCROLLBARS_ALWAYS: i32 = 2 as i32;
pub const LAYOUT_CELL_FLOATING: i32 = 0x1 as i32;
pub const CLIENT_EXIT: i32 = 0x4 as i32;
pub const CLIENT_REDRAWSTATUS: i32 = 0x10 as i32;
pub const CLIENT_SUSPENDED: i32 = 0x40 as i32;
pub const CLIENT_DEAD: i32 = 0x200 as i32;
pub const CLIENT_READONLY: i32 = 0x800 as i32;
pub const CLIENT_CONTROL: i32 = 0x2000 as i32;
pub const CLIENT_UTF8: i32 = 0x10000 as i32;
pub const CLIENT_CONTROL_NEWLAYOUTS: u64 = 0x800000000 as u64;
pub const CLIENT_UNATTACHEDFLAGS: i32 = CLIENT_DEAD | CLIENT_SUSPENDED | CLIENT_EXIT;
pub const FORMAT_STATUS: i32 = 0x1 as i32;
pub const FORMAT_FORCE: i32 = 0x2 as i32;
pub const FORMAT_NOJOBS: i32 = 0x4 as i32;
pub const FORMAT_VERBOSE: i32 = 0x8 as i32;
pub const FORMAT_NONE: i32 = 0 as i32;
pub const FORMAT_PANE: u32 = 0x80000000 as u32;
pub const FORMAT_WINDOW: u32 = 0x40000000 as u32;
pub const JOB_NOWAIT: i32 = 0x1 as i32;
pub const LAYOUT_CUSTOM_OLD_FORMAT: i32 = 0x1 as i32;

#[cfg(test)]
mod tests {
    use super::*;

    mod expansion_bytes {
        use super::*;
        use crate::app::server::tests::message::global_options_guard;
        use crate::config::options::{options_create, options_free};

        fn exercise_expansion_methods() {
            unsafe {
                let _guard = global_options_guard();
                global_options = options_create(None);
                global_w_options = options_create(None);
                global_s_options = options_create(None);
                global_environ = Box::into_raw(Box::<Environment>::default());

                let tree = format_create_no_jobs(ptr::null_mut(), ptr::null_mut(), 0, 0);
                let format_tree = &mut *tree;
                format_tree.add(b"raw", |message| message.bytes(b"caf\xe9 \xff"));
                assert_eq!(
                    format_tree
                        .expand(b"")
                        .as_slice(),
                    b""
                );
                assert_eq!(
                    format_tree
                        .expand(b"#{raw}")
                        .as_slice(),
                    b"caf\xe9 \xff"
                );
                assert_eq!(
                    format_tree
                        .expand(b"#{q:raw}")
                        .as_slice(),
                    b"caf\xe9\\ \xff"
                );
                assert_eq!(
                    format_tree
                        .expand(b"#{?raw,yes,no}")
                        .as_slice(),
                    b"yes"
                );
                assert_eq!(
                    format_tree
                        .expand(b"head\0#{raw}tail")
                        .as_slice(),
                    b"head"
                );
                assert_eq!(
                    format_tree
                        .expand(b"#{missing}")
                        .as_slice(),
                    b""
                );
                // A key named like a modifier that takes arguments ends the text right after it.
                format_tree.add(b"V", |message| message.bytes(b"#0"));
                assert_eq!(
                    format_tree
                        .expand(b"#{V} #{w:V}")
                        .as_slice(),
                    b"#0 2"
                );
                assert_eq!(
                    format_tree
                        .expand_time(b"")
                        .as_slice(),
                    b""
                );
                assert_eq!(
                    format_tree
                        .expand_time(b"\xff")
                        .as_slice(),
                    b"\xff"
                );
                assert_eq!(
                    format_tree
                        .expand_time(b"head\0tail")
                        .as_slice(),
                    b"head"
                );
                assert_eq!(
                    format_tree
                        .expand_time(b"#{missing}")
                        .as_slice(),
                    b""
                );

                format_free(tree);
                options_free(global_options);
                options_free(global_w_options);
                options_free(global_s_options);
                drop(Box::from_raw(global_environ));
                global_options = ptr::null_mut();
                global_w_options = ptr::null_mut();
                global_s_options = ptr::null_mut();
                global_environ = ptr::null_mut();
            }
        }

        #[test]
        fn expansion_methods_keep_raw_bytes_and_c_string_boundaries() {
            exercise_expansion_methods()
        }

        #[test]
        fn byte_truth_rule_cuts_at_nul() {
            assert!(!format_true_bytes(b""));
            assert!(!format_true_bytes(b"0"));
            assert!(!format_true_bytes(b"0\0true"));
            assert!(format_true_bytes(b"00"));
            assert!(format_true_bytes(b"\xff"));
        }

        #[test]
        fn byte_quoting_preserves_non_utf8() {
            assert_eq!(quote_shell(b"a b\xff").as_slice(), b"a\\ b\xff");
            assert_eq!(quote_shell_single(b"it's\xff").as_slice(), b"'it'\\''s\xff'");
            assert_eq!(quote_style(b"a#\xff").as_slice(), b"a##\xff");
        }
    }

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
                let ft = format_create_no_jobs(ptr::null_mut(), ptr::null_mut(), 0, 0);
                let tree = &mut *ft;
                tree.add(KEY, |message| message.bytes(EXISTING));
                arm_interposer();
                tree.add(KEY, |message| message.bytes(&text));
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

        use core::sync::atomic::{AtomicUsize, Ordering};
        use std::ffi::{CStr, CString};
        use std::sync::Once;

        use super::super::*;

        /// One entry exactly as the tree stores it: raw key bytes, the value if one is
        /// resolved, the timestamp, and whether a lazy callback is still attached.
        type Stored = (Vec<u8>, Option<Vec<u8>>, i64, bool);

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
        static METHOD_SOURCE: LazySource = LazySource::new(Some(c"method value"));

        fn string_source_cb(_ft: *mut format_tree) -> Option<CString> {
            STRING_SOURCE.produce()
        }

        fn null_source_cb(_ft: *mut format_tree) -> Option<CString> {
            NULL_SOURCE.produce()
        }

        fn empty_source_cb(_ft: *mut format_tree) -> Option<CString> {
            EMPTY_SOURCE.produce()
        }

        fn each_source_cb(_ft: *mut format_tree) -> Option<CString> {
            EACH_SOURCE.produce()
        }

        fn merge_source_cb(_ft: *mut format_tree) -> Option<CString> {
            MERGE_SOURCE.produce()
        }

        fn replaced_source_cb(_ft: *mut format_tree) -> Option<CString> {
            REPLACED_SOURCE.produce()
        }

        fn method_source_cb(_ft: *mut format_tree) -> Option<CString> {
            METHOD_SOURCE.produce()
        }

        /// Walks the whole tree and keeps every pair in the order it was reported.
        unsafe fn collect(ft: *mut format_tree) -> Vec<Reported> {
            let mut collected: Vec<Reported> = Vec::new();
            unsafe {
                (&mut *ft).each(|key, value| {
                    collected.push((key.to_vec(), value.map(|value| value.to_vec())));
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
            unsafe { format_create_no_jobs(ptr::null_mut(), ptr::null_mut(), 0, 0) }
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
            unsafe { (&mut *ft).add(key, |message| message.bytes(value)) };
        }

        unsafe fn add_time(ft: *mut format_tree, key: &[u8], seconds: i64) {
            unsafe { (&mut *ft).add_time(key, seconds) };
        }

        unsafe fn add_lazy(ft: *mut format_tree, key: &[u8], cb: StringCallback) {
            unsafe { (&mut *ft).add_cb(key, cb) };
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

                (&mut *ft).resolve_entry(0);
                (&mut *ft).resolve_entry(0);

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

                (&mut *ft).resolve_entry(0);
                (&mut *ft).resolve_entry(0);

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
                (&mut *ft).resolve_entry(0);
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
                (&mut *ft).merge(&*from);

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

        #[test]
        fn byte_methods_cover_owned_values_lookup_iteration_callbacks_and_merge() {
            arm_builtin_table();
            unsafe {
                let source = tree();
                let source_tree = &mut *source;
                source_tree.add_owned(b"merged", BString::from(b"copied".as_slice()));

                let ft = tree();
                let tree = &mut *ft;
                tree.add(b"built", |message| message.bytes(b"raw\xff\0ignored"));
                tree.add_owned(b"\xffkey\0ignored", BString::from(b"\xfevalue\0ignored".as_slice()));
                tree.add_owned(b"empty", BString::from(b"".as_slice()));
                tree.add_owned(b"", BString::from(b"nameless".as_slice()));
                tree.add_time(b"stamp", 42);
                tree.add_cb(b"lazy", method_source_cb);
                tree.merge(source_tree);

                let built = tree.get(b"built");
                assert_eq!(
                    built
                        .as_ref()
                        .map(|value| value.as_slice()),
                    Some(b"raw\xff".as_slice())
                );
                let owned = tree.get(b"\xffkey\0different tail");
                assert_eq!(
                    owned
                        .as_ref()
                        .map(|value| value.as_slice()),
                    Some(b"\xfevalue".as_slice())
                );
                let empty = tree.get(b"empty");
                assert_eq!(
                    empty
                        .as_ref()
                        .map(|value| value.as_slice()),
                    Some(b"".as_slice())
                );
                let nameless = tree.get(b"");
                assert_eq!(
                    nameless
                        .as_ref()
                        .map(|value| value.as_slice()),
                    Some(b"nameless".as_slice())
                );
                let stamp = tree.get(b"stamp");
                assert_eq!(
                    stamp
                        .as_ref()
                        .map(|value| value.as_slice()),
                    Some(b"42".as_slice())
                );
                let lazy = tree.get(b"lazy");
                assert_eq!(
                    lazy.as_ref()
                        .map(|value| value.as_slice()),
                    Some(b"method value".as_slice())
                );
                assert_eq!(METHOD_SOURCE.calls(), 1);
                assert!(
                    tree.get(b"missing")
                        .is_none()
                );

                let mut iterated = None;
                tree.each(|key, value| {
                    if &key[..] == b"\xffkey" {
                        iterated = value.map(|value| value.to_vec());
                    }
                });
                assert_eq!(iterated, Some(b"\xfevalue".to_vec()));

                let merged = tree.get(b"merged");
                assert_eq!(
                    merged
                        .as_ref()
                        .map(|value| value.as_slice()),
                    Some(b"copied".as_slice())
                );
                format_free(ft);
                format_free(source);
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

            let gd = grid_create(LINE_CELLS as u32, 1, 0);
            for (x, byte) in line_bytes()
                .into_iter()
                .enumerate()
            {
                put_cell(gd, x as u32, &[byte], 1);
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

            let gd = grid_create(4, 1, 0);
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
            let gd = grid_create(8, 1, 0);
            put_cell(gd, 0, b"", 2);
            put_cell(gd, 1, b"c", 1);
            let leading = unsafe { format_grid_line(gd, 0) };
            assert_eq!(
                leading.map(|value| value.into_bytes()),
                Some(Vec::new()),
                "a leading zero-size cell removed the value",
            );
            unsafe { grid_destroy(gd) };

            let gd = grid_create(8, 1, 0);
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

        fn put_cell(gd: *mut Grid, x: u32, bytes: &[u8], width: u8) {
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
                    global_s_options = options_create(None);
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
                    global_s_options = ptr::null_mut();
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
            fn new(sx: u32, sy: u32) -> Self {
                let guard = global_options_guard();
                unsafe {
                    assert!(global_s_options.is_null(), "another test left session options behind",);
                    global_s_options = options_create(None);
                    let entry = options_search(c"word-separators".as_ptr());
                    assert!(!entry.is_null(), "word-separators is not a known option");
                    assert!(
                        !options_default(global_s_options, entry).is_null(),
                        "word-separators has no default",
                    );
                    Self {
                        gd: grid_create(sx, sy, 0 as u32),
                        _options: guard,
                    }
                }
            }

            /// Writes `text`'s bytes one per cell, as a run of plain single-width
            /// characters.
            fn write(&self, x: u32, y: u32, text: &[u8]) {
                for (offset, byte) in text
                    .iter()
                    .enumerate()
                {
                    self.put(x + offset as u32, y, &[*byte], 1, CellFlags::empty());
                }
            }

            /// Writes one cell holding `bytes` as one character of `width` columns.
            fn put(&self, x: u32, y: u32, bytes: &[u8], width: u8, flags: CellFlags) {
                unsafe {
                    let mut gc = grid_default_cell;
                    gc.character = Utf8Char::from_parts(bytes, width);
                    gc.flags
                        .insert(flags);
                    grid_set_cell(self.gd, x, y, &raw const gc);
                }
            }

            fn wrap(&self, y: u32) {
                unsafe {
                    let gl = grid_get_line(self.gd, y);
                    (*gl)
                        .flags
                        .insert(LineFlags::WRAPPED);
                }
            }

            fn word(&self, x: u32, y: u32) -> Option<Vec<u8>> {
                unsafe { format_grid_word(self.gd, x, y).map(|value| value.into_bytes()) }
            }

            fn line(&self, y: u32) -> Option<Vec<u8>> {
                unsafe { format_grid_line(self.gd, y).map(|value| value.into_bytes()) }
            }
        }

        impl Drop for GridFixture {
            fn drop(&mut self) {
                unsafe {
                    grid_destroy(self.gd);
                    options_free(global_s_options);
                    global_s_options = ptr::null_mut();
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
        use std::ptr;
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
            JobHandle::new(ptr::dangling_mut::<job>())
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
                        ptr::null_mut(),
                        ptr::null_mut(),
                        ptr::null_mut(),
                        ptr::null(),
                        crate::process::job::JobCallbacks {
                            update: Some(Box::new(move |job, io| {
                                super::super::format_job_update(job, owner, io)
                            })),
                            complete: Some(Box::new(move |job, io| {
                                super::super::format_job_complete(job, owner, io)
                            })),
                            on_release: Some(Box::new(move || super::super::format_job_closed(owner))),
                        },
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
                crate::app::tmux::global_environ = ptr::null_mut();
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
            let ft = format_create_no_jobs(ptr::null_mut(), ptr::null_mut(), 0, flags);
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
            let native = built(|writer| {
                writer.bytes(b"format '");
                writer.bytes(value.as_bytes());
                writer.bytes(b"' found: ");
                writer.bytes(value.as_bytes());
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
                writer.bytes(text.as_bytes());
            });
            assert_eq!(signed, c_reference!(b"applied length limit %d: %s\0", limit, text.as_ptr()));

            let size = built(|writer| write!(writer, "found #*{n}["));
            assert_eq!(size, c_reference!(b"found #*%zu[\0", n));

            let narrow = built(|writer| {
                writer.bytes(b"found #");
                writer.narrow_char(ch);
                writer.bytes(b": ");
                writer.bytes(text.as_bytes());
            });
            assert_eq!(narrow, c_reference!(b"found #%c: %s\0", ch, text.as_ptr()));

            for precision in [0, 3, 10, 20, -1] {
                let native = built(|writer| {
                    writer.bytes(b"#");
                    writer.bytes_precision(spaces.as_bytes(), precision);
                    writer.bytes(text.as_bytes());
                });
                assert_eq!(
                    native,
                    c_reference!(b"#%.*s%s\0", precision, spaces.as_ptr(), text.as_ptr()),
                    "precision {precision}"
                );
            }

            let key = CString::new("inner{key}").unwrap();
            let precision_arg = built(|writer| {
                writer.bytes(b"found #{}: ");
                writer.bytes_precision(key.as_bytes(), n as c_int);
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
                // Wraps like C: this is an LCG, multiplied modulo 2^64.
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
                        append_fixed_float(writer, precision as u32, value);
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
                let ft = format_create_no_jobs(ptr::null_mut(), ptr::null_mut(), 0, 0);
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
                cfg_nfiles = table.len() as u32;
                let value = with_tree(|ft| {
                    // Armed as late as possible, so only the callback's own growth can
                    // match the refused size.
                    if arm {
                        arm_interposer();
                    }
                    format_cb_config_files(ft)
                });
                cfg_files = ptr::null_mut();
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
            // Armed as late as possible, so only the join's own growth can
            // match the refused size.
            if arm {
                arm_interposer();
            }
            Some(join_start_command_arguments(&owned))
        }

        /// One tree for one callback read. The tree has no client, item or jobs: these
        /// two callbacks read nothing else from it.
        unsafe fn with_tree(read: impl FnOnce(*mut format_tree) -> Option<CString>) -> Option<CString> {
            let ft = format_create_no_jobs(ptr::null_mut(), ptr::null_mut(), 0, 0);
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
