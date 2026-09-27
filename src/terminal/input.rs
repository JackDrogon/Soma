pub use crate::app::server_client::client;
use std::cell::RefCell;
use std::ptr::{self, NonNull};

use nix::errno::Errno;
use tokio::time::{Duration, Instant};

use crate::app::core::CoreHandle;
use crate::app::log::LogBytes;
use crate::command::cmd_find::cmd_find_from_pane;
pub use crate::command::cmd_find::cmd_find_state;
use crate::platform::base64::{b64_ntop, b64_pton};
use crate::platform::bytes::{ByteWriter, build_c_string_or_fatal, c_string_bytes};
use crate::platform::compat::strtonum::strtonum_bytes;
use crate::platform::is_c_space;
use crate::platform::libc_bindings::{free, time};
use crate::platform::opaque::OpaqueCString;
use crate::runtime::buffer::Buffer;
use crate::runtime::deadline::{
    DeadlineDispatchOrder, DeadlineKind, DeadlineOwner, DeadlineRevision, DueDeadline, InputDeadlineOwner,
};
pub use crate::terminal::screen_write::{InitTtyContext, ScreenWriter};
use crate::terminal::screen_write::{
    screen_write_alignmenttest, screen_write_alternateoff, screen_write_alternateon, screen_write_backspace,
    screen_write_carriagereturn, screen_write_clearcharacter, screen_write_clearendofline,
    screen_write_clearendofscreen, screen_write_clearhistory, screen_write_clearline, screen_write_clearscreen,
    screen_write_clearstartofline, screen_write_clearstartofscreen, screen_write_collect_add,
    screen_write_collect_end, screen_write_cursordown, screen_write_cursorleft, screen_write_cursormove,
    screen_write_cursorright, screen_write_cursorup, screen_write_deletecharacter, screen_write_deleteline,
    screen_write_end_sync, screen_write_fullredraw, screen_write_insertcharacter, screen_write_insertline,
    screen_write_linefeed, screen_write_mode_clear, screen_write_mode_set, screen_write_rawstring,
    screen_write_reset, screen_write_reverseindex, screen_write_scrolldown, screen_write_scrollregion,
    screen_write_scrollup, screen_write_setselection, screen_write_start_sync, screen_write_stop_sync,
};
pub use crate::terminal::tty::tty_code_code;
use crate::terminal::tty::{TtyFlags, tty_default_colours, tty_putcode_ss, tty_puts, tty_set_selection};
use core::ffi::CStr;
use std::ffi::CString;

use crate::app::paste::{paste_add, paste_buffer_data, paste_get_top};
pub use crate::app::server_client::client_theme;
pub use crate::app::server_client::input_requests;
use crate::config::options::OptionStore;
use crate::mux::alerts::alerts_queue;
use crate::mux::session::session_has;

use crate::mux::window::{
    PaneFlags, window_pane_get_bg, window_pane_get_fg, window_pane_get_fg_control_client,
    window_pane_get_new_data, window_pane_get_theme, window_pane_update_used_data, window_set_name,
    window_update_activity,
};
pub use crate::mux::window::{window, window_pane};
pub use crate::terminal::grid::{Cell, Line, LineFlags, Osc133Marks};
pub use crate::terminal::screen::{CursorStyle, Screen, progress_bar_state};
use crate::terminal::screen::{
    ScreenMode, screen_pop_title, screen_push_title, screen_set_cursor_colour, screen_set_cursor_style,
    screen_set_path, screen_set_progress_bar, screen_set_title,
};
use crate::terminal::utf8::{Utf8Char, utf8_append, utf8_copy, utf8_isvalid, utf8_open, utf8_state};

use crate::app::server::clients as server_clients;
use crate::app::server_fn::{server_redraw_window_borders, server_status_window};
use crate::events::payload::{
    event_payload_create, event_payload_set_int, event_payload_set_pane, event_payload_set_session,
    event_payload_set_string, event_payload_set_target, event_payload_set_time, event_payload_set_uint,
    event_payload_set_window,
};
use crate::events::{events_fire, events_fire_pane};

use crate::app::tmux::{get_timer, getversion, global_options, global_w_options};
use crate::config::options::{
    options_get_number, options_get_only, options_remove_or_default, options_set_number,
};
use crate::platform::xmalloc::xmalloc;
use crate::terminal::colour::{AnsiColour, Colour, ColourPalette};
use crate::terminal::grid::{
    CellAttributes, grid_cells_look_equal, grid_default_cell, grid_get_cell, grid_get_line, grid_set_tab,
};
use crate::terminal::hyperlinks::hyperlinks_put;
/// The escape-sequence parser for one pane, popup or copy-mode screen (tmux
/// `struct input_ctx`).
///
/// Everything a sequence needs across reads lives here: the state, the
/// collected intermediates, parameters and string, and an unfinished UTF-8
/// character, so input may be split at any byte. Each collection keeps
/// tmux's bound and marks the sequence for discard rather than growing past it.
///
/// Owned through the raw pointer [`input_init`] returns and [`input_free`]
/// takes back, because the pane, popup and copy-mode state holding it are
/// still C-shaped. Aligned to 64 so its allocation goes through
/// `posix_memalign`, where the allocation-failure test refuses it.
#[repr(align(64))]
pub struct InputParser {
    /// The pane replies go to and whose options apply; null for a popup or
    /// copy-mode screen.
    pane: *mut window_pane,
    writer: ScreenWriter,
    palette: *mut ColourPalette,
    /// The client a popup parser belongs to, or null.
    client: *mut client,
    cell: InputCell,
    /// What DECSC saved for DECRC (tmux `old_cell`, `old_cx`, `old_cy` and
    /// `old_mode`).
    saved: SavedCursor,
    /// tmux `interm_buf`.
    intermediates: SequenceBytes<INPUT_INTERMEDIATES_LIMIT>,
    /// The raw CSI or DCS parameters (tmux `param_buf`).
    parameter_bytes: SequenceBytes<INPUT_PARAMETER_BYTES_LIMIT>,
    /// The OSC, DCS, APC or rename payload (tmux `input_buf`).
    string_buffer: InputStringBuffer,
    input_end: input_end_type,
    /// `parameter_bytes` split at `;` by the last dispatch (tmux `param_list`).
    params: Vec<InputParam>,
    utf8data: Utf8Char,
    /// Whether `utf8data` holds the start of an unfinished character.
    utf8_started: bool,
    /// The byte being handled (tmux `ch`).
    current_byte: u8,
    last: Utf8Char,
    state: InputState,
    flags: InputFlags,
    requests: input_requests,
    request_count: u32,
    deadline_state: InputDeadlineState,
    /// Replies kept for the caller instead of written to the pane; popups
    /// collect them this way.
    replies: RefCell<Option<Vec<u8>>>,
    /// Bytes received since the parser was last in the ground state.
    since_ground: Buffer,
}

bitflags::bitflags! {
    /// tmux `INPUT_*` parser flags.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    struct InputFlags: u8 {
        /// The sequence outgrew a bound and is dropped when it ends.
        const DISCARD = 0x1;
        /// The last byte printed a character that `REP` may repeat.
        const LAST = 0x2;
    }
}

/// One parameter of a CSI sequence after splitting at `;` (tmux
/// `struct input_param`).
enum InputParam {
    Missing,
    Number(i32),
    /// A parameter with `:` sub-parameters, kept as its bytes for SGR.
    String(Vec<u8>),
}

/// tmux's `interm_buf` holds three bytes and its terminator.
const INPUT_INTERMEDIATES_LIMIT: usize = 3;
/// tmux's `param_buf` holds 63 bytes and its terminator.
const INPUT_PARAMETER_BYTES_LIMIT: usize = 63;
/// tmux's `param_list` has 24 entries; a sequence reaching that is dropped.
const INPUT_PARAMS_LIMIT: usize = 24;

/// Bytes collected for one sequence, refused past `LIMIT` like tmux's fixed arrays.
#[derive(Default)]
struct SequenceBytes<const LIMIT: usize> {
    bytes: Vec<u8>,
}

impl<const LIMIT: usize> SequenceBytes<LIMIT> {
    /// Appends `byte`, or returns false when the bound is reached.
    fn push(&mut self, byte: u8) -> bool {
        if self
            .bytes
            .len()
            == LIMIT
        {
            return false;
        }
        self.bytes
            .push(byte);
        true
    }

    fn clear(&mut self) {
        self.bytes
            .clear();
    }

    #[inline]
    fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }
}

/// The string payload of an OSC, DCS, APC or rename sequence (tmux
/// `input_buf`, `input_len` and `input_space`).
///
/// tmux doubles the allocation from `INPUT_BUF_START` and refuses a byte once
/// the next size would pass `input-buffer-size`, so where a string stops being
/// accepted depends on that allocation size; `space` keeps it rather than
/// relying on `Vec`'s capacity. The bytes stay NUL-terminated for the
/// handlers that still pass them on as a C string.
struct InputStringBuffer {
    /// The payload followed by one NUL.
    bytes: Vec<u8>,
    space: usize,
}

impl Default for InputStringBuffer {
    fn default() -> Self {
        let mut bytes = Vec::with_capacity(INPUT_BUF_START);
        bytes.push(0);
        Self {
            bytes,
            space: INPUT_BUF_START,
        }
    }
}

impl InputStringBuffer {
    #[inline]
    fn len(&self) -> usize {
        self.bytes
            .len()
            - 1
    }

    /// The whole payload, including any NUL a DCS carried.
    #[inline]
    fn as_bytes(&self) -> &[u8] {
        &self.bytes[..self.len()]
    }

    /// The payload as a C string, ending at the first NUL a DCS carried;
    /// only DCS strings can hold one.
    #[inline]
    fn as_c_str(&self) -> &CStr {
        CStr::from_bytes_until_nul(&self.bytes).expect("the payload is NUL-terminated")
    }

    /// Appends `byte`, or returns false when doubling the space would pass `limit`.
    fn push(&mut self, byte: u8, limit: usize) -> bool {
        let mut available = self.space;
        while self.len() + 1 >= available {
            available *= 2;
            if available > limit {
                return false;
            }
            self.space = available;
        }
        let terminator = self.len();
        self.bytes[terminator] = byte;
        self.bytes
            .push(0);
        true
    }

    /// Empties the payload; the space stays as grown, as in tmux.
    fn clear(&mut self) {
        self.bytes
            .clear();
        self.bytes
            .push(0);
    }

    /// Returns to the initial space once the sequence is over (tmux shrinks
    /// the allocation on entering ground). Every string state clears the
    /// payload before collecting, so dropping it here loses nothing.
    fn release(&mut self) {
        if self.space > INPUT_BUF_START {
            self.space = INPUT_BUF_START;
            self.clear();
            self.bytes
                .shrink_to(INPUT_BUF_START);
        }
    }
}

#[repr(C)]
pub struct input_request {
    pub c: *mut client,
    pub ictx: *mut InputParser,
    pub r#type: input_request_type,
    pub t: u64,
    pub end: input_end_type,
    pub idx: i32,
    /// The complete reply an `INPUT_REQUEST_QUEUE` request holds back until the
    /// requests queued before it have been answered.
    ///
    /// Only that type owns a reply. A palette or clipboard request is answered
    /// from `input_request_reply`, whose data belongs to its caller, so it
    /// leaves this empty and nothing here can release the wrong payload.
    ///
    /// The owner is declared through [`OpaqueCString`] because this struct is
    /// still reached from generated `extern` declarations; it holds exactly the
    /// bytes `xvasprintf` used to produce.
    pub reply: Option<OpaqueCString>,
    pub entry: C2Rust_Unnamed_31,
    pub centry: C2Rust_Unnamed_30,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_30 {
    pub tqe_next: *mut input_request,
    pub tqe_prev: *mut *mut input_request,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_31 {
    pub tqe_next: *mut input_request,
    pub tqe_prev: *mut *mut input_request,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct input_end_type(pub u32);
impl input_end_type {
    pub const INPUT_END_ST: Self = Self(0);
    pub const INPUT_END_BEL: Self = Self(1);

    /// What ends a reply to a string that ended this way.
    fn terminator(self) -> &'static [u8] {
        if self == Self::INPUT_END_BEL {
            b"\x07"
        } else {
            b"\x1B\\"
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct input_request_type(pub u32);
impl input_request_type {
    pub const INPUT_REQUEST_PALETTE: Self = Self(0);
    pub const INPUT_REQUEST_CLIPBOARD: Self = Self(1);
    pub const INPUT_REQUEST_QUEUE: Self = Self(2);
}
/// The cell printed text takes its attributes from, and the character-set
/// state (tmux `struct input_cell`).
#[derive(Clone, Copy, Default)]
struct InputCell {
    cell: Cell,
    /// SO switched to G1; SI goes back to G0 (tmux `set`).
    shifted_out: bool,
    /// Whether G0 is the DEC line-drawing set (tmux `g0set`).
    g0_line_drawing: bool,
    /// Whether G1 is the DEC line-drawing set (tmux `g1set`).
    g1_line_drawing: bool,
}

impl InputCell {
    /// Whether the set currently shifted in draws lines.
    #[inline]
    fn line_drawing(&self) -> bool {
        if self.shifted_out {
            self.g1_line_drawing
        } else {
            self.g0_line_drawing
        }
    }
}

/// The state DECSC saves and DECRC restores.
#[derive(Clone, Copy, Default)]
struct SavedCursor {
    cell: InputCell,
    cursor_x: u32,
    cursor_y: u32,
    mode: ScreenMode,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct input_request_palette_data {
    pub idx: i32,
    pub c: i32,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct input_request_clipboard_data {
    pub buf: *mut u8,
    pub len: usize,
    /// The OSC 52 selection byte.
    pub clip: u8,
}
/// An ESC sequence tmux acts on (tmux `enum input_esc_type`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EscCommand {
    /// Fill the screen with `E`.
    Decaln,
    /// Application keypad.
    Deckpam,
    /// Numeric keypad.
    Deckpnm,
    /// Restore the cursor saved by DECSC.
    Decrc,
    /// Save the cursor, its attributes and origin mode.
    Decsc,
    /// Set a tab stop.
    Hts,
    /// Index: line feed.
    Ind,
    /// Next line.
    Nel,
    /// Reverse index.
    Ri,
    /// Full reset.
    Ris,
    /// G0 is ASCII.
    Scsg0Off,
    /// G0 is DEC line drawing.
    Scsg0On,
    /// G1 is ASCII.
    Scsg1Off,
    /// G1 is DEC line drawing.
    Scsg1On,
    /// String terminator with nothing to terminate.
    St,
}

/// A CSI sequence tmux acts on (tmux `enum input_csi_type`), by its VT name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CsiCommand {
    Cbt,
    Cnl,
    Cpl,
    Cub,
    Cud,
    Cuf,
    Cup,
    Cuu,
    Da,
    DaTwo,
    Dch,
    Decscusr,
    Decstbm,
    Dl,
    Dsr,
    DsrPrivate,
    Ech,
    Ed,
    El,
    Hpa,
    Ich,
    Il,
    ModOff,
    ModSet,
    Query,
    QueryPrivate,
    Rcp,
    Rep,
    Rm,
    RmPrivate,
    Scp,
    Sd,
    Sgr,
    Sm,
    SmGraphics,
    SmPrivate,
    Su,
    Tbc,
    Vpa,
    Winops,
    Xda,
}

/// One row of a dispatch table: the final byte and the intermediates
/// collected before it select `command` (tmux `struct input_table_entry`).
struct DispatchEntry<Command> {
    final_byte: u8,
    intermediates: &'static [u8],
    command: Command,
}

const fn dispatch<Command>(
    final_byte: u8,
    intermediates: &'static [u8],
    command: Command,
) -> DispatchEntry<Command> {
    DispatchEntry {
        final_byte,
        intermediates,
        command,
    }
}

/// The command for `final_byte` after `intermediates` (tmux's `bsearch` with
/// `input_table_compare`). The tables are sorted by final byte, then by
/// intermediates in `strcmp` order, which is byte-slice order.
fn dispatch_lookup<Command: Copy>(
    table: &[DispatchEntry<Command>],
    final_byte: u8,
    intermediates: &[u8],
) -> Option<Command> {
    table
        .binary_search_by(|entry| {
            entry
                .final_byte
                .cmp(&final_byte)
                .then_with(|| {
                    entry
                        .intermediates
                        .cmp(intermediates)
                })
        })
        .ok()
        .map(|index| table[index].command)
}

pub use crate::platform::libc_bindings::INT_MAX;
pub const WINDOW_BELL: i32 = 0x1;
pub const CLIENT_EXIT: i32 = 0x4;
pub const CLIENT_SUSPENDED: i32 = 0x40;
pub const CLIENT_DEAD: i32 = 0x200;
pub const CLIENT_UNATTACHEDFLAGS: i32 = CLIENT_DEAD | CLIENT_SUSPENDED | CLIENT_EXIT;
pub const INPUT_BUF_DEFAULT_SIZE: usize = 1_048_576;
pub const INPUT_REQUEST_TIMEOUT: u64 = 500;
/// The string buffer's first space, doubled as a string grows.
const INPUT_BUF_START: usize = 32;
/// tmux `input_esc_table`, row for row.
static ESC_TABLE: [DispatchEntry<EscCommand>; 15] = {
    use EscCommand::*;
    [
        dispatch(b'0', b"(", Scsg0On),
        dispatch(b'0', b")", Scsg1On),
        dispatch(b'7', b"", Decsc),
        dispatch(b'8', b"", Decrc),
        dispatch(b'8', b"#", Decaln),
        dispatch(b'=', b"", Deckpam),
        dispatch(b'>', b"", Deckpnm),
        dispatch(b'B', b"(", Scsg0Off),
        dispatch(b'B', b")", Scsg1Off),
        dispatch(b'D', b"", Ind),
        dispatch(b'E', b"", Nel),
        dispatch(b'H', b"", Hts),
        dispatch(b'M', b"", Ri),
        dispatch(b'\\', b"", St),
        dispatch(b'c', b"", Ris),
    ]
};
/// tmux `input_csi_table`, row for row.
static CSI_TABLE: [DispatchEntry<CsiCommand>; 43] = {
    use CsiCommand::*;
    [
        dispatch(b'@', b"", Ich),
        dispatch(b'A', b"", Cuu),
        dispatch(b'B', b"", Cud),
        dispatch(b'C', b"", Cuf),
        dispatch(b'D', b"", Cub),
        dispatch(b'E', b"", Cnl),
        dispatch(b'F', b"", Cpl),
        dispatch(b'G', b"", Hpa),
        dispatch(b'H', b"", Cup),
        dispatch(b'J', b"", Ed),
        dispatch(b'K', b"", El),
        dispatch(b'L', b"", Il),
        dispatch(b'M', b"", Dl),
        dispatch(b'P', b"", Dch),
        dispatch(b'S', b"", Su),
        dispatch(b'S', b"?", SmGraphics),
        dispatch(b'T', b"", Sd),
        dispatch(b'X', b"", Ech),
        dispatch(b'Z', b"", Cbt),
        dispatch(b'`', b"", Hpa),
        dispatch(b'b', b"", Rep),
        dispatch(b'c', b"", Da),
        dispatch(b'c', b">", DaTwo),
        dispatch(b'd', b"", Vpa),
        dispatch(b'f', b"", Cup),
        dispatch(b'g', b"", Tbc),
        dispatch(b'h', b"", Sm),
        dispatch(b'h', b"?", SmPrivate),
        dispatch(b'l', b"", Rm),
        dispatch(b'l', b"?", RmPrivate),
        dispatch(b'm', b"", Sgr),
        dispatch(b'm', b">", ModSet),
        dispatch(b'n', b"", Dsr),
        dispatch(b'n', b">", ModOff),
        dispatch(b'n', b"?", DsrPrivate),
        dispatch(b'p', b"$", Query),
        dispatch(b'p', b"?$", QueryPrivate),
        dispatch(b'q', b" ", Decscusr),
        dispatch(b'q', b">", Xda),
        dispatch(b'r', b"", Decstbm),
        dispatch(b's', b"", Scp),
        dispatch(b't', b"", Winops),
        dispatch(b'u', b"", Rcp),
    ]
};
/// Where the parser is in an escape sequence (tmux's `input_state_*`).
///
/// It is kept between reads, so a sequence split across any number of them
/// continues where the previous read stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InputState {
    Ground,
    EscEnter,
    EscIntermediate,
    CsiEnter,
    CsiParameter,
    CsiIntermediate,
    CsiIgnore,
    DcsEnter,
    DcsParameter,
    DcsIntermediate,
    DcsHandler,
    DcsEscape,
    DcsIgnore,
    OscString,
    ApcString,
    RenameString,
    ConsumeSt,
}

impl InputState {
    /// tmux's name for the state, as the debug log shows it.
    fn name(self) -> &'static CStr {
        match self {
            Self::Ground => c"ground",
            Self::EscEnter => c"esc_enter",
            Self::EscIntermediate => c"esc_intermediate",
            Self::CsiEnter => c"csi_enter",
            Self::CsiParameter => c"csi_parameter",
            Self::CsiIntermediate => c"csi_intermediate",
            Self::CsiIgnore => c"csi_ignore",
            Self::DcsEnter => c"dcs_enter",
            Self::DcsParameter => c"dcs_parameter",
            Self::DcsIntermediate => c"dcs_intermediate",
            Self::DcsHandler => c"dcs_handler",
            Self::DcsEscape => c"dcs_escape",
            Self::DcsIgnore => c"dcs_ignore",
            Self::OscString => c"osc_string",
            Self::ApcString => c"apc_string",
            Self::RenameString => c"rename_string",
            Self::ConsumeSt => c"consume_st",
        }
    }

    /// The byte ranges the state handles, searched in order.
    fn transitions(self) -> &'static [InputTransition] {
        use transition_tables as table;
        match self {
            Self::Ground => &table::GROUND,
            Self::EscEnter => &table::ESC_ENTER,
            Self::EscIntermediate => &table::ESC_INTERMEDIATE,
            Self::CsiEnter => &table::CSI_ENTER,
            Self::CsiParameter => &table::CSI_PARAMETER,
            Self::CsiIntermediate => &table::CSI_INTERMEDIATE,
            Self::CsiIgnore => &table::CSI_IGNORE,
            Self::DcsEnter => &table::DCS_ENTER,
            Self::DcsParameter => &table::DCS_PARAMETER,
            Self::DcsIntermediate => &table::DCS_INTERMEDIATE,
            Self::DcsHandler => &table::DCS_HANDLER,
            Self::DcsEscape => &table::DCS_ESCAPE,
            Self::DcsIgnore => &table::DCS_IGNORE,
            Self::OscString => &table::OSC_STRING,
            Self::ApcString | Self::RenameString => &table::STRING,
            Self::ConsumeSt => &table::CONSUME_ST,
        }
    }

    /// Runs the handler for moving into the state (tmux `enter`).
    unsafe fn enter(self, parser: *mut InputParser) {
        match self {
            Self::Ground => input_ground(parser),
            Self::EscEnter | Self::CsiEnter => input_clear(parser),
            Self::DcsEnter => input_enter_string(parser, "input_enter_dcs"),
            Self::OscString => input_enter_string(parser, "input_enter_osc"),
            Self::ApcString => input_enter_string(parser, "input_enter_apc"),
            // tmux enters the strings it ignores (SOS, PM) through the rename handler.
            Self::RenameString | Self::ConsumeSt => input_enter_string(parser, "input_enter_rename"),
            Self::EscIntermediate
            | Self::CsiParameter
            | Self::CsiIntermediate
            | Self::CsiIgnore
            | Self::DcsParameter
            | Self::DcsIntermediate
            | Self::DcsHandler
            | Self::DcsEscape
            | Self::DcsIgnore => {}
        }
    }

    /// Runs the handler for leaving the state (tmux `exit`); only the string
    /// states act on what they collected.
    unsafe fn exit(self, parser: *mut InputParser) {
        match self {
            Self::OscString => input_exit_osc(parser),
            Self::ApcString => input_exit_apc(parser),
            Self::RenameString => input_exit_rename(parser),
            _ => {}
        }
    }
}

/// The handler a transition runs on the current byte (tmux's `handler`).
#[derive(Clone, Copy, PartialEq, Eq)]
enum InputAction {
    C0Dispatch,
    Print,
    TopBitSet,
    Intermediate,
    Parameter,
    EscDispatch,
    CsiDispatch,
    /// Appends the byte to the string being collected (tmux `input_input`).
    CollectString,
    DcsDispatch,
    EndBel,
}

impl InputAction {
    /// Runs the handler. tmux lets a handler return nonzero to stay in the
    /// current state, but none of its handlers does, so the transition always
    /// follows.
    unsafe fn run(self, parser: *mut InputParser) {
        match self {
            Self::C0Dispatch => input_c0_dispatch(parser),
            Self::Print => input_print(parser),
            Self::TopBitSet => input_top_bit_set(parser),
            Self::Intermediate => input_intermediate(parser),
            Self::Parameter => input_parameter(parser),
            Self::EscDispatch => input_esc_dispatch(parser),
            Self::CsiDispatch => input_csi_dispatch(parser),
            Self::CollectString => input_input(parser),
            Self::DcsDispatch => input_dcs_dispatch(parser),
            Self::EndBel => input_end_bel(parser),
        }
    }
}

/// What a byte in `first..=last` does: run `action`, then move to `next`.
#[derive(Clone, Copy)]
struct InputTransition {
    first: u8,
    last: u8,
    action: Option<InputAction>,
    next: Option<InputState>,
}

impl InputTransition {
    #[inline]
    fn handles(&self, byte: u8) -> bool {
        (self.first..=self.last).contains(&byte)
    }
}

/// tmux's transition tables, row for row; the `-1` row that ended each C
/// table is the end of the slice. Every table covers all 256 bytes.
mod transition_tables {
    use super::InputAction::*;
    use super::InputState::*;
    use super::{InputAction, InputState, InputTransition};

    const fn row(first: u8, last: u8, action: Option<InputAction>, next: Option<InputState>) -> InputTransition {
        InputTransition {
            first,
            last,
            action,
            next,
        }
    }

    // tmux `INPUT_STATE_ANYWHERE`: CAN and SUB abort the sequence and ESC
    // starts a new one. Every table except the DCS passthrough ones starts
    // with these.
    const CANCEL: InputTransition = row(0x18, 0x18, Some(C0Dispatch), Some(Ground));
    const SUBSTITUTE: InputTransition = row(0x1a, 0x1a, Some(C0Dispatch), Some(Ground));
    const ESCAPE: InputTransition = row(0x1b, 0x1b, None, Some(EscEnter));

    pub(super) static GROUND: [InputTransition; 9] = [
        CANCEL,
        SUBSTITUTE,
        ESCAPE,
        row(0x00, 0x17, Some(C0Dispatch), None),
        row(0x19, 0x19, Some(C0Dispatch), None),
        row(0x1c, 0x1f, Some(C0Dispatch), None),
        row(0x20, 0x7e, Some(Print), None),
        row(0x7f, 0x7f, None, None),
        row(0x80, 0xff, Some(TopBitSet), None),
    ];

    pub(super) static ESC_ENTER: [InputTransition; 22] = [
        CANCEL,
        SUBSTITUTE,
        ESCAPE,
        row(0x00, 0x17, Some(C0Dispatch), None),
        row(0x19, 0x19, Some(C0Dispatch), None),
        row(0x1c, 0x1f, Some(C0Dispatch), None),
        row(0x20, 0x2f, Some(Intermediate), Some(EscIntermediate)),
        row(0x30, 0x4f, Some(EscDispatch), Some(Ground)),
        row(0x50, 0x50, None, Some(DcsEnter)),
        row(0x51, 0x57, Some(EscDispatch), Some(Ground)),
        row(0x58, 0x58, None, Some(ConsumeSt)),
        row(0x59, 0x59, Some(EscDispatch), Some(Ground)),
        row(0x5a, 0x5a, Some(EscDispatch), Some(Ground)),
        row(0x5b, 0x5b, None, Some(CsiEnter)),
        row(0x5c, 0x5c, Some(EscDispatch), Some(Ground)),
        row(0x5d, 0x5d, None, Some(OscString)),
        row(0x5e, 0x5e, None, Some(ConsumeSt)),
        row(0x5f, 0x5f, None, Some(ApcString)),
        row(0x60, 0x6a, Some(EscDispatch), Some(Ground)),
        row(0x6b, 0x6b, None, Some(RenameString)),
        row(0x6c, 0x7e, Some(EscDispatch), Some(Ground)),
        row(0x7f, 0xff, None, None),
    ];

    pub(super) static ESC_INTERMEDIATE: [InputTransition; 9] = [
        CANCEL,
        SUBSTITUTE,
        ESCAPE,
        row(0x00, 0x17, Some(C0Dispatch), None),
        row(0x19, 0x19, Some(C0Dispatch), None),
        row(0x1c, 0x1f, Some(C0Dispatch), None),
        row(0x20, 0x2f, Some(Intermediate), None),
        row(0x30, 0x7e, Some(EscDispatch), Some(Ground)),
        row(0x7f, 0xff, None, None),
    ];

    pub(super) static CSI_ENTER: [InputTransition; 13] = [
        CANCEL,
        SUBSTITUTE,
        ESCAPE,
        row(0x00, 0x17, Some(C0Dispatch), None),
        row(0x19, 0x19, Some(C0Dispatch), None),
        row(0x1c, 0x1f, Some(C0Dispatch), None),
        row(0x20, 0x2f, Some(Intermediate), Some(CsiIntermediate)),
        row(0x30, 0x39, Some(Parameter), Some(CsiParameter)),
        row(0x3a, 0x3a, Some(Parameter), Some(CsiParameter)),
        row(0x3b, 0x3b, Some(Parameter), Some(CsiParameter)),
        row(0x3c, 0x3f, Some(Intermediate), Some(CsiParameter)),
        row(0x40, 0x7e, Some(CsiDispatch), Some(Ground)),
        row(0x7f, 0xff, None, None),
    ];

    pub(super) static CSI_PARAMETER: [InputTransition; 13] = [
        CANCEL,
        SUBSTITUTE,
        ESCAPE,
        row(0x00, 0x17, Some(C0Dispatch), None),
        row(0x19, 0x19, Some(C0Dispatch), None),
        row(0x1c, 0x1f, Some(C0Dispatch), None),
        row(0x20, 0x2f, Some(Intermediate), Some(CsiIntermediate)),
        row(0x30, 0x39, Some(Parameter), None),
        row(0x3a, 0x3a, Some(Parameter), None),
        row(0x3b, 0x3b, Some(Parameter), None),
        row(0x3c, 0x3f, None, Some(CsiIgnore)),
        row(0x40, 0x7e, Some(CsiDispatch), Some(Ground)),
        row(0x7f, 0xff, None, None),
    ];

    pub(super) static CSI_INTERMEDIATE: [InputTransition; 10] = [
        CANCEL,
        SUBSTITUTE,
        ESCAPE,
        row(0x00, 0x17, Some(C0Dispatch), None),
        row(0x19, 0x19, Some(C0Dispatch), None),
        row(0x1c, 0x1f, Some(C0Dispatch), None),
        row(0x20, 0x2f, Some(Intermediate), None),
        row(0x30, 0x3f, None, Some(CsiIgnore)),
        row(0x40, 0x7e, Some(CsiDispatch), Some(Ground)),
        row(0x7f, 0xff, None, None),
    ];

    pub(super) static CSI_IGNORE: [InputTransition; 9] = [
        CANCEL,
        SUBSTITUTE,
        ESCAPE,
        row(0x00, 0x17, Some(C0Dispatch), None),
        row(0x19, 0x19, Some(C0Dispatch), None),
        row(0x1c, 0x1f, Some(C0Dispatch), None),
        row(0x20, 0x3f, None, None),
        row(0x40, 0x7e, None, Some(Ground)),
        row(0x7f, 0xff, None, None),
    ];

    pub(super) static DCS_ENTER: [InputTransition; 13] = [
        CANCEL,
        SUBSTITUTE,
        ESCAPE,
        row(0x00, 0x17, None, None),
        row(0x19, 0x19, None, None),
        row(0x1c, 0x1f, None, None),
        row(0x20, 0x2f, Some(Intermediate), Some(DcsIntermediate)),
        row(0x30, 0x39, Some(Parameter), Some(DcsParameter)),
        row(0x3a, 0x3a, None, Some(DcsIgnore)),
        row(0x3b, 0x3b, Some(Parameter), Some(DcsParameter)),
        row(0x3c, 0x3f, Some(Intermediate), Some(DcsParameter)),
        row(0x40, 0x7e, Some(CollectString), Some(DcsHandler)),
        row(0x7f, 0xff, None, None),
    ];

    pub(super) static DCS_PARAMETER: [InputTransition; 13] = [
        CANCEL,
        SUBSTITUTE,
        ESCAPE,
        row(0x00, 0x17, None, None),
        row(0x19, 0x19, None, None),
        row(0x1c, 0x1f, None, None),
        row(0x20, 0x2f, Some(Intermediate), Some(DcsIntermediate)),
        row(0x30, 0x39, Some(Parameter), None),
        row(0x3a, 0x3a, None, Some(DcsIgnore)),
        row(0x3b, 0x3b, Some(Parameter), None),
        row(0x3c, 0x3f, None, Some(DcsIgnore)),
        row(0x40, 0x7e, Some(CollectString), Some(DcsHandler)),
        row(0x7f, 0xff, None, None),
    ];

    pub(super) static DCS_INTERMEDIATE: [InputTransition; 10] = [
        CANCEL,
        SUBSTITUTE,
        ESCAPE,
        row(0x00, 0x17, None, None),
        row(0x19, 0x19, None, None),
        row(0x1c, 0x1f, None, None),
        row(0x20, 0x2f, Some(Intermediate), None),
        row(0x30, 0x3f, None, Some(DcsIgnore)),
        row(0x40, 0x7e, Some(CollectString), Some(DcsHandler)),
        row(0x7f, 0xff, None, None),
    ];

    // The DCS body is passed through whole, so only ESC is special in it.
    pub(super) static DCS_HANDLER: [InputTransition; 3] = [
        row(0x00, 0x1a, Some(CollectString), None),
        row(0x1b, 0x1b, None, Some(DcsEscape)),
        row(0x1c, 0xff, Some(CollectString), None),
    ];

    pub(super) static DCS_ESCAPE: [InputTransition; 3] = [
        row(0x00, 0x5b, Some(CollectString), Some(DcsHandler)),
        row(0x5c, 0x5c, Some(DcsDispatch), Some(Ground)),
        row(0x5d, 0xff, Some(CollectString), Some(DcsHandler)),
    ];

    pub(super) static DCS_IGNORE: [InputTransition; 7] = [
        CANCEL,
        SUBSTITUTE,
        ESCAPE,
        row(0x00, 0x17, None, None),
        row(0x19, 0x19, None, None),
        row(0x1c, 0x1f, None, None),
        row(0x20, 0xff, None, None),
    ];

    pub(super) static OSC_STRING: [InputTransition; 9] = [
        CANCEL,
        SUBSTITUTE,
        ESCAPE,
        row(0x00, 0x06, None, None),
        row(0x07, 0x07, Some(EndBel), Some(Ground)),
        row(0x08, 0x17, None, None),
        row(0x19, 0x19, None, None),
        row(0x1c, 0x1f, None, None),
        row(0x20, 0xff, Some(CollectString), None),
    ];

    /// APC and rename strings: tmux's two tables are identical.
    pub(super) static STRING: [InputTransition; 7] = [
        CANCEL,
        SUBSTITUTE,
        ESCAPE,
        row(0x00, 0x17, None, None),
        row(0x19, 0x19, None, None),
        row(0x1c, 0x1f, None, None),
        row(0x20, 0xff, Some(CollectString), None),
    ];

    pub(super) static CONSUME_ST: [InputTransition; 7] = [
        CANCEL,
        SUBSTITUTE,
        ESCAPE,
        row(0x00, 0x17, None, None),
        row(0x19, 0x19, None, None),
        row(0x1c, 0x1f, None, None),
        row(0x20, 0xff, None, None),
    ];
}
static mut input_buffer_size: usize = INPUT_BUF_DEFAULT_SIZE;

struct InputDeadlineState {
    core: CoreHandle,
    owner: InputDeadlineOwner,
    registered: std::cell::Cell<bool>,
    ground_order: DeadlineDispatchOrder,
    ground_revision: std::cell::Cell<Option<DeadlineRevision>>,
    request_order: DeadlineDispatchOrder,
    request_revision: std::cell::Cell<Option<DeadlineRevision>>,
}

#[derive(Default)]
pub(crate) struct InputContexts {
    active: Vec<DriverInputContext>,
}

struct DriverInputContext {
    owner: InputDeadlineOwner,
    context: NonNull<InputParser>,
}

impl InputDeadlineState {
    fn new(core: CoreHandle, owner: InputDeadlineOwner, orders: [DeadlineDispatchOrder; 2]) -> Self {
        Self {
            core,
            owner,
            registered: std::cell::Cell::new(true),
            ground_order: orders[0],
            ground_revision: std::cell::Cell::new(None),
            request_order: orders[1],
            request_revision: std::cell::Cell::new(None),
        }
    }
}

impl Drop for InputDeadlineState {
    fn drop(&mut self) {
        input_unregister_deadlines(self);
    }
}

impl InputParser {
    /// A parser in the ground state, registered with `core` for its timers.
    ///
    /// Registration needs the final address, so the allocation is made
    /// first; refusing it is fatal with the `xcalloc` diagnostic tmux gives.
    unsafe fn new(
        core: CoreHandle,
        pane: *mut window_pane,
        palette: *mut ColourPalette,
        client: *mut client,
    ) -> Box<Self> {
        let mut allocation = Box::<Self>::try_new_uninit().unwrap_or_else(|_| {
            crate::fatal!(Errno::ENOMEM, "xcalloc: allocating {} bytes", size_of::<Self>(),)
        });
        let address = NonNull::new_unchecked(allocation.as_mut_ptr());
        let (owner, orders) = core
            .try_register_input_context(address)
            .unwrap_or_else(|_| crate::fatalx!("out of memory"));
        allocation.write(Self {
            pane,
            writer: ScreenWriter::default(),
            palette,
            client,
            cell: InputCell::default(),
            saved: SavedCursor::default(),
            intermediates: SequenceBytes::default(),
            parameter_bytes: SequenceBytes::default(),
            string_buffer: InputStringBuffer::default(),
            input_end: input_end_type::INPUT_END_ST,
            params: Vec::new(),
            utf8data: Utf8Char::EMPTY,
            utf8_started: false,
            current_byte: 0,
            last: Utf8Char::EMPTY,
            state: InputState::Ground,
            flags: InputFlags::empty(),
            requests: input_requests {
                tqh_first: ptr::null_mut(),
                tqh_last: ptr::null_mut(),
            },
            request_count: 0,
            deadline_state: InputDeadlineState::new(core, owner, orders),
            replies: RefCell::new(None),
            since_ground: Buffer::new(),
        });
        let mut parser = allocation.assume_init();
        parser
            .requests
            .tqh_last = &raw mut parser
            .requests
            .tqh_first;
        parser
    }
}

impl Drop for InputParser {
    /// tmux `input_free`: the timers go first so none fires into a parser
    /// being torn down, then the outstanding requests and the pane's
    /// synchronized-output state.
    fn drop(&mut self) {
        input_unregister_deadlines(&self.deadline_state);
        let parser: *mut InputParser = self;
        unsafe {
            let mut request = (*parser)
                .requests
                .tqh_first;
            while !request.is_null() {
                let next = (*request)
                    .entry
                    .tqe_next;
                input_free_request(request);
                request = next;
            }
            screen_write_stop_sync((*parser).pane);
        }
    }
}

impl InputContexts {
    pub(crate) fn try_register(
        &mut self,
        owner: InputDeadlineOwner,
        context: NonNull<InputParser>,
    ) -> Result<(), crate::runtime::deadline::DeadlineRegistrationError> {
        self.active
            .try_reserve(1)
            .map_err(|_| crate::runtime::deadline::DeadlineRegistrationError::OutOfMemory)?;
        self.active
            .push(DriverInputContext {
                owner,
                context,
            });
        Ok(())
    }

    pub(crate) fn context(&self, owner: InputDeadlineOwner) -> Option<NonNull<InputParser>> {
        self.active
            .iter()
            .find(|context| context.owner == owner)
            .map(|context| context.context)
    }

    pub(crate) fn remove(&mut self, owner: InputDeadlineOwner) -> bool {
        let Some(index) = self
            .active
            .iter()
            .position(|context| context.owner == owner)
        else {
            return false;
        };
        self.active
            .swap_remove(index);
        true
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.active
            .len()
    }
}

unsafe fn input_arm_deadline(ictx: *mut InputParser, kind: DeadlineKind, at: Instant) {
    let state = input_deadline_state(ictx);
    let (order, revision) = match kind {
        DeadlineKind::InputGround => (state.ground_order, &state.ground_revision),
        DeadlineKind::InputRequest => (state.request_order, &state.request_revision),
        _ => unreachable!("non-input deadline routed through input parser"),
    };
    revision.set(Some(
        state
            .core
            .try_arm(DeadlineOwner::Input(state.owner), kind, order, at)
            .unwrap_or_else(|_| crate::fatalx!("out of memory")),
    ));
}

unsafe fn input_cancel_deadline(ictx: *mut InputParser, kind: DeadlineKind) {
    let state = input_deadline_state(ictx);
    state
        .core
        .disarm(DeadlineOwner::Input(state.owner), kind);
    match kind {
        DeadlineKind::InputGround => state
            .ground_revision
            .set(None),
        DeadlineKind::InputRequest => state
            .request_revision
            .set(None),
        _ => unreachable!("non-input deadline routed through input parser"),
    }
}

pub(crate) unsafe fn input_handle_deadline(core: CoreHandle, due: DueDeadline) {
    let DeadlineOwner::Input(owner) = due.owner else {
        return;
    };
    let Some(context) = core.input_context(owner) else {
        return;
    };
    let state = input_deadline_state(context.as_ptr());
    let revision = match due.kind {
        DeadlineKind::InputGround => &state.ground_revision,
        DeadlineKind::InputRequest => &state.request_revision,
        _ => return,
    };
    if revision.get() != Some(due.revision) {
        return;
    }
    revision.set(None);
    match due.kind {
        DeadlineKind::InputGround => input_ground_timer_expired(context.as_ptr()),
        DeadlineKind::InputRequest => input_request_timer_expired(context.as_ptr()),
        _ => unreachable!("non-input deadline dispatched to input parser"),
    }
}

/// What a UTF-8 sequence cut short by a non-continuation byte prints: U+FFFD.
const REPLACEMENT_CHARACTER: Utf8Char = Utf8Char::from_parts(b"\xEF\xBF\xBD", 1);

/// Ends an unfinished UTF-8 character, printing the replacement character for it.
unsafe fn input_stop_utf8(parser: *mut InputParser) {
    if (*parser).utf8_started {
        (*parser)
            .cell
            .cell
            .character = REPLACEMENT_CHARACTER;
        screen_write_collect_add(
            &raw mut (*parser).writer,
            &raw mut (*parser)
                .cell
                .cell,
        );
    }
    (*parser).utf8_started = false;
}

unsafe fn input_fire_pane_title_changed(pane: &window_pane, title: &[u8]) {
    let pane_pointer = ptr::from_ref(pane).cast_mut();
    let window = &*pane.window();
    let window_pointer = ptr::from_ref(window).cast_mut();
    let mut target = cmd_find_state::default();
    let payload = event_payload_create();
    cmd_find_from_pane(&mut target, pane_pointer, crate::command::cmd_find::FindFlags::empty());
    event_payload_set_target(payload, &target);
    event_payload_set_pane(payload, c"pane".as_ptr(), pane_pointer);
    event_payload_set_window(payload, c"window".as_ptr(), window_pointer);
    event_payload_set_string(payload, c"new_title".as_ptr(), |value| value.bytes(title));
    events_fire(c"pane-title-changed".as_ptr(), payload);
}

/// A sequence was left unfinished for too long: drop it and go back to ground.
unsafe fn input_ground_timer_expired(parser: *mut InputParser) {
    crate::log_debug!(
        "input_ground_timer_callback: {} expired",
        LogBytes(
            (*parser)
                .state
                .name()
                .to_bytes()
        ),
    );
    input_reset(parser, 0);
}

unsafe fn input_start_ground_timer(parser: *mut InputParser) {
    input_arm_deadline(parser, DeadlineKind::InputGround, Instant::now() + Duration::from_secs(5));
}

/// Back to the default cell and ASCII sets; DECRC then restores this at the origin.
unsafe fn input_reset_cell(parser: *mut InputParser) {
    let parser = &mut *parser;
    parser.cell = InputCell {
        cell: grid_default_cell,
        ..InputCell::default()
    };
    // The saved mode is not reset, as in tmux.
    parser.saved = SavedCursor {
        cell: parser.cell,
        cursor_x: 0,
        cursor_y: 0,
        mode: parser
            .saved
            .mode,
    };
}

/// DECSC.
unsafe fn input_save_state(parser: *mut InputParser) {
    let screen = (*parser)
        .writer
        .screen;
    (*parser).saved = SavedCursor {
        cell: (*parser).cell,
        cursor_x: (*screen).cursor_x,
        cursor_y: (*screen).cursor_y,
        mode: (*screen).mode,
    };
}

/// DECRC.
unsafe fn input_restore_state(parser: *mut InputParser) {
    let writer: *mut ScreenWriter = &raw mut (*parser).writer;
    let saved = (*parser).saved;
    (*parser).cell = saved.cell;
    if saved
        .mode
        .contains(ScreenMode::ORIGIN)
    {
        screen_write_mode_set(writer, ScreenMode::ORIGIN);
    } else {
        screen_write_mode_clear(writer, ScreenMode::ORIGIN);
    }
    screen_write_cursormove(writer, Some(saved.cursor_x), Some(saved.cursor_y), false);
}
unsafe fn input_deadline_state(ictx: *mut InputParser) -> &'static InputDeadlineState {
    &(*ictx).deadline_state
}

fn input_unregister_deadlines(state: &InputDeadlineState) {
    if state
        .registered
        .replace(false)
    {
        unsafe {
            state
                .core
                .remove_input_context(state.owner)
        };
    }
}

/// Creates a parser for `pane` (or a paneless screen) and hands it to its
/// C-shaped owner, which gives it back to [`input_free`].
pub(crate) unsafe fn input_init(
    core: CoreHandle,
    pane: *mut window_pane,
    palette: *mut ColourPalette,
    client: *mut client,
) -> *mut InputParser {
    let parser = Box::into_raw(InputParser::new(core, pane, palette, client));
    input_reset(parser, 0);
    parser
}

/// [`input_init`] for a parser whose replies the caller collects with
/// [`input_take_replies`] instead of writing them to a pane.
pub unsafe fn input_init_bytes(
    core: CoreHandle,
    pane: *mut window_pane,
    palette: *mut ColourPalette,
    client: *mut client,
) -> *mut InputParser {
    let parser = input_init(core, pane, palette, client);
    *(*parser)
        .replies
        .borrow_mut() = Some(Vec::new());
    parser
}

pub unsafe fn input_take_replies(ictx: *mut InputParser) -> Vec<u8> {
    (*ictx)
        .replies
        .borrow_mut()
        .as_mut()
        .map(std::mem::take)
        .unwrap_or_default()
}

/// Takes back a parser from [`input_init`] and destroys it.
pub(crate) unsafe fn input_free(parser: *mut InputParser) {
    drop(Box::from_raw(parser));
}
/// Drops any sequence in progress and resets the cell; with `clear` nonzero
/// the pane's screen is reset too.
pub unsafe fn input_reset(parser: *mut InputParser, clear: i32) {
    let pane = (*parser).pane;
    input_reset_cell(parser);
    if clear != 0 && !pane.is_null() {
        let writer: *mut ScreenWriter = &raw mut (*parser).writer;
        *writer = input_pane_writer(pane);
        screen_write_reset(writer);
        (*writer).finish();
    }
    input_clear(parser);
    (*parser).state = InputState::Ground;
    (*parser).flags = InputFlags::empty();
}

/// A writer on the pane's own screen; it only redraws the pane when no mode
/// covers it.
unsafe fn input_pane_writer(pane: *mut window_pane) -> ScreenWriter {
    if (*pane)
        .modes
        .is_empty()
    {
        ScreenWriter::start_pane(pane, &raw mut (*pane).base)
    } else {
        ScreenWriter::start(&raw mut (*pane).base)
    }
}

/// The bytes of the sequence in progress, received since the parser was last
/// in the ground state.
pub(crate) fn input_pending(parser: &InputParser) -> &[u8] {
    parser
        .since_ground
        .as_bytes()
}

unsafe fn input_set_state(parser: *mut InputParser, next: InputState) {
    (*parser)
        .state
        .exit(parser);
    (*parser).state = next;
    next.enter(parser);
}
/// Feeds `len` bytes at `buf` through the state machine; the writer must be
/// started on the target screen.
unsafe fn input_parse(parser: *mut InputParser, buf: *const u8, len: usize) {
    let writer: *mut ScreenWriter = &raw mut (*parser).writer;
    // The transition found for the previous byte, reused while the state is
    // unchanged and the next byte falls in the same range.
    let mut previous: Option<(InputState, &'static InputTransition)> = None;
    for &byte in ::core::slice::from_raw_parts(buf, len) {
        (*parser).current_byte = byte;
        let state = (*parser).state;
        let transition = match previous {
            Some((previous_state, transition)) if previous_state == state && transition.handles(byte) => {
                transition
            }
            _ => state
                .transitions()
                .iter()
                .find(|transition| transition.handles(byte))
                .unwrap_or_else(|| crate::fatalx!("no transition from state")),
        };
        previous = Some((state, transition));

        // Printable runs are collected; anything else ends the run first.
        if transition.action != Some(InputAction::Print) {
            screen_write_collect_end(writer);
        }
        if let Some(action) = transition.action {
            action.run(parser);
        }
        if let Some(next) = transition.next {
            input_set_state(parser, next);
        }
        if (*parser).state != InputState::Ground {
            drop(
                (*parser)
                    .since_ground
                    .append(::core::slice::from_ref(&byte)),
            );
        }
    }
}
/// Parses the output the pane has received since the last call.
pub unsafe fn input_parse_pane(pane: *mut window_pane) {
    let mut new_size: usize = 0;
    let new_data = window_pane_get_new_data(pane, &raw mut (*pane).offset, &raw mut new_size);
    if new_size != 0 {
        (*pane).last_output_time = time(ptr::null_mut());
    }
    input_parse_buffer(pane, new_data as *const u8, new_size);
    window_pane_update_used_data(pane, &raw mut (*pane).offset, new_size);
}

/// Parses `len` bytes at `buf` into the pane's screen.
pub unsafe fn input_parse_buffer(pane: *mut window_pane, buf: *const u8, len: usize) {
    let parser = crate::mux::window::window_pane_parser(pane);
    if len == 0 {
        return;
    }
    (*pane).output_generation += 1;
    let pane_ref = &*pane;
    let window = &*pane_ref.window();
    window_update_activity(ptr::from_ref(window).cast_mut());
    if !(*pane)
        .flags
        .contains(PaneFlags::ACTIVITY)
    {
        (*pane)
            .flags
            .insert(PaneFlags::ACTIVITY);
        events_fire_pane(c"pane-activity".as_ptr(), pane);
    }
    (*pane)
        .flags
        .insert(PaneFlags::CHANGED);
    if !(*pane)
        .modes
        .is_empty()
    {
        (*pane)
            .flags
            .insert(PaneFlags::UNSEENCHANGES);
    }
    (*parser).writer = input_pane_writer(pane);
    let bytes = ::core::slice::from_raw_parts(buf, len);
    crate::log_debug!(
        "input_parse_buffer: %{} {}, {len} bytes: {}",
        (*pane)
            .id
            .get(),
        LogBytes(
            (*parser)
                .state
                .name()
                .to_bytes()
        ),
        // C printed the bytes with `%.*s`, which stops at a NUL.
        LogBytes(c_string_bytes(bytes)),
    );
    input_parse(parser, buf, len);
    (*parser)
        .writer
        .finish();
}
/// Parses `len` bytes at `buf` into `screen`, redrawing through `callback`.
pub unsafe fn input_parse_screen(
    parser: *mut InputParser,
    screen: *mut Screen,
    callback: Option<InitTtyContext>,
    callback_data: *mut ::core::ffi::c_void,
    buf: *const u8,
    len: usize,
) {
    if len == 0 {
        return;
    }
    (*parser).writer = ScreenWriter::start_callback(screen, callback, callback_data);
    input_parse(parser, buf, len);
    (*parser)
        .writer
        .finish();
}
impl InputParser {
    /// Splits the collected parameter bytes at `;` into `params` (tmux
    /// `input_split`); false drops the sequence for a number past `INT_MAX`
    /// or a list reaching `INPUT_PARAMS_LIMIT`.
    fn split_parameters(&mut self) -> bool {
        let Self {
            parameter_bytes,
            params,
            ..
        } = self;
        params.clear();
        if parameter_bytes
            .as_bytes()
            .is_empty()
        {
            return true;
        }
        for field in parameter_bytes
            .as_bytes()
            .split(|&byte| byte == b';')
        {
            let param = if field.is_empty() {
                InputParam::Missing
            } else if field.contains(&b':') {
                InputParam::String(field.to_vec())
            } else {
                match strtonum_bytes(field, 0, i64::from(INT_MAX)) {
                    Ok(number) => InputParam::Number(number as i32),
                    Err(_) => return false,
                }
            };
            params.push(param);
            if params.len() == INPUT_PARAMS_LIMIT {
                return false;
            }
        }
        for (index, param) in params
            .iter()
            .enumerate()
        {
            match param {
                InputParam::Missing => crate::log_debug!("parameter {index}: missing"),
                InputParam::String(text) => {
                    crate::log_debug!("parameter {index}: string {}", LogBytes(text));
                }
                InputParam::Number(number) => {
                    crate::log_debug!("parameter {index}: number {number}");
                }
            }
        }
        true
    }

    /// Parameter `index` of the last CSI, at least `minimum`: `default` when
    /// it is absent or empty and -1 when it has sub-parameters (tmux
    /// `input_get`). Numbers are never negative, so -1 is only ambiguous with
    /// a default of -1, as in tmux.
    #[inline]
    fn param(&self, index: usize, minimum: i32, default: i32) -> i32 {
        param_value(&self.params, index, minimum, default)
    }

    /// The count most cursor and editing sequences take from their first
    /// parameter: at least 1, 1 when absent; none when it has sub-parameters.
    fn count_param(&self) -> Option<u32> {
        match self.param(0, 1, 1) {
            -1 => None,
            count => Some(count as u32),
        }
    }

    /// The byte being handled, as C's `%c` logged it.
    #[inline]
    fn current_byte_for_log(&self) -> LogBytes<'_> {
        LogBytes(::core::slice::from_ref(&self.current_byte))
    }

    /// Logs that `function` has no handling for the current byte.
    #[cold]
    fn log_unknown(&self, function: &str) {
        crate::log_debug!("{function}: unknown '{}'", self.current_byte_for_log());
    }
}

/// See [`InputParser::param`].
fn param_value(params: &[InputParam], index: usize, minimum: i32, default: i32) -> i32 {
    match params.get(index) {
        None | Some(InputParam::Missing) => default,
        Some(InputParam::String(_)) => -1,
        Some(InputParam::Number(number)) => (*number).max(minimum),
    }
}
unsafe fn input_write_reply(parser: *mut InputParser, data: &[u8]) {
    if let Some(replies) = (*parser)
        .replies
        .borrow_mut()
        .as_mut()
    {
        replies.extend_from_slice(data);
    } else if !(*parser)
        .pane
        .is_null()
    {
        // Replies go back to the pane PTY (upstream: bufferevent_write(ictx->event)).
        crate::mux::window::window_pane_write_raw(
            (*parser).pane,
            data.as_ptr()
                .cast(),
            data.len(),
        );
    }
}

unsafe fn input_send_reply(parser: *mut InputParser, reply: &[u8]) {
    // C printed the reply with `%.*s`, which stops at a NUL.
    crate::log_debug!("input_send_reply: {}", LogBytes(c_string_bytes(reply)));
    input_write_reply(parser, reply);
}

/// Sends the reply a queued request was holding, once the requests ahead of it
/// are done. Taking it keeps the request's own teardown from sending it twice.
unsafe fn input_send_queued_reply(ir: *mut input_request) {
    if let Some(reply) = (*ir)
        .reply
        .take()
    {
        input_send_reply((*ir).ictx, reply.as_bytes());
    }
}

/// Answers the terminal with one complete escape sequence.
///
/// The reply exists in full before anything can happen to it, so a refused
/// allocation ends the process under `xvasprintf`'s diagnostic rather than
/// letting half a sequence reach the pane. With `add` the reply waits behind
/// the requests already outstanding instead of overtaking their answers.
unsafe fn input_reply(parser: *mut InputParser, add: bool, build: impl FnOnce(&mut ByteWriter)) {
    let reply = OpaqueCString::new(build_c_string_or_fatal(build));
    if add
        && !(*parser)
            .requests
            .tqh_first
            .is_null()
    {
        let request = input_make_request(parser, input_request_type::INPUT_REQUEST_QUEUE);
        (*request).reply = Some(reply);
    } else {
        input_send_reply(parser, reply.as_bytes());
    }
}

/// Forgets the sequence collected so far (entering ESC, CSI and the string states).
unsafe fn input_clear(parser: *mut InputParser) {
    input_cancel_deadline(parser, DeadlineKind::InputGround);
    let parser = &mut *parser;
    parser
        .intermediates
        .clear();
    parser
        .parameter_bytes
        .clear();
    parser
        .string_buffer
        .clear();
    parser.input_end = input_end_type::INPUT_END_ST;
    parser
        .flags
        .remove(InputFlags::DISCARD);
}

/// Entering ground: the sequence is over.
unsafe fn input_ground(parser: *mut InputParser) {
    input_cancel_deadline(parser, DeadlineKind::InputGround);
    let parser = &mut *parser;
    parser
        .since_ground
        .drain(usize::MAX);
    parser
        .string_buffer
        .release();
}

/// Prints the current byte in the character set shifted in.
unsafe fn input_print(parser: *mut InputParser) {
    input_stop_utf8(parser);
    let line_drawing = (*parser)
        .cell
        .line_drawing();
    let cell = &mut (*parser)
        .cell
        .cell;
    cell.attributes
        .set(CellAttributes::CHARSET, line_drawing);
    cell.character = Utf8Char::from_byte((*parser).current_byte);
    screen_write_collect_add(
        &raw mut (*parser).writer,
        &raw mut (*parser)
            .cell
            .cell,
    );
    utf8_copy(
        &raw mut (*parser).last,
        &raw const (*parser)
            .cell
            .cell
            .character,
    );
    (*parser)
        .flags
        .insert(InputFlags::LAST);
    (*parser)
        .cell
        .cell
        .attributes
        .remove(CellAttributes::CHARSET);
}

unsafe fn input_intermediate(parser: *mut InputParser) {
    let parser = &mut *parser;
    if !parser
        .intermediates
        .push(parser.current_byte)
    {
        parser
            .flags
            .insert(InputFlags::DISCARD);
    }
}

unsafe fn input_parameter(parser: *mut InputParser) {
    let parser = &mut *parser;
    if !parser
        .parameter_bytes
        .push(parser.current_byte)
    {
        parser
            .flags
            .insert(InputFlags::DISCARD);
    }
}

/// Appends the current byte to the string being collected (tmux `input_input`).
unsafe fn input_input(parser: *mut InputParser) {
    let parser = &mut *parser;
    if !parser
        .string_buffer
        .push(parser.current_byte, input_buffer_size)
    {
        parser
            .flags
            .insert(InputFlags::DISCARD);
    }
}

unsafe fn input_c0_dispatch(parser: *mut InputParser) {
    let writer: *mut ScreenWriter = &raw mut (*parser).writer;
    let screen = (*writer).screen;
    input_stop_utf8(parser);
    crate::log_debug!("input_c0_dispatch: '{}'", (*parser).current_byte_for_log());
    match (*parser).current_byte {
        // NUL
        0x00 => {}
        // BEL
        0x07 => {
            let pane = (*parser).pane;
            if !pane.is_null() {
                events_fire_pane(c"pane-bell".as_ptr(), pane);
                let pane = &*pane;
                let window = &*pane.window();
                alerts_queue(ptr::from_ref(window).cast_mut(), WINDOW_BELL);
            }
        }
        // BS
        0x08 => screen_write_backspace(writer),
        // HT
        0x09 => input_horizontal_tab(parser),
        // LF, VT, FF
        0x0a..=0x0c => {
            screen_write_linefeed(
                writer,
                0,
                (*parser)
                    .cell
                    .cell
                    .background,
            );
            if (*screen)
                .mode
                .contains(ScreenMode::CRLF)
            {
                screen_write_carriagereturn(writer);
            }
        }
        // CR
        0x0d => screen_write_carriagereturn(writer),
        // SO
        0x0e => {
            (*parser)
                .cell
                .shifted_out = true
        }
        // SI
        0x0f => {
            (*parser)
                .cell
                .shifted_out = false
        }
        _ => (*parser).log_unknown("input_c0_dispatch"),
    }
    (*parser)
        .flags
        .remove(InputFlags::LAST);
}

/// Moves to the next tab stop. Over blank cells that all look alike, the
/// run becomes one tab cell instead, so it is copied as a tab.
unsafe fn input_horizontal_tab(parser: *mut InputParser) {
    let screen = (*parser)
        .writer
        .screen;
    let grid = (*screen).grid;
    let last_column = (*grid).width - 1;
    let start = (*screen).cursor_x;
    if start >= last_column {
        return;
    }
    let line = (*screen).cursor_y + (*grid).history_size;
    let mut first = Cell::default();
    grid_get_cell(grid, start, line, &raw mut first);

    let mut column = start;
    let mut has_content = false;
    loop {
        if !has_content {
            let mut cell = Cell::default();
            grid_get_cell(grid, column, line, &raw mut cell);
            has_content = cell
                .character
                .len()
                != 1
                || cell
                    .character
                    .first_byte()
                    != b' '
                || grid_cells_look_equal(&raw mut cell, &raw mut first) == 0;
        }
        column += 1;
        if (*screen)
            .tab_stops
            .contains(column)
            || column >= last_column
        {
            break;
        }
    }

    // tmux compares against the size of a cell's character bytes.
    let width = column - start;
    if has_content || width as usize > Utf8Char::CAPACITY {
        (*screen).cursor_x = column;
    } else {
        let mut cell = Cell::default();
        grid_get_cell(grid, start, line, &raw mut cell);
        grid_set_tab(&mut cell, width);
        screen_write_collect_add(&raw mut (*parser).writer, &raw mut cell);
    }
}

unsafe fn input_esc_dispatch(parser: *mut InputParser) {
    let writer: *mut ScreenWriter = &raw mut (*parser).writer;
    let screen = (*writer).screen;
    if (*parser)
        .flags
        .contains(InputFlags::DISCARD)
    {
        return;
    }
    crate::log_debug!(
        "input_esc_dispatch: '{}', {}",
        (*parser).current_byte_for_log(),
        LogBytes(
            (*parser)
                .intermediates
                .as_bytes()
        ),
    );
    let Some(command) = dispatch_lookup(
        &ESC_TABLE,
        (*parser).current_byte,
        (*parser)
            .intermediates
            .as_bytes(),
    ) else {
        (*parser).log_unknown("input_esc_dispatch");
        return;
    };
    let background = (*parser)
        .cell
        .cell
        .background;
    match command {
        EscCommand::Ris => {
            if let Some(palette) = (*parser)
                .palette
                .as_mut()
            {
                palette.reset();
            }
            input_reset_cell(parser);
            screen_write_reset(writer);
            screen_write_fullredraw(writer);
        }
        EscCommand::Ind => screen_write_linefeed(writer, 0, background),
        EscCommand::Nel => {
            screen_write_carriagereturn(writer);
            screen_write_linefeed(writer, 0, background);
        }
        EscCommand::Hts => {
            let grid = &*(*screen).grid;
            if (*screen).cursor_x < grid.width {
                (*screen)
                    .tab_stops
                    .set((*screen).cursor_x);
            }
        }
        EscCommand::Ri => screen_write_reverseindex(writer, background),
        EscCommand::Deckpam => screen_write_mode_set(writer, ScreenMode::KEYPAD),
        EscCommand::Deckpnm => screen_write_mode_clear(writer, ScreenMode::KEYPAD),
        EscCommand::Decsc => input_save_state(parser),
        EscCommand::Decrc => input_restore_state(parser),
        EscCommand::Decaln => screen_write_alignmenttest(writer),
        EscCommand::Scsg0On => {
            (*parser)
                .cell
                .g0_line_drawing = true
        }
        EscCommand::Scsg0Off => {
            (*parser)
                .cell
                .g0_line_drawing = false
        }
        EscCommand::Scsg1On => {
            (*parser)
                .cell
                .g1_line_drawing = true
        }
        EscCommand::Scsg1Off => {
            (*parser)
                .cell
                .g1_line_drawing = false
        }
        EscCommand::St => {}
    }
    (*parser)
        .flags
        .remove(InputFlags::LAST);
}
unsafe fn input_csi_dispatch(parser: *mut InputParser) {
    let writer: *mut ScreenWriter = &raw mut (*parser).writer;
    let screen = (*writer).screen;
    if (*parser)
        .flags
        .contains(InputFlags::DISCARD)
    {
        return;
    }
    crate::log_debug!(
        "input_csi_dispatch: '{}' \"{}\" \"{}\"",
        (*parser).current_byte_for_log(),
        LogBytes(
            (*parser)
                .intermediates
                .as_bytes()
        ),
        LogBytes(
            (*parser)
                .parameter_bytes
                .as_bytes()
        ),
    );
    if !(*parser).split_parameters() {
        return;
    }
    let Some(command) = dispatch_lookup(
        &CSI_TABLE,
        (*parser).current_byte,
        (*parser)
            .intermediates
            .as_bytes(),
    ) else {
        (*parser).log_unknown("input_csi_dispatch");
        return;
    };

    let background = (*parser)
        .cell
        .cell
        .background;
    // Most sequences move or edit by the count in their first parameter.
    let count = (*parser).count_param();
    match command {
        CsiCommand::Cbt => input_backward_tab(parser),
        CsiCommand::Cub => {
            if let Some(count) = count {
                screen_write_cursorleft(writer, count);
            }
        }
        CsiCommand::Cud => {
            if let Some(count) = count {
                screen_write_cursordown(writer, count);
            }
        }
        CsiCommand::Cuf => {
            if let Some(count) = count {
                screen_write_cursorright(writer, count);
            }
        }
        CsiCommand::Cuu => {
            if let Some(count) = count {
                screen_write_cursorup(writer, count);
            }
        }
        CsiCommand::Cnl => {
            if let Some(count) = count {
                screen_write_carriagereturn(writer);
                screen_write_cursordown(writer, count);
            }
        }
        CsiCommand::Cpl => {
            if let Some(count) = count {
                screen_write_carriagereturn(writer);
                screen_write_cursorup(writer, count);
            }
        }
        CsiCommand::Cup => {
            let row = (*parser).param(0, 1, 1);
            let column = (*parser).param(1, 1, 1);
            if row != -1 && column != -1 {
                screen_write_cursormove(writer, Some((column - 1) as u32), Some((row - 1) as u32), true);
            }
        }
        CsiCommand::Hpa => {
            let column = (*parser).param(0, 1, 1);
            if column != -1 {
                screen_write_cursormove(writer, Some((column - 1) as u32), None, true);
            }
        }
        CsiCommand::Vpa => {
            let row = (*parser).param(0, 1, 1);
            if row != -1 {
                screen_write_cursormove(writer, None, Some((row - 1) as u32), true);
            }
        }
        CsiCommand::ModSet => input_csi_dispatch_modset(parser),
        CsiCommand::ModOff => {
            if (*parser).param(0, 0, 0) == 4 {
                screen_write_mode_clear(writer, ScreenMode::EXTENDED_KEY_MODES);
                if options_get_number(global_options, c"extended-keys".as_ptr()) == 2 {
                    screen_write_mode_set(writer, ScreenMode::EXTENDED_KEYS);
                }
            }
        }
        CsiCommand::Winops => input_csi_dispatch_winops(parser),
        CsiCommand::Da => match (*parser).param(0, 0, 0) {
            -1 => {}
            0 => input_reply(parser, true, |reply| reply.bytes(b"\x1B[?1;2c")),
            _ => (*parser).log_unknown("input_csi_dispatch"),
        },
        CsiCommand::DaTwo => match (*parser).param(0, 0, 0) {
            -1 => {}
            0 => input_reply(parser, true, |reply| reply.bytes(b"\x1B[>84;0;0c")),
            _ => (*parser).log_unknown("input_csi_dispatch"),
        },
        CsiCommand::Ech => {
            if let Some(count) = count {
                screen_write_clearcharacter(writer, count, background);
            }
        }
        CsiCommand::Dch => {
            if let Some(count) = count {
                screen_write_deletecharacter(writer, count, background);
            }
        }
        CsiCommand::Ich => {
            if let Some(count) = count {
                screen_write_insertcharacter(writer, count, background);
            }
        }
        CsiCommand::Dl => {
            if let Some(count) = count {
                screen_write_deleteline(writer, count, background);
            }
        }
        CsiCommand::Il => {
            if let Some(count) = count {
                screen_write_insertline(writer, count, background);
            }
        }
        CsiCommand::Su => {
            if let Some(count) = count {
                screen_write_scrollup(writer, count, background);
            }
        }
        CsiCommand::Sd => {
            if let Some(count) = count {
                screen_write_scrolldown(writer, count, background);
            }
        }
        CsiCommand::Decstbm => {
            let top = (*parser).param(0, 1, 1);
            let grid = &*(*screen).grid;
            let bottom = (*parser).param(1, 1, grid.height as i32);
            if top != -1 && bottom != -1 {
                screen_write_scrollregion(writer, (top - 1) as u32, (bottom - 1) as u32);
            }
        }
        CsiCommand::DsrPrivate => {
            if (*parser).param(0, 0, 0) == 996 {
                input_report_current_theme(parser);
            }
        }
        CsiCommand::Query => {
            let mode = (*parser).param(0, 0, 0);
            let state = match mode {
                4 => decrqm_state(
                    (*screen)
                        .mode
                        .contains(ScreenMode::INSERT),
                ),
                _ => 0,
            };
            if mode > 0 {
                input_reply(parser, true, |reply| write!(reply, "\x1B[{mode};{state}$y"));
            }
        }
        CsiCommand::QueryPrivate => {
            let mode = (*parser).param(0, 0, 0);
            let state = input_private_mode_state(parser, mode);
            if mode > 0 {
                input_reply(parser, true, |reply| write!(reply, "\x1B[?{mode};{state}$y"));
            }
        }
        CsiCommand::Dsr => match (*parser).param(0, 0, 0) {
            -1 => {}
            5 => input_reply(parser, true, |reply| reply.bytes(b"\x1B[0n")),
            6 => {
                let row = (*screen).cursor_y + 1;
                let column = (*screen).cursor_x + 1;
                input_reply(parser, true, |reply| write!(reply, "\x1B[{row};{column}R"));
            }
            _ => (*parser).log_unknown("input_csi_dispatch"),
        },
        CsiCommand::Ed => match (*parser).param(0, 0, 0) {
            -1 => {}
            0 => screen_write_clearendofscreen(writer, background),
            1 => screen_write_clearstartofscreen(writer, background),
            2 => screen_write_clearscreen(writer, background),
            3 => {
                if (*parser).param(1, 0, 0) == 0 {
                    screen_write_clearhistory(writer);
                }
            }
            _ => (*parser).log_unknown("input_csi_dispatch"),
        },
        CsiCommand::El => match (*parser).param(0, 0, 0) {
            -1 => {}
            0 => screen_write_clearendofline(writer, background),
            1 => screen_write_clearstartofline(writer, background),
            2 => screen_write_clearline(writer, background),
            _ => (*parser).log_unknown("input_csi_dispatch"),
        },
        CsiCommand::Rep => input_repeat(parser),
        CsiCommand::Rcp => input_restore_state(parser),
        CsiCommand::Scp => input_save_state(parser),
        CsiCommand::Sgr => input_csi_dispatch_sgr(parser),
        CsiCommand::Rm => input_csi_dispatch_rm(parser),
        CsiCommand::RmPrivate => input_csi_dispatch_rm_private(parser),
        CsiCommand::Sm => input_csi_dispatch_sm(parser),
        CsiCommand::SmPrivate => input_csi_dispatch_sm_private(parser),
        // XTSMGRAPHICS: tmux has no graphics to report on.
        CsiCommand::SmGraphics => {}
        CsiCommand::Tbc => match (*parser).param(0, 0, 0) {
            -1 => {}
            0 => {
                let grid = &*(*screen).grid;
                if (*screen).cursor_x < grid.width {
                    (*screen)
                        .tab_stops
                        .clear((*screen).cursor_x);
                }
            }
            3 => (*screen)
                .tab_stops
                .clear_all(),
            _ => (*parser).log_unknown("input_csi_dispatch"),
        },
        CsiCommand::Decscusr => {
            let style = (*parser).param(0, 0, 0);
            if style != -1 {
                let style = style as u32;
                screen_set_cursor_style(style, &mut (*screen).cursor_style, &mut (*screen).mode);
                if style == 0 {
                    screen_write_mode_clear(writer, ScreenMode::CURSOR_BLINKING_SET);
                }
            }
        }
        CsiCommand::Xda => {
            if (*parser).param(0, 0, 0) == 0 {
                input_reply(parser, true, |reply| {
                    reply.bytes(b"\x1BP>|tmux ");
                    reply.c_str(getversion());
                    reply.bytes(b"\x1B\\");
                });
            }
        }
    }
    (*parser)
        .flags
        .remove(InputFlags::LAST);
}

/// CSI > 4 ; Pv m: the extended key mode, if `extended-keys` allows one.
unsafe fn input_csi_dispatch_modset(parser: *mut InputParser) {
    let writer: *mut ScreenWriter = &raw mut (*parser).writer;
    if (*parser).param(0, 0, 0) != 4 {
        return;
    }
    let requested = (*parser).param(1, 0, 0);
    let extended_keys = options_get_number(global_options, c"extended-keys".as_ptr());
    if extended_keys == 0 {
        return;
    }
    screen_write_mode_clear(writer, ScreenMode::EXTENDED_KEY_MODES);
    if requested == 2 {
        screen_write_mode_set(writer, ScreenMode::EXTENDED_KEYS_2);
    } else if requested == 1 || extended_keys == 2 {
        screen_write_mode_set(writer, ScreenMode::EXTENDED_KEYS);
    }
}

/// CBT: back to the previous tab stop, `count` times.
unsafe fn input_backward_tab(parser: *mut InputParser) {
    let screen = (*parser)
        .writer
        .screen;
    let grid = &*(*screen).grid;
    let last_column = grid.width - 1;
    let mut column = (*screen)
        .cursor_x
        .min(last_column);
    let Some(count) = (*parser).count_param() else {
        return;
    };
    for _ in 0..count {
        if column == 0 {
            break;
        }
        column -= 1;
        while column > 0
            && !(*screen)
                .tab_stops
                .contains(column)
        {
            column -= 1;
        }
    }
    (*screen).cursor_x = column;
}

/// REP: prints the last printed character again, no further than the
/// right edge.
unsafe fn input_repeat(parser: *mut InputParser) {
    let Some(count) = (*parser).count_param() else {
        return;
    };
    let screen = (*parser)
        .writer
        .screen;
    // A pane narrowed in the alternate screen keeps its old cursor column; C's
    // int remainder is then negative and nothing is repeated.
    let grid = &*(*screen).grid;
    let count = count.min(
        grid.width
            .saturating_sub((*screen).cursor_x),
    );
    if !(*parser)
        .flags
        .contains(InputFlags::LAST)
    {
        return;
    }
    let line_drawing = (*parser)
        .cell
        .line_drawing();
    (*parser)
        .cell
        .cell
        .attributes
        .set(CellAttributes::CHARSET, line_drawing);
    utf8_copy(
        &raw mut (*parser)
            .cell
            .cell
            .character,
        &raw const (*parser).last,
    );
    for _ in 0..count {
        screen_write_collect_add(
            &raw mut (*parser).writer,
            &raw mut (*parser)
                .cell
                .cell,
        );
    }
}

/// The DECRQM answer: 1 for a mode that is set, 2 for one that is reset.
#[inline]
fn decrqm_state(set: bool) -> i32 {
    if set { 1 } else { 2 }
}

/// The DECRQM answer for private mode `mode`; 4 is permanently reset and 0
/// an unknown mode.
unsafe fn input_private_mode_state(parser: *mut InputParser, mode: i32) -> i32 {
    let screen = (*parser)
        .writer
        .screen;
    let flag = match mode {
        1 => ScreenMode::CURSOR_KEYS,
        3 => return 4,
        6 => ScreenMode::ORIGIN,
        7 => ScreenMode::WRAP,
        12 => return input_cursor_blinking_state(parser),
        25 => ScreenMode::CURSOR,
        47 | 1047 | 1049 => {
            return decrqm_state(
                (*screen)
                    .saved_grid
                    .is_some(),
            );
        }
        1000 => ScreenMode::MOUSE_STANDARD,
        1002 => ScreenMode::MOUSE_BUTTON,
        1003 => ScreenMode::MOUSE_ALL,
        1004 => ScreenMode::FOCUS_EVENTS,
        1005 => ScreenMode::MOUSE_UTF8,
        1006 => ScreenMode::MOUSE_SGR,
        2004 => ScreenMode::BRACKET_PASTE,
        2026 => ScreenMode::SYNC,
        2031 => ScreenMode::THEME_UPDATES,
        _ => return 0,
    };
    decrqm_state(
        (*screen)
            .mode
            .contains(flag),
    )
}

/// DECRQM for mode 12: the screen's own blinking once an application chose
/// a cursor, otherwise what the `cursor-style` option says.
unsafe fn input_cursor_blinking_state(parser: *mut InputParser) -> i32 {
    let screen = (*parser)
        .writer
        .screen;
    if (*screen).cursor_style != CursorStyle::Default
        || (*screen)
            .mode
            .contains(ScreenMode::CURSOR_BLINKING_SET)
    {
        return decrqm_state(
            (*screen)
                .mode
                .contains(ScreenMode::CURSOR_BLINKING),
        );
    }
    let style = options_get_number(input_options(parser), c"cursor-style".as_ptr());
    // The blinking block, underline and bar styles.
    decrqm_state(matches!(style, 1 | 3 | 5))
}

/// The pane's options, or the global window options for a parser without a pane.
unsafe fn input_options(parser: *mut InputParser) -> *mut OptionStore {
    let pane = (*parser).pane;
    if pane.is_null() {
        global_w_options
    } else {
        (*pane).options
    }
}
/// RM: resets each ANSI mode listed.
unsafe fn input_csi_dispatch_rm(parser: *mut InputParser) {
    let writer: *mut ScreenWriter = &raw mut (*parser).writer;
    for index in 0..(*parser)
        .params
        .len()
    {
        match (*parser).param(index, 0, -1) {
            -1 => {}
            4 => screen_write_mode_clear(writer, ScreenMode::INSERT),
            34 => screen_write_mode_set(writer, ScreenMode::CURSOR_VERY_VISIBLE),
            _ => (*parser).log_unknown("input_csi_dispatch_rm"),
        }
    }
}

/// DECRST: resets each private mode listed.
unsafe fn input_csi_dispatch_rm_private(parser: *mut InputParser) {
    let writer: *mut ScreenWriter = &raw mut (*parser).writer;
    let cell: *mut Cell = &raw mut (*parser)
        .cell
        .cell;
    for index in 0..(*parser)
        .params
        .len()
    {
        match (*parser).param(index, 0, -1) {
            -1 => {}
            1 => screen_write_mode_clear(writer, ScreenMode::CURSOR_KEYS),
            3 => {
                screen_write_cursormove(writer, Some(0), Some(0), true);
                screen_write_clearscreen(writer, (*cell).background);
            }
            6 => {
                screen_write_mode_clear(writer, ScreenMode::ORIGIN);
                screen_write_cursormove(writer, Some(0), Some(0), true);
            }
            7 => screen_write_mode_clear(writer, ScreenMode::WRAP),
            12 => {
                screen_write_mode_clear(writer, ScreenMode::CURSOR_BLINKING);
                screen_write_mode_set(writer, ScreenMode::CURSOR_BLINKING_SET);
            }
            25 => screen_write_mode_clear(writer, ScreenMode::CURSOR),
            1000..=1003 => screen_write_mode_clear(writer, ScreenMode::ALL_MOUSE_MODES),
            1004 => screen_write_mode_clear(writer, ScreenMode::FOCUS_EVENTS),
            1005 => screen_write_mode_clear(writer, ScreenMode::MOUSE_UTF8),
            1006 => screen_write_mode_clear(writer, ScreenMode::MOUSE_SGR),
            47 | 1047 => screen_write_alternateoff(writer, cell, 0),
            1049 => screen_write_alternateoff(writer, cell, 1),
            2004 => screen_write_mode_clear(writer, ScreenMode::BRACKET_PASTE),
            2026 => screen_write_end_sync(writer),
            2031 => {
                screen_write_mode_clear(writer, ScreenMode::THEME_UPDATES);
                let pane = (*parser).pane;
                if !pane.is_null() {
                    (*pane)
                        .flags
                        .remove(PaneFlags::THEMECHANGED);
                }
            }
            _ => (*parser).log_unknown("input_csi_dispatch_rm_private"),
        }
    }
}

/// SM: sets each ANSI mode listed.
unsafe fn input_csi_dispatch_sm(parser: *mut InputParser) {
    let writer: *mut ScreenWriter = &raw mut (*parser).writer;
    for index in 0..(*parser)
        .params
        .len()
    {
        match (*parser).param(index, 0, -1) {
            -1 => {}
            4 => screen_write_mode_set(writer, ScreenMode::INSERT),
            34 => screen_write_mode_clear(writer, ScreenMode::CURSOR_VERY_VISIBLE),
            _ => (*parser).log_unknown("input_csi_dispatch_sm"),
        }
    }
}

/// DECSET: sets each private mode listed.
unsafe fn input_csi_dispatch_sm_private(parser: *mut InputParser) {
    let writer: *mut ScreenWriter = &raw mut (*parser).writer;
    let cell: *mut Cell = &raw mut (*parser)
        .cell
        .cell;
    for index in 0..(*parser)
        .params
        .len()
    {
        match (*parser).param(index, 0, -1) {
            -1 => {}
            1 => screen_write_mode_set(writer, ScreenMode::CURSOR_KEYS),
            3 => {
                screen_write_cursormove(writer, Some(0), Some(0), true);
                screen_write_clearscreen(writer, (*cell).background);
            }
            6 => {
                screen_write_mode_set(writer, ScreenMode::ORIGIN);
                screen_write_cursormove(writer, Some(0), Some(0), true);
            }
            7 => screen_write_mode_set(writer, ScreenMode::WRAP),
            12 => {
                screen_write_mode_set(writer, ScreenMode::CURSOR_BLINKING);
                screen_write_mode_set(writer, ScreenMode::CURSOR_BLINKING_SET);
            }
            25 => screen_write_mode_set(writer, ScreenMode::CURSOR),
            // Each mouse mode replaces the others.
            1000 => {
                screen_write_mode_clear(writer, ScreenMode::ALL_MOUSE_MODES);
                screen_write_mode_set(writer, ScreenMode::MOUSE_STANDARD);
            }
            1002 => {
                screen_write_mode_clear(writer, ScreenMode::ALL_MOUSE_MODES);
                screen_write_mode_set(writer, ScreenMode::MOUSE_BUTTON);
            }
            1003 => {
                screen_write_mode_clear(writer, ScreenMode::ALL_MOUSE_MODES);
                screen_write_mode_set(writer, ScreenMode::MOUSE_ALL);
            }
            1004 => screen_write_mode_set(writer, ScreenMode::FOCUS_EVENTS),
            1005 => screen_write_mode_set(writer, ScreenMode::MOUSE_UTF8),
            1006 => screen_write_mode_set(writer, ScreenMode::MOUSE_SGR),
            47 | 1047 => screen_write_alternateon(writer, cell, 0),
            1049 => screen_write_alternateon(writer, cell, 1),
            2004 => screen_write_mode_set(writer, ScreenMode::BRACKET_PASTE),
            2031 => {
                screen_write_mode_set(writer, ScreenMode::THEME_UPDATES);
                let pane = (*parser).pane;
                if !pane.is_null() {
                    (*pane).last_theme = window_pane_get_theme(pane);
                    (*pane)
                        .flags
                        .remove(PaneFlags::THEMECHANGED);
                }
            }
            2026 => screen_write_start_sync((*parser).pane),
            _ => (*parser).log_unknown("input_csi_dispatch_sm_private"),
        }
    }
}
/// XTWINOPS: each operation in the list, skipping the arguments of those
/// tmux ignores. A missing argument ends the list.
unsafe fn input_csi_dispatch_winops(parser: *mut InputParser) {
    let screen = (*parser)
        .writer
        .screen;
    let pane = (*parser).pane;
    let window: *mut window = if pane.is_null() {
        ptr::null_mut()
    } else {
        let pane = &*pane;
        pane.window()
    };
    let grid = &*(*screen).grid;
    let width = grid.width;
    let height = grid.height;
    // Cells and pixels per cell both come from 16-bit terminal sizes, so
    // their products fit a u32.
    let window_pixels = || (height * (*window).ypixel, width * (*window).xpixel);

    let mut index = 0;
    loop {
        let operation = (*parser).param(index, 0, -1);
        if operation == -1 {
            break;
        }
        match operation {
            1 | 2 | 5 | 6 | 7 | 11 | 13 | 20 | 21 | 24 => {}
            3 | 4 | 8 | 9 | 10 => {
                // Moves and resizes take two arguments, maximizing one.
                let arguments = if matches!(operation, 9 | 10) { 1 } else { 2 };
                for _ in 0..arguments {
                    index += 1;
                    if (*parser).param(index, 0, -1) == -1 {
                        return;
                    }
                }
            }
            14 if !window.is_null() => {
                let (pixel_height, pixel_width) = window_pixels();
                input_reply(parser, true, |reply| {
                    write!(reply, "\x1B[4;{pixel_height};{pixel_width}t");
                });
            }
            15 if !window.is_null() => {
                let (pixel_height, pixel_width) = window_pixels();
                input_reply(parser, true, |reply| {
                    write!(reply, "\x1B[5;{pixel_height};{pixel_width}t");
                });
            }
            16 if !window.is_null() => {
                let (ypixel, xpixel) = ((*window).ypixel, (*window).xpixel);
                input_reply(parser, true, |reply| {
                    write!(reply, "\x1B[6;{ypixel};{xpixel}t");
                });
            }
            14..=16 => {}
            18 => input_reply(parser, true, |reply| write!(reply, "\x1B[8;{height};{width}t")),
            19 => input_reply(parser, true, |reply| write!(reply, "\x1B[9;{height};{width}t")),
            22 => {
                index += 1;
                match (*parser).param(index, 0, -1) {
                    -1 => return,
                    0 | 2 => screen_push_title(screen),
                    _ => {}
                }
            }
            23 => {
                index += 1;
                match (*parser).param(index, 0, -1) {
                    -1 => return,
                    0 | 2 => {
                        screen_pop_title(screen);
                        if !pane.is_null() {
                            let title = (*screen)
                                .title
                                .clone();
                            input_fire_pane_title_changed(&*pane, &title);
                            server_redraw_window_borders(window);
                            server_status_window(window);
                        }
                    }
                    _ => {}
                }
            }
            _ => (*parser).log_unknown("input_csi_dispatch_winops"),
        }
        index += 1;
    }
}
/// SGR: applies each attribute listed to the cell printed text takes.
unsafe fn input_csi_dispatch_sgr(parser: *mut InputParser) {
    let InputParser {
        cell,
        params,
        ..
    } = &mut *parser;
    apply_sgr(&mut cell.cell, params, grid_default_cell);
}

/// Applies an SGR parameter list to `cell`; an empty list or 0 resets it to
/// `default_cell`.
fn apply_sgr(cell: &mut Cell, params: &[InputParam], default_cell: Cell) {
    if params.is_empty() {
        *cell = default_cell;
        return;
    }
    let mut index = 0;
    while index < params.len() {
        if let InputParam::String(sub_parameters) = &params[index] {
            apply_sgr_sub_parameters(cell, sub_parameters);
            index += 1;
            continue;
        }
        let number = param_value(params, index, 0, 0);
        match number {
            // An extended colour takes its form and values from the
            // parameters that follow, which it then consumes.
            38 | 48 | 58 => {
                index += 1;
                let argument = |offset| param_value(params, index + offset, 0, -1);
                match argument(0) {
                    2 => {
                        if apply_sgr_rgb(cell, number, argument(1), argument(2), argument(3)) {
                            index += 3;
                        }
                    }
                    5 => {
                        apply_sgr_256(cell, number, argument(1));
                        index += 1;
                    }
                    _ => {}
                }
            }
            _ => apply_sgr_attribute(cell, number, default_cell),
        }
        index += 1;
    }
}

/// One plain SGR number; unknown ones are ignored.
fn apply_sgr_attribute(cell: &mut Cell, number: i32, default_cell: Cell) {
    let attributes = &mut cell.attributes;
    match number {
        0 => {
            // A reset keeps the hyperlink, which only OSC 8 ends.
            let link = cell.link;
            *cell = default_cell;
            cell.link = link;
        }
        1 => attributes.insert(CellAttributes::BRIGHT),
        2 => attributes.insert(CellAttributes::DIM),
        3 => attributes.insert(CellAttributes::ITALICS),
        4 => set_underscore(cell, CellAttributes::UNDERSCORE),
        5 | 6 => attributes.insert(CellAttributes::BLINK),
        7 => attributes.insert(CellAttributes::REVERSE),
        8 => attributes.insert(CellAttributes::HIDDEN),
        9 => attributes.insert(CellAttributes::STRIKETHROUGH),
        21 => set_underscore(cell, CellAttributes::DOUBLE_UNDERSCORE),
        22 => attributes.remove(CellAttributes::BRIGHT | CellAttributes::DIM),
        23 => attributes.remove(CellAttributes::ITALICS),
        24 => attributes.remove(CellAttributes::ALL_UNDERSCORES),
        25 => attributes.remove(CellAttributes::BLINK),
        27 => attributes.remove(CellAttributes::REVERSE),
        28 => attributes.remove(CellAttributes::HIDDEN),
        29 => attributes.remove(CellAttributes::STRIKETHROUGH),
        30..=37 => cell.foreground = Colour::Basic(AnsiColour::ALL[(number - 30) as usize]),
        39 => cell.foreground = Colour::Default,
        40..=47 => cell.background = Colour::Basic(AnsiColour::ALL[(number - 40) as usize]),
        49 => cell.background = Colour::Default,
        53 => attributes.insert(CellAttributes::OVERLINE),
        55 => attributes.remove(CellAttributes::OVERLINE),
        59 => cell.underline_colour = Colour::Default,
        90..=97 => cell.foreground = Colour::Bright(AnsiColour::ALL[(number - 90) as usize]),
        100..=107 => cell.background = Colour::Bright(AnsiColour::ALL[(number - 100) as usize]),
        _ => {}
    }
}

/// Replaces whichever underline style the cell had with `style`.
#[inline]
fn set_underscore(cell: &mut Cell, style: CellAttributes) {
    cell.attributes
        .remove(CellAttributes::ALL_UNDERSCORES);
    cell.attributes
        .insert(style);
}

/// SGR 38, 48 or 58 (`selector`) with 5 and palette `index`. An index out of
/// range resets the foreground or background; the underline colour is then
/// left alone, as in tmux.
fn apply_sgr_256(cell: &mut Cell, selector: i32, index: i32) {
    match (selector, u8::try_from(index)) {
        (38, Ok(index)) => cell.foreground = Colour::Palette(index),
        (48, Ok(index)) => cell.background = Colour::Palette(index),
        (58, Ok(index)) => cell.underline_colour = Colour::Palette(index),
        (38, Err(_)) => cell.foreground = Colour::Default,
        (48, Err(_)) => cell.background = Colour::Default,
        _ => {}
    }
}

/// SGR 38, 48 or 58 (`selector`) with 2 and an RGB colour. False, leaving the
/// cell alone, when a component is missing or past 255.
fn apply_sgr_rgb(cell: &mut Cell, selector: i32, red: i32, green: i32, blue: i32) -> bool {
    let (Ok(red), Ok(green), Ok(blue)) = (u8::try_from(red), u8::try_from(green), u8::try_from(blue)) else {
        return false;
    };
    let colour = Colour::Rgb(red, green, blue);
    match selector {
        38 => cell.foreground = colour,
        48 => cell.background = colour,
        58 => cell.underline_colour = colour,
        _ => {}
    }
    true
}

/// tmux keeps the sub-parameters of one SGR parameter in an array of eight
/// and drops the parameter when the eighth arrives.
const SGR_SUB_PARAMETERS_LIMIT: usize = 8;

/// Applies one SGR parameter with `:` sub-parameters (tmux
/// `input_csi_dispatch_sgr_colon`): an underline style (`4:n`) or an
/// extended colour (`38:2:[colourspace:]r:g:b`, `38:5:n`).
fn apply_sgr_sub_parameters(cell: &mut Cell, param: &[u8]) {
    // Step 1: the numbers, -1 where a field is empty. A number past INT_MAX
    // or an eighth field drops the whole parameter.
    let mut values = [-1; SGR_SUB_PARAMETERS_LIMIT];
    let mut count = 0;
    for field in param.split(|&byte| byte == b':') {
        if !field.is_empty() {
            match strtonum_bytes(field, 0, i64::from(INT_MAX)) {
                Ok(value) => values[count] = value as i32,
                Err(_) => return,
            }
        }
        count += 1;
        if count == SGR_SUB_PARAMETERS_LIMIT {
            return;
        }
        crate::log_debug!("input_csi_dispatch_sgr_colon: {} = {}", count - 1, values[count - 1]);
    }

    // Step 2: what they select. Missing fields stay -1, which every use
    // below treats as out of range.
    let selector = values[0];
    if selector == 4 {
        if count != 2 {
            return;
        }
        let style = match values[1] {
            0 => {
                cell.attributes
                    .remove(CellAttributes::ALL_UNDERSCORES);
                return;
            }
            1 => CellAttributes::UNDERSCORE,
            2 => CellAttributes::DOUBLE_UNDERSCORE,
            3 => CellAttributes::CURLY_UNDERSCORE,
            4 => CellAttributes::DOTTED_UNDERSCORE,
            5 => CellAttributes::DASHED_UNDERSCORE,
            _ => return,
        };
        set_underscore(cell, style);
        return;
    }
    if count < 2 || !matches!(selector, 38 | 48 | 58) {
        return;
    }
    match values[1] {
        2 if count >= 3 => {
            // Five fields are `38:2:r:g:b`; otherwise a colourspace comes first.
            let first = if count == 5 { 2 } else { 3 };
            if count >= first + 3 {
                apply_sgr_rgb(cell, selector, values[first], values[first + 1], values[first + 2]);
            }
        }
        5 if count >= 3 => apply_sgr_256(cell, selector, values[2]),
        _ => {}
    }
}
unsafe fn input_end_bel(parser: *mut InputParser) {
    crate::log_debug!("input_end_bel");
    (*parser).input_end = input_end_type::INPUT_END_BEL;
}

/// Entering a DCS, OSC, APC or rename string: `function` names the tmux
/// handler for the log. An unfinished string times out.
unsafe fn input_enter_string(parser: *mut InputParser, function: &str) {
    crate::log_debug!("{function}");
    input_clear(parser);
    input_start_ground_timer(parser);
    (*parser)
        .flags
        .remove(InputFlags::LAST);
}

/// DECRQSS: only the cursor style (`$q q`) is answered; anything else is
/// reported as invalid.
unsafe fn input_handle_decrqss(parser: *mut InputParser) {
    let request = (*parser)
        .string_buffer
        .as_bytes();
    if request.len() < 3 || request[1] != b' ' || request[2] != b'q' {
        input_reply(parser, true, |reply| reply.bytes(b"\x1BP0$r\x1B\\"));
        return;
    }

    // The DECSCUSR number: the screen's style if an application set one,
    // otherwise the `cursor-style` option.
    let screen = (*parser)
        .writer
        .screen;
    let blinking = (*screen)
        .mode
        .contains(ScreenMode::CURSOR_BLINKING);
    let style = match (*screen).cursor_style {
        CursorStyle::Block => {
            if blinking {
                1
            } else {
                2
            }
        }
        CursorStyle::Underline => {
            if blinking {
                3
            } else {
                4
            }
        }
        CursorStyle::Bar => {
            if blinking {
                5
            } else {
                6
            }
        }
        CursorStyle::Default => {
            // C keeps the option number in an int (low 32 bits).
            let option = options_get_number(input_options(parser), c"cursor-style".as_ptr()) as i32;
            if (0..=6).contains(&option) { option } else { 0 }
        }
    };
    let mode = (*screen)
        .mode
        .bits();
    // C's `%#x` prints zero without the prefix.
    let mode_prefix = if mode == 0 { "" } else { "0x" };
    crate::log_debug!(
        "input_handle_decrqss: DECRQSS cursor -> Ps={style} (cstyle={} mode={mode_prefix}{mode:x})",
        (*screen).cursor_style as i32,
    );
    input_reply(parser, true, |reply| write!(reply, "\x1BP1$r q{style} q\x1B\\"));
}

/// The end of a DCS string: DECRQSS, or passthrough to the outer terminal
/// when `allow-passthrough` permits.
unsafe fn input_dcs_dispatch(parser: *mut InputParser) {
    if (*parser)
        .flags
        .contains(InputFlags::DISCARD)
    {
        crate::log_debug!(
            "input_dcs_dispatch: {} bytes (discard)",
            (*parser)
                .string_buffer
                .len()
        );
        return;
    }
    if (*parser)
        .intermediates
        .as_bytes()
        == b"$"
        && (*parser)
            .string_buffer
            .as_bytes()
            .first()
            == Some(&b'q')
    {
        input_handle_decrqss(parser);
        return;
    }
    let allow_passthrough = options_get_number(input_options(parser), c"allow-passthrough".as_ptr());
    if allow_passthrough == 0 {
        return;
    }
    let payload = (*parser)
        .string_buffer
        .as_bytes();
    crate::log_debug!("input_dcs_dispatch: \"{}\"", LogBytes(c_string_bytes(payload)));
    if let Some(passthrough) = payload.strip_prefix(b"tmux;") {
        // The writer only reads the passthrough bytes.
        // C passes the length as a u_int (low 32 bits) and the flag as 0/1.
        let length = passthrough.len() as u32;
        let flag = i32::from(allow_passthrough == 2);
        screen_write_rawstring(
            &raw mut (*parser).writer,
            passthrough
                .as_ptr()
                .cast_mut(),
            length,
            flag,
        );
    }
}
/// The end of an OSC string: `Ps;Pt`, dispatched on the number.
unsafe fn input_exit_osc(parser: *mut InputParser) {
    if (*parser)
        .flags
        .contains(InputFlags::DISCARD)
    {
        return;
    }
    // The handlers below reach back into the parser, so they work on a copy.
    let payload = (*parser)
        .string_buffer
        .as_c_str()
        .to_owned();
    let bytes = payload.to_bytes();
    if !bytes
        .first()
        .is_some_and(u8::is_ascii_digit)
    {
        return;
    }
    let end = if (*parser).input_end == input_end_type::INPUT_END_ST {
        "ST"
    } else {
        "BEL"
    };
    crate::log_debug!("input_exit_osc: \"{}\" (end {end})", LogBytes(bytes));

    let digits = bytes
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    // Wraps like C: OSC numbers accumulate in a u32, so 4294967300 selects OSC 4.
    let option = bytes[..digits]
        .iter()
        .fold(0u32, |option, &digit| {
            option
                .wrapping_mul(10)
                .wrapping_add(u32::from(digit - b'0'))
        });
    let argument_start = match bytes.get(digits) {
        None => digits,
        Some(b';') => digits + 1,
        Some(_) => return,
    };
    let argument = CStr::from_bytes_with_nul(&payload.as_bytes_with_nul()[argument_start..])
        .expect("the rest of a C string is a C string");

    let pane = (*parser).pane;
    match option {
        0 | 2 => input_set_title(parser, argument),
        4 => input_osc_4(parser, argument.to_bytes()),
        7 => {
            if !pane.is_null()
                && screen_set_path(
                    (*parser)
                        .writer
                        .screen,
                    argument.as_ptr(),
                    true,
                )
            {
                let pane = &*pane;
                let window = &*pane.window();
                let window_pointer = ptr::from_ref(window).cast_mut();
                server_redraw_window_borders(window_pointer);
                server_status_window(window_pointer);
            }
        }
        8 => input_osc_8(parser, argument.to_bytes()),
        9 => input_osc_9(parser, argument.to_bytes()),
        10 => input_osc_10(parser, argument.to_bytes()),
        11 => input_osc_11(parser, argument.to_bytes()),
        12 => input_osc_12(parser, argument.to_bytes()),
        52 => input_osc_52(parser, argument.to_bytes()),
        104 => input_osc_104(parser, argument.to_bytes()),
        110 => input_osc_110(parser, argument.to_bytes()),
        111 => input_osc_111(parser, argument.to_bytes()),
        112 => input_osc_112(parser, argument.to_bytes()),
        133 => input_osc_133(parser, argument.to_bytes()),
        _ => crate::log_debug!("input_exit_osc: unknown '{option}'"),
    }
}

/// OSC 0 or 2 and APC: sets the pane title if `allow-set-title` is on.
unsafe fn input_set_title(parser: *mut InputParser, title: &CStr) {
    let pane = (*parser).pane;
    if !pane.is_null()
        && options_get_number((*pane).options, c"allow-set-title".as_ptr()) != 0
        && screen_set_title(
            (*parser)
                .writer
                .screen,
            title.as_ptr(),
            true,
        )
    {
        input_fire_pane_title_changed(&*pane, title.to_bytes());
        let pane = &*pane;
        let window = &*pane.window();
        let window_pointer = ptr::from_ref(window).cast_mut();
        server_redraw_window_borders(window_pointer);
        server_status_window(window_pointer);
    }
}

unsafe fn input_exit_apc(parser: *mut InputParser) {
    if (*parser)
        .flags
        .contains(InputFlags::DISCARD)
    {
        return;
    }
    let title = (*parser)
        .string_buffer
        .as_c_str()
        .to_owned();
    crate::log_debug!("input_exit_apc: \"{}\"", LogBytes(title.to_bytes()));
    input_set_title(parser, &title);
}

/// The end of a rename string (`ESC k name ST`): names the window if
/// `allow-rename` is on; an empty name gives it back to `automatic-rename`.
unsafe fn input_exit_rename(parser: *mut InputParser) {
    let pane = (*parser).pane;
    if pane.is_null()
        || (*parser)
            .flags
            .contains(InputFlags::DISCARD)
    {
        return;
    }
    if options_get_number((*pane).options, c"allow-rename".as_ptr()) == 0 {
        return;
    }
    let name = (*parser)
        .string_buffer
        .as_c_str()
        .to_owned();
    crate::log_debug!("input_exit_rename: \"{}\"", LogBytes(name.to_bytes()));
    if utf8_isvalid(name.as_ptr()) == 0 {
        return;
    }
    let pane_ref = &*pane;
    let window = &*pane_ref.window();
    let window_pointer = ptr::from_ref(window).cast_mut();
    let automatic_rename = c"automatic-rename".as_ptr();
    if name.is_empty() {
        let entry = options_get_only(window.options, automatic_rename);
        if !entry.is_null() {
            // Removing a whole option cannot fail.
            let _ = options_remove_or_default(entry, None);
        }
        if options_get_number(window.options, automatic_rename) == 0 {
            window_set_name(window_pointer, c"".as_ptr(), 1);
        }
    } else {
        options_set_number(window.options, automatic_rename, 0);
        window_set_name(window_pointer, name.as_ptr(), 1);
    }
    server_redraw_window_borders(window_pointer);
    server_status_window(window_pointer);
}
/// A byte with the top bit set: the start or next byte of a UTF-8
/// character, printed once complete.
unsafe fn input_top_bit_set(parser: *mut InputParser) {
    let pending: *mut Utf8Char = &raw mut (*parser).utf8data;
    let byte = (*parser).current_byte;
    (*parser)
        .flags
        .remove(InputFlags::LAST);
    if !(*parser).utf8_started {
        (*parser).utf8_started = true;
        if utf8_open(pending, byte) != utf8_state::UTF8_MORE {
            input_stop_utf8(parser);
        }
        return;
    }
    match utf8_append(pending, byte) {
        utf8_state::UTF8_MORE => return,
        utf8_state::UTF8_ERROR => {
            input_stop_utf8(parser);
            return;
        }
        _ => {}
    }
    (*parser).utf8_started = false;
    crate::log_debug!(
        "input_top_bit_set {} '{}' (width {})",
        (*pending).len(),
        LogBytes((*pending).as_bytes()),
        (*pending).width(),
    );
    utf8_copy(
        &raw mut (*parser)
            .cell
            .cell
            .character,
        pending,
    );
    screen_write_collect_add(
        &raw mut (*parser).writer,
        &raw mut (*parser)
            .cell
            .cell,
    );
    utf8_copy(
        &raw mut (*parser).last,
        &raw const (*parser)
            .cell
            .cell
            .character,
    );
    (*parser)
        .flags
        .insert(InputFlags::LAST);
}
/// Answers a colour query for OSC `osc` (4 with palette `index`, 10, 11 or
/// 12) in the terminator the query used. `colour` is tmux's integer colour;
/// one without an RGB value gets no answer.
unsafe fn input_osc_colour_reply(
    parser: *mut InputParser,
    add: bool,
    osc: u32,
    index: i32,
    colour: i32,
    end: input_end_type,
) {
    let Some((red, green, blue)) = Colour::try_from(colour)
        .ok()
        .and_then(Colour::to_rgb)
    else {
        return;
    };
    input_reply(parser, add, |reply| {
        write!(reply, "\x1B]{osc};");
        // Only OSC 4 names which palette entry it is answering about.
        if osc == 4 {
            write!(reply, "{index};");
        }
        write!(reply, "rgb:{red:02x}{red:02x}/{green:02x}{green:02x}/{blue:02x}{blue:02x}");
        reply.bytes(end.terminator());
    });
}

/// Items read from an OSC 4 or 104 list, up to the first malformed one.
#[derive(Debug, PartialEq, Eq)]
struct PaletteList<Item> {
    items: Vec<Item>,
    malformed: bool,
}

/// `strtol(bytes, &end, 10)` as the OSC 4 and 104 lists use it: the number
/// as a palette index, none when it is negative or past 255 (overflow
/// included), and the bytes after it. Without digits `strtol` consumes
/// nothing, giving 0 and all of `bytes`.
fn parse_palette_index(bytes: &[u8]) -> (Option<u8>, &[u8]) {
    let start = bytes
        .iter()
        .position(|&byte| !is_c_space(byte))
        .unwrap_or(bytes.len());
    let signed = &bytes[start..];
    let (negative, unsigned) = match signed.first() {
        Some(b'-') => (true, &signed[1..]),
        Some(b'+') => (false, &signed[1..]),
        _ => (false, signed),
    };
    let digits = unsigned
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    if digits == 0 {
        return (Some(0), bytes);
    }
    // Saturating keeps an overflowing number out of range, as strtol's
    // clamp to LONG_MAX does.
    let magnitude = unsigned[..digits]
        .iter()
        .fold(0u32, |value, &digit| {
            value
                .saturating_mul(10)
                .saturating_add(u32::from(digit - b'0'))
        });
    let index = if negative && magnitude != 0 {
        None
    } else {
        u8::try_from(magnitude).ok()
    };
    (index, &unsigned[digits..])
}

/// The `index;spec` pairs of an OSC 4 payload; a spec is `?` for a query or
/// a colour. The list stops at an index that is missing its `;` or out of
/// range.
fn parse_osc_4(payload: &[u8]) -> PaletteList<(u8, &[u8])> {
    let mut items = Vec::new();
    let mut rest = payload;
    while !rest.is_empty() {
        let (index, after_index) = parse_palette_index(rest);
        let (Some(index), Some(after_separator)) = (index, after_index.strip_prefix(b";")) else {
            return PaletteList {
                items,
                malformed: true,
            };
        };
        let (spec, next) = match after_separator
            .iter()
            .position(|&byte| byte == b';')
        {
            Some(end) => (&after_separator[..end], &after_separator[end + 1..]),
            None => (after_separator, &after_separator[after_separator.len()..]),
        };
        items.push((index, spec));
        rest = next;
    }
    PaletteList {
        items,
        malformed: false,
    }
}

/// OSC 4: sets or queries palette entries. A query the palette cannot
/// answer is passed to the outer terminal.
unsafe fn input_osc_4(parser: *mut InputParser, payload: &[u8]) {
    let palette = (*parser).palette;
    let list = parse_osc_4(payload);
    let mut redraw = false;
    for &(index, spec) in &list.items {
        if spec == b"?" {
            let colour = palette
                .as_ref()
                .and_then(|palette| palette.get(Colour::Palette(index)))
                .map_or(-1, i32::from);
            if colour == -1 {
                input_add_request(parser, input_request_type::INPUT_REQUEST_PALETTE, index.into());
            } else {
                let end = (*parser).input_end;
                input_osc_colour_reply(parser, true, 4, index.into(), colour, end);
            }
        } else if let Ok(colour) = Colour::parse_x11(spec)
            && palette
                .as_mut()
                .is_some_and(|palette| palette.set(index, Some(colour)))
        {
            redraw = true;
        }
    }
    if list.malformed {
        crate::log_debug!("bad OSC 4: {}", LogBytes(payload));
    }
    if redraw {
        screen_write_fullredraw(&raw mut (*parser).writer);
    }
}

/// What an OSC 8 payload (`params;uri`) asks of the current hyperlink.
#[derive(Debug, PartialEq, Eq)]
enum HyperlinkRequest<'a> {
    /// An empty URI ends the link.
    End,
    /// Starts a link, named by the `id=` parameter if there is one.
    Start {
        id: Option<&'a [u8]>,
        uri: &'a [u8],
    },
}

/// Reads an OSC 8 payload; none without the `;` or with a second `id=`.
/// Parameters are `:`-separated, and an `id=` with nothing after it is
/// ignored.
fn parse_osc_8(payload: &[u8]) -> Option<HyperlinkRequest<'_>> {
    let separator = payload
        .iter()
        .position(|&byte| byte == b';')?;
    let (parameters, uri) = (&payload[..separator], &payload[separator + 1..]);
    let mut id = None;
    for parameter in parameters.split(|&byte| byte == b':') {
        if parameter.len() > 3 && parameter.starts_with(b"id=") {
            if id.is_some() {
                return None;
            }
            id = Some(&parameter[3..]);
        }
    }
    Some(if uri.is_empty() {
        HyperlinkRequest::End
    } else {
        HyperlinkRequest::Start {
            id,
            uri,
        }
    })
}

/// OSC 8: starts or ends the hyperlink printed text carries.
unsafe fn input_osc_8(parser: *mut InputParser, payload: &[u8]) {
    let cell: *mut Cell = &raw mut (*parser)
        .cell
        .cell;
    let (id, uri) = match parse_osc_8(payload) {
        None => {
            crate::log_debug!("bad OSC 8 {}", LogBytes(payload));
            return;
        }
        Some(HyperlinkRequest::End) => {
            (*cell).link = None;
            return;
        }
        Some(HyperlinkRequest::Start {
            id,
            uri,
        }) => (id, uri),
    };
    // An OSC payload never holds a NUL.
    let c_string = |bytes: &[u8]| CString::new(bytes).expect("an OSC payload has no NUL");
    let id = id.map(c_string);
    let screen = &mut *(*parser)
        .writer
        .screen;
    let hyperlinks = screen.hyperlinks_ptr();
    (*cell).link = hyperlinks_put(
        hyperlinks,
        c_string(uri).as_ptr(),
        id.as_ref()
            .map_or(ptr::null(), |id| id.as_ptr()),
    );
    // tmux logs "no link" as 0.
    let logged_link = (*cell)
        .link
        .map_or(0, u32::from);
    match id {
        None => crate::log_debug!("hyperlink (anonymous) {} = {logged_link}", LogBytes(uri)),
        Some(id) => {
            crate::log_debug!("hyperlink (id={}) {} = {logged_link}", LogBytes(id.as_bytes()), LogBytes(uri),)
        }
    }
}

unsafe fn input_set_progress_bar(parser: *mut InputParser, state: progress_bar_state, progress: i32) {
    screen_set_progress_bar(
        (*parser)
            .writer
            .screen,
        state,
        progress,
    );
    let pane = (*parser).pane;
    if !pane.is_null() {
        let pane = &*pane;
        let window = &*pane.window();
        let window_pointer = ptr::from_ref(window).cast_mut();
        server_redraw_window_borders(window_pointer);
        server_status_window(window_pointer);
    }
}

/// What an OSC 9 payload asks of the progress bar.
#[derive(Debug, PartialEq, Eq)]
enum ProgressRequest {
    /// Not ConEmu's `9;4`, or nothing after it.
    Ignored,
    Malformed,
    /// A state with its percentage, -1 when it gave none.
    Set(u32, i32),
}

/// Reads an OSC 9 payload: `4;state[;percentage]`, state 0 to 4 and the
/// percentage at most 100.
fn parse_osc_9(payload: &[u8]) -> ProgressRequest {
    let Some(rest) = payload.strip_prefix(b"4") else {
        return ProgressRequest::Ignored;
    };
    if rest.is_empty() || rest == b";" {
        return ProgressRequest::Ignored;
    }
    let Some(rest) = rest.strip_prefix(b";") else {
        return ProgressRequest::Ignored;
    };
    let Some((&state, rest)) = rest
        .split_first()
        .filter(|(state, _)| (b'0'..=b'4').contains(state))
    else {
        return ProgressRequest::Malformed;
    };
    let state = u32::from(state - b'0');
    if rest.is_empty() || rest == b";" {
        return ProgressRequest::Set(state, -1);
    }
    let Some(percentage) = rest.strip_prefix(b";") else {
        return ProgressRequest::Malformed;
    };
    let digits = percentage
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    let mut progress: i32 = 0;
    // tmux checks before each digit, so the value stays small.
    for &digit in &percentage[..digits] {
        if progress > 100 {
            return ProgressRequest::Malformed;
        }
        progress = progress * 10 + i32::from(digit - b'0');
    }
    if digits != percentage.len() || progress > 100 {
        return ProgressRequest::Malformed;
    }
    ProgressRequest::Set(state, progress)
}

/// OSC 9;4: the progress bar.
unsafe fn input_osc_9(parser: *mut InputParser, payload: &[u8]) {
    match parse_osc_9(payload) {
        ProgressRequest::Ignored => {}
        ProgressRequest::Malformed => crate::log_debug!("bad OSC 9;4 {}", LogBytes(payload)),
        ProgressRequest::Set(state, progress) => {
            input_set_progress_bar(parser, progress_bar_state(state), progress);
        }
    }
}
/// OSC 10: sets or queries the pane's default foreground.
unsafe fn input_osc_10(parser: *mut InputParser, payload: &[u8]) {
    let pane = (*parser).pane;
    if payload == b"?" {
        if pane.is_null() {
            return;
        }
        let mut colour = window_pane_get_fg_control_client(pane);
        if colour == -1 {
            let mut defaults = Cell::default();
            tty_default_colours(&raw mut defaults, pane, ptr::null_mut());
            colour = if defaults
                .foreground
                .is_default_or_terminal()
            {
                window_pane_get_fg(pane)
            } else {
                defaults
                    .foreground
                    .into()
            };
        }
        let end = (*parser).input_end;
        input_osc_colour_reply(parser, true, 10, 0, colour, end);
        return;
    }
    let Ok(colour) = Colour::parse_x11(payload) else {
        crate::log_debug!("bad OSC 10: {}", LogBytes(payload));
        return;
    };
    input_set_default_colour(parser, |palette| palette.foreground = colour, PaneFlags::STYLECHANGED);
}

/// OSC 110: resets the pane's default foreground.
unsafe fn input_osc_110(parser: *mut InputParser, payload: &[u8]) {
    if payload.is_empty() {
        input_set_default_colour(
            parser,
            |palette| palette.foreground = Colour::Default,
            PaneFlags::STYLECHANGED,
        );
    }
}

/// OSC 11: sets or queries the pane's default background.
unsafe fn input_osc_11(parser: *mut InputParser, payload: &[u8]) {
    let pane = (*parser).pane;
    if payload == b"?" {
        if pane.is_null() {
            return;
        }
        let colour = window_pane_get_bg(pane);
        let end = (*parser).input_end;
        input_osc_colour_reply(parser, true, 11, 0, colour, end);
        return;
    }
    let Ok(colour) = Colour::parse_x11(payload) else {
        crate::log_debug!("bad OSC 11: {}", LogBytes(payload));
        return;
    };
    input_set_default_colour(
        parser,
        |palette| palette.background = colour,
        PaneFlags::STYLECHANGED | PaneFlags::THEMECHANGED,
    );
}

/// OSC 111: resets the pane's default background.
unsafe fn input_osc_111(parser: *mut InputParser, payload: &[u8]) {
    if payload.is_empty() {
        input_set_default_colour(
            parser,
            |palette| palette.background = Colour::Default,
            PaneFlags::STYLECHANGED | PaneFlags::THEMECHANGED,
        );
    }
}

/// Changes a default colour in the palette, marks the pane with
/// `pane_flags` and redraws. Nothing happens without a palette.
unsafe fn input_set_default_colour(
    parser: *mut InputParser,
    change: impl FnOnce(&mut ColourPalette),
    pane_flags: PaneFlags,
) {
    let Some(palette) = (*parser)
        .palette
        .as_mut()
    else {
        return;
    };
    change(palette);
    let pane = (*parser).pane;
    if !pane.is_null() {
        (*pane)
            .flags
            .insert(pane_flags);
    }
    screen_write_fullredraw(&raw mut (*parser).writer);
}

/// OSC 12: sets or queries the cursor colour.
unsafe fn input_osc_12(parser: *mut InputParser, payload: &[u8]) {
    let screen = (*parser)
        .writer
        .screen;
    if payload == b"?" {
        if !(*parser)
            .pane
            .is_null()
        {
            let mut colour = (*screen).cursor_colour;
            if colour == Colour::Unset {
                colour = (*screen).default_cursor_colour;
            }
            let end = (*parser).input_end;
            input_osc_colour_reply(parser, true, 12, 0, colour.into(), end);
        }
        return;
    }
    let Ok(colour) = Colour::parse_x11(payload) else {
        crate::log_debug!("bad OSC 12: {}", LogBytes(payload));
        return;
    };
    screen_set_cursor_colour(screen, colour);
}

/// OSC 112: resets the cursor colour.
unsafe fn input_osc_112(parser: *mut InputParser, payload: &[u8]) {
    if payload.is_empty() {
        screen_set_cursor_colour(
            (*parser)
                .writer
                .screen,
            Colour::Unset,
        );
    }
}

/// The exit status an OSC 133;D mark (`D;status[;key=value...]`) carries: 0
/// when there is none or the first field is a `key=value`, 255 when it is
/// not a number up to 255.
fn osc_133_exit_status(payload: &[u8]) -> i32 {
    let Some(rest) = payload
        .get(1..)
        .and_then(|rest| rest.strip_prefix(b";"))
    else {
        return 0;
    };
    let field = rest
        .split(|&byte| byte == b';')
        .next()
        .unwrap_or_default();
    if field.is_empty() || field.contains(&b'=') {
        return 0;
    }
    match strtonum_bytes(field, 0, 255) {
        Ok(status) => status as i32,
        Err(_) => 255,
    }
}

/// Whether an OSC 133;P mark has `k=s`, a secondary (continuation) prompt.
/// tmux only looks at the first `;k=s`.
fn osc_133_is_secondary_prompt(payload: &[u8]) -> bool {
    const KIND: &[u8] = b";k=s";
    payload
        .windows(KIND.len())
        .position(|window| window == KIND)
        .is_some_and(|start| matches!(payload.get(start + KIND.len()), None | Some(b';')))
}

unsafe fn input_fire_command_event(pane: &window_pane, name: &CStr) {
    let pane_pointer = ptr::from_ref(pane).cast_mut();
    let window = &*pane.window();
    let window_pointer = ptr::from_ref(window).cast_mut();
    let mut target = cmd_find_state::default();
    let start_time = pane.cmd_start_time;
    let end_time = pane.cmd_end_time;
    let payload = event_payload_create();
    cmd_find_from_pane(&mut target, pane_pointer, crate::command::cmd_find::FindFlags::empty());
    event_payload_set_target(payload, &target);
    let session = target.session();
    if !session.is_null() {
        event_payload_set_session(payload, c"session".as_ptr(), session);
    }
    let winlink = target.winlink();
    if !winlink.is_null() {
        event_payload_set_int(payload, c"window_index".as_ptr(), (*winlink).idx);
    }
    event_payload_set_window(payload, c"window".as_ptr(), window_pointer);
    event_payload_set_pane(payload, c"pane".as_ptr(), pane_pointer);
    if pane.cmd_status != -1 {
        event_payload_set_int(payload, c"command_status".as_ptr(), pane.cmd_status);
    }
    if start_time != 0 {
        event_payload_set_time(payload, c"command_start_time".as_ptr(), start_time);
    }
    if end_time != 0 {
        event_payload_set_time(payload, c"command_end_time".as_ptr(), end_time);
    }
    if start_time != 0 {
        // A running command lasts until now; a clock that went back counts as 0.
        let until = if pane
            .flags
            .contains(PaneFlags::CMDRUNNING)
        {
            time(ptr::null_mut())
        } else {
            end_time
        };
        let duration = until.max(start_time) - start_time;
        // C reports the duration in a u_int: the low 32 bits.
        event_payload_set_uint(payload, c"command_duration".as_ptr(), duration as u32);
    }
    events_fire(name.as_ptr(), payload);
}

/// OSC 133: shell integration marks on the cursor line (A prompt, B
/// command, C output, D finished) and the events they fire.
unsafe fn input_osc_133(parser: *mut InputParser, payload: &[u8]) {
    let pane = (*parser).pane;
    let screen = (*parser)
        .writer
        .screen;
    let grid = (*screen).grid;
    let line_index = (*screen).cursor_y + (*grid).history_size;
    let line: *mut Line = if line_index < (*grid).history_size + (*grid).height {
        grid_get_line(grid, line_index)
    } else {
        ptr::null_mut()
    };
    // Marks keep the column in 16 bits, as tmux does.
    let column = (*screen).cursor_x as u16;
    match payload.first() {
        Some(b'A' | b'N') => {
            if !line.is_null() {
                (*line).marks = Osc133Marks::default();
                (*line)
                    .marks
                    .prompt_column = column;
                (*line)
                    .flags
                    .insert(LineFlags::START_PROMPT);
            }
            if !pane.is_null() {
                (*pane).last_prompt_time = time(ptr::null_mut());
                events_fire_pane(c"pane-shell-prompt".as_ptr(), pane);
            }
        }
        Some(b'P') => {
            if !line.is_null() {
                if osc_133_is_secondary_prompt(payload) {
                    (*line)
                        .flags
                        .insert(LineFlags::SECOND_PROMPT);
                } else {
                    (*line)
                        .flags
                        .insert(LineFlags::START_PROMPT);
                }
                (*line)
                    .marks
                    .prompt_column = column;
            }
        }
        Some(b'B' | b'I') => {
            if !line.is_null() {
                (*line)
                    .flags
                    .insert(LineFlags::START_COMMAND);
                (*line)
                    .marks
                    .command_column = column;
            }
        }
        Some(b'C') => {
            if !line.is_null() {
                (*line)
                    .flags
                    .insert(LineFlags::START_OUTPUT);
                (*line)
                    .marks
                    .output_start_column = column;
            }
            if !pane.is_null() {
                (*pane).cmd_start_time = time(ptr::null_mut());
                (*pane).cmd_end_time = 0;
                (*pane)
                    .flags
                    .insert(PaneFlags::CMDRUNNING);
                (*pane).cmd_status = -1;
                input_fire_command_event(&*pane, c"pane-command-started");
            }
        }
        Some(b'D') => {
            let status = osc_133_exit_status(payload);
            if !pane.is_null() {
                (*pane).cmd_end_time = time(ptr::null_mut());
                (*pane)
                    .flags
                    .remove(PaneFlags::CMDRUNNING);
                (*pane).cmd_status = status;
                input_fire_command_event(&*pane, c"pane-command-finished");
            }
            if !line.is_null() {
                (*line)
                    .flags
                    .insert(LineFlags::END_OUTPUT);
                (*line)
                    .marks
                    .output_end_column = column;
                (*line)
                    .marks
                    .exit_status = status as u8;
            }
        }
        _ => {}
    }
}
/// OSC 52 with `?`: answers with the top paste buffer, or asks the outer
/// terminal, as `get-clipboard` says. `selection` is the first one named.
unsafe fn input_osc_52_reply(parser: *mut InputParser, selection: u8) {
    let state = options_get_number(global_options, c"get-clipboard".as_ptr());
    match state {
        0 => {}
        1 => {
            let buffer = paste_get_top(ptr::null_mut());
            if buffer.is_null() {
                return;
            }
            let mut size: usize = 0;
            let data = paste_buffer_data(buffer, &raw mut size);
            let end = (*parser).input_end;
            input_reply_clipboard(parser, raw_bytes(data.cast(), size), end, selection);
        }
        _ => {
            let end = (*parser).input_end;
            input_add_request(parser, input_request_type::INPUT_REQUEST_CLIPBOARD, end.0 as i32);
        }
    }
}

/// The selections an OSC 52 may name: clipboard, primary, secondary, select
/// and the cut buffers.
const CLIPBOARD_SELECTIONS: &[u8] = b"cpqs01234567";

/// An OSC 52 payload (`selections;data`).
#[derive(Debug, PartialEq, Eq)]
struct ClipboardRequest<'a> {
    /// Each valid selection named, once, in order, NUL-terminated like
    /// tmux's `clip`.
    selections: [u8; CLIPBOARD_SELECTIONS.len() + 1],
    /// Base64 text, or `?` for a query.
    data: &'a [u8],
}

/// Reads an OSC 52 payload; none without the `;` or with no data after it.
fn parse_osc_52(payload: &[u8]) -> Option<ClipboardRequest<'_>> {
    let separator = payload
        .iter()
        .position(|&byte| byte == b';')?;
    let (names, data) = (&payload[..separator], &payload[separator + 1..]);
    if data.is_empty() {
        return None;
    }
    crate::log_debug!("input_osc_52_parse: {}", LogBytes(data));
    let mut selections = [0; CLIPBOARD_SELECTIONS.len() + 1];
    let mut count = 0;
    for &name in names {
        if CLIPBOARD_SELECTIONS.contains(&name) && !selections[..count].contains(&name) {
            selections[count] = name;
            count += 1;
        }
    }
    crate::log_debug!("input_osc_52_parse: {} {}", LogBytes(names), LogBytes(&selections[..count]));
    Some(ClipboardRequest {
        selections,
        data,
    })
}

/// OSC 52: sets the clipboard, when `set-clipboard` is `on`, or queries it.
unsafe fn input_osc_52(parser: *mut InputParser, payload: &[u8]) {
    if options_get_number(global_options, c"set-clipboard".as_ptr()) != 2 {
        return;
    }
    let Some(mut request) = parse_osc_52(payload) else {
        return;
    };
    if request.data == b"?" {
        input_osc_52_reply(parser, request.selections[0]);
        return;
    }

    // Decoded into a malloc'd buffer, because paste_add takes it over.
    let capacity = request
        .data
        .len()
        .div_ceil(4)
        * 3;
    let decoded = xmalloc(capacity).cast::<u8>();
    // Zeroed first so the fresh allocation can be viewed as an initialised slice.
    ptr::write_bytes(decoded, 0, capacity);
    let Some(length) = b64_pton(request.data, ::core::slice::from_raw_parts_mut(decoded, capacity)) else {
        free(decoded.cast());
        return;
    };
    let selections: *mut ::core::ffi::c_char = request
        .selections
        .as_mut_ptr()
        .cast();

    let pane = (*parser).pane;
    if pane.is_null() {
        let client = (*parser).client;
        if client.is_null() {
            free(decoded.cast());
            return;
        }
        tty_set_selection(&raw mut (*client).tty, selections, decoded.cast(), length);
    } else {
        let mut writer = ScreenWriter::start_pane(pane, ptr::null_mut());
        // C passes the decoded length as a u_int (low 32 bits).
        screen_write_setselection(&raw mut writer, selections, decoded, length as u32);
        writer.finish();
        events_fire_pane(c"pane-set-clipboard".as_ptr(), pane);
    }
    paste_add(ptr::null(), decoded.cast(), length);
}

/// The palette indexes of an OSC 104 list (`index[;index...]`), stopping at
/// one out of range or followed by anything but `;`.
fn parse_osc_104(payload: &[u8]) -> PaletteList<u8> {
    let mut items = Vec::new();
    let mut rest = payload;
    while !rest.is_empty() {
        let (index, after_index) = parse_palette_index(rest);
        let terminated = matches!(after_index.first(), None | Some(b';'));
        let Some(index) = index.filter(|_| terminated) else {
            return PaletteList {
                items,
                malformed: true,
            };
        };
        items.push(index);
        rest = after_index
            .strip_prefix(b";")
            .unwrap_or(after_index);
    }
    PaletteList {
        items,
        malformed: false,
    }
}

/// OSC 104: resets the palette entries listed, or all of them.
unsafe fn input_osc_104(parser: *mut InputParser, payload: &[u8]) {
    let palette = (*parser).palette;
    if payload.is_empty() {
        if let Some(palette) = palette.as_mut() {
            palette.reset();
        }
        screen_write_fullredraw(&raw mut (*parser).writer);
        return;
    }
    let list = parse_osc_104(payload);
    let mut redraw = false;
    for &index in &list.items {
        if palette
            .as_mut()
            .is_some_and(|palette| palette.set(index, None))
        {
            redraw = true;
        }
    }
    if list.malformed {
        crate::log_debug!("bad OSC 104: {}", LogBytes(payload));
    }
    if redraw {
        screen_write_fullredraw(&raw mut (*parser).writer);
    }
}

/// Answers an OSC 52 query with `data` in base64, naming `selection` unless
/// it is 0.
unsafe fn input_reply_clipboard(parser: *mut InputParser, data: &[u8], end: input_end_type, selection: u8) {
    let mut encoded = Vec::new();
    if !data.is_empty() {
        // tmux refuses data whose encoding would not fit an int.
        if data.len() >= INT_MAX as usize * 3 / 4 - 1 {
            return;
        }
        let size = 4 * data
            .len()
            .div_ceil(3)
            + 1;
        if encoded
            .try_reserve_exact(size)
            .is_err()
        {
            crate::fatal!(Errno::ENOMEM, "xmalloc: allocating {size} bytes");
        }
        encoded.resize(size, 0);
        let Some(length) = b64_ntop(data, &mut encoded) else {
            return;
        };
        encoded.truncate(length);
    }
    input_write_reply(parser, b"\x1B]52;");
    if selection != 0 {
        input_write_reply(parser, &[selection]);
    }
    input_write_reply(parser, b";");
    if !encoded.is_empty() {
        input_write_reply(parser, &encoded);
    }
    input_write_reply(parser, end.terminator());
}

/// A byte buffer handed over as pointer and size; null is empty.
unsafe fn raw_bytes<'a>(data: *const u8, size: usize) -> &'a [u8] {
    if data.is_null() {
        &[]
    } else {
        ::core::slice::from_raw_parts(data, size)
    }
}
/// `input-buffer-size` changed: the longest string a parser collects from now on.
pub unsafe fn input_set_buffer_size(buffer_size: usize) {
    let previous = input_buffer_size;
    crate::log_debug!("input_set_buffer_size: {previous} -> {buffer_size}");
    input_buffer_size = buffer_size;
}

/// Drops requests the outer terminal has not answered in time, sending the
/// replies queued behind them, and checks again while any are left.
unsafe fn input_request_timer_expired(parser: *mut InputParser) {
    // Wraps like C: the monotonic clock is a uint64; it passes the timeout
    // long before a subtraction would wrap.
    let expired_before = get_timer().wrapping_sub(INPUT_REQUEST_TIMEOUT);
    let mut request = (*parser)
        .requests
        .tqh_first;
    while !request.is_null() {
        let next = (*request)
            .entry
            .tqe_next;
        if (*request).t < expired_before {
            if (*request).r#type == input_request_type::INPUT_REQUEST_QUEUE {
                input_send_queued_reply(request);
            }
            input_free_request(request);
        }
        request = next;
    }
    if (*parser).request_count != 0 {
        input_start_request_timer(parser);
    }
}

unsafe fn input_start_request_timer(parser: *mut InputParser) {
    input_arm_deadline(parser, DeadlineKind::InputRequest, Instant::now() + Duration::from_millis(100));
}

/// Queues a request of `request_type` on the parser, starting the timer for
/// the first one.
unsafe fn input_make_request(parser: *mut InputParser, request_type: input_request_type) -> *mut input_request {
    let request = Box::try_new(input_request {
        c: ptr::null_mut(),
        ictx: parser,
        r#type: request_type,
        t: get_timer(),
        end: input_end_type::INPUT_END_ST,
        idx: 0,
        reply: None,
        entry: C2Rust_Unnamed_31 {
            tqe_next: ptr::null_mut(),
            tqe_prev: ptr::null_mut(),
        },
        centry: C2Rust_Unnamed_30 {
            tqe_next: ptr::null_mut(),
            tqe_prev: ptr::null_mut(),
        },
    })
    .unwrap_or_else(|_| crate::fatalx!("out of memory"));
    let request = Box::into_raw(request);
    (*parser).request_count += 1;
    if (*parser).request_count == 1 {
        input_start_request_timer(parser);
    }
    (*request)
        .entry
        .tqe_prev = (*parser)
        .requests
        .tqh_last;
    *(*parser)
        .requests
        .tqh_last = request;
    (*parser)
        .requests
        .tqh_last = &raw mut (*request)
        .entry
        .tqe_next;
    request
}

/// Unlinks `request` from its parser and client and frees it.
unsafe fn input_free_request(request: *mut input_request) {
    let parser = (*request).ictx;
    let client = (*request).c;
    if !client.is_null() {
        if (*request)
            .centry
            .tqe_next
            .is_null()
        {
            (*client)
                .input_requests
                .tqh_last = (*request)
                .centry
                .tqe_prev;
        } else {
            let next = &mut *(*request)
                .centry
                .tqe_next;
            next.centry
                .tqe_prev = (*request)
                .centry
                .tqe_prev;
        }
        *(*request)
            .centry
            .tqe_prev = (*request)
            .centry
            .tqe_next;
    }
    (*parser).request_count -= 1;
    if (*request)
        .entry
        .tqe_next
        .is_null()
    {
        (*parser)
            .requests
            .tqh_last = (*request)
            .entry
            .tqe_prev;
    } else {
        let next = &mut *(*request)
            .entry
            .tqe_next;
        next.entry
            .tqe_prev = (*request)
            .entry
            .tqe_prev;
    }
    *(*request)
        .entry
        .tqe_prev = (*request)
        .entry
        .tqe_next;
    drop(Box::from_raw(request));
}

/// Asks the outer terminal of the most recently active client showing the
/// pane (palette entry `index`, or the clipboard). A parser without a pane,
/// or a pane no started client shows, asks nothing.
unsafe fn input_add_request(parser: *mut InputParser, request_type: input_request_type, index: i32) {
    let pane = (*parser).pane;
    if pane.is_null() {
        return;
    }
    let pane = &*pane;
    let window = &*pane.window();
    let window_pointer = ptr::from_ref(window).cast_mut();
    let mut chosen: *mut client = ptr::null_mut();
    let mut candidate = server_clients.tqh_first;
    while !candidate.is_null() {
        let usable = (*candidate).flags & CLIENT_UNATTACHEDFLAGS as u64 == 0
            && !(*candidate)
                .session
                .is_null()
            && session_has((*candidate).session, window_pointer) != 0
            && (*candidate)
                .tty
                .flags
                .contains(TtyFlags::STARTED);
        if usable && (chosen.is_null() || input_client_more_active(candidate, chosen)) {
            chosen = candidate;
        }
        candidate = (*candidate)
            .entry
            .tqe_next;
    }
    if chosen.is_null() {
        return;
    }

    let request = input_make_request(parser, request_type);
    (*request).c = chosen;
    (*request).idx = index;
    (*request).end = (*parser).input_end;
    (*request)
        .centry
        .tqe_prev = (*chosen)
        .input_requests
        .tqh_last;
    *(*chosen)
        .input_requests
        .tqh_last = request;
    (*chosen)
        .input_requests
        .tqh_last = &raw mut (*request)
        .centry
        .tqe_next;

    let tty = &raw mut (*chosen).tty;
    match request_type {
        input_request_type::INPUT_REQUEST_PALETTE => {
            let query = CString::new(format!("\x1B]4;{index};?\x1B\\")).expect("a formatted number has no NUL");
            tty_puts(tty, query.as_ptr());
        }
        input_request_type::INPUT_REQUEST_CLIPBOARD => {
            tty_putcode_ss(tty, tty_code_code::TTYC_MS, c"".as_ptr(), c"?".as_ptr());
        }
        _ => {}
    }
}

/// Whether `client` was active more recently than `other` (tmux `timercmp`).
unsafe fn input_client_more_active(client: *const client, other: *const client) -> bool {
    let (time, other_time) = ((*client).activity_time, (*other).activity_time);
    (time.tv_sec, time.tv_usec) > (other_time.tv_sec, other_time.tv_usec)
}

/// The outer terminal answered a palette request.
unsafe fn input_request_palette_reply(request: *mut input_request, reply: &input_request_palette_data) {
    input_osc_colour_reply((*request).ictx, false, 4, reply.idx, reply.c, (*request).end);
}

/// The outer terminal answered a clipboard request: passes the data on, and
/// with `get-clipboard` at `both` also keeps it as a paste buffer.
unsafe fn input_request_clipboard_reply(request: *mut input_request, reply: &input_request_clipboard_data) {
    let state = options_get_number(global_options, c"get-clipboard".as_ptr());
    if state == 0 || state == 1 {
        return;
    }
    let data = raw_bytes(
        reply
            .buf
            .cast_const()
            .cast(),
        reply.len,
    );
    if state == 3 {
        // paste_add takes over a malloc'd copy.
        let copy = xmalloc(data.len()).cast::<u8>();
        ptr::copy_nonoverlapping(data.as_ptr(), copy, data.len());
        paste_add(ptr::null(), copy.cast(), data.len());
    }
    // A clipboard request keeps the terminator of the query in its index.
    let end = if (*request).idx == input_end_type::INPUT_END_BEL.0 as i32 {
        input_end_type::INPUT_END_BEL
    } else {
        input_end_type::INPUT_END_ST
    };
    input_reply_clipboard((*request).ictx, data, end, reply.clip);
}

/// The outer terminal of `c` answered a request of `request_type`; `data`
/// points to the matching `input_request_*_data`.
///
/// Requests of `c` that came before the answered one were not going to be
/// answered and are dropped. Its parser then sends the replies queued before
/// the answer, the answer itself, and those queued behind it up to the next
/// outstanding request.
pub unsafe fn input_request_reply(
    c: *mut client,
    request_type: input_request_type,
    data: *mut ::core::ffi::c_void,
) {
    // Step 1: find the request answered among the client's.
    let palette = data.cast::<input_request_palette_data>();
    let mut found: *mut input_request = ptr::null_mut();
    let mut request = (*c)
        .input_requests
        .tqh_first;
    while !request.is_null() {
        let next = (*request)
            .centry
            .tqe_next;
        let answered = (*request).r#type == request_type
            && (request_type == input_request_type::INPUT_REQUEST_CLIPBOARD
                || request_type == input_request_type::INPUT_REQUEST_PALETTE
                    && (*palette).idx == (*request).idx);
        if answered {
            found = request;
            break;
        }
        input_free_request(request);
        request = next;
    }
    if found.is_null() {
        return;
    }

    // Step 2: drain the parser's queue in order through the answer.
    let mut complete = false;
    let found_ref = &*found;
    let parser = &*found_ref.ictx;
    let mut request = parser
        .requests
        .tqh_first;
    while !request.is_null() {
        let next = (*request)
            .entry
            .tqe_next;
        let queued = (*request).r#type == input_request_type::INPUT_REQUEST_QUEUE;
        if complete && !queued {
            break;
        }
        if queued {
            input_send_queued_reply(request);
        } else if request == found {
            match request_type {
                input_request_type::INPUT_REQUEST_PALETTE => {
                    input_request_palette_reply(request, &*palette);
                }
                input_request_type::INPUT_REQUEST_CLIPBOARD => {
                    input_request_clipboard_reply(request, &*data.cast::<input_request_clipboard_data>());
                }
                _ => {}
            }
            complete = true;
        }
        input_free_request(request);
        request = next;
    }
}

/// Drops the requests waiting for answers from `c`'s terminal.
pub unsafe fn input_cancel_requests(c: *mut client) {
    let mut request = (*c)
        .input_requests
        .tqh_first;
    while !request.is_null() {
        let next = (*request)
            .centry
            .tqe_next;
        input_free_request(request);
        request = next;
    }
}

/// Reports the pane's theme (CSI ? 996 n) and clears its pending change.
unsafe fn input_report_current_theme(parser: *mut InputParser) {
    let pane = (*parser).pane;
    if pane.is_null() {
        return;
    }
    (*pane).last_theme = window_pane_get_theme(pane);
    (*pane)
        .flags
        .remove(PaneFlags::THEMECHANGED);
    let pane_id = (*pane)
        .id
        .get();
    match (*pane).last_theme {
        client_theme::THEME_DARK => {
            crate::log_debug!("input_report_current_theme: %{pane_id} dark theme");
            input_reply(parser, false, |reply| reply.bytes(b"\x1B[?997;1n"));
        }
        client_theme::THEME_LIGHT => {
            crate::log_debug!("input_report_current_theme: %{pane_id} light theme");
            input_reply(parser, false, |reply| reply.bytes(b"\x1B[?997;2n"));
        }
        client_theme::THEME_UNKNOWN => {
            crate::log_debug!("input_report_current_theme: %{pane_id} unknown theme");
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    mod parser_snapshot {
        //! What the parser does with a fixed corpus of byte streams, fed whole, one
        //! byte at a time and at other chunk boundaries.
        //!
        //! Every observable result (screen cells, line marks, cursor, modes, palette,
        //! replies, the bytes kept since ground and the state the stream ends in) is
        //! rendered into one transcript whose hash is pinned. The hash was recorded
        //! from the C-shaped `input_ctx` before its representation changed, so
        //! the parser keeps exactly that behaviour, including where over-long
        //! parameters and strings stop being accepted.

        use std::fmt::Write as _;
        use std::ptr;

        use crate::app::core::CoreState;
        use crate::app::server::tests::message::MessageLog;
        use crate::app::tmux::{global_options, global_w_options};
        use crate::config::options::{
            options_create, options_default, options_free, options_search, options_set_number,
        };
        use crate::terminal::colour::{Colour, ColourPalette};
        use crate::terminal::grid::{Cell, grid_get_cell, grid_get_line};
        use crate::terminal::screen::{Screen, screen_free, screen_init};

        use super::super::{
            INPUT_BUF_DEFAULT_SIZE, InputParser, input_free, input_init_bytes, input_parse_screen,
            input_pending, input_set_buffer_size, input_take_replies,
        };

        /// The FNV-1a hash of the transcript the C-shaped parser produced.
        const EXPECTED_TRANSCRIPT_HASH: u64 = 11_646_409_972_654_967_324;

        /// Set to a file path to keep the transcript for inspection.
        const TRANSCRIPT_ENV: &str = "SOMA_INPUT_SNAPSHOT_TRANSCRIPT";

        struct Case {
            name: &'static str,
            bytes: Vec<u8>,
            /// `input-buffer-size` while the case runs.
            buffer_size: usize,
        }

        fn case(name: &'static str, bytes: &[u8]) -> Case {
            Case {
                name,
                bytes: bytes.to_vec(),
                buffer_size: INPUT_BUF_DEFAULT_SIZE,
            }
        }

        /// An OSC 4 setting palette entry `index` whose payload is exactly
        /// `length` bytes, padded with leading zeros on the index.
        fn osc4_of_length(index: u8, length: usize) -> Vec<u8> {
            let tail = format!("{index};#0a0b0c");
            let mut payload = b"4;".to_vec();
            payload.resize(length - tail.len(), b'0');
            payload.extend_from_slice(tail.as_bytes());
            assert_eq!(payload.len(), length);
            [&b"\x1b]"[..], &payload, b"\x07"].concat()
        }

        fn corpus() -> Vec<Case> {
            let mut cases = vec![
                case("plain", b"hello world\r\nline two\n\ttab\x08X\r\n"),
                case(
                    "scroll into history",
                    b"1\r\n2\r\n3\r\n4\r\n5\r\n6\r\n7\r\nabcdefghijklmnopqrstuvwxyz0123",
                ),
                case(
                    "utf8",
                    "\u{e9}\u{4e2d}\u{6587}\u{1f600}e\u{301}x\u{200d}y".as_bytes(),
                ),
                case("utf8 wide at margin", "0123456789012345678\u{4e2d}z".as_bytes()),
                case("utf8 invalid", b"a\xffb\xc3(c\xe4\xb8d\xf0\x9f\x98e\x80f\xed\xa0\x80g"),
                case("utf8 truncated at end", b"ok\xf0\x9f\x98"),
                case(
                    "csi cursor",
                    b"\x1b[2;5H*\x1b[A\x1b[3C#\x1b[B\x1b[2D%\x1b[E&\x1b[F'\x1b[4G(\x1b[3d)\x1b[5`+",
                ),
                case(
                    "csi erase and edit",
                    b"abcdefghij\r\nklmnopqrst\x1b[1;4H\x1b[2@\x1b[P\x1b[2X\x1b[2;3H\x1b[K\x1b[1;8H\x1b[1K\x1b[L\x1b[M\x1b[J",
                ),
                case(
                    "csi scroll region and origin",
                    b"\x1b[2;4r\x1b[?6h\x1b[1;1H@\x1b[10;1H!\x1b[?6l\x1b[r\x1b[2S\x1b[T\x1b[5;1H\x1bM\x1bD\x1bE",
                ),
                case("csi repeat", "x\x1b[5b\r\n\u{4e2d}\x1b[3b\r\n\x1b[1mq\x1b[0m\x1b[2b".as_bytes()),
                case("tab stops", b"\x1b[3g\x1b[1;5H\x1bH\x1b[1;1H\ta\x1b[1;5H\x1b[0g\x1b[1;1H\tb\t\tc"),
                case(
                    "private modes",
                    b"\x1b[?1000h\x1b[?1006h\x1b[?2004h\x1b[?25l\x1b[?7l\x1b[?1h\x1b[?12h\x1b[?2031h\x1b[?1004h\x1b[4h",
                ),
                case("alternate screen", b"main\x1b[?1049halt\x1b[2;2Hx\x1b[?1049lback\x1b[?47hA\x1b[?47l"),
                case(
                    "sgr",
                    b"\x1b[1;4;31;42mA\x1b[38;5;196mB\x1b[48;2;1;2;3mC\x1b[4:3mD\x1b[38:2::10:20:30mE\x1b[58:5:9mF\x1b[0mG\x1b[;1;;mH\x1b[2;3;5;7;8;9;53;21mI\x1b[22;23;24;25;27;28;29;55;39;49;59mJ\x1b[91;102mK\x1b[mL",
                ),
                case(
                    "sgr colon edge cases",
                    b"\x1b[4:mA\x1b[4:1:2mB\x1b[38:5mC\x1b[38:2:1:2mD\x1b[48:2:0:1:2:3mE\x1b[1:2:3:4:5:6:7:8:9mF\x1b[38:x:1mG\x1b[38:2:9999999999:1:1mH",
                ),
                case(
                    "sgr numeric edge cases",
                    b"\x1b[2147483647mA\x1b[2147483648mB\x1b[38;5mC\x1b[38;2;1;2mD\x1b[48;5;300mE\x1b[38;2;256;0;0mF",
                ),
                case(
                    "replies",
                    b"\x1b[c\x1b[>c\x1b[5n\x1b[6n\x1b[?6n\x1b[?2004$p\x1b[4$p\x1b[?1049$p\x1b[18t\x1b[19t\x1b[>q\x1b[>0q\x1b[14t\x1b[?996n",
                ),
                case(
                    "extended keys and cursor style",
                    b"\x1b[>4;2m\x1b[>4;1m\x1b[>4n\x1b[>4;0m\x1b[3 q\x1b[0 q\x1b[?12$p\x1b[22;0t\x1b[23;0t",
                ),
                case(
                    "intermediates and private markers",
                    b"\x1b[>1;2c\x1b[=5c\x1b[1;2;3!pA\x1b[ !\"#mB\x1b[?1$pC\x1b[1<2mD\x1b[1 =mE",
                ),
                case(
                    "esc sequences",
                    b"ab\x1b7\x1b[3;3HX\x1b8Y\x1b(0lqkx\x1b(B\x1b)0\x0elqk\x0f\x1b=\x1b>\x1b%G\x1b !\"#0Z",
                ),
                case("decaln and ris", b"\x1b#8\x1b[2;2Hq\x1b[1;31m\x1b]4;1;red\x07\x1bcAfter"),
                case(
                    "osc titles and paths",
                    b"\x1b]0;title\x07\x1b]2;t2\x1b\\\x1b]7;file:///tmp\x07\x1b]abc\x07\x1b]999;x\x07\x1b];x\x07\x1b]0\x07",
                ),
                case(
                    "osc palette",
                    b"\x1b]4;1;red;2;#00ff00\x07\x1b]4;1;?\x07\x1b]4;3;?\x1b\\\x1b]4;256;red\x07\x1b]4;x\x07\x1b]104;2\x07\x1b]4;5;blue\x07\x1b]104\x07\x1b]4;6;#123456\x07",
                ),
                case(
                    "osc colours",
                    b"\x1b]10;#112233\x07\x1b]11;rgb:44/55/66\x1b\\\x1b]10;?\x07\x1b]12;blue\x07\x1b]12;?\x07\x1b]10;bogus\x07\x1b]110\x07\x1b]111;\x07\x1b]112\x07",
                ),
                case(
                    "osc hyperlinks",
                    b"\x1b]8;id=x;http://a\x07link\x1b]8;;\x07plain\x1b]8;;http://b\x1b\\anon\x1b]8;;\x1b\\\x1b]8;id=1:id=2;u\x07bad\x1b]8;nosemicolon\x07",
                ),
                case(
                    "osc clipboard and progress",
                    b"\x1b]52;c;aGVsbG8=\x07\x1b]52;c;?\x07\x1b]52;;\x07\x1b]9;4;1;50\x07\x1b]9;4;3\x07\x1b]9;4;1;101\x07\x1b]9;4\x07",
                ),
                case(
                    "osc 133 marks",
                    b"\x1b]133;A\x07$ \x1b]133;B\x07cmd\x1b]133;C\x07\r\nout\r\n\x1b]133;D;1\x07\x1b]133;P;k=s\x07> \x1b]133;D;x=1\x07\x1b]133;D;300\x07",
                ),
                case(
                    "dcs",
                    b"\x1bP$qm\x1b\\\x1b[2 q\x1bP$q q\x1b\\\x1bPtmux;\x1b\x1b[1m\x1b\\\x1bP1;2|data\x1b\\\x1bP:x\x1b\\\x1bP$q\x00 q\x1b\\\x1bP1;2;3;4$q q\x1b\\z",
                ),
                case(
                    "apc sos pm rename",
                    b"\x1b_apc title\x1b\\\x1bknewname\x1b\\\x1bXsos\x1b\\\x1b^pm\x1b\\\x1b_x\x07y\x1b\\z",
                ),
                case(
                    "c0 controls",
                    b"A\x00B\x01C\x05D\x07E\x0bF\x0cG\x0eH\x0fI\x7fJ\x1cK\x1fL\r\n",
                ),
                case(
                    "can and sub abort",
                    b"\x1b[1;2\x18X\x1b]0;x\x1aY\x1bP$q\x18Z\x1b[?\x1a\x1b(\x18W\x1b\x1b[1mV",
                ),
                case("c1 bytes", b"\x9b1mA\xc2\x9b1mB\x901C\x9d0;t\x9cD"),
                case("escape inside strings", b"\x1b]0;a\x1b[1mB\x1bP$q\x1b[2mC\x1b_x\x1bD\x1b\x1b"),
                case("truncated csi", b"abc\x1b[12"),
                case("truncated osc", b"\x1b]0;unterminated title"),
                case("truncated dcs", b"\x1bP1$qdata"),
                case("truncated escape", b"x\x1b"),
                case("csi ignore", b"\x1b[1;2<3mA\x1b[1 1mB\x1b[1:2:3:4mC\x1b[:mD"),
            ];

            // Parameter lists and parameter bytes at and past their bounds.
            let params = |count: usize| {
                let mut bytes = b"\x1b[".to_vec();
                bytes.extend(std::iter::repeat_n(&b"1;"[..], count - 1).flatten());
                bytes.extend_from_slice(b"4mU\x1b[0m");
                bytes
            };
            cases.push(Case {
                name: "23 parameters",
                bytes: params(23),
                buffer_size: INPUT_BUF_DEFAULT_SIZE,
            });
            cases.push(Case {
                name: "24 parameters",
                bytes: params(24),
                buffer_size: INPUT_BUF_DEFAULT_SIZE,
            });
            let digits = |count: usize| {
                let mut bytes = b"\x1b[".to_vec();
                bytes.resize(2 + count - 1, b'0');
                bytes.extend_from_slice(b"1mP\x1b[0m");
                bytes
            };
            for (name, count) in [("63 parameter bytes", 63), ("64 parameter bytes", 64)] {
                cases.push(Case {
                    name,
                    bytes: digits(count),
                    buffer_size: INPUT_BUF_DEFAULT_SIZE,
                });
            }

            // Strings at and past the space `input-buffer-size` allows: the space
            // doubles from 32, so a limit of 100 accepts 63 bytes and one of 20
            // still accepts the 31 the first allocation holds.
            for (name, buffer_size, length) in [
                ("osc at a 100 byte limit", 100, 63),
                ("osc past a 100 byte limit", 100, 64),
                ("osc at a 20 byte limit", 20, 31),
                ("osc past a 20 byte limit", 20, 32),
            ] {
                let mut bytes = osc4_of_length(1, length);
                bytes.extend_from_slice(b"\x1b]4;2;?\x07");
                cases.push(Case {
                    name,
                    bytes,
                    buffer_size,
                });
            }
            let mut long_dcs = b"\x1bP$q q".to_vec();
            long_dcs.resize(long_dcs.len() + 40, b' ');
            long_dcs.extend_from_slice(b"\x1b\\");
            cases.push(Case {
                name: "dcs past a 20 byte limit",
                bytes: long_dcs.clone(),
                buffer_size: 20,
            });
            cases.push(Case {
                name: "dcs within the default limit",
                bytes: long_dcs,
                buffer_size: INPUT_BUF_DEFAULT_SIZE,
            });
            // A long string grows the buffer; the next one after ground starts
            // from the initial space again.
            let mut regrow = osc4_of_length(1, 60);
            regrow.extend_from_slice(&osc4_of_length(2, 64));
            cases.push(Case {
                name: "string space after ground",
                bytes: regrow,
                buffer_size: 100,
            });
            cases
        }

        /// How a case's bytes are handed to the parser.
        #[derive(Clone, Copy)]
        enum Split {
            Whole,
            Every(usize),
            /// Chunk lengths from a fixed pseudo-random sequence.
            Seeded(u64),
        }

        impl Split {
            fn label(self) -> String {
                match self {
                    Split::Whole => "whole".to_owned(),
                    Split::Every(size) => format!("every {size}"),
                    Split::Seeded(seed) => format!("seeded {seed}"),
                }
            }

            fn chunks(self, bytes: &[u8]) -> Vec<&[u8]> {
                match self {
                    Split::Whole => vec![bytes],
                    Split::Every(size) => bytes
                        .chunks(size)
                        .collect(),
                    Split::Seeded(mut seed) => {
                        let mut chunks = Vec::new();
                        let mut rest = bytes;
                        while !rest.is_empty() {
                            // Modular LCG step; the multiplier is odd, so it wraps.
                            seed = seed
                                .wrapping_mul(6_364_136_223_846_793_005)
                                .wrapping_add(1_442_695_040_888_963_407);
                            let length = 1 + (seed >> 33) as usize % 9;
                            let (chunk, tail) = rest.split_at(length.min(rest.len()));
                            chunks.push(chunk);
                            rest = tail;
                        }
                        chunks
                    }
                }
            }
        }

        const SPLITS: [Split; 6] = [
            Split::Whole,
            Split::Every(1),
            Split::Every(2),
            Split::Every(7),
            Split::Seeded(1),
            Split::Seeded(0x5eed),
        ];

        fn escaped(bytes: &[u8]) -> String {
            bytes
                .iter()
                .flat_map(|byte| std::ascii::escape_default(*byte))
                .map(char::from)
                .collect()
        }

        /// The state the parser is in, by its tmux name.
        unsafe fn state_name(parser: *mut InputParser) -> String {
            unsafe {
                (*parser)
                    .state
                    .name()
            }
            .to_string_lossy()
            .into_owned()
        }

        fn render_cell(out: &mut String, cell: &Cell) {
            let _ = write!(
                out,
                "[{} a{:x} f{:x} {:?} {:?} {:?} {:?}]",
                escaped(
                    cell.character
                        .as_bytes()
                ),
                cell.attributes
                    .bits(),
                cell.flags
                    .bits(),
                cell.foreground,
                cell.background,
                cell.underline_colour,
                cell.link
                    .map(u32::from),
            );
        }

        unsafe fn render_screen(out: &mut String, screen: &mut Screen, palette: &ColourPalette) {
            let _ = writeln!(
                out,
                "cursor {},{} mode {:#x} style {:?} colour {:?} region {}-{}",
                screen.cursor_x,
                screen.cursor_y,
                screen
                    .mode
                    .bits(),
                screen.cursor_style,
                screen.cursor_colour,
                screen.scroll_upper,
                screen.scroll_lower,
            );
            let _ = writeln!(
                out,
                "title {} stack {} path {:?} progress {} {} tabs {:?}",
                escaped(&screen.title),
                screen
                    .title_stack
                    .len(),
                screen.path,
                screen
                    .progress_bar
                    .state
                    .0,
                screen
                    .progress_bar
                    .progress,
                screen.tab_stops,
            );
            let _ = writeln!(
                out,
                "palette fg {:?} bg {:?} entries {:?}",
                palette.foreground,
                palette.background,
                (0..=255u8)
                    .filter_map(|index| palette
                        .get(Colour::Palette(index))
                        .map(|colour| (index, colour)))
                    .collect::<Vec<_>>(),
            );
            let grid = screen.grid;
            let lines = unsafe { (*grid).history_size + (*grid).height };
            for y in 0..lines {
                let line = unsafe { grid_get_line(grid, y) };
                let marks = unsafe { (*line).marks };
                let _ = write!(
                    out,
                    "{y:2} f{:x} m{},{},{},{},{} ",
                    unsafe {
                        (*line)
                            .flags
                            .bits()
                    },
                    marks.prompt_column,
                    marks.command_column,
                    marks.output_start_column,
                    marks.output_end_column,
                    marks.exit_status,
                );
                for x in 0..unsafe { (*grid).width } {
                    let mut cell = Cell::default();
                    unsafe { grid_get_cell(grid, x, y, &mut cell) };
                    render_cell(out, &cell);
                }
                out.push('\n');
            }
        }

        /// Runs one case with one split and renders everything it changed.
        unsafe fn run(core: &CoreState, case: &Case, split: Split) -> String {
            unsafe { input_set_buffer_size(case.buffer_size) };
            let mut screen = Screen::default();
            unsafe { screen_init(&mut screen, 20, 5, 10) };
            let mut palette = ColourPalette::default();
            let parser =
                unsafe { input_init_bytes(core.handle(), ptr::null_mut(), &mut palette, ptr::null_mut()) };

            let mut replies = Vec::new();
            for chunk in split.chunks(&case.bytes) {
                unsafe {
                    input_parse_screen(parser, &mut screen, None, ptr::null_mut(), chunk.as_ptr(), chunk.len());
                    replies.extend(input_take_replies(parser));
                }
            }

            let mut out = String::new();
            let _ = writeln!(
                out,
                "state {} pending {} replies {}",
                unsafe { state_name(parser) },
                escaped(unsafe { input_pending(&*parser) }),
                escaped(&replies),
            );
            unsafe { render_screen(&mut out, &mut screen, &palette) };

            unsafe {
                input_free(parser);
                screen_free(&mut screen);
                input_set_buffer_size(INPUT_BUF_DEFAULT_SIZE);
            }
            out
        }

        fn fnv1a(bytes: &[u8]) -> u64 {
            bytes
                .iter()
                .fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
                    // FNV-1a mix is modular by definition.
                    (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
                })
        }

        /// The process-wide options the parser reads, set for the corpus.
        unsafe fn install_options() {
            unsafe {
                for (name, value) in
                    [(c"extended-keys", None), (c"get-clipboard", None), (c"set-clipboard", Some(2))]
                {
                    assert!(!options_default(global_options, options_search(name.as_ptr())).is_null());
                    if let Some(value) = value {
                        options_set_number(global_options, name.as_ptr(), value);
                    }
                }
                assert!(global_w_options.is_null(), "another test left window options behind");
                global_w_options = options_create(None);
                for (name, value) in [(c"cursor-style", None), (c"allow-passthrough", Some(1))] {
                    assert!(!options_default(global_w_options, options_search(name.as_ptr())).is_null());
                    if let Some(value) = value {
                        options_set_number(global_w_options, name.as_ptr(), value);
                    }
                }
            }
        }

        #[test]
        fn corpus_transcript_matches_the_c_shaped_parser_for_every_split() {
            let runtime = crate::runtime::build_current_thread().expect("failed to build test runtime");
            let _entered = runtime.enter();
            let _options = unsafe { MessageLog::new(1000, 0) };
            unsafe { install_options() };
            let core = CoreState::new();

            let mut transcript = String::new();
            for case in corpus() {
                let whole = unsafe { run(&core, &case, Split::Whole) };
                let _ = write!(transcript, "== {} ==\n{whole}", case.name);
                for split in &SPLITS[1..] {
                    let result = unsafe { run(&core, &case, *split) };
                    if result == whole {
                        let _ = writeln!(transcript, "{}: same", split.label());
                    } else {
                        let _ = write!(transcript, "{}: differs\n{result}", split.label());
                    }
                }
            }

            unsafe {
                options_free(global_w_options);
                global_w_options = ptr::null_mut();
            }
            if let Some(path) = std::env::var_os(TRANSCRIPT_ENV) {
                std::fs::write(path, &transcript).expect("failed to write the transcript");
            }
            assert_eq!(
                fnv1a(transcript.as_bytes()),
                EXPECTED_TRANSCRIPT_HASH,
                "parser transcript changed; set {TRANSCRIPT_ENV} to inspect it",
            );
        }
    }

    mod input_allocation {
        use std::process::Command;
        use std::ptr;

        use crate::app::core::CoreState;
        use crate::app::log::{log_add_level, log_open};
        use crate::runtime::deadline::{DeadlineKind, DeadlineOwner};

        use super::super::{
            InputParser, input_deadline_state, input_free, input_free_request, input_init, input_make_request,
            input_request_type,
        };

        const INPUT_ALLOC_FAILURE_CHILD_ENV: &str = "SOMA_INPUT_ALLOC_FAILURE_CHILD";
        const INPUT_ALLOC_FAILURE_CHILD_TEST: &str =
            "terminal::input::tests::input_allocation::input_parser_allocation_failure_child";

        #[test]
        fn input_parser_box_is_aligned_and_unregisters_on_drop() {
            // The failure test below relies on the 64-byte alignment routing the
            // allocation through posix_memalign.
            assert_eq!(core::mem::align_of::<InputParser>(), 64);
            let core = Box::new(CoreState::new());
            let handle = core.handle();
            let parser = unsafe { InputParser::new(handle, ptr::null_mut(), ptr::null_mut(), ptr::null_mut()) };
            assert_eq!((&raw const *parser).addr() % 64, 0);
            assert_eq!(unsafe { handle.input_context_count() }, 1);
            drop(parser);
            assert_eq!(unsafe { handle.input_context_count() }, 0);
        }

        #[test]
        fn input_request_box_lifecycle_preserves_parser_queue_and_deadline_cleanup() {
            let runtime = crate::runtime::build_current_thread().expect("failed to build test runtime");
            let _entered = runtime.enter();
            let core = Box::new(CoreState::new());
            let handle = core.handle();
            let input = unsafe { input_init(handle, ptr::null_mut(), ptr::null_mut(), ptr::null_mut()) };
            let owner = DeadlineOwner::Input(unsafe { input_deadline_state(input) }.owner);

            let request = unsafe { input_make_request(input, input_request_type::INPUT_REQUEST_QUEUE) };
            assert_eq!(unsafe { (*input).request_count }, 1);
            assert_eq!(
                unsafe {
                    (*input)
                        .requests
                        .tqh_first
                },
                request
            );
            assert_eq!(unsafe { handle.deadline_count() }, 1);
            assert!(unsafe { handle.is_armed(owner, DeadlineKind::InputRequest) });

            unsafe { input_free_request(request) };
            assert_eq!(unsafe { (*input).request_count }, 0);
            assert!(
                unsafe {
                    (*input)
                        .requests
                        .tqh_first
                }
                .is_null()
            );
            assert_eq!(
                unsafe {
                    (*input)
                        .requests
                        .tqh_last
                },
                unsafe {
                    &raw mut (*input)
                        .requests
                        .tqh_first
                }
            );

            unsafe { input_free(input) };
            assert_eq!(unsafe { handle.input_context_count() }, 0);
            assert_eq!(unsafe { handle.deadline_count() }, 0);
        }

        #[test]
        fn input_parser_allocation_failure_preserves_xcalloc_fatal_contract() {
            let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
            let run_root = root
                .join("_ref/tmp")
                .join(format!("input-posix-memalign-failure-{}", std::process::id()));
            std::fs::create_dir(&run_root).expect("failed to create allocation-failure test directory");
            let preload = run_root.join("input-posix-memalign-failure.so");
            let compile = Command::new("/usr/bin/timeout")
                .args(["--kill-after=1s", "10s", "cc", "-shared", "-fPIC", "-Werror"])
                .arg(format!("-DINPUT_CTX_SIZE={}", core::mem::size_of::<InputParser>()))
                .arg(root.join("tests/fixtures/input_posix_memalign_failure.c"))
                .arg("-o")
                .arg(&preload)
                .output()
                .expect("failed to launch cc for allocation-failure interposer");
            assert!(
                compile
                    .status
                    .success(),
                "failed to compile allocation-failure interposer:\n{}",
                String::from_utf8_lossy(&compile.stderr),
            );

            let executable = std::env::current_exe().expect("missing current unit-test executable");
            let output = Command::new("/usr/bin/timeout")
                .args(["--signal=TERM", "--kill-after=1s", "5s"])
                .arg(executable)
                .args(["--exact", INPUT_ALLOC_FAILURE_CHILD_TEST, "--nocapture", "--test-threads=1"])
                .env(INPUT_ALLOC_FAILURE_CHILD_ENV, "1")
                .env("LD_PRELOAD", &preload)
                .env("LC_ALL", "C")
                .current_dir(&run_root)
                .output()
                .expect("failed to launch allocation-failure child");
            let log_path = std::fs::read_dir(&run_root)
                .expect("failed to inspect allocation-failure test directory")
                .map(|entry| {
                    entry
                        .expect("failed to inspect allocation-failure artifact")
                        .path()
                })
                .find(|path| {
                    path.file_name()
                        .and_then(|name| name.to_str())
                        .is_some_and(|name| name.starts_with("tmux-input-allocation-"))
                })
                .expect("allocation failure did not produce a fatal log");
            let fatal_log = std::fs::read_to_string(log_path).expect("failed to read allocation fatal log");
            assert!(
                output
                    .status
                    .code()
                    == Some(1),
                "allocation failure was not fatal: {}\n{fatal_log}",
                output.status,
            );
            let expected = format!(
                "fatal: Cannot allocate memory: xcalloc: allocating {} bytes",
                core::mem::size_of::<InputParser>(),
            );
            assert!(
                fatal_log.contains(&expected),
                "allocation failure did not preserve errno and fatal text:\n{fatal_log}",
            );
            std::fs::remove_dir_all(&run_root).expect("failed to clean allocation-failure test directory");
        }

        #[test]
        fn input_parser_allocation_failure_child() {
            if std::env::var_os(INPUT_ALLOC_FAILURE_CHILD_ENV).is_none() {
                return;
            }
            unsafe {
                log_add_level();
                log_open(c"input-allocation".as_ptr());
            }
            let core = Box::new(CoreState::new());
            // The injected first allocation must fail before any event backend is touched.
            let input = unsafe { input_init(core.handle(), ptr::null_mut(), ptr::null_mut(), ptr::null_mut()) };
            unsafe { input_free(input) };
            panic!("input_init returned after injected posix_memalign failure");
        }
    }

    mod pending {
        use std::path::Path;
        use std::process::Command;
        use std::ptr;

        use crate::app::core::CoreState;
        use crate::app::tmux::global_options;
        use crate::config::options::{options_create, options_default, options_free, options_search};
        use crate::terminal::screen::{Screen, screen_free, screen_init};

        use super::super::{
            InputParser, input_free, input_ground, input_init, input_parse_screen, input_pending,
        };

        const CHILD_ENV: &str = "SOMA_WP8_PENDING_PARSER_CHILD";
        const PRESERVE_TEST: &str =
            "terminal::input::tests::pending::pending_bytes_preserve_split_escape_osc_and_truncated_utf8";
        const BORROW_TEST: &str =
            "terminal::input::tests::pending::capture_pending_borrows_the_parser_owned_prefix";

        struct ParserFixture {
            context: *mut InputParser,
            screen: Screen,
            _core: Box<CoreState>,
        }

        impl ParserFixture {
            unsafe fn new() -> Self {
                assert!(unsafe { global_options.is_null() });
                unsafe {
                    global_options = options_create(None);
                    let entry = options_search(c"extended-keys".as_ptr());
                    assert!(!entry.is_null());
                    assert!(!options_default(global_options, entry).is_null());
                }

                let mut screen = Screen::default();
                unsafe { screen_init(&mut screen, 80, 24, 0) };
                let core = Box::new(CoreState::new());
                let context = unsafe { parser(core.handle()) };
                Self {
                    context,
                    screen,
                    _core: core,
                }
            }

            unsafe fn parse(&mut self, bytes: &[u8]) {
                unsafe {
                    input_parse_screen(
                        self.context,
                        &mut self.screen,
                        None,
                        ptr::null_mut(),
                        bytes.as_ptr(),
                        bytes.len(),
                    )
                };
            }
        }

        impl Drop for ParserFixture {
            fn drop(&mut self) {
                unsafe {
                    input_free(self.context);
                    screen_free(&mut self.screen);
                    options_free(global_options);
                    global_options = ptr::null_mut();
                }
            }
        }

        fn run_isolated(test: &str) -> bool {
            if std::env::var_os(CHILD_ENV).is_some() {
                return false;
            }

            let root = Path::new(env!("CARGO_MANIFEST_DIR"));
            let executable = std::env::current_exe().expect("missing current unit-test executable");
            let status = Command::new("/usr/bin/timeout")
                .args([
                    "--signal=TERM",
                    "--kill-after=1s",
                    "5s",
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
                    CHILD_ENV,
                    "1",
                    "--chdir",
                ])
                .arg(root)
                .arg(executable)
                .args(["--exact", test, "--nocapture", "--test-threads=1"])
                .status()
                .expect("failed to launch isolated pending-parser child");
            assert!(status.success(), "isolated pending-parser child failed: {status}");
            true
        }

        unsafe fn parser(core: crate::app::core::CoreHandle) -> *mut InputParser {
            input_init(core, ptr::null_mut(), ptr::null_mut(), ptr::null_mut())
        }

        unsafe fn pending(context: *mut InputParser) -> Vec<u8> {
            input_pending(&*context).to_vec()
        }

        #[test]
        fn pending_bytes_preserve_split_escape_osc_and_truncated_utf8() {
            if run_isolated(PRESERVE_TEST) {
                return;
            }
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();

            {
                let mut fixture = unsafe { ParserFixture::new() };
                let context = fixture.context;
                unsafe { fixture.parse(b"\x1b") };
                assert_eq!(unsafe { pending(context) }, b"\x1b");
                unsafe { fixture.parse(b"[31") };
                assert_eq!(unsafe { pending(context) }, b"\x1b[31");
                unsafe { input_ground(context) };
                assert!(unsafe { pending(context) }.is_empty());
            }

            {
                let mut fixture = unsafe { ParserFixture::new() };
                let context = fixture.context;
                unsafe { fixture.parse(b"\x1b]0;") };
                unsafe { fixture.parse(b"split title") };
                assert_eq!(unsafe { pending(context) }, b"\x1b]0;split title");
                unsafe { input_ground(context) };
                assert!(unsafe { pending(context) }.is_empty());
            }

            let mut fixture = unsafe { ParserFixture::new() };
            let context = fixture.context;
            unsafe { fixture.parse(b"\xf0") };
            unsafe { fixture.parse(b"\x9f") };
            assert!(unsafe { pending(context) }.is_empty());
            assert!(unsafe { (*context).utf8_started });
            unsafe { input_ground(context) };
            assert!(unsafe { pending(context) }.is_empty());
        }

        #[test]
        fn capture_pending_borrows_the_parser_owned_prefix() {
            if run_isolated(BORROW_TEST) {
                return;
            }
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let mut fixture = unsafe { ParserFixture::new() };
            let context = fixture.context;
            unsafe { fixture.parse(b"\x1b]52;c;truncated") };

            let first = unsafe { input_pending(&*context) };
            assert_eq!(first, b"\x1b]52;c;truncated");
            assert_eq!(first.as_ptr(), unsafe { input_pending(&*context) }.as_ptr());
        }
    }

    mod reply {
        //! What the parser answers with, and when it is allowed to say it.
        //!
        //! A reply used to be a `char *` from `xvasprintf` that `input_reply` either
        //! wrote to the pane or parked on a queued request until the requests ahead of
        //! it were answered. The native builder has to keep both halves of that: the
        //! exact bytes of every fixed escape sequence, and the order and ownership of a
        //! deferred one.
        //!
        //! The cases drive a real parser whose replies are captured instead of written
        //! to a pane, which is the same context popups already parse in. Allocation
        //! failure ends the process, so it goes through the shared
        //! [`crate::platform::alloc_failure_harness`] rather than being observed here.

        use std::ptr;

        use crate::app::core::CoreState;
        use crate::app::log::{log_add_level, log_open};
        use crate::app::server::tests::message::MessageLog;
        use crate::app::tmux::global_options;
        use crate::config::options::{options_default, options_search};
        use crate::platform::alloc_failure_harness::{
            arm_interposer, assert_timestamped_fatal, child_log, compile_interposer, new_run_root, run_child,
        };
        use crate::terminal::screen::{Screen, ScreenMode, screen_free, screen_init};

        use super::super::{
            Colour, InputParser, getversion, input_end_type, input_free, input_init_bytes, input_make_request,
            input_osc_colour_reply, input_parse_screen, input_reply, input_request_timer_expired,
            input_request_type, input_take_replies,
        };

        /// A parser with no pane, whose replies stay in the context so a case can read
        /// exactly what the terminal would have received.
        pub(super) struct ReplyFixture {
            pub(super) context: *mut InputParser,
            pub(super) screen: Screen,
            core: Box<CoreState>,
            /// Exclusive use of the process-wide server options every screen reads.
            _options: MessageLog,
        }

        impl ReplyFixture {
            pub(super) unsafe fn new() -> Self {
                let options = MessageLog::new(1000, 0);
                let entry = options_search(c"extended-keys".as_ptr());
                assert!(!entry.is_null(), "extended-keys is not a known option");
                assert!(!options_default(global_options, entry).is_null());

                let mut screen = Screen::default();
                screen_init(&mut screen, 80, 24, 0);
                let core = Box::new(CoreState::new());
                let context = input_init_bytes(core.handle(), ptr::null_mut(), ptr::null_mut(), ptr::null_mut());
                Self {
                    context,
                    screen,
                    core,
                    _options: options,
                }
            }

            pub(super) unsafe fn parse(&mut self, bytes: &[u8]) {
                input_parse_screen(
                    self.context,
                    &mut self.screen,
                    None,
                    ptr::null_mut(),
                    bytes.as_ptr(),
                    bytes.len(),
                );
            }

            /// The bytes written back so far, and clears them for the next step.
            pub(super) unsafe fn replies(&mut self) -> Vec<u8> {
                input_take_replies(self.context)
            }

            pub(super) unsafe fn free(self) {
                let ReplyFixture {
                    context,
                    mut screen,
                    core,
                    _options,
                } = self;
                input_free(context);
                screen_free(&mut screen);
                assert_eq!(
                    core.handle()
                        .input_context_count(),
                    0
                );
                assert_eq!(
                    core.handle()
                        .deadline_count(),
                    0
                );
            }
        }

        #[test]
        fn repeat_after_narrowing_in_the_alternate_screen_writes_nothing() {
            // A pane narrowed while in the alternate screen keeps its old cursor
            // column (no reflow, no clamp). C's `int` remainder for REP is then
            // negative, so nothing is repeated; this used to overflow in debug.
            let runtime = crate::runtime::build_current_thread().expect("failed to build test runtime");
            let _entered = runtime.enter();
            let mut fixture = unsafe { ReplyFixture::new() };
            unsafe {
                fixture.parse(b"a\x1B[?1049h\x1B[1;71H");
                crate::terminal::screen::screen_resize(&mut fixture.screen, 1, 24, false);
                assert_eq!(
                    (
                        fixture
                            .screen
                            .cursor_x,
                        (*fixture
                            .screen
                            .grid)
                            .width
                    ),
                    (70, 1)
                );
                fixture.parse(b"\x1B[5b");
                assert_eq!(
                    fixture
                        .screen
                        .cursor_x,
                    70
                );
                assert_eq!(
                    (*fixture
                        .screen
                        .grid)
                        .width,
                    1
                );
                fixture.free();
            }
        }

        #[test]
        fn every_immediate_reply_keeps_its_fixed_escape_sequence() {
            let runtime = crate::runtime::build_current_thread().expect("failed to build test runtime");
            let _entered = runtime.enter();
            let mut fixture = unsafe { ReplyFixture::new() };

            let mut version = b"\x1BP>|tmux ".to_vec();
            version.extend_from_slice(unsafe { core::ffi::CStr::from_ptr(getversion()) }.to_bytes());
            version.extend_from_slice(b"\x1B\\");

            for (request, expected) in [
                // Primary and secondary device attributes: fixed literals.
                (&b"\x1B[c"[..], &b"\x1B[?1;2c"[..]),
                (&b"\x1B[>c"[..], &b"\x1B[>84;0;0c"[..]),
                // Device status: literal, then the one-based cursor position.
                (&b"\x1B[5n"[..], &b"\x1B[0n"[..]),
                (&b"\x1B[6n"[..], &b"\x1B[1;1R"[..]),
                // DECRQM for insert mode, which this screen does not have set.
                (&b"\x1B[4$p"[..], &b"\x1B[4;2$y"[..]),
                // Window operations report the screen in cells.
                (&b"\x1B[18t"[..], &b"\x1B[8;24;80t"[..]),
                (&b"\x1B[19t"[..], &b"\x1B[9;24;80t"[..]),
                // XTVERSION embeds a C string.
                (&b"\x1B[>q"[..], &version[..]),
                // DECRQSS: too short to be a cursor style request, then one that is,
                // for the cursor style set just before it.
                (&b"\x1BP$qm\x1B\\"[..], &b"\x1BP0$r\x1B\\"[..]),
                (&b"\x1B[2 q\x1BP$q q\x1B\\"[..], &b"\x1BP1$r q2 q\x1B\\"[..]),
            ] {
                unsafe { fixture.parse(request) };
                assert_eq!(unsafe { fixture.replies() }, expected.to_vec(), "unexpected reply to {request:?}",);
            }

            unsafe { fixture.free() };
        }

        /// The OSC colour replies are the only ones with a repeated hexadecimal
        /// conversion and an optional palette index, and they are reached from a client
        /// answer rather than from the byte stream.
        #[test]
        fn osc_colour_replies_keep_their_hex_and_terminator() {
            let runtime = crate::runtime::build_current_thread().expect("failed to build test runtime");
            let _entered = runtime.enter();
            let mut fixture = unsafe { ReplyFixture::new() };
            let colour = i32::from(Colour::Rgb(0x0a, 0xb0, 0xff));

            unsafe {
                input_osc_colour_reply(fixture.context, false, 4, 3, colour, input_end_type::INPUT_END_ST);
            }
            assert_eq!(unsafe { fixture.replies() }, b"\x1B]4;3;rgb:0a0a/b0b0/ffff\x1B\\".to_vec(),);

            unsafe {
                input_osc_colour_reply(fixture.context, false, 11, -1, colour, input_end_type::INPUT_END_BEL);
            }
            assert_eq!(unsafe { fixture.replies() }, b"\x1B]11;rgb:0a0a/b0b0/ffff\x07".to_vec(),);

            unsafe { fixture.free() };
        }

        /// DECSET and DECRST move the screen's mode bits, a new mouse mode
        /// replaces the old one, and DECRQM reports what is set.
        #[test]
        fn private_modes_set_reset_and_report_the_screen_mode_bits() {
            let runtime = crate::runtime::build_current_thread().expect("failed to build test runtime");
            let _entered = runtime.enter();
            let mut fixture = unsafe { ReplyFixture::new() };
            let initial = ScreenMode::CURSOR | ScreenMode::WRAP;
            assert_eq!(
                fixture
                    .screen
                    .mode,
                initial
            );

            unsafe { fixture.parse(b"\x1B[?1000h") };
            assert_eq!(
                fixture
                    .screen
                    .mode,
                initial | ScreenMode::MOUSE_STANDARD
            );
            unsafe { fixture.parse(b"\x1B[?1002h\x1B[?1006h\x1B[?2004h\x1B[?1h") };
            assert_eq!(
                fixture
                    .screen
                    .mode,
                initial
                    | ScreenMode::MOUSE_BUTTON
                    | ScreenMode::MOUSE_SGR
                    | ScreenMode::BRACKET_PASTE
                    | ScreenMode::CURSOR_KEYS,
            );
            unsafe { fixture.parse(b"\x1B[?2004$p\x1B[?1000$p") };
            assert_eq!(unsafe { fixture.replies() }, b"\x1B[?2004;1$y\x1B[?1000;2$y".to_vec(),);

            // Resetting any mouse mode clears all three tracking modes.
            unsafe { fixture.parse(b"\x1B[?1000l\x1B[?2004l\x1B[?1l\x1B[?25l") };
            assert_eq!(
                fixture
                    .screen
                    .mode,
                ScreenMode::WRAP | ScreenMode::MOUSE_SGR
            );

            unsafe { fixture.free() };
        }

        #[test]
        fn replies_wait_behind_an_outstanding_request_and_drain_in_order() {
            let runtime = crate::runtime::build_current_thread().expect("failed to build test runtime");
            let _entered = runtime.enter();
            let mut fixture = unsafe { ReplyFixture::new() };

            // A palette request the terminal has not answered yet. Everything replied
            // to after it has to wait, or it would overtake that answer.
            let outstanding =
                unsafe { input_make_request(fixture.context, input_request_type::INPUT_REQUEST_PALETTE) };
            unsafe {
                fixture.parse(b"\x1B[c");
                fixture.parse(b"\x1B[5n");
            }
            assert_eq!(unsafe { (*fixture.context).request_count }, 3);
            assert!(unsafe { fixture.replies() }.is_empty(), "a reply overtook the outstanding request",);

            // Time out every request, which is what releases the queued replies when
            // the terminal never answers.
            let mut request = unsafe {
                (*fixture.context)
                    .requests
                    .tqh_first
            };
            while !request.is_null() {
                unsafe {
                    (*request).t = 0;
                    request = (*request)
                        .entry
                        .tqe_next;
                }
            }
            unsafe {
                input_request_timer_expired(fixture.context);
            }

            assert_eq!(
                unsafe { fixture.replies() },
                b"\x1B[?1;2c\x1B[0n".to_vec(),
                "queued replies left in the wrong order",
            );
            assert_eq!(unsafe { (*fixture.context).request_count }, 0);
            assert!(
                unsafe {
                    (*fixture.context)
                        .requests
                        .tqh_first
                }
                .is_null()
            );
            let _ = outstanding;

            unsafe { fixture.free() };
        }

        #[test]
        fn a_parser_that_goes_away_releases_the_replies_it_was_holding() {
            let runtime = crate::runtime::build_current_thread().expect("failed to build test runtime");
            let _entered = runtime.enter();
            let mut fixture = unsafe { ReplyFixture::new() };

            unsafe { input_make_request(fixture.context, input_request_type::INPUT_REQUEST_PALETTE) };
            unsafe { fixture.parse(b"\x1B[c") };
            assert_eq!(unsafe { (*fixture.context).request_count }, 2);
            assert!(unsafe { fixture.replies() }.is_empty());

            // The queued reply is never sent, and its owner ends with the parser.
            unsafe { fixture.free() };
        }

        /// Bytes the child's reply carries. The length is odd and unusual so no
        /// unrelated allocation in the child matches a reservation under test.
        const REPLY_SIZE: usize = 6143;

        const CHILD_ENV: &str = "SOMA_INPUT_REPLY_ALLOC_FAILURE_CHILD";
        const CHILD_TEST: &str = "terminal::input::tests::reply::allocation_failure_child";
        const LOG_PREFIX: &str = "tmux-input-reply-allocation-";
        const PROCEEDED: &str = "proceeded";

        /// Building the reply is the first of the two allocations that replaced
        /// `xvasprintf`, and it reports what `xvasprintf` reported.
        #[test]
        fn reply_allocation_failure_exits_like_fatal() {
            prove_fatal("input-reply", REPLY_SIZE);
        }

        /// The second: the assembled bytes are copied into the NUL-terminated buffer
        /// the reply goes on to own.
        #[test]
        fn reply_nul_buffer_allocation_failure_exits_like_fatal() {
            prove_fatal("input-reply-nul", REPLY_SIZE + 1);
        }

        /// Negative control: the same child and the same payload with only the refused
        /// reservation removed, so the fatal exits above are attributable to the
        /// injected failure rather than to the payload or the harness.
        #[test]
        fn replying_succeeds_without_the_injected_failure() {
            let run_root = new_run_root("input-reply-control");

            let output = run_child(&run_root, CHILD_ENV, CHILD_TEST, REPLY_SIZE, None);
            let log = child_log(&run_root, LOG_PREFIX);

            assert_eq!(
                output
                    .status
                    .code(),
                Some(0),
                "control child did not finish normally: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
            assert!(
                !log.contains("fatal:"),
                "control child reported a fatal without an injected failure:\n{log}",
            );
            assert!(
                run_root
                    .join(PROCEEDED)
                    .is_file(),
                "control child never sent its reply",
            );

            std::fs::remove_dir_all(&run_root).expect("failed to clean the reply allocation directory");
        }

        fn prove_fatal(case: &str, fail_size: usize) {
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
            let child_stderr = String::from_utf8_lossy(&output.stderr);
            assert!(
                !child_stderr.contains("memory allocation of"),
                "{case} aborted in the allocator instead of exiting like fatal:\n{child_stderr}",
            );
            assert_timestamped_fatal(&log, "fatal: Cannot allocate memory: xvasprintf");
            assert!(
                !run_root
                    .join(PROCEEDED)
                    .exists(),
                "{case} sent a reply after a refused allocation",
            );

            std::fs::remove_dir_all(&run_root).expect("failed to clean the reply allocation directory");
        }

        /// The child answers one parser with a single large reply, which is the
        /// shortest path through both reply allocations.
        #[test]
        fn allocation_failure_child() {
            if std::env::var_os(CHILD_ENV).is_none() {
                return;
            }
            // `fatal` reports to the log file rather than to a standard stream.
            unsafe {
                log_add_level();
                log_open(c"input-reply-allocation".as_ptr());
            }

            let core = Box::new(CoreState::new());
            let context =
                unsafe { input_init_bytes(core.handle(), ptr::null_mut(), ptr::null_mut(), ptr::null_mut()) };

            // The payload is built with spare capacity, before arming, so neither its
            // own buffer nor its length can be confused with the reservations under
            // test.
            let mut payload = Vec::with_capacity(2 * REPLY_SIZE);
            payload.resize(REPLY_SIZE, b'x');

            arm_interposer();
            unsafe { input_reply(context, false, |reply| reply.bytes(&payload)) };

            assert_eq!(
                unsafe { input_take_replies(context) },
                payload,
                "the reply did not reach the parser's sink",
            );
            std::fs::write(PROCEEDED, b"1").expect("failed to record reply allocation progress");
        }
    }

    mod sequence_parsers {
        //! The byte-slice parsers that replaced tmux's `strtol`, `strsep`,
        //! `strchr`, `strpbrk`, `strstr` and `strtonum` loops, each compared
        //! with the C-shaped code it replaced over a fixed corpus and every
        //! short input from a relevant alphabet; then the whole parser fed
        //! hostile parameters.

        use core::ffi::{CStr, c_char};
        use std::ffi::CString;
        use std::ptr;

        use crate::platform::compat::strtonum::strtonum;
        use crate::platform::libc_bindings::{strchr, strncmp, strpbrk, strsep, strstr, strtol};
        use crate::terminal::colour::Colour;
        use crate::terminal::grid::{Cell, CellAttributes, grid_get_cell, grid_get_line};

        use super::super::{
            HyperlinkRequest, INT_MAX, PaletteList, ProgressRequest, apply_sgr_sub_parameters,
            osc_133_exit_status, osc_133_is_secondary_prompt, parse_osc_4, parse_osc_8, parse_osc_9,
            parse_osc_52, parse_osc_104, parse_palette_index,
        };
        use super::reply::ReplyFixture;

        /// Calls `visit` with every sequence of up to `max_length` indexes
        /// below `count`, the empty one included.
        fn each_sequence(count: usize, max_length: usize, visit: &mut impl FnMut(&[usize])) {
            fn extend(
                count: usize,
                remaining: usize,
                prefix: &mut Vec<usize>,
                visit: &mut impl FnMut(&[usize]),
            ) {
                visit(prefix);
                if remaining == 0 {
                    return;
                }
                for index in 0..count {
                    prefix.push(index);
                    extend(count, remaining - 1, prefix, visit);
                    prefix.pop();
                }
            }
            extend(count, max_length, &mut Vec::new(), visit);
        }

        /// Every string of up to `max_length` bytes from `alphabet`.
        fn each_string(alphabet: &[u8], max_length: usize, visit: &mut impl FnMut(&[u8])) {
            each_sequence(alphabet.len(), max_length, &mut |indexes| {
                let text: Vec<u8> = indexes
                    .iter()
                    .map(|&index| alphabet[index])
                    .collect();
                visit(&text);
            });
        }

        /// Every concatenation of up to `max_length` tokens.
        fn each_concatenation(tokens: &[&[u8]], max_length: usize, visit: &mut impl FnMut(&[u8])) {
            each_sequence(tokens.len(), max_length, &mut |indexes| {
                let text: Vec<u8> = indexes
                    .iter()
                    .flat_map(|&index| tokens[index])
                    .copied()
                    .collect();
                visit(&text);
            });
        }

        fn c_string(bytes: &[u8]) -> CString {
            CString::new(bytes).expect("generated inputs have no NUL")
        }

        #[test]
        fn palette_index_matches_strtol() {
            unsafe fn with_strtol(bytes: &[u8]) -> (Option<u8>, usize) {
                let text = c_string(bytes);
                let mut end: *mut c_char = ptr::null_mut();
                let value = unsafe { strtol(text.as_ptr(), &raw mut end, 10) };
                let consumed = unsafe { end.offset_from(text.as_ptr()) } as usize;
                (
                    (0..256)
                        .contains(&value)
                        .then_some(value as u8),
                    consumed,
                )
            }
            let mut compare = |bytes: &[u8]| {
                let (index, rest) = parse_palette_index(bytes);
                assert_eq!((index, bytes.len() - rest.len()), unsafe { with_strtol(bytes) }, "{bytes:?}");
            };
            each_string(b" \t\x0b+-01259;x", 5, &mut compare);
            for bytes in [
                &b"255"[..],
                b"256",
                b"-0",
                b"-256",
                b"0000000000000000000000000255",
                b"99999999999999999999999",
                b"-99999999999999999999999",
                b"4294967297",
                b"\xa05",
                b" \x0c\r\n+7;",
            ] {
                compare(bytes);
            }
        }

        #[test]
        fn osc_4_and_104_lists_match_the_strtol_and_strsep_loops() {
            unsafe fn old_osc_4(payload: &[u8]) -> PaletteList<(u8, Vec<u8>)> {
                unsafe {
                    let mut copy = [payload, b"\0"].concat();
                    let mut s: *mut c_char = copy
                        .as_mut_ptr()
                        .cast();
                    let mut next: *mut c_char = ptr::null_mut();
                    let mut items = Vec::new();
                    while !s.is_null() && *s != 0 {
                        let index = strtol(s, &raw mut next, 10);
                        let separator = next;
                        next = next.add(1);
                        if *separator != b';' as c_char || !(0..256).contains(&index) {
                            return PaletteList {
                                items,
                                malformed: true,
                            };
                        }
                        s = strsep(&raw mut next, c";".as_ptr());
                        items.push((
                            index as u8,
                            CStr::from_ptr(s)
                                .to_bytes()
                                .to_vec(),
                        ));
                        s = next;
                    }
                    PaletteList {
                        items,
                        malformed: false,
                    }
                }
            }
            unsafe fn old_osc_104(payload: &[u8]) -> PaletteList<u8> {
                unsafe {
                    let mut copy = [payload, b"\0"].concat();
                    let mut s: *mut c_char = copy
                        .as_mut_ptr()
                        .cast();
                    let mut items = Vec::new();
                    while *s != 0 {
                        let index = strtol(s, &raw mut s, 10);
                        if (*s != 0 && *s != b';' as c_char) || !(0..256).contains(&index) {
                            return PaletteList {
                                items,
                                malformed: true,
                            };
                        }
                        items.push(index as u8);
                        if *s == b';' as c_char {
                            s = s.add(1);
                        }
                    }
                    PaletteList {
                        items,
                        malformed: false,
                    }
                }
            }
            let tokens: [&[u8]; 12] =
                [b";", b"0", b"1", b"255", b"256", b"-1", b" 2", b"+3", b"?", b"red", b"x", b"99999999999"];
            each_concatenation(&tokens, 5, &mut |payload| {
                let new = parse_osc_4(payload);
                let new = PaletteList {
                    items: new
                        .items
                        .iter()
                        .map(|&(index, spec)| (index, spec.to_vec()))
                        .collect(),
                    malformed: new.malformed,
                };
                assert_eq!(new, unsafe { old_osc_4(payload) }, "OSC 4 {payload:?}");
                assert_eq!(parse_osc_104(payload), unsafe { old_osc_104(payload) }, "OSC 104 {payload:?}");
            });
        }

        #[test]
        fn osc_8_matches_the_strpbrk_loop() {
            /// None for a bad payload, else the id and URI (empty to end).
            unsafe fn old_osc_8(payload: &[u8]) -> Option<(Option<Vec<u8>>, Vec<u8>)> {
                unsafe {
                    let text = c_string(payload);
                    let mut start = text.as_ptr();
                    let mut id = None;
                    let mut end;
                    loop {
                        end = strpbrk(start, c":;".as_ptr()).cast_const();
                        if end.is_null() {
                            break;
                        }
                        if end.offset_from(start) >= 4 && strncmp(start, c"id=".as_ptr(), 3) == 0 {
                            if id.is_some() {
                                return None;
                            }
                            let length = end.offset_from(start) as usize - 3;
                            id = Some(
                                core::slice::from_raw_parts(
                                    start
                                        .add(3)
                                        .cast::<u8>(),
                                    length,
                                )
                                .to_vec(),
                            );
                        }
                        if *end == b';' as c_char {
                            break;
                        }
                        start = end.add(1);
                    }
                    if end.is_null() || *end != b';' as c_char {
                        return None;
                    }
                    Some((
                        id,
                        CStr::from_ptr(end.add(1))
                            .to_bytes()
                            .to_vec(),
                    ))
                }
            }
            let tokens: [&[u8]; 7] = [b"id=", b"id=a", b"id=bc", b"k", b":", b";", b"u"];
            each_concatenation(&tokens, 7, &mut |payload| {
                let new = parse_osc_8(payload).map(|request| match request {
                    HyperlinkRequest::End => None,
                    HyperlinkRequest::Start {
                        id,
                        uri,
                    } => Some((id.map(<[u8]>::to_vec), uri.to_vec())),
                });
                let old = unsafe { old_osc_8(payload) }.map(|(id, uri)| (!uri.is_empty()).then_some((id, uri)));
                assert_eq!(new, old, "{payload:?}");
            });
        }

        #[test]
        fn osc_9_matches_the_pointer_walk() {
            unsafe fn old_osc_9(payload: &[u8]) -> ProgressRequest {
                unsafe {
                    let text = c_string(payload);
                    let mut pb = text.as_ptr();
                    let at = |pointer: *const c_char| *pointer as u8;
                    if at(pb) != b'4' {
                        return ProgressRequest::Ignored;
                    }
                    pb = pb.add(1);
                    if at(pb) == 0 || (at(pb) == b';' && at(pb.add(1)) == 0) {
                        return ProgressRequest::Ignored;
                    }
                    if at(pb) != b';' {
                        return ProgressRequest::Ignored;
                    }
                    pb = pb.add(1);
                    if !(b'0'..=b'4').contains(&at(pb)) {
                        return ProgressRequest::Malformed;
                    }
                    let state = u32::from(at(pb) - b'0');
                    pb = pb.add(1);
                    if at(pb) == 0 || (at(pb) == b';' && at(pb.add(1)) == 0) {
                        return ProgressRequest::Set(state, -1);
                    }
                    if at(pb) != b';' {
                        return ProgressRequest::Malformed;
                    }
                    pb = pb.add(1);
                    let mut progress = 0;
                    while at(pb).is_ascii_digit() {
                        if progress > 100 {
                            return ProgressRequest::Malformed;
                        }
                        progress = progress * 10 + i32::from(at(pb) - b'0');
                        pb = pb.add(1);
                    }
                    if at(pb) != 0 || !(0..=100).contains(&progress) {
                        return ProgressRequest::Malformed;
                    }
                    ProgressRequest::Set(state, progress)
                }
            }
            let mut compare = |payload: &[u8]| {
                assert_eq!(parse_osc_9(payload), unsafe { old_osc_9(payload) }, "{payload:?}");
            };
            each_string(b"4;0159x", 7, &mut compare);
            for payload in [&b"4;1;100"[..], b"4;1;101", b"4;4;99999999999999999999", b"4;1;0100"] {
                compare(payload);
            }
        }

        #[test]
        fn osc_133_matches_strchr_strtonum_and_strstr() {
            unsafe fn old_exit_status(payload: &[u8]) -> i32 {
                unsafe {
                    let text = c_string(payload);
                    let p = text.as_ptr();
                    if *p.add(1) != b';' as c_char
                        || *p.add(2) == 0
                        || strchr(p.add(2), i32::from(b'=')).cast_const() == p.add(2)
                    {
                        return 0;
                    }
                    let end = strchr(p.add(2), i32::from(b';')).cast_const();
                    if end == p.add(2) {
                        return 0;
                    }
                    let field = if end.is_null() {
                        CStr::from_ptr(p.add(2))
                            .to_bytes()
                            .to_vec()
                    } else {
                        core::slice::from_raw_parts(
                            p.add(2)
                                .cast::<u8>(),
                            end.offset_from(p.add(2)) as usize,
                        )
                        .to_vec()
                    };
                    if field.contains(&b'=') {
                        return 0;
                    }
                    let field = c_string(&field);
                    let mut error: *const c_char = ptr::null();
                    let status = strtonum(field.as_ptr(), 0, 255, &raw mut error);
                    if error.is_null() { status as i32 } else { 255 }
                }
            }
            unsafe fn old_is_secondary_prompt(payload: &[u8]) -> bool {
                unsafe {
                    let text = c_string(payload);
                    let found = strstr(text.as_ptr(), c";k=s".as_ptr());
                    !found.is_null() && matches!(*found.add(4) as u8, b';' | 0)
                }
            }
            each_string(b";=0125x ", 6, &mut |rest| {
                let payload = [b"D", rest].concat();
                assert_eq!(osc_133_exit_status(&payload), unsafe { old_exit_status(&payload) }, "{payload:?}");
            });
            for payload in [&b"D;256"[..], b"D;99999999999999999999", b"D; +7;x=1", b"D;-0"] {
                assert_eq!(osc_133_exit_status(payload), unsafe { old_exit_status(payload) });
            }
            each_string(b";k=sx", 8, &mut |rest| {
                let payload = [b"P", rest].concat();
                assert_eq!(
                    osc_133_is_secondary_prompt(&payload),
                    unsafe { old_is_secondary_prompt(&payload) },
                    "{payload:?}"
                );
            });
        }

        #[test]
        fn osc_52_matches_the_strchr_loop() {
            /// The NUL-padded selections and the data, or none when ignored.
            unsafe fn old_osc_52(payload: &[u8]) -> Option<([u8; 13], Vec<u8>)> {
                unsafe {
                    let text = c_string(payload);
                    let p = text.as_ptr();
                    let separator = strchr(p, i32::from(b';')).cast_const();
                    if separator.is_null() {
                        return None;
                    }
                    let end = separator.add(1);
                    if *end == 0 {
                        return None;
                    }
                    let mut clip = [0u8; 13];
                    let mut count = 0;
                    let mut i = 0;
                    while p.add(i) != end {
                        let name = *p.add(i);
                        if !strchr(c"cpqs01234567".as_ptr(), i32::from(name)).is_null()
                            && strchr(
                                clip.as_ptr()
                                    .cast(),
                                i32::from(name),
                            )
                            .is_null()
                        {
                            clip[count] = name as u8;
                            count += 1;
                        }
                        i += 1;
                    }
                    Some((
                        clip,
                        CStr::from_ptr(end)
                            .to_bytes()
                            .to_vec(),
                    ))
                }
            }
            each_string(b"cps078;?Q", 6, &mut |payload| {
                let new = parse_osc_52(payload).map(|request| {
                    (
                        request.selections,
                        request
                            .data
                            .to_vec(),
                    )
                });
                assert_eq!(new, unsafe { old_osc_52(payload) }, "{payload:?}");
            });
            let every = b"cpqs01234567cpqs01234567x;?";
            assert_eq!(
                parse_osc_52(every).map(|request| request.selections),
                unsafe { old_osc_52(every) }.map(|(clip, _)| clip),
            );
        }

        #[test]
        fn sgr_sub_parameters_match_the_strsep_loop() {
            fn old_256(cell: &mut Cell, selector: i32, index: i32) {
                if index == -1 || index > 255 {
                    if selector == 38 {
                        cell.foreground = Colour::Default;
                    } else if selector == 48 {
                        cell.background = Colour::Default;
                    }
                } else if selector == 38 {
                    cell.foreground = Colour::Palette(index as u8);
                } else if selector == 48 {
                    cell.background = Colour::Palette(index as u8);
                } else if selector == 58 {
                    cell.underline_colour = Colour::Palette(index as u8);
                }
            }
            fn old_rgb(cell: &mut Cell, selector: i32, red: i32, green: i32, blue: i32) {
                if [red, green, blue]
                    .iter()
                    .any(|&value| value == -1 || value > 255)
                {
                    return;
                }
                let colour = Colour::Rgb(red as u8, green as u8, blue as u8);
                if selector == 38 {
                    cell.foreground = colour;
                } else if selector == 48 {
                    cell.background = colour;
                } else if selector == 58 {
                    cell.underline_colour = colour;
                }
            }
            unsafe fn old_colon(cell: &mut Cell, param: &[u8]) {
                unsafe {
                    let mut copy = [param, b"\0"].concat();
                    let mut ptr: *mut c_char = copy
                        .as_mut_ptr()
                        .cast();
                    let mut p = [-1i32; 8];
                    let mut n = 0usize;
                    let mut error: *const c_char = ptr::null();
                    loop {
                        let out = strsep(&raw mut ptr, c":".as_ptr());
                        if out.is_null() {
                            break;
                        }
                        if *out != 0 {
                            p[n] = strtonum(out, 0, i64::from(INT_MAX), &raw mut error) as i32;
                            n += 1;
                            if !error.is_null() || n == p.len() {
                                return;
                            }
                        } else {
                            n += 1;
                            if n == p.len() {
                                return;
                            }
                        }
                    }
                    if n == 0 {
                        return;
                    }
                    if p[0] == 4 {
                        if n != 2 {
                            return;
                        }
                        let style = match p[1] {
                            0 => CellAttributes::empty(),
                            1 => CellAttributes::UNDERSCORE,
                            2 => CellAttributes::DOUBLE_UNDERSCORE,
                            3 => CellAttributes::CURLY_UNDERSCORE,
                            4 => CellAttributes::DOTTED_UNDERSCORE,
                            5 => CellAttributes::DASHED_UNDERSCORE,
                            _ => return,
                        };
                        cell.attributes
                            .remove(CellAttributes::ALL_UNDERSCORES);
                        cell.attributes
                            .insert(style);
                        return;
                    }
                    if n < 2 || (p[0] != 38 && p[0] != 48 && p[0] != 58) {
                        return;
                    }
                    match p[1] {
                        2 if n >= 3 => {
                            let i = if n == 5 { 2 } else { 3 };
                            if n >= i + 3 {
                                old_rgb(cell, p[0], p[i], p[i + 1], p[i + 2]);
                            }
                        }
                        5 if n >= 3 => old_256(cell, p[0], p[2]),
                        _ => {}
                    }
                }
            }
            let start = Cell {
                attributes: CellAttributes::BRIGHT | CellAttributes::CURLY_UNDERSCORE,
                foreground: Colour::Palette(1),
                background: Colour::Rgb(1, 2, 3),
                underline_colour: Colour::Palette(9),
                ..Cell::default()
            };
            let render = |cell: &Cell| {
                format!(
                    "{:x} {:?} {:?} {:?}",
                    cell.attributes
                        .bits(),
                    cell.foreground,
                    cell.background,
                    cell.underline_colour
                )
            };
            let mut compare = |param: &[u8]| {
                let (mut new, mut old) = (start, start);
                apply_sgr_sub_parameters(&mut new, param);
                unsafe { old_colon(&mut old, param) };
                assert_eq!(render(&new), render(&old), "{param:?}");
            };
            let fields: [&[u8]; 14] = [
                b"",
                b"0",
                b"1",
                b"2",
                b"3",
                b"4",
                b"5",
                b"6",
                b"38",
                b"48",
                b"58",
                b"256",
                b"2147483647",
                b"2147483648",
            ];
            each_sequence(fields.len(), 5, &mut |indexes| {
                if indexes.len() >= 2 {
                    let param = indexes
                        .iter()
                        .map(|&index| fields[index])
                        .collect::<Vec<_>>()
                        .join(&b':');
                    compare(&param);
                }
            });
            // Longer lists, drawn with a fixed pseudo-random sequence.
            let mut seed = 0x5eed_u64;
            for _ in 0..20_000 {
                // Modular LCG step; the multiplier is odd, so it wraps.
                seed = seed
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                let count = 6 + (seed >> 33) as usize % 5;
                let param = (0..count)
                    .map(|position| fields[((seed >> (position * 4 % 60)) as usize) % fields.len()])
                    .collect::<Vec<_>>()
                    .join(&b':');
                compare(&param);
            }
        }

        #[test]
        fn hostile_parameters_keep_c_results_without_panicking() {
            let runtime = crate::runtime::build_current_thread().expect("failed to build test runtime");
            let _entered = runtime.enter();
            let mut fixture = unsafe { ReplyFixture::new() };
            let cursor = |fixture: &ReplyFixture| {
                (
                    fixture
                        .screen
                        .cursor_x,
                    fixture
                        .screen
                        .cursor_y,
                )
            };

            // Counts up to INT_MAX move as far as the screen allows.
            unsafe { fixture.parse(b"\x1B[12;40H\x1B[2147483647A") };
            assert_eq!(cursor(&fixture), (39, 0));
            unsafe { fixture.parse(b"\x1B[2147483647B\x1B[2147483647C") };
            assert_eq!(cursor(&fixture), (79, 23));
            unsafe { fixture.parse(b"\x1B[2147483647D\x1B[2147483647;2147483647H") };
            assert_eq!(cursor(&fixture), (79, 23));
            unsafe { fixture.parse(b"\x1B[1;40H\x1B[2147483647Z") };
            assert_eq!(cursor(&fixture), (0, 0));

            // A number past INT_MAX drops the whole sequence.
            unsafe { fixture.parse(b"\x1B[5;5H\x1B[2147483648A\x1B[99999999999999999999B") };
            assert_eq!(cursor(&fixture), (4, 4));

            // REP stops at the right edge rather than wrapping.
            unsafe { fixture.parse(b"\x1B[1;1Hx\x1B[2147483647b") };
            let grid = fixture
                .screen
                .grid;
            let character = |x, y| {
                let mut cell = Cell::default();
                unsafe { grid_get_cell(grid, x, y, &mut cell) };
                cell.character
                    .as_bytes()
                    .to_vec()
            };
            assert_eq!(character(79, 0), b"x");
            assert_eq!(character(0, 1), b" ");

            // A scroll region past the screen is refused.
            unsafe { fixture.parse(b"\x1B[2147483647;2147483647r") };
            assert_eq!(
                (
                    fixture
                        .screen
                        .scroll_upper,
                    fixture
                        .screen
                        .scroll_lower
                ),
                (0, 23)
            );

            // Extended colours out of range: RGB leaves the colour (and, as
            // in tmux, its components are then read as attributes: 7 is
            // reverse), a palette index resets it.
            unsafe {
                fixture.parse(b"\x1B[2;1H\x1B[38;5;1m\x1B[38;2;2147483647;7;7mA");
                fixture.parse(b"\x1B[48;5;2m\x1B[48:5:2147483647mB\x1B[0m");
            }
            let colours = |x| {
                let mut cell = Cell::default();
                unsafe { grid_get_cell(grid, x, 1, &mut cell) };
                (cell.foreground, cell.background)
            };
            assert_eq!(colours(0), (Colour::Palette(1), Colour::Default));
            assert_eq!(colours(1), (Colour::Palette(1), Colour::Default));

            // Every parameter slot at INT_MAX, for sequences that loop over them.
            let mut full = b"\x1B[".to_vec();
            full.extend(std::iter::repeat_n(&b"2147483647;"[..], 22).flatten());
            full.extend_from_slice(b"2147483647");
            for final_byte in [b'm', b't', b'h', b'l'] {
                let mut sequence = full.clone();
                sequence.push(final_byte);
                unsafe { fixture.parse(&sequence) };
            }
            unsafe { fixture.parse(b"\x1B[?2147483647$p\x1B[24;80H\x1B[6n") };
            assert_eq!(unsafe { fixture.replies() }, b"\x1B[?2147483647;0$y\x1B[24;80R".to_vec());

            // tmux reads the OSC number into a u_int, so 4294967308 is OSC 12.
            unsafe { fixture.parse(b"\x1B]4294967308;blue\x07") };
            assert_eq!(
                fixture
                    .screen
                    .cursor_colour,
                Colour::parse_x11(b"blue").expect("blue is an X11 colour")
            );

            // An overlong percentage is malformed; an overlong exit status is 255.
            unsafe { fixture.parse(b"\x1B]9;4;1;99999999999999999999\x07") };
            assert_eq!(
                fixture
                    .screen
                    .progress_bar
                    .state
                    .0,
                0
            );
            unsafe { fixture.parse(b"\x1B[3;1H\x1B]133;D;99999999999999999999\x07") };
            let marks = unsafe { (*grid_get_line(grid, 2)).marks };
            assert_eq!(marks.exit_status, 255);

            unsafe { fixture.free() };
        }
    }

    mod deadline_tests {
        use super::super::*;
        use crate::app::core::CoreState;
        use crate::terminal::screen_write::WriteLine;

        unsafe fn parser(core: CoreHandle) -> *mut InputParser {
            input_init(core, ptr::null_mut(), ptr::null_mut(), ptr::null_mut())
        }

        #[test]
        fn parser_deadlines_rearm_cancel_and_drop_immediately() {
            let runtime = crate::runtime::build_current_thread().expect("failed to build test runtime");
            let entered = runtime.enter();
            let core = Box::new(CoreState::new());
            let handle = core.handle();
            let context = unsafe { parser(handle) };
            let state = unsafe { input_deadline_state(context) };
            let owner = DeadlineOwner::Input(state.owner);

            unsafe {
                input_arm_deadline(context, DeadlineKind::InputGround, Instant::now() + Duration::from_secs(5));
            }
            assert_eq!(unsafe { handle.input_context_count() }, 1);
            assert_eq!(unsafe { handle.deadline_count() }, 1);
            assert!(unsafe { handle.is_armed(owner, DeadlineKind::InputGround) });

            unsafe {
                input_arm_deadline(context, DeadlineKind::InputGround, Instant::now() + Duration::from_secs(6));
            }
            assert_eq!(unsafe { handle.deadline_count() }, 1, "rearm inserted a stale record");

            unsafe { input_cancel_deadline(context, DeadlineKind::InputGround) };
            assert_eq!(unsafe { handle.deadline_count() }, 0);

            unsafe {
                input_arm_deadline(context, DeadlineKind::InputGround, Instant::now() + Duration::from_secs(5));
                input_arm_deadline(
                    context,
                    DeadlineKind::InputRequest,
                    Instant::now() + Duration::from_micros(100_000),
                );
            }
            assert_eq!(unsafe { handle.deadline_count() }, 2);

            unsafe { input_free(context) };
            assert_eq!(unsafe { handle.input_context_count() }, 0);
            assert_eq!(unsafe { handle.deadline_count() }, 0, "parser drop retained driver deadlines");
            drop(entered);
        }

        #[test]
        fn pane_popup_and_copy_parsers_have_distinct_owners_and_orders() {
            let runtime = crate::runtime::build_current_thread().expect("failed to build test runtime");
            let entered = runtime.enter();
            let core = Box::new(CoreState::new());
            let handle = core.handle();
            let pane = unsafe { parser(handle) };
            let popup = unsafe { parser(handle) };
            let copy = unsafe { parser(handle) };
            let pane_state = unsafe { input_deadline_state(pane) };
            let popup_state = unsafe { input_deadline_state(popup) };
            let copy_state = unsafe { input_deadline_state(copy) };

            assert_ne!(pane_state.owner, popup_state.owner);
            assert_ne!(pane_state.owner, copy_state.owner);
            assert_ne!(popup_state.owner, copy_state.owner);
            assert_ne!(pane_state.ground_order, popup_state.ground_order);
            assert_ne!(popup_state.ground_order, copy_state.ground_order);
            assert_ne!(pane_state.request_order, popup_state.request_order);
            assert_ne!(popup_state.request_order, copy_state.request_order);
            assert_eq!(unsafe { handle.input_context_count() }, 3);

            unsafe {
                input_free(pane);
                input_free(popup);
                input_free(copy);
            }
            assert_eq!(unsafe { handle.input_context_count() }, 0);
            drop(entered);
        }

        #[test]
        fn partial_sequence_timeout_resets_the_live_parser() {
            let runtime = crate::runtime::build_current_thread().expect("failed to build test runtime");
            let entered = runtime.enter();
            let core = Box::new(CoreState::new());
            let handle = core.handle();
            let context = unsafe { parser(handle) };
            let mut target = Screen::default();
            target
                .write_list
                .push(WriteLine::default());
            unsafe {
                (*context)
                    .writer
                    .screen = &raw mut target;
            }
            let partial = b"\x1b]0;partial";

            unsafe { input_parse(context, partial.as_ptr(), partial.len()) };
            assert_ne!(unsafe { (*context).state }, InputState::Ground);
            assert_eq!(unsafe { handle.deadline_count() }, 1);

            let due = unsafe { handle.pop_due_for_test(Instant::now() + Duration::from_secs(6)) }
                .expect("ground deadline was not due");
            unsafe { input_handle_deadline(handle, due) };

            assert_eq!(unsafe { (*context).state }, InputState::Ground);
            assert_eq!(unsafe { handle.deadline_count() }, 0, "ground timeout remained armed");
            unsafe { input_free(context) };
            drop(entered);
        }

        #[test]
        fn stale_deadline_cannot_reach_a_freed_parser() {
            let runtime = crate::runtime::build_current_thread().expect("failed to build test runtime");
            let entered = runtime.enter();
            let core = Box::new(CoreState::new());
            let handle = core.handle();
            let context = unsafe { parser(handle) };

            unsafe {
                input_arm_deadline(context, DeadlineKind::InputGround, Instant::now());
            }
            let due = unsafe { handle.pop_due_for_test(Instant::now() + Duration::from_secs(1)) }
                .expect("ground deadline was not due");
            unsafe { input_free(context) };

            unsafe { input_handle_deadline(handle, due) };
            assert_eq!(unsafe { handle.input_context_count() }, 0);
            assert_eq!(unsafe { handle.deadline_count() }, 0);
            drop(entered);
        }
    }
}
