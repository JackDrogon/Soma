use crate::app::core::CoreHandle;
use crate::app::log::{fatal, fatalx, log_debug};
pub use crate::app::paste::paste_buffer;
use crate::app::paste::{paste_add, paste_buffer_data, paste_get_top, paste_set};
pub use crate::app::server_client::client;
use crate::app::tmux::{get_timer, global_options, global_w_options};
pub use crate::command::cmd_find::cmd_find_state;
use crate::platform::bytes::{ByteWriter, build_c_string_or_fatal, c_string_bytes, try_build_bytes};
use crate::platform::libc_bindings::strtonum;
use crate::runtime::deadline::{DeadlineDispatchOrder, DeadlineKind, DeadlineOwner, DueDeadline};
pub use crate::terminal::screen_write::ScreenWriter;
use crate::terminal::screen_write::{
    screen_write_carriagereturn, screen_write_cell, screen_write_cursormove, screen_write_deleteline,
    screen_write_insertline, screen_write_linefeed, screen_write_nputs, screen_write_nputs_bytes,
    screen_write_putc, screen_write_setselection, screen_write_strlen,
};
use crate::terminal::style::style_apply;
pub use crate::terminal::tty::tty_ctx;
use crate::terminal::tty::tty_window_offset;
use crate::terminal::tty_acs::tty_acs_get;
use crate::terminal::tty_keys::MouseEvent;
use crate::ui::status::status_message_set;
use std::ffi::{CStr, CString};
use std::time::Duration;
use std::{mem, ptr};
use tokio::time::Instant;

use crate::command::arguments::Args;
pub use crate::command::arguments::args_parse;
use crate::command::arguments::{args_count, args_has, args_string, args_values};
use crate::command::cmd::{CmdFlow, CmdResult, cmd_mouse_at, cmd_mouse_pane};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_append, cmdq_get_callback1};
use crate::config::options::{OptionStore, options_get_number, options_get_string};
use crate::format::draw::format_draw;
pub use crate::format::format_tree;
use crate::format::{
    format_add, format_add_cb, format_create_defaults, format_expand, format_free, format_get_pane,
    format_grid_hyperlink, format_grid_line, format_grid_word, format_single,
};
pub use crate::mux::session::session;

use crate::mux::window::{
    WindowMode, WindowModeDescriptor, window_mode_state, window_pane_reset_mode,
    window_pane_scrollbar_overlay_visible, window_pane_scrollbar_redraw, window_pane_scrollbar_show,
    window_set_active_pane,
};
pub use crate::mux::window::{window_mode_entry, window_pane, winlink};
use crate::terminal::colour::Colour;
use crate::terminal::grid::{
    Cell, CellAttributes, CellFlags, Grid, GridFlags, Line, LineFlags, grid_adjust_lines, grid_default_cell,
    grid_duplicate_lines, grid_get_cell, grid_get_line, grid_in_set, grid_line_length, grid_line_limit,
    grid_line_time, grid_peek_line, grid_trim_history, grid_unwrap_position, grid_wrap_position,
};
use crate::terminal::grid_reader::GridReader;
pub use crate::terminal::input::InputParser;
use crate::terminal::input::{input_free, input_init, input_parse_screen};
pub use crate::terminal::screen::Screen;
use crate::terminal::screen::{
    ModeKeys, Selection, screen_check_selection, screen_free, screen_init, screen_resize, screen_resize_cursor,
    screen_set_default_cursor,
};
use crate::terminal::utf8::{Utf8Char, utf8_copy, utf8_fromcstr, utf8_set, utf8_to_data};

use crate::process::job::{JobCallbacks, job_run, job_write};

use crate::events::events_fire_pane;
use crate::platform::xmalloc::{xcalloc, xmalloc, xrealloc, xreallocarray, xstrdup};

use crate::platform::libc_bindings::{
    free, memcmp, memcpy, memmove, regcomp, regexec, regfree, strcasecmp, strchr, strcmp, strcspn, strlen,
    tolower,
};
pub use crate::platform::libc_bindings::{
    regex_t, regmatch_t, size_t, ssize_t, time_t, u_char, u_int, uint64_t,
};
pub struct window_copy_mode_data {
    pub screen: Screen,
    pub backing: *mut Screen,
    pub backing_written: i32,
    pub ictx: *mut InputParser,
    pub sync_added: u32,
    pub sync_collected: u32,
    pub sync_generation: u32,
    pub viewmode: i32,
    pub oy: u32,
    pub selx: u32,
    pub sely: u32,
    pub endselx: u32,
    pub endsely: u32,
    pub cursordrag: CopyCursorDrag,
    pub modekeys: i32,
    pub lineflag: CopyLineSelection,
    pub rectflag: i32,
    pub scroll_exit: i32,
    pub hide_position: i32,
    pub line_numbers: i32,
    pub selflag: CopySelectionUnit,
    pub recentre_state: CopyRecentreState,
    pub recentre_line: u32,
    pub separators: *const ::core::ffi::c_char,
    pub dx: u32,
    pub dy: u32,
    pub selrx: u32,
    pub selry: u32,
    pub endselrx: u32,
    pub endselry: u32,
    pub cx: u32,
    pub cy: u32,
    pub lastcx: u32,
    pub lastsx: u32,
    pub mx: u32,
    pub my: u32,
    pub showmark: i32,
    pub searchtype: i32,
    pub searchdirection: i32,
    pub searchregex: i32,
    pub searchstr: *mut ::core::ffi::c_char,
    pub searchmark: *mut u8,
    pub searchcount: i32,
    pub searchmore: i32,
    pub searchall: i32,
    pub searchx: i32,
    pub searchy: i32,
    pub searcho: i32,
    pub searchgen: u8,
    pub timeout: i32,
    pub jumptype: i32,
    pub jumpchar: *mut Utf8Char,
    pub drag_deadline_order: Option<DeadlineDispatchOrder>,
    pub refresh_deadline_order: Option<DeadlineDispatchOrder>,
    pub refresh_active: i32,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct CopyRecentreState(pub ::core::ffi::c_uint);
impl CopyRecentreState {
    pub const RECENTRE_TOP: Self = Self(0);
    pub const RECENTRE_MIDDLE: Self = Self(1);
    pub const RECENTRE_BOTTOM: Self = Self(2);
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct CopySelectionUnit(pub ::core::ffi::c_uint);
impl CopySelectionUnit {
    pub const SEL_CHAR: Self = Self(0);
    pub const SEL_WORD: Self = Self(1);
    pub const SEL_LINE: Self = Self(2);
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct CopyLineSelection(pub ::core::ffi::c_uint);
impl CopyLineSelection {
    pub const LINE_SEL_NONE: Self = Self(0);
    pub const LINE_SEL_LEFT_RIGHT: Self = Self(1);
    pub const LINE_SEL_RIGHT_LEFT: Self = Self(2);
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct CopyCursorDrag(pub ::core::ffi::c_uint);
impl CopyCursorDrag {
    pub const CURSORDRAG_NONE: Self = Self(0);
    pub const CURSORDRAG_ENDSEL: Self = Self(1);
    pub const CURSORDRAG_SEL: Self = Self(2);
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct window_copy_cmd_action(pub ::core::ffi::c_uint);
impl window_copy_cmd_action {
    pub const WINDOW_COPY_CMD_NOTHING: Self = Self(0);
    pub const WINDOW_COPY_CMD_MOVE: Self = Self(1);
    pub const WINDOW_COPY_CMD_REDRAW: Self = Self(2);
    pub const WINDOW_COPY_CMD_CANCEL: Self = Self(3);
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum window_copy_cmd_clear {
    Always,
    Never,
    EmacsOnly,
}
impl window_copy_cmd_clear {
    const WINDOW_COPY_CMD_CLEAR_ALWAYS: Self = Self::Always;
    const WINDOW_COPY_CMD_CLEAR_NEVER: Self = Self::Never;
    const WINDOW_COPY_CMD_CLEAR_EMACS_ONLY: Self = Self::EmacsOnly;
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct window_copy_cmd_state {
    pub wme: *mut window_mode_entry,
    pub args: *mut Args,
    pub wargs: *mut Args,
    pub m: *mut MouseEvent,
    pub c: *mut client,
    pub s: *mut session,
    pub wl: *mut winlink,
}
struct CopyCommand {
    name: &'static CStr,
    minargs: u32,
    maxargs: u32,
    args: args_parse,
    readonly: bool,
    clear: window_copy_cmd_clear,
    handler: unsafe fn(&mut window_copy_cmd_state) -> window_copy_cmd_action,
}
#[derive(Copy, Clone)]
#[repr(C)]
struct CopyCellText {
    pub d: *const ::core::ffi::c_char,
    pub dlen: usize,
    pub allocated: i32,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
struct CopyRecentreTarget(pub ::core::ffi::c_uint);
impl CopyRecentreTarget {
    pub const MIDDLE: Self = Self(0);
    pub const TOP: Self = Self(1);
    pub const BOTTOM: Self = Self(2);
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
struct CopySearchOrJump(pub ::core::ffi::c_uint);
impl CopySearchOrJump {
    pub const WINDOW_COPY_OFF: Self = Self(0);
    pub const WINDOW_COPY_SEARCHUP: Self = Self(1);
    pub const WINDOW_COPY_SEARCHDOWN: Self = Self(2);
    pub const WINDOW_COPY_JUMPFORWARD: Self = Self(3);
    pub const WINDOW_COPY_JUMPBACKWARD: Self = Self(4);
    pub const WINDOW_COPY_JUMPTOFORWARD: Self = Self(5);
    pub const WINDOW_COPY_JUMPTOBACKWARD: Self = Self(6);
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
struct CopyRelativePosition(pub ::core::ffi::c_uint);
impl CopyRelativePosition {
    pub const WINDOW_COPY_REL_POS_ABOVE: Self = Self(0);
    pub const WINDOW_COPY_REL_POS_ON_SCREEN: Self = Self(1);
    pub const WINDOW_COPY_REL_POS_BELOW: Self = Self(2);
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct window_copy_line_numbers(pub ::core::ffi::c_uint);
impl window_copy_line_numbers {
    pub const WINDOW_COPY_LINE_NUMBERS_OFF: Self = Self(0);
    pub const WINDOW_COPY_LINE_NUMBERS_DEFAULT: Self = Self(1);
    pub const WINDOW_COPY_LINE_NUMBERS_ABSOLUTE: Self = Self(2);
    pub const WINDOW_COPY_LINE_NUMBERS_RELATIVE: Self = Self(3);
    pub const WINDOW_COPY_LINE_NUMBERS_HYBRID: Self = Self(4);
}
pub use crate::platform::libc_bindings::NULL;
pub use crate::platform::libc_bindings::UCHAR_MAX;
pub use crate::platform::libc_bindings::{INT_MAX, REG_EXTENDED, REG_ICASE, REG_NOTBOL, UINT_MAX};
pub const WHITESPACE: [::core::ffi::c_char; 3] =
    unsafe { mem::transmute::<[u8; 3], [::core::ffi::c_char; 3]>(*b"\t \0") };
pub const MODEKEY_EMACS: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const MODEKEY_VI: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const MOUSE_MASK_BUTTONS: ::core::ffi::c_int = 195 as ::core::ffi::c_int;
pub const MOUSE_WHEEL_UP: ::core::ffi::c_int = 64 as ::core::ffi::c_int;
pub const MOUSE_WHEEL_DOWN: ::core::ffi::c_int = 65 as ::core::ffi::c_int;
pub const CLIENT_READONLY: ::core::ffi::c_int = 0x800 as ::core::ffi::c_int;
pub const JOB_NOWAIT: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub static window_copy_mode: WindowModeDescriptor =
    WindowModeDescriptor::native(c"copy-mode", None, 0, window_copy_init);
pub static window_view_mode: WindowModeDescriptor =
    WindowModeDescriptor::native(c"view-mode", None, 0, window_copy_view_init);

pub(crate) unsafe fn window_copy_input_ctx(wme: *mut window_mode_entry) -> *mut InputParser {
    let mode = (*wme).mode;
    if !ptr::eq(mode, &window_copy_mode) && !ptr::eq(mode, &window_view_mode) {
        return ptr::null_mut();
    }
    let data = window_mode_state::<window_copy_mode_data>(wme);
    (*data).ictx
}

pub const WINDOW_COPY_SEARCH_TIMEOUT: ::core::ffi::c_int = 10000 as ::core::ffi::c_int;
pub const WINDOW_COPY_SEARCH_ALL_TIMEOUT: ::core::ffi::c_int = 200 as ::core::ffi::c_int;
pub const WINDOW_COPY_SEARCH_MAX_LINE: ::core::ffi::c_int = 2000 as ::core::ffi::c_int;
pub const WINDOW_COPY_DRAG_REPEAT_TIME: ::core::ffi::c_int = 50000 as ::core::ffi::c_int;
pub const WINDOW_COPY_REFRESH_INTERVAL: ::core::ffi::c_int = 50000 as ::core::ffi::c_int;
unsafe fn window_copy_deadline_owner(wme: *mut window_mode_entry) -> (CoreHandle, DeadlineOwner) {
    let wp = (*wme).wp;
    let core = (*wp)
        .model
        .expect("copy mode pane has no core owner");
    let pane = (*wp)
        .key
        .expect("copy mode pane has no model key");
    let instance = (*wme)
        .instance
        .expect("copy mode has no instance identity");
    (
        core,
        DeadlineOwner::UiMode {
            pane,
            instance,
        },
    )
}
unsafe fn window_copy_arm_deadline(wme: *mut window_mode_entry, kind: DeadlineKind) {
    let data = window_mode_state::<window_copy_mode_data>(wme);
    let (order, interval) = match kind {
        DeadlineKind::CopyDrag => (
            (*data)
                .drag_deadline_order
                .expect("copy mode has no drag deadline order"),
            WINDOW_COPY_DRAG_REPEAT_TIME,
        ),
        DeadlineKind::CopyRefresh => (
            (*data)
                .refresh_deadline_order
                .expect("copy mode has no refresh deadline order"),
            WINDOW_COPY_REFRESH_INTERVAL,
        ),
        _ => return,
    };
    let (core, owner) = window_copy_deadline_owner(wme);
    if core
        .try_arm(owner, kind, order, Instant::now() + Duration::from_micros(interval as u64))
        .is_err()
    {
        fatalx(c"out of memory".as_ptr());
    }
}
unsafe fn window_copy_handle_drag_deadline(mut wme: *mut window_mode_entry) {
    let mut wp: *mut window_pane = (*wme).wp;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    if (*wp).current_mode() != wme {
        return;
    }
    if (*data).cy == 0 as u_int {
        window_copy_arm_deadline(wme, DeadlineKind::CopyDrag);
        window_copy_cursor_up(wme, 1 as ::core::ffi::c_int);
    } else {
        let data_ref = &*data;
        let screen = &data_ref.screen;
        let screen_grid = &*screen.grid;
        if data_ref.cy == screen_grid.height - 1 {
            window_copy_arm_deadline(wme, DeadlineKind::CopyDrag);
            window_copy_cursor_down(wme, 1 as ::core::ffi::c_int);
        }
    }
}
// The visible copy row is measured from the first unscrolled history line.
#[inline]
fn window_copy_visible_row(history_size: u32, scroll: u32, row: u32) -> u32 {
    // Copy mode never scrolls past its history, and `row` is inside the view.
    history_size - scroll + row
}
unsafe fn window_copy_clone_screen(
    mut src: *mut Screen,
    mut hint: *mut Screen,
    mut cx: *mut u32,
    mut cy: *mut u32,
    mut trim: i32,
) -> *mut Screen {
    let mut dst: *mut Screen = ptr::null_mut();
    let mut gl: *const Line = ptr::null();
    let mut sy: u32 = 0;
    let mut wx: u32 = 0;
    let mut wy: u32 = 0;
    let mut reflow: i32 = 0;
    dst = Box::into_raw(Box::new(Screen::default()));
    let source = &*src;
    let source_grid = &*source.grid;
    let hint_screen = &*hint;
    let hint_grid = &*hint_screen.grid;
    sy = source_grid.history_size + source_grid.height;
    if trim != 0 {
        while sy > source_grid.history_size {
            gl = grid_peek_line(source.grid, sy - 1);
            if gl.is_null() || (*gl).used_cell_count() != 0 as u_int {
                break;
            }
            sy -= 1;
        }
    }
    log_debug(
        b"%s: target screen is %ux%u, source %ux%u\0".as_ptr() as *const ::core::ffi::c_char,
        b"window_copy_clone_screen\0".as_ptr() as *const ::core::ffi::c_char,
        source_grid.width,
        sy,
        hint_grid.width,
        source_grid.history_size + source_grid.height,
    );
    screen_init(dst, source_grid.width, sy, source_grid.history_limit);
    {
        let destination = &mut *dst;
        let destination_grid = &mut *destination.grid;
        destination_grid
            .flags
            .insert(GridFlags::HISTORY);
        grid_duplicate_lines(ptr::from_mut(destination_grid), 0 as u_int, source.grid, 0 as u_int, sy);
        destination_grid.height = sy - source_grid.history_size;
        destination_grid.history_size = source_grid.history_size;
        destination_grid.history_scrolled = source_grid.history_scrolled;
        if destination_grid.height > 0 && source.cursor_y >= destination_grid.height {
            destination.cursor_x = 0 as u_int;
            destination.cursor_y = destination_grid.height - 1;
        } else {
            destination.cursor_x = source.cursor_x;
            destination.cursor_y = source.cursor_y;
        }
        if !cx.is_null() && !cy.is_null() {
            *cx = destination.cursor_x;
            *cy = destination_grid.history_size + destination.cursor_y;
            reflow = (hint_grid.width != destination_grid.width) as ::core::ffi::c_int;
        } else {
            reflow = 0 as ::core::ffi::c_int;
        }
    }
    if reflow != 0 {
        let destination = &mut *dst;
        let destination_grid = &mut *destination.grid;
        grid_wrap_position(ptr::from_mut(destination_grid), *cx, *cy, &raw mut wx, &raw mut wy);
    }
    screen_resize_cursor(dst, hint_grid.width, hint_grid.height, true, false, false);
    if reflow != 0 {
        let destination = &mut *dst;
        grid_unwrap_position(destination.grid, cx, cy, wx, wy);
    }
    return dst;
}
unsafe fn window_copy_sync_snapshot(mut data: *mut window_copy_mode_data, mut src: *mut Grid) {
    (*data).sync_added = (*src).scroll_added;
    (*data).sync_collected = (*src).scroll_collected;
    (*data).sync_generation = (*src).scroll_generation;
}
unsafe fn window_copy_sync_backing(mut wme: *mut window_mode_entry) -> ::core::ffi::c_int {
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut wp: *mut window_pane = (*wme).swp;
    let mut src: *mut Screen = &raw mut (*wp).base;
    let mut dst: *mut Screen = (*data).backing;
    let mut sg: *mut Grid = (*src).grid;
    let mut dg: *mut Grid = (*dst).grid;
    let sy: u32 = (*sg).height;
    let old_hsize: u32 = (*dg).history_size;
    let new_hsize: u32 = (*sg).history_size;
    let added: u32;
    let collected: u32;
    let kept: u32;
    if (*data).viewmode != 0 || (*wme).swp != (*wme).wp {
        return 0 as ::core::ffi::c_int;
    }
    if (*sg).width != (*dg).width
        || (*sg).height != (*dg).height
        || (*sg).scroll_generation != (*data).sync_generation
    {
        return 0 as ::core::ffi::c_int;
    }
    // A long-lived pane can scroll through u32::MAX lines without resetting these counters.
    added = (*sg)
        .scroll_added
        .wrapping_sub((*data).sync_added);
    collected = (*sg)
        .scroll_collected
        .wrapping_sub((*data).sync_collected);
    if added > INT_MAX as u32
        || collected > INT_MAX as u32
        || collected > old_hsize
        || old_hsize + added - collected != new_hsize
    {
        return 0 as ::core::ffi::c_int;
    }
    kept = old_hsize - collected;
    if added == 0 as u_int && collected == 0 as u_int {
        grid_duplicate_lines(dg, (*dg).history_size, sg, (*sg).history_size, sy);
    } else {
        if collected > 0 as u_int {
            // `dg.history_size` is still `old_hsize` here, as the trim needs.
            grid_trim_history(dg, collected);
        }
        if new_hsize + sy != old_hsize + sy - collected {
            grid_adjust_lines(dg, new_hsize + sy);
        }
        (*dg).history_size = new_hsize;
        if added > 0 as u_int {
            grid_duplicate_lines(dg, kept, sg, kept, added);
        }
        grid_duplicate_lines(dg, new_hsize, sg, new_hsize, sy);
    }
    (*dg).history_scrolled = (*sg).history_scrolled;
    if (*dg).height > 0 && (*src).cursor_y >= (*dg).height {
        (*dst).cursor_x = 0 as u_int;
        (*dst).cursor_y = (*dg).height - 1;
    } else {
        (*dst).cursor_x = (*src).cursor_x;
        (*dst).cursor_y = (*src).cursor_y;
    }
    return 1 as ::core::ffi::c_int;
}
unsafe fn window_copy_common_init(mut wme: *mut window_mode_entry) -> *mut window_copy_mode_data {
    let mut wp: *mut window_pane = (*wme).wp;
    let mut data: *mut window_copy_mode_data;
    let mut base: *mut Screen = &raw mut (*wp).base;
    let (core, _) = window_copy_deadline_owner(wme);
    let drag_deadline_order = match core.allocate_deadline_order() {
        Ok(order) => order,
        Err(_) => fatalx(c"out of memory".as_ptr()),
    };
    let refresh_deadline_order = match core.allocate_deadline_order() {
        Ok(order) => order,
        Err(_) => fatalx(c"out of memory".as_ptr()),
    };
    // Zeroed bytes are not a valid screen, so the data stays uninitialised
    // until `screen_init` below writes it.
    data = Box::into_raw(Box::<window_copy_mode_data>::new_zeroed()).cast();
    (*data).drag_deadline_order = Some(drag_deadline_order);
    (*data).refresh_deadline_order = Some(refresh_deadline_order);
    (*data).cursordrag = CopyCursorDrag::CURSORDRAG_NONE;
    (*data).lineflag = CopyLineSelection::LINE_SEL_NONE;
    (*data).selflag = CopySelectionUnit::SEL_CHAR;
    if let Some(search) = (*wp)
        .searchstr
        .as_ref()
    {
        (*data).searchtype = CopySearchOrJump::WINDOW_COPY_SEARCHUP.0 as ::core::ffi::c_int;
        (*data).searchregex = (*wp).searchregex;
        (*data).searchstr = xstrdup(search.as_ptr());
    } else {
        (*data).searchtype = CopySearchOrJump::WINDOW_COPY_OFF.0 as ::core::ffi::c_int;
        (*data).searchregex = 0 as ::core::ffi::c_int;
        (*data).searchstr = ptr::null_mut();
    }
    (*data).searcho = -1 as ::core::ffi::c_int;
    (*data).searchy = (*data).searcho;
    (*data).searchx = (*data).searchy;
    (*data).searchall = 1 as ::core::ffi::c_int;
    (*data).jumptype = CopySearchOrJump::WINDOW_COPY_OFF.0 as ::core::ffi::c_int;
    (*data).jumpchar = ptr::null_mut();
    (*data).line_numbers = 1 as ::core::ffi::c_int;
    let base_screen = &*base;
    let base_grid = &*base_screen.grid;
    screen_init(&raw mut (*data).screen, base_grid.width, base_grid.height, 0 as u_int);
    screen_set_default_cursor(&raw mut (*data).screen, global_w_options);
    let pane = &*wp;
    let window = &*pane.window();
    (*data).modekeys = options_get_number(window.options, b"mode-keys\0".as_ptr() as *const ::core::ffi::c_char)
        as ::core::ffi::c_int;
    (*wme).state = Some(Box::from_raw(data));
    return data;
}
unsafe fn window_copy_init(
    mut wme: *mut window_mode_entry,
    _item: *mut cmdq_item,
    _fs: *const cmd_find_state,
    mut args: *mut Args,
) -> (Box<dyn WindowMode>, *mut Screen) {
    let mut wp: *mut window_pane = (*wme).swp;
    let mut data: *mut window_copy_mode_data = ptr::null_mut();
    let mut base: *mut Screen = &raw mut (*wp).base;
    let mut ctx: ScreenWriter = ScreenWriter::default();
    let mut cx: u32 = 0;
    let mut cy: u32 = 0;
    data = window_copy_common_init(wme);
    (*data).backing = window_copy_clone_screen(
        base,
        &raw mut (*data).screen,
        &raw mut cx,
        &raw mut cy,
        ((*wme).swp != (*wme).wp) as ::core::ffi::c_int,
    );
    window_copy_sync_snapshot(data, (*base).grid);
    (*data).cx = cx;
    let backing_history_size = {
        let backing = &*(*data).backing;
        let backing_grid = &*backing.grid;
        backing_grid.history_size
    };
    if cy < backing_history_size {
        (*data).cy = 0 as u_int;
        (*data).oy = backing_history_size - cy;
    } else {
        (*data).cy = cy - backing_history_size;
        (*data).oy = 0 as u_int;
    }
    (*data).scroll_exit = args_has(args, 'e' as u_char);
    (*data).hide_position = args_has(args, 'H' as u_char);
    if let Some(links) = &(*base).hyperlinks {
        (*data)
            .screen
            .hyperlinks = Some(links.clone());
    }
    let screen_width = {
        let data_ref = &*data;
        let screen = &data_ref.screen;
        let screen_grid = &*screen.grid;
        screen_grid.width
    };
    (*data)
        .screen
        .cursor_x = window_copy_cursor_offset(wme, (*data).cx, screen_width);
    (*data)
        .screen
        .cursor_y = (*data).cy;
    (*data).mx = (*data).cx;
    (*data).my = backing_history_size + (*data).cy - (*data).oy;
    (*data).showmark = 0 as ::core::ffi::c_int;
    ctx = ScreenWriter::start(&raw mut (*data).screen);
    let screen_height = {
        let data_ref = &*data;
        let screen = &data_ref.screen;
        let screen_grid = &*screen.grid;
        screen_grid.height
    };
    for row in 0..screen_height {
        window_copy_write_line(wme, &raw mut ctx, row);
    }
    screen_write_cursormove(
        &raw mut ctx,
        Some(window_copy_cursor_offset(wme, (*data).cx, screen_width)),
        Some((*data).cy),
        false,
    );
    ctx.finish();
    (*data).recentre_state = CopyRecentreState::RECENTRE_MIDDLE;
    (*data).recentre_line = 0 as u_int;
    let screen = &raw mut (*data).screen;
    (
        (*wme)
            .state
            .take()
            .expect("initialized copy mode"),
        screen,
    )
}
unsafe fn window_copy_view_init(
    mut wme: *mut window_mode_entry,
    _item: *mut cmdq_item,
    _fs: *const cmd_find_state,
    _args: *mut Args,
) -> (Box<dyn WindowMode>, *mut Screen) {
    let mut wp: *mut window_pane = (*wme).wp;
    let mut data: *mut window_copy_mode_data = ptr::null_mut();
    let mut base: *mut Screen = &raw mut (*wp).base;
    let base_screen = &*base;
    let base_grid = &*base_screen.grid;
    let sx: u32 = base_grid.width;
    data = window_copy_common_init(wme);
    (*data).viewmode = 1 as ::core::ffi::c_int;
    (*data).line_numbers = 0 as ::core::ffi::c_int;
    (*data).backing = Box::into_raw(Box::new(Screen::default()));
    screen_init((*data).backing, sx, base_grid.height, UINT_MAX);
    (*data).ictx = input_init(
        (*wp)
            .model
            .expect("copy mode pane has no core owner"),
        ptr::null_mut(),
        ptr::null_mut(),
        ptr::null_mut(),
    );
    (*data).mx = (*data).cx;
    let data_ref = &mut *data;
    let backing = &*data_ref.backing;
    let backing_grid = &*backing.grid;
    data_ref.my = backing_grid.history_size + data_ref.cy - data_ref.oy;
    (*data).showmark = 0 as ::core::ffi::c_int;
    let screen = &raw mut (*data).screen;
    (
        (*wme)
            .state
            .take()
            .expect("initialized view mode"),
        screen,
    )
}
impl WindowMode for window_copy_mode_data {
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    unsafe fn free(&mut self, entry: *mut window_mode_entry) {
        let (core, owner) = window_copy_deadline_owner(entry);
        core.remove_deadline_owner(owner);
        free(
            self.searchmark
                .cast(),
        );
        free(
            self.searchstr
                .cast(),
        );
        free(
            self.jumpchar
                .cast(),
        );
        if !self
            .ictx
            .is_null()
        {
            input_free(self.ictx);
        }
        screen_free(self.backing);
        drop(Box::from_raw(self.backing));
        screen_free(&raw mut self.screen);
    }

    unsafe fn resize(&mut self, entry: *mut window_mode_entry, sx: u32, sy: u32) {
        window_copy_resize(entry, sx, sy);
    }

    unsafe fn style_changed(&mut self, entry: *mut window_mode_entry) {
        window_copy_style_changed(entry);
    }

    unsafe fn key_table(&mut self, entry: *mut window_mode_entry) -> Option<&'static CStr> {
        Some(CStr::from_ptr(window_copy_key_table(entry)))
    }

    unsafe fn command(
        &mut self,
        entry: *mut window_mode_entry,
        client: *mut client,
        session: *mut session,
        winlink: *mut winlink,
        args: *mut Args,
        mouse: *mut MouseEvent,
    ) {
        window_copy_command(entry, client, session, winlink, args, mouse);
    }

    fn supports_command(&self) -> bool {
        true
    }

    unsafe fn formats(&mut self, entry: *mut window_mode_entry, tree: *mut format_tree) {
        window_copy_formats(entry, tree);
    }

    unsafe fn screen(&mut self, entry: *mut window_mode_entry) -> Option<*mut Screen> {
        Some(window_copy_get_screen(entry))
    }
}
fn window_copy_init_ctx_cb(_ctx: *mut ScreenWriter, _ttyctx: *mut tty_ctx) {}

/// Appends one line to a view-mode pane's backing screen and redraws what
/// changed.
///
/// `parse` picks how the line is read: as terminal output, where escape
/// sequences act, or as literal text written through the default cell. Either
/// way the whole line is assembled first and ends at its first NUL, which is
/// where both C paths stopped as well.
///
/// # Safety
/// `build` may append through the unsafe [`ByteWriter`] methods, whose pointer
/// requirements the caller has to meet.
pub(crate) unsafe fn window_copy_add(
    mut wp: *mut window_pane,
    mut parse: ::core::ffi::c_int,
    build: impl FnOnce(&mut ByteWriter),
) {
    let mut wme: *mut window_mode_entry = (*wp).current_mode();
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut backing: *mut Screen = (*data).backing;
    let mut backing_ctx: ScreenWriter = ScreenWriter::default();
    let mut ctx: ScreenWriter = ScreenWriter::default();
    let mut gc: Cell = Cell::default();
    let mut old_hsize: u_int = 0;
    let mut old_cy: u_int = 0;
    let backing_screen = &*backing;
    let backing_grid = &*backing_screen.grid;
    old_hsize = backing_grid.history_size;
    backing_ctx = ScreenWriter::start(backing);
    if (*data).backing_written != 0 {
        screen_write_carriagereturn(&raw mut backing_ctx);
        screen_write_linefeed(&raw mut backing_ctx, 0 as ::core::ffi::c_int, Colour::Default);
    } else {
        (*data).backing_written = 1 as ::core::ffi::c_int;
    }
    old_cy = (*backing).cursor_y;

    // Both branches below read the line as the C string `xvasprintf` produced,
    // so it is assembled once and cut once. C's parse branch used plain
    // `vasprintf`, which left its buffer indeterminate when the allocation was
    // refused; a refused line now ends the process the way the literal branch
    // already did.
    let message = try_build_bytes(build).unwrap_or_else(|_| fatal(c"xvasprintf".as_ptr()));
    let message = c_string_bytes(&message);
    if parse != 0 {
        input_parse_screen(
            (*data).ictx,
            backing,
            Some(window_copy_init_ctx_cb),
            data as *mut ::core::ffi::c_void,
            message.as_ptr(),
            message.len(),
        );
    } else {
        memcpy(
            &raw mut gc as *mut ::core::ffi::c_void,
            &raw const grid_default_cell as *const ::core::ffi::c_void,
            size_of::<Cell>(),
        );
        screen_write_nputs_bytes(&raw mut backing_ctx, 0 as ssize_t, &raw mut gc, message);
    }
    backing_ctx.finish();
    // View-mode output can trim history past the old size while the view is open.
    let backing_screen = &*backing;
    let backing_grid = &*backing_screen.grid;
    let new_hsize = backing_grid.history_size;
    (*data).oy = (*data)
        .oy
        .wrapping_add(new_hsize.wrapping_sub(old_hsize));
    ctx = ScreenWriter::start_pane(wp, &raw mut (*data).screen);
    if backing_grid.history_size != 0 {
        window_copy_redraw_lines(wme, 0 as u_int, 1 as u_int);
    }
    // Parsed view-mode output can move the cursor above old_cy with an escape sequence.
    window_copy_redraw_lines(wme, old_cy, ((*backing).cursor_y + 1).wrapping_sub(old_cy));
    ctx.finish();
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_copy_scroll(
    mut wp: *mut window_pane,
    mut sl_mpos: ::core::ffi::c_int,
    mut my: u_int,
    mut tty_oy: u_int,
    mut scroll_exit: ::core::ffi::c_int,
) {
    let mut wme: *mut window_mode_entry = (*wp).current_mode();
    if !wme.is_null() {
        let pane = &*wp;
        let window_pointer = pane.window();
        window_set_active_pane(window_pointer, wp, 0 as ::core::ffi::c_int);
        window_copy_scroll1(wme, wp, sl_mpos, my, tty_oy, scroll_exit);
    }
}
unsafe fn window_copy_scroll1(
    wme: *mut window_mode_entry,
    wp: *mut window_pane,
    sl_mpos: i32,
    my: u32,
    tty_oy: u32,
    scroll_exit: i32,
) {
    let data = window_mode_state::<window_copy_mode_data>(wme);
    let slider_height = (*wp).sb_slider_h;
    let sb_height = (*wp).sy;
    let sb_top = (*wp).yoff as u32;
    let backing = &*(*data).backing;
    let backing_grid = &*backing.grid;
    let sy = backing_grid.height;
    // Terminal mouse rows can exceed the client height; adding the tty view offset can wrap.
    let my_w = my.wrapping_add(tty_oy);
    let new_slider_y = if my_w <= sb_top + sl_mpos as u32 {
        0
    } else if my_w - sl_mpos as u32 > sb_top + sb_height - slider_height {
        (sb_height - slider_height) as i32
    } else {
        (my_w - sb_top - sl_mpos as u32) as i32
    };
    let mut offset = 0;
    let mut size = 0;
    if (*wp)
        .modes
        .is_empty()
        || window_copy_get_current_offset(wp, &raw mut offset, &raw mut size) == 0 as ::core::ffi::c_int
    {
        return;
    }
    let new_offset = (new_slider_y as f32 * ((size + sb_height) as f32 / sb_height as f32)) as u32;
    // Dragging the slider below its current position gives a negative signed scroll delta.
    let delta = offset.wrapping_sub(new_offset) as i32;
    let absolute_y = backing_grid.history_size + (*data).cy - (*data).oy;
    let ox = window_copy_find_length(wme, absolute_y);
    if (*data).cx != ox {
        (*data).lastcx = (*data).cx;
        (*data).lastsx = ox;
    }
    (*data).cx = (*data).lastcx;
    if delta >= 0 {
        let n = delta as u32;
        if n > backing_grid.history_size - (*data).oy {
            (*data).oy = backing_grid.history_size;
            if (*data).cy < n {
                (*data).cy = 0;
            } else {
                (*data).cy -= n;
            }
        } else {
            (*data).oy += n;
        }
    } else {
        let n = -delta as u32;
        if (*data).oy < n {
            (*data).oy = 0;
            // A trimmed copy-mode backing grid can have no visible rows.
            if n >= sy.wrapping_sub((*data).cy) {
                (*data).cy = sy.wrapping_sub(1);
            } else {
                (*data).cy += n;
            }
        } else {
            (*data).oy -= n;
        }
    }
    (*data).cursordrag = CopyCursorDrag::CURSORDRAG_NONE;
    if (*data)
        .screen
        .sel
        .is_none()
        || (*data).rectflag == 0
    {
        let py = window_copy_visible_row(backing_grid.history_size, (*data).oy, (*data).cy);
        let px = window_copy_find_length(wme, py);
        if (*data).cx >= (*data).lastsx && (*data).cx != px || (*data).cx > px {
            window_copy_cursor_end_of_line(wme);
        }
    }
    if scroll_exit != 0
        && (*data).oy == 0 as u_int
        && (*data)
            .screen
            .sel
            .is_none()
    {
        window_pane_reset_mode(wp);
        return;
    }
    if !(*data)
        .searchmark
        .is_null()
        && (*data).timeout == 0
    {
        window_copy_search_marks(wme, ptr::null_mut(), (*data).searchregex, 1 as ::core::ffi::c_int);
    }
    window_copy_update_selection_view(wme, 1 as ::core::ffi::c_int, 0 as ::core::ffi::c_int);
    window_pane_scrollbar_show(wp, 1 as ::core::ffi::c_int);
    window_copy_redraw_screen(wme);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_copy_pageup(mut wp: *mut window_pane, mut half_page: ::core::ffi::c_int) {
    window_copy_pageup1((*wp).current_mode(), half_page);
}
unsafe fn window_copy_pageup1(wme: *mut window_mode_entry, half_page: i32) {
    let data = window_mode_state::<window_copy_mode_data>(wme);
    let screen = &(*data).screen;
    let screen_grid = &*screen.grid;
    let backing = &*(*data).backing;
    let backing_grid = &*backing.grid;
    let screen_height = screen_grid.height;
    let current_row = window_copy_visible_row(backing_grid.history_size, (*data).oy, (*data).cy);
    let ox = window_copy_find_length(wme, current_row);
    if (*data).cx != ox {
        (*data).lastcx = (*data).cx;
        (*data).lastsx = ox;
    }
    (*data).cx = (*data).lastcx;
    let n = if screen_height <= 2 {
        1
    } else if half_page != 0 {
        screen_height / 2
    } else {
        screen_height - 2
    };
    if n > backing_grid.history_size - (*data).oy {
        (*data).oy = backing_grid.history_size;
        if (*data).cy < n {
            (*data).cy = 0;
        } else {
            (*data).cy -= n;
        }
    } else {
        (*data).oy += n;
    }
    if (*data)
        .screen
        .sel
        .is_none()
        || (*data).rectflag == 0
    {
        let py = backing_grid.history_size + (*data).cy - (*data).oy;
        let px = window_copy_find_length(wme, py);
        if (*data).cx >= (*data).lastsx && (*data).cx != px || (*data).cx > px {
            window_copy_cursor_end_of_line(wme);
        }
    }
    if !(*data)
        .searchmark
        .is_null()
        && (*data).timeout == 0
    {
        window_copy_search_marks(wme, ptr::null_mut(), (*data).searchregex, 1 as ::core::ffi::c_int);
    }
    window_copy_update_selection(wme, 1 as ::core::ffi::c_int, 0 as ::core::ffi::c_int);
    window_pane_scrollbar_show((*wme).wp, 1 as ::core::ffi::c_int);
    window_copy_redraw_screen(wme);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_copy_pagedown(
    mut wp: *mut window_pane,
    mut half_page: ::core::ffi::c_int,
    mut scroll_exit: ::core::ffi::c_int,
) {
    if window_copy_pagedown1((*wp).current_mode(), half_page, scroll_exit) != 0 {
        window_pane_reset_mode(wp);
        return;
    }
}
unsafe fn window_copy_pagedown1(wme: *mut window_mode_entry, half_page: i32, scroll_exit: i32) -> i32 {
    let data = window_mode_state::<window_copy_mode_data>(wme);
    let screen = &(*data).screen;
    let screen_grid = &*screen.grid;
    let backing = &*(*data).backing;
    let backing_grid = &*backing.grid;
    let screen_height = screen_grid.height;
    let current_row = backing_grid.history_size + (*data).cy - (*data).oy;
    let ox = window_copy_find_length(wme, current_row);
    if (*data).cx != ox {
        (*data).lastcx = (*data).cx;
        (*data).lastsx = ox;
    }
    (*data).cx = (*data).lastcx;
    let n = if screen_height <= 2 {
        1
    } else if half_page != 0 {
        screen_height / 2
    } else {
        screen_height - 2
    };
    if (*data).oy < n {
        (*data).oy = 0;
        if (*data).cy + n >= backing_grid.height {
            // Copy-mode -s can trim every blank visible line from the backing grid.
            (*data).cy = backing_grid
                .height
                .wrapping_sub(1);
        } else {
            (*data).cy += n;
        }
    } else {
        (*data).oy -= n;
    }
    if (*data)
        .screen
        .sel
        .is_none()
        || (*data).rectflag == 0
    {
        let py = backing_grid.history_size + (*data).cy - (*data).oy;
        let px = window_copy_find_length(wme, py);
        if (*data).cx >= (*data).lastsx && (*data).cx != px || (*data).cx > px {
            window_copy_cursor_end_of_line(wme);
        }
    }
    if scroll_exit != 0
        && (*data).oy == 0 as u_int
        && (*data)
            .screen
            .sel
            .is_none()
    {
        return 1 as ::core::ffi::c_int;
    }
    if !(*data)
        .searchmark
        .is_null()
        && (*data).timeout == 0
    {
        window_copy_search_marks(wme, ptr::null_mut(), (*data).searchregex, 1 as ::core::ffi::c_int);
    }
    window_copy_update_selection(wme, 1 as ::core::ffi::c_int, 0 as ::core::ffi::c_int);
    window_pane_scrollbar_show((*wme).wp, 1 as ::core::ffi::c_int);
    window_copy_redraw_screen(wme);
    return 0 as ::core::ffi::c_int;
}
unsafe fn window_copy_previous_paragraph(mut wme: *mut window_mode_entry) {
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut oy: u_int = 0;
    let backing = &*(*data).backing;
    let backing_grid = &*backing.grid;
    oy = backing_grid.history_size + (*data).cy - (*data).oy;
    while oy > 0 as u_int && window_copy_find_length(wme, oy) == 0 as u_int {
        oy -= 1;
    }
    while oy > 0 as u_int && window_copy_find_length(wme, oy) > 0 as u_int {
        oy -= 1;
    }
    window_copy_scroll_to(wme, 0 as u_int, oy, 0 as ::core::ffi::c_int);
}
unsafe fn window_copy_next_paragraph(mut wme: *mut window_mode_entry) {
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut s: *mut Screen = &raw mut (*data).screen;
    let mut maxy: u_int = 0;
    let mut ox: u_int = 0;
    let mut oy: u_int = 0;
    let backing = &*(*data).backing;
    let backing_grid = &*backing.grid;
    let screen = &*s;
    let screen_grid = &*screen.grid;
    oy = backing_grid.history_size + (*data).cy - (*data).oy;
    maxy = backing_grid.history_size + screen_grid.height - 1;
    while oy < maxy && window_copy_find_length(wme, oy) == 0 as u_int {
        oy += 1;
    }
    while oy < maxy && window_copy_find_length(wme, oy) > 0 as u_int {
        oy += 1;
    }
    ox = window_copy_find_length(wme, oy);
    window_copy_scroll_to(wme, ox, oy, 0 as ::core::ffi::c_int);
}
/// The word at coordinates the pane's own view names: copy mode reads the
/// scrolled-back text, so the offset it is scrolled by is taken off here.
pub unsafe fn window_copy_get_word(wp: *mut window_pane, x: u_int, y: u_int) -> Option<CString> {
    let mut wme: *mut window_mode_entry = (*wp).current_mode();
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let backing = &*(*data).backing;
    let gd: *mut Grid = backing.grid;
    return format_grid_word(gd, x, (*gd).history_size - (*data).oy + y);
}
/// The line at a coordinate the pane's own view names; see
/// [`window_copy_get_word`] for the offset.
pub unsafe fn window_copy_get_line(wp: *mut window_pane, y: u_int) -> Option<CString> {
    let mut wme: *mut window_mode_entry = (*wp).current_mode();
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let backing = &*(*data).backing;
    let gd: *mut Grid = backing.grid;
    return format_grid_line(gd, (*gd).history_size - (*data).oy + y);
}
/// The hyperlink at coordinates the pane's own view names. This one reads the
/// mode's own screen, which is not scrolled back, so no offset applies.
pub unsafe fn window_copy_get_hyperlink(wp: *mut window_pane, x: u_int, y: u_int) -> Option<CString> {
    let mut wme: *mut window_mode_entry = (*wp).current_mode();
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut gd: *mut Grid = (*data)
        .screen
        .grid;
    return format_grid_hyperlink(gd, x, (*gd).history_size + y, (*wp).screen);
}
/// Adopts a value [`window_copy_match_at_cursor`] allocated.
///
/// That producer still returns a C allocation, so the bytes are copied into the
/// value the format tree keeps and the C block released here; nothing takes
/// ownership of the foreign pointer.
unsafe fn adopted_copy_value(produced: *mut ::core::ffi::c_char) -> Option<CString> {
    if produced.is_null() {
        return None;
    }
    let copied = build_c_string_or_fatal(|message| message.c_str(produced));
    free(produced as *mut ::core::ffi::c_void);
    Some(copied)
}

unsafe fn window_copy_cursor_hyperlink_cb(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = format_get_pane(ft);
    let mut wme: *mut window_mode_entry = (*wp).current_mode();
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut gd: *mut Grid = (*data)
        .screen
        .grid;
    return format_grid_hyperlink(gd, (*data).cx, (*gd).history_size + (*data).cy, &raw mut (*data).screen);
}
unsafe fn window_copy_cursor_word_cb(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = format_get_pane(ft);
    let mut wme: *mut window_mode_entry = (*wp).current_mode();
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    return window_copy_get_word(wp, (*data).cx, (*data).cy);
}
unsafe fn window_copy_cursor_line_cb(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = format_get_pane(ft);
    let mut wme: *mut window_mode_entry = (*wp).current_mode();
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    return window_copy_get_line(wp, (*data).cy);
}
unsafe fn window_copy_search_match_cb(mut ft: *mut format_tree) -> Option<CString> {
    let mut wp: *mut window_pane = format_get_pane(ft);
    let mut wme: *mut window_mode_entry = (*wp).current_mode();
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    return adopted_copy_value(window_copy_match_at_cursor(data));
}
unsafe fn window_copy_formats(mut wme: *mut window_mode_entry, mut ft: *mut format_tree) {
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let backing = &*(*data).backing;
    let backing_grid = &*backing.grid;
    let mut hsize: u_int = backing_grid.history_size;
    let mut position: u_int = 0;
    let mut limit: u_int = 0;
    let mut gl: *mut Line = ptr::null_mut();
    let mut t: time_t = 0;
    gl = grid_get_line(backing.grid, hsize - (*data).oy);
    t = grid_line_time(gl);
    format_add(ft, b"top_line_time\0".as_ptr() as *const ::core::ffi::c_char, |message| {
        write!(message, "{}", t as ::core::ffi::c_ulonglong)
    });
    format_add(ft, b"scroll_position\0".as_ptr() as *const ::core::ffi::c_char, |message| {
        write!(message, "{}", (*data).oy as ::core::ffi::c_int)
    });
    if window_copy_line_number_is_absolute(wme) != 0 {
        position = hsize - (*data).oy + 1;
        limit = hsize + backing_grid.height;
    } else {
        position = (*data).oy;
        limit = hsize;
    }
    format_add(ft, b"copy_position\0".as_ptr() as *const ::core::ffi::c_char, |message| {
        write!(message, "{position}")
    });
    format_add(ft, b"copy_position_limit\0".as_ptr() as *const ::core::ffi::c_char, |message| {
        write!(message, "{limit}")
    });
    format_add(ft, b"copy_line_numbers\0".as_ptr() as *const ::core::ffi::c_char, |message| {
        write!(message, "{}", window_copy_line_numbers_active(wme))
    });
    format_add(ft, b"refresh_active\0".as_ptr() as *const ::core::ffi::c_char, |message| {
        write!(message, "{}", (*data).refresh_active)
    });
    format_add(ft, b"rectangle_toggle\0".as_ptr() as *const ::core::ffi::c_char, |message| {
        write!(message, "{}", (*data).rectflag)
    });
    format_add(ft, b"copy_cursor_x\0".as_ptr() as *const ::core::ffi::c_char, |message| {
        write!(message, "{}", (*data).cx as ::core::ffi::c_int)
    });
    format_add(ft, b"copy_cursor_y\0".as_ptr() as *const ::core::ffi::c_char, |message| {
        write!(message, "{}", (*data).cy as ::core::ffi::c_int)
    });
    if (*data)
        .screen
        .sel
        .is_some()
    {
        format_add(ft, b"selection_start_x\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            write!(message, "{}", (*data).selx as ::core::ffi::c_int)
        });
        format_add(ft, b"selection_start_y\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            write!(message, "{}", (*data).sely as ::core::ffi::c_int)
        });
        format_add(ft, b"selection_end_x\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            write!(message, "{}", (*data).endselx as ::core::ffi::c_int)
        });
        format_add(ft, b"selection_end_y\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            write!(message, "{}", (*data).endsely as ::core::ffi::c_int)
        });
        if (*data)
            .cursordrag
            .0
            != CopyCursorDrag::CURSORDRAG_NONE.0
        {
            format_add(ft, b"selection_active\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                message.bytes(b"1")
            });
        } else {
            format_add(ft, b"selection_active\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                message.bytes(b"0")
            });
        }
        if (*data).endselx != (*data).selx || (*data).endsely != (*data).sely {
            format_add(ft, b"selection_present\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                message.bytes(b"1")
            });
        } else {
            format_add(ft, b"selection_present\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                message.bytes(b"0")
            });
        }
    } else {
        format_add(ft, b"selection_active\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            message.bytes(b"0")
        });
        format_add(ft, b"selection_present\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            message.bytes(b"0")
        });
    }
    match (*data).selflag {
        CopySelectionUnit::SEL_CHAR => {
            format_add(ft, b"selection_mode\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                message.bytes(b"char")
            });
        }
        CopySelectionUnit::SEL_WORD => {
            format_add(ft, b"selection_mode\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                message.bytes(b"word")
            });
        }
        CopySelectionUnit::SEL_LINE => {
            format_add(ft, b"selection_mode\0".as_ptr() as *const ::core::ffi::c_char, |message| {
                message.bytes(b"line")
            });
        }
        _ => {}
    }
    format_add(ft, b"search_present\0".as_ptr() as *const ::core::ffi::c_char, |message| {
        write!(
            message,
            "{}",
            !(*data)
                .searchmark
                .is_null() as ::core::ffi::c_int
        )
    });
    format_add(ft, b"search_timed_out\0".as_ptr() as *const ::core::ffi::c_char, |message| {
        write!(message, "{}", (*data).timeout)
    });
    if (*data).searchcount != -1 as ::core::ffi::c_int {
        format_add(ft, b"search_count\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            write!(message, "{}", (*data).searchcount)
        });
        format_add(ft, b"search_count_partial\0".as_ptr() as *const ::core::ffi::c_char, |message| {
            write!(message, "{}", (*data).searchmore)
        });
    }
    format_add_cb(ft, c"search_match".as_ptr(), window_copy_search_match_cb);
    format_add_cb(ft, c"copy_cursor_word".as_ptr(), window_copy_cursor_word_cb);
    format_add_cb(ft, c"copy_cursor_line".as_ptr(), window_copy_cursor_line_cb);
    format_add_cb(ft, c"copy_cursor_hyperlink".as_ptr(), window_copy_cursor_hyperlink_cb);
}
unsafe fn window_copy_get_screen(mut wme: *mut window_mode_entry) -> *mut Screen {
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    return (*data).backing;
}
unsafe fn window_copy_size_changed(mut wme: *mut window_mode_entry) {
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut s: *mut Screen = &raw mut (*data).screen;
    let mut ctx: ScreenWriter = ScreenWriter::default();
    let mut search: ::core::ffi::c_int = !(*data)
        .searchmark
        .is_null() as ::core::ffi::c_int;
    window_copy_clear_selection(wme);
    window_copy_clear_marks(wme);
    ctx = ScreenWriter::start(s);
    let screen = &*s;
    let screen_grid = &*screen.grid;
    window_copy_write_lines(wme, &raw mut ctx, 0 as u_int, screen_grid.height);
    ctx.finish();
    if search != 0 && (*data).timeout == 0 {
        window_copy_search_marks(wme, ptr::null_mut(), (*data).searchregex, 0 as ::core::ffi::c_int);
    }
    (*data).searchx = (*data).cx as ::core::ffi::c_int;
    (*data).searchy = (*data).cy as ::core::ffi::c_int;
    (*data).searcho = (*data).oy as ::core::ffi::c_int;
}
unsafe fn window_copy_resize(mut wme: *mut window_mode_entry, mut sx: u_int, mut sy: u_int) {
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut s: *mut Screen = &raw mut (*data).screen;
    let backing = &*(*data).backing;
    let mut gd: *mut Grid = backing.grid;
    let mut cx: u32 = 0;
    let mut cy: u32 = 0;
    let mut wx: u32 = 0;
    let mut wy: u32 = 0;
    let reflow: bool;
    screen_resize(s, sx, sy, false);
    cx = (*data).cx;
    let absolute_row = (*gd).history_size + (*data).cy;
    if (*data).oy > absolute_row {
        (*data).oy = absolute_row;
    }
    cy = absolute_row - (*data).oy;
    reflow = (*gd).width != sx;
    if reflow {
        grid_wrap_position(gd, cx, cy, &raw mut wx, &raw mut wy);
    }
    screen_resize_cursor((*data).backing, sx, sy, true, false, false);
    if reflow {
        grid_unwrap_position(gd, &raw mut cx, &raw mut cy, wx, wy);
    }
    (*data).cx = cx;
    if cy < (*gd).history_size {
        (*data).cy = 0 as u_int;
        (*data).oy = (*gd).history_size - cy;
    } else {
        (*data).cy = cy - (*gd).history_size;
        (*data).oy = 0 as u_int;
    }
    window_copy_size_changed(wme);
    window_copy_redraw_screen(wme);
}
unsafe fn window_copy_key_table(mut wme: *mut window_mode_entry) -> *const ::core::ffi::c_char {
    let mut wp: *mut window_pane = (*wme).wp;
    let pane = &*wp;
    let window = &*pane.window();
    if options_get_number(window.options, b"mode-keys\0".as_ptr() as *const ::core::ffi::c_char)
        == MODEKEY_VI as ::core::ffi::c_longlong
    {
        return b"copy-mode-vi\0".as_ptr() as *const ::core::ffi::c_char;
    }
    return b"copy-mode\0".as_ptr() as *const ::core::ffi::c_char;
}
unsafe fn window_copy_expand_search_string(mut cs: *mut window_copy_cmd_state) -> ::core::ffi::c_int {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut ss: *const ::core::ffi::c_char = args_string((*cs).wargs, 0 as u_int);
    let mut expanded: *mut ::core::ffi::c_char = ptr::null_mut();
    if ss.is_null() || *ss as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
        return 0 as ::core::ffi::c_int;
    }
    if args_has((*cs).args, 'F' as u_char) != 0 {
        let entry = &*wme;
        let pane = &*entry.wp;
        expanded = format_single(
            pane.model
                .expect("copy mode pane has no core owner"),
            ptr::null_mut(),
            ss,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            entry.wp,
        );
        if *expanded as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
            free(expanded as *mut ::core::ffi::c_void);
            return 0 as ::core::ffi::c_int;
        }
        free((*data).searchstr as *mut ::core::ffi::c_void);
        (*data).searchstr = expanded;
    } else {
        free((*data).searchstr as *mut ::core::ffi::c_void);
        (*data).searchstr = xstrdup(ss);
    }
    return 1 as ::core::ffi::c_int;
}
unsafe fn window_copy_cmd_append_selection(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut s: *mut session = (*cs).s;
    if !s.is_null() {
        window_copy_append_selection(wme);
    }
    window_copy_clear_selection(wme);
    return window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW;
}
unsafe fn window_copy_cmd_append_selection_and_cancel(
    mut cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut s: *mut session = (*cs).s;
    if !s.is_null() {
        window_copy_append_selection(wme);
    }
    window_copy_clear_selection(wme);
    return window_copy_cmd_action::WINDOW_COPY_CMD_CANCEL;
}
unsafe fn window_copy_cmd_back_to_indentation(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    window_copy_cursor_back_to_indentation(wme);
    return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_begin_selection(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut c: *mut client = (*cs).c;
    let mut m: *mut MouseEvent = (*cs).m;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    if !m.is_null() {
        window_copy_start_drag(c, m);
        return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
    }
    (*data).lineflag = CopyLineSelection::LINE_SEL_NONE;
    (*data).selflag = CopySelectionUnit::SEL_CHAR;
    window_copy_start_selection(wme);
    return window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW;
}
unsafe fn window_copy_cmd_stop_selection(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    (*data).cursordrag = CopyCursorDrag::CURSORDRAG_NONE;
    (*data).lineflag = CopyLineSelection::LINE_SEL_NONE;
    (*data).selflag = CopySelectionUnit::SEL_CHAR;
    return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_bottom_line(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    (*data).cx = 0 as u_int;
    let data_ref = &*data;
    let screen = &data_ref.screen;
    let screen_grid = &*screen.grid;
    (*data).cy = screen_grid.height - 1;
    window_copy_update_selection(wme, 1 as ::core::ffi::c_int, 0 as ::core::ffi::c_int);
    return window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW;
}
unsafe fn window_copy_cmd_cancel(_cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    return window_copy_cmd_action::WINDOW_COPY_CMD_CANCEL;
}
unsafe fn window_copy_cmd_clear_selection(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    window_copy_clear_selection(wme);
    return window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW;
}
unsafe fn window_copy_do_copy_end_of_line(
    mut cs: *mut window_copy_cmd_state,
    mut pipe: ::core::ffi::c_int,
    mut cancel: ::core::ffi::c_int,
) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut c: *mut client = (*cs).c;
    let mut s: *mut session = (*cs).s;
    let mut wl: *mut winlink = (*cs).wl;
    let mut wp: *mut window_pane = (*wme).wp;
    let mut count: u_int = args_count((*cs).wargs);
    let mut np: u_int = (*wme).prefix;
    let mut ocx: u_int = 0;
    let mut ocy: u_int = 0;
    let mut ooy: u_int = 0;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut prefix: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut command: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut arg0: *const ::core::ffi::c_char = args_string((*cs).wargs, 0 as u_int);
    let mut arg1: *const ::core::ffi::c_char = args_string((*cs).wargs, 1 as u_int);
    let mut set_paste: ::core::ffi::c_int = (args_has((*cs).wargs, 'P' as u_char) == 0) as ::core::ffi::c_int;
    let mut set_clip: ::core::ffi::c_int = (args_has((*cs).wargs, 'C' as u_char) == 0) as ::core::ffi::c_int;
    if pipe != 0 {
        if count == 2 as u_int {
            prefix = format_single(
                (*wp)
                    .model
                    .expect("copy mode pane has no core owner"),
                ptr::null_mut(),
                arg1,
                c,
                s,
                wl,
                wp,
            );
        }
        if !s.is_null() && count > 0 as u_int && *arg0 as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
            command = format_single(
                (*wp)
                    .model
                    .expect("copy mode pane has no core owner"),
                ptr::null_mut(),
                arg0,
                c,
                s,
                wl,
                wp,
            );
        }
    } else if count == 1 as u_int {
        prefix = format_single(
            (*wp)
                .model
                .expect("copy mode pane has no core owner"),
            ptr::null_mut(),
            arg0,
            c,
            s,
            wl,
            wp,
        );
    }
    ocx = (*data).cx;
    ocy = (*data).cy;
    ooy = (*data).oy;
    window_copy_start_selection(wme);
    while np > 1 as u_int {
        window_copy_cursor_down(wme, 0 as ::core::ffi::c_int);
        np -= 1;
    }
    window_copy_cursor_end_of_line(wme);
    if !s.is_null() {
        if pipe != 0 {
            window_copy_copy_pipe(wme, s, prefix, command, set_paste, set_clip);
        } else {
            window_copy_copy_selection(wme, prefix, set_paste, set_clip);
        }
        if cancel != 0 {
            free(prefix as *mut ::core::ffi::c_void);
            free(command as *mut ::core::ffi::c_void);
            return window_copy_cmd_action::WINDOW_COPY_CMD_CANCEL;
        }
    }
    window_copy_clear_selection(wme);
    (*data).cx = ocx;
    (*data).cy = ocy;
    (*data).oy = ooy;
    free(prefix as *mut ::core::ffi::c_void);
    free(command as *mut ::core::ffi::c_void);
    return window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW;
}
unsafe fn window_copy_cmd_copy_end_of_line(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    return window_copy_do_copy_end_of_line(cs, 0 as ::core::ffi::c_int, 0 as ::core::ffi::c_int);
}
unsafe fn window_copy_cmd_copy_end_of_line_and_cancel(
    mut cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    return window_copy_do_copy_end_of_line(cs, 0 as ::core::ffi::c_int, 1 as ::core::ffi::c_int);
}
unsafe fn window_copy_cmd_copy_pipe_end_of_line(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    return window_copy_do_copy_end_of_line(cs, 1 as ::core::ffi::c_int, 0 as ::core::ffi::c_int);
}
unsafe fn window_copy_cmd_copy_pipe_end_of_line_and_cancel(
    mut cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    return window_copy_do_copy_end_of_line(cs, 1 as ::core::ffi::c_int, 1 as ::core::ffi::c_int);
}
unsafe fn window_copy_do_copy_line(
    mut cs: *mut window_copy_cmd_state,
    mut pipe: ::core::ffi::c_int,
    mut cancel: ::core::ffi::c_int,
) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut c: *mut client = (*cs).c;
    let mut s: *mut session = (*cs).s;
    let mut wl: *mut winlink = (*cs).wl;
    let mut wp: *mut window_pane = (*wme).wp;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut count: u_int = args_count((*cs).wargs);
    let mut np: u_int = (*wme).prefix;
    let mut ocx: u_int = 0;
    let mut ocy: u_int = 0;
    let mut ooy: u_int = 0;
    let mut prefix: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut command: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut arg0: *const ::core::ffi::c_char = args_string((*cs).wargs, 0 as u_int);
    let mut arg1: *const ::core::ffi::c_char = args_string((*cs).wargs, 1 as u_int);
    let mut set_paste: ::core::ffi::c_int = (args_has((*cs).wargs, 'P' as u_char) == 0) as ::core::ffi::c_int;
    let mut set_clip: ::core::ffi::c_int = (args_has((*cs).wargs, 'C' as u_char) == 0) as ::core::ffi::c_int;
    if pipe != 0 {
        if count == 2 as u_int {
            prefix = format_single(
                (*wp)
                    .model
                    .expect("copy mode pane has no core owner"),
                ptr::null_mut(),
                arg1,
                c,
                s,
                wl,
                wp,
            );
        }
        if !s.is_null() && count > 0 as u_int && *arg0 as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
            command = format_single(
                (*wp)
                    .model
                    .expect("copy mode pane has no core owner"),
                ptr::null_mut(),
                arg0,
                c,
                s,
                wl,
                wp,
            );
        }
    } else if count == 1 as u_int {
        prefix = format_single(
            (*wp)
                .model
                .expect("copy mode pane has no core owner"),
            ptr::null_mut(),
            arg0,
            c,
            s,
            wl,
            wp,
        );
    }
    ocx = (*data).cx;
    ocy = (*data).cy;
    ooy = (*data).oy;
    (*data).selflag = CopySelectionUnit::SEL_CHAR;
    window_copy_cursor_start_of_line(wme);
    window_copy_start_selection(wme);
    while np > 1 as u_int {
        window_copy_cursor_down(wme, 0 as ::core::ffi::c_int);
        np -= 1;
    }
    window_copy_cursor_end_of_line(wme);
    if !s.is_null() {
        if pipe != 0 {
            window_copy_copy_pipe(wme, s, prefix, command, set_paste, set_clip);
        } else {
            window_copy_copy_selection(wme, prefix, set_paste, set_clip);
        }
        if cancel != 0 {
            free(prefix as *mut ::core::ffi::c_void);
            free(command as *mut ::core::ffi::c_void);
            return window_copy_cmd_action::WINDOW_COPY_CMD_CANCEL;
        }
    }
    window_copy_clear_selection(wme);
    (*data).cx = ocx;
    (*data).cy = ocy;
    (*data).oy = ooy;
    free(prefix as *mut ::core::ffi::c_void);
    free(command as *mut ::core::ffi::c_void);
    return window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW;
}
unsafe fn window_copy_cmd_copy_line(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    return window_copy_do_copy_line(cs, 0 as ::core::ffi::c_int, 0 as ::core::ffi::c_int);
}
unsafe fn window_copy_cmd_copy_line_and_cancel(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    return window_copy_do_copy_line(cs, 0 as ::core::ffi::c_int, 1 as ::core::ffi::c_int);
}
unsafe fn window_copy_cmd_copy_pipe_line(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    return window_copy_do_copy_line(cs, 1 as ::core::ffi::c_int, 0 as ::core::ffi::c_int);
}
unsafe fn window_copy_cmd_copy_pipe_line_and_cancel(
    mut cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    return window_copy_do_copy_line(cs, 1 as ::core::ffi::c_int, 1 as ::core::ffi::c_int);
}
unsafe fn window_copy_cmd_copy_selection_no_clear(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut c: *mut client = (*cs).c;
    let mut s: *mut session = (*cs).s;
    let mut wl: *mut winlink = (*cs).wl;
    let mut wp: *mut window_pane = (*wme).wp;
    let mut prefix: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut arg0: *const ::core::ffi::c_char = args_string((*cs).wargs, 0 as u_int);
    let mut set_paste: ::core::ffi::c_int = (args_has((*cs).wargs, 'P' as u_char) == 0) as ::core::ffi::c_int;
    let mut set_clip: ::core::ffi::c_int = (args_has((*cs).wargs, 'C' as u_char) == 0) as ::core::ffi::c_int;
    if !arg0.is_null() {
        prefix = format_single(
            (*wp)
                .model
                .expect("copy mode pane has no core owner"),
            ptr::null_mut(),
            arg0,
            c,
            s,
            wl,
            wp,
        );
    }
    if !s.is_null() {
        window_copy_copy_selection(wme, prefix, set_paste, set_clip);
    }
    free(prefix as *mut ::core::ffi::c_void);
    return window_copy_cmd_action::WINDOW_COPY_CMD_NOTHING;
}
unsafe fn window_copy_cmd_copy_selection(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    window_copy_cmd_copy_selection_no_clear(cs);
    window_copy_clear_selection(wme);
    return window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW;
}
unsafe fn window_copy_cmd_copy_selection_and_cancel(
    mut cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    window_copy_cmd_copy_selection_no_clear(cs);
    window_copy_clear_selection(wme);
    return window_copy_cmd_action::WINDOW_COPY_CMD_CANCEL;
}
unsafe fn window_copy_cmd_cursor_down(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut np: u_int = (*wme).prefix;
    while np != 0 as u_int {
        window_copy_cursor_down(wme, 0 as ::core::ffi::c_int);
        np -= 1;
    }
    return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_cursor_down_and_cancel(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut np: u_int = (*wme).prefix;
    let mut cy: u_int = 0;
    cy = (*data).cy;
    while np != 0 as u_int {
        window_copy_cursor_down(wme, 0 as ::core::ffi::c_int);
        np -= 1;
    }
    if cy == (*data).cy && (*data).oy == 0 as u_int {
        return window_copy_cmd_action::WINDOW_COPY_CMD_CANCEL;
    }
    return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_cursor_left(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut np: u_int = (*wme).prefix;
    while np != 0 as u_int {
        window_copy_cursor_left(wme);
        np -= 1;
    }
    return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_cursor_right(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut np: u_int = (*wme).prefix;
    while np != 0 as u_int {
        window_copy_cursor_right(
            wme,
            ((*data)
                .screen
                .sel
                .is_some()
                && (*data).rectflag != 0) as ::core::ffi::c_int,
        );
        np -= 1;
    }
    return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_scroll_to(
    mut cs: *mut window_copy_cmd_state,
    mut to: u_int,
) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut oy: u_int = 0;
    let mut delta: u_int = 0;
    let mut scroll_up: ::core::ffi::c_int = 0;
    scroll_up = (*data).cy as i32 - to as i32;
    delta = scroll_up.unsigned_abs();
    let backing = &*(*data).backing;
    let backing_grid = &*backing.grid;
    oy = backing_grid.history_size - (*data).oy;
    if scroll_up > 0 as ::core::ffi::c_int && (*data).oy >= delta {
        window_copy_scroll_up(wme, delta);
        (*data).cy -= delta;
    } else if scroll_up < 0 as ::core::ffi::c_int && oy >= delta {
        window_copy_scroll_down(wme, delta);
        (*data).cy += delta;
    }
    window_copy_update_selection_view(wme, 0 as ::core::ffi::c_int, 0 as ::core::ffi::c_int);
    return window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW;
}
unsafe fn window_copy_cmd_scroll_bottom(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>((*cs).wme);
    let mut bottom: u_int = 0;
    let data_ref = &*data;
    let screen = &data_ref.screen;
    let screen_grid = &*screen.grid;
    bottom = screen_grid.height - 1;
    return window_copy_cmd_scroll_to(cs, bottom);
}
unsafe fn window_copy_cmd_scroll_middle(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>((*cs).wme);
    let mut mid_value: u_int = 0;
    let data_ref = &*data;
    let screen = &data_ref.screen;
    let screen_grid = &*screen.grid;
    mid_value = (screen_grid.height - 1) / 2;
    return window_copy_cmd_scroll_to(cs, mid_value);
}
unsafe fn window_copy_cmd_scroll_to_mouse(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut wp: *mut window_pane = (*wme).wp;
    let mut c: *mut client = (*cs).c;
    let mut m: *mut MouseEvent = (*cs).m;
    let mut scroll_exit: ::core::ffi::c_int = args_has((*cs).wargs, 'e' as u_char);
    let mut tty_ox: u_int = 0;
    let mut tty_oy: u_int = 0;
    let mut tty_sx: u_int = 0;
    let mut tty_sy: u_int = 0;
    tty_window_offset(&raw mut (*c).tty, &raw mut tty_ox, &raw mut tty_oy, &raw mut tty_sx, &raw mut tty_sy);
    window_copy_scroll(
        wp,
        (*c).tty
            .mouse_slider_mpos,
        (*m).y,
        tty_oy,
        scroll_exit,
    );
    return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_scroll_top(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    return window_copy_cmd_scroll_to(cs, 0 as u_int);
}
unsafe fn window_copy_cmd_cursor_up(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut np: u_int = (*wme).prefix;
    while np != 0 as u_int {
        window_copy_cursor_up(wme, 0 as ::core::ffi::c_int);
        np -= 1;
    }
    return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_centre_vertical(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let entry = &*wme;
    let pane = &*entry.wp;
    window_copy_update_cursor(wme, (*data).cx, pane.sy / 2);
    window_copy_update_selection(wme, 1 as ::core::ffi::c_int, 0 as ::core::ffi::c_int);
    return window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW;
}
unsafe fn window_copy_cmd_centre_horizontal(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let entry = &*wme;
    let pane = &*entry.wp;
    window_copy_update_cursor(wme, pane.sx / 2, (*data).cy);
    window_copy_update_selection(wme, 1 as ::core::ffi::c_int, 0 as ::core::ffi::c_int);
    return window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW;
}
unsafe fn window_copy_cmd_end_of_line(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    window_copy_cursor_end_of_line(wme);
    return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_halfpage_down(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut np: u_int = (*wme).prefix;
    while np != 0 as u_int {
        if window_copy_pagedown1(wme, 1 as ::core::ffi::c_int, (*data).scroll_exit) != 0 {
            return window_copy_cmd_action::WINDOW_COPY_CMD_CANCEL;
        }
        np -= 1;
    }
    return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_halfpage_down_and_cancel(
    mut cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut np: u_int = (*wme).prefix;
    while np != 0 as u_int {
        if window_copy_pagedown1(wme, 1 as ::core::ffi::c_int, 1 as ::core::ffi::c_int) != 0 {
            return window_copy_cmd_action::WINDOW_COPY_CMD_CANCEL;
        }
        np -= 1;
    }
    return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_halfpage_up(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut np: u_int = (*wme).prefix;
    while np != 0 as u_int {
        window_copy_pageup1(wme, 1 as ::core::ffi::c_int);
        np -= 1;
    }
    return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_toggle_position(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    (*data).hide_position = ((*data).hide_position == 0) as ::core::ffi::c_int;
    return window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW;
}
unsafe fn window_copy_cmd_history_bottom(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut s: *mut Screen = (*data).backing;
    let backing = &*s;
    let backing_grid = &*backing.grid;
    let mut oy: u_int = 0;
    let mut old_oy: u_int = (*data).oy;
    oy = window_copy_visible_row(backing_grid.history_size, (*data).oy, (*data).cy);
    if (*data)
        .lineflag
        .0
        == CopyLineSelection::LINE_SEL_RIGHT_LEFT.0
        && oy == (*data).endsely
    {
        window_copy_other_end(wme);
    }
    let data_ref = &*data;
    let screen = &data_ref.screen;
    let screen_grid = &*screen.grid;
    (*data).cy = screen_grid.height - 1;
    (*data).cx = window_copy_cursor_limit(
        wme,
        window_copy_visible_row(backing_grid.history_size, 0, (*data).cy),
        0 as ::core::ffi::c_int,
    );
    (*data).oy = 0 as u_int;
    if !(*data)
        .searchmark
        .is_null()
        && (*data).timeout == 0
    {
        window_copy_search_marks(wme, ptr::null_mut(), (*data).searchregex, 1 as ::core::ffi::c_int);
    }
    window_copy_update_selection(wme, 1 as ::core::ffi::c_int, 0 as ::core::ffi::c_int);
    if (*data).oy != old_oy {
        window_pane_scrollbar_show((*wme).wp, 1 as ::core::ffi::c_int);
    }
    return window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW;
}
unsafe fn window_copy_cmd_history_top(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut oy: u_int = 0;
    let mut old_oy: u_int = (*data).oy;
    let backing = &*(*data).backing;
    let backing_grid = &*backing.grid;
    oy = window_copy_visible_row(backing_grid.history_size, (*data).oy, (*data).cy);
    if (*data)
        .lineflag
        .0
        == CopyLineSelection::LINE_SEL_LEFT_RIGHT.0
        && oy == (*data).sely
    {
        window_copy_other_end(wme);
    }
    (*data).cy = 0 as u_int;
    (*data).cx = 0 as u_int;
    (*data).oy = backing_grid.history_size;
    if !(*data)
        .searchmark
        .is_null()
        && (*data).timeout == 0
    {
        window_copy_search_marks(wme, ptr::null_mut(), (*data).searchregex, 1 as ::core::ffi::c_int);
    }
    window_copy_update_selection(wme, 1 as ::core::ffi::c_int, 0 as ::core::ffi::c_int);
    if (*data).oy != old_oy {
        window_pane_scrollbar_show((*wme).wp, 1 as ::core::ffi::c_int);
    }
    return window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW;
}
unsafe fn window_copy_cmd_jump_again(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut np: u_int = (*wme).prefix;
    match (*data).jumptype {
        3 => {
            while np != 0 as u_int {
                window_copy_cursor_jump(wme);
                np -= 1;
            }
        }
        4 => {
            while np != 0 as u_int {
                window_copy_cursor_jump_back(wme);
                np -= 1;
            }
        }
        5 => {
            while np != 0 as u_int {
                window_copy_cursor_jump_to(wme);
                np -= 1;
            }
        }
        6 => {
            while np != 0 as u_int {
                window_copy_cursor_jump_to_back(wme);
                np -= 1;
            }
        }
        _ => {}
    }
    return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_jump_reverse(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut np: u_int = (*wme).prefix;
    match (*data).jumptype {
        3 => {
            while np != 0 as u_int {
                window_copy_cursor_jump_back(wme);
                np -= 1;
            }
        }
        4 => {
            while np != 0 as u_int {
                window_copy_cursor_jump(wme);
                np -= 1;
            }
        }
        5 => {
            while np != 0 as u_int {
                window_copy_cursor_jump_to_back(wme);
                np -= 1;
            }
        }
        6 => {
            while np != 0 as u_int {
                window_copy_cursor_jump_to(wme);
                np -= 1;
            }
        }
        _ => {}
    }
    return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_middle_line(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    (*data).cx = 0 as u_int;
    let data_ref = &*data;
    let screen = &data_ref.screen;
    let screen_grid = &*screen.grid;
    (*data).cy = (screen_grid.height - 1) / 2;
    window_copy_update_selection(wme, 1 as ::core::ffi::c_int, 0 as ::core::ffi::c_int);
    return window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW;
}
unsafe fn window_copy_cmd_previous_matching_bracket(
    mut cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut np: u_int = (*wme).prefix;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut s: *mut Screen = (*data).backing;
    let mut open: [::core::ffi::c_char; 4] = mem::transmute::<[u8; 4], [::core::ffi::c_char; 4]>(*b"{[(\0");
    let mut close: [::core::ffi::c_char; 4] = mem::transmute::<[u8; 4], [::core::ffi::c_char; 4]>(*b"}])\0");
    let mut tried: ::core::ffi::c_char = 0;
    let mut found: ::core::ffi::c_char = 0;
    let mut start: ::core::ffi::c_char = 0;
    let mut cp: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut px: u_int = 0;
    let mut py: u_int = 0;
    let mut xx: u_int = 0;
    let mut n: u_int = 0;
    let mut gc: Cell = Cell::default();
    let mut failed: ::core::ffi::c_int = 0;
    let backing = &*s;
    let backing_grid = &*backing.grid;
    while np != 0 as u_int {
        px = (*data).cx;
        py = window_copy_visible_row(backing_grid.history_size, (*data).oy, (*data).cy);
        xx = window_copy_find_length(wme, py);
        if xx == 0 as u_int {
            break;
        }
        tried = 0 as ::core::ffi::c_char;
        loop {
            grid_get_cell((*s).grid, px, py, &raw mut gc);
            if gc
                .character
                .len() as ::core::ffi::c_int
                != 1 as ::core::ffi::c_int
                || gc
                    .flags
                    .contains(CellFlags::PADDING)
            {
                cp = ptr::null_mut();
            } else {
                found = gc
                    .character
                    .first_byte() as ::core::ffi::c_char;
                cp = strchr(&raw mut close as *mut ::core::ffi::c_char, found as ::core::ffi::c_int);
            }
            if cp.is_null() {
                if (*data).modekeys != MODEKEY_EMACS {
                    break;
                }
                if tried == 0 && px > 0 as u_int {
                    px -= 1;
                    tried = 1 as ::core::ffi::c_char;
                } else {
                    window_copy_cursor_previous_word(
                        wme,
                        &raw mut close as *mut ::core::ffi::c_char,
                        1 as ::core::ffi::c_int,
                    );
                    break;
                }
            } else {
                start = open[cp.offset_from(&raw mut close as *mut ::core::ffi::c_char) as usize];
                n = 1 as u_int;
                failed = 0 as ::core::ffi::c_int;
                loop {
                    if px == 0 as u_int {
                        if py == 0 as u_int {
                            failed = 1 as ::core::ffi::c_int;
                            break;
                        } else {
                            loop {
                                py -= 1;
                                xx = window_copy_find_length(wme, py);
                                if !(xx == 0 as u_int && py > 0 as u_int) {
                                    break;
                                }
                            }
                            if xx == 0 as u_int && py == 0 as u_int {
                                failed = 1 as ::core::ffi::c_int;
                                break;
                            } else {
                                px = xx - 1;
                            }
                        }
                    } else {
                        px -= 1;
                    }
                    grid_get_cell((*s).grid, px, py, &raw mut gc);
                    if gc
                        .character
                        .len() as ::core::ffi::c_int
                        == 1 as ::core::ffi::c_int
                        && !gc
                            .flags
                            .contains(CellFlags::PADDING)
                    {
                        if gc
                            .character
                            .first_byte() as ::core::ffi::c_int
                            == found as ::core::ffi::c_int
                        {
                            n += 1;
                        } else if gc
                            .character
                            .first_byte() as ::core::ffi::c_int
                            == start as ::core::ffi::c_int
                        {
                            n -= 1;
                        }
                    }
                    if n == 0 as u_int {
                        break;
                    }
                }
                if failed == 0 {
                    window_copy_scroll_to(wme, px, py, 0 as ::core::ffi::c_int);
                }
                break;
            }
        }
        np -= 1;
    }
    return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_next_matching_bracket(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut np: u_int = (*wme).prefix;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut s: *mut Screen = (*data).backing;
    let mut open: [::core::ffi::c_char; 4] = mem::transmute::<[u8; 4], [::core::ffi::c_char; 4]>(*b"{[(\0");
    let mut close: [::core::ffi::c_char; 4] = mem::transmute::<[u8; 4], [::core::ffi::c_char; 4]>(*b"}])\0");
    let mut tried: ::core::ffi::c_char = 0;
    let mut found: ::core::ffi::c_char = 0;
    let mut end: ::core::ffi::c_char = 0;
    let mut cp: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut px: u_int = 0;
    let mut py: u_int = 0;
    let mut xx: u_int = 0;
    let mut yy: u_int = 0;
    let mut sx: u_int = 0;
    let mut sy: u_int = 0;
    let mut n: u_int = 0;
    let mut gc: Cell = Cell::default();
    let mut failed: ::core::ffi::c_int = 0;
    let mut gl: *mut Line = ptr::null_mut();
    let backing = &*s;
    let backing_grid = &*backing.grid;
    's_264: while np != 0 as u_int {
        px = (*data).cx;
        py = window_copy_visible_row(backing_grid.history_size, (*data).oy, (*data).cy);
        xx = window_copy_find_length(wme, py);
        yy = backing_grid.history_size + backing_grid.height - 1;
        if xx == 0 as u_int {
            break;
        }
        tried = 0 as ::core::ffi::c_char;
        loop {
            grid_get_cell((*s).grid, px, py, &raw mut gc);
            if gc
                .character
                .len() as ::core::ffi::c_int
                != 1 as ::core::ffi::c_int
                || gc
                    .flags
                    .contains(CellFlags::PADDING)
            {
                cp = ptr::null_mut();
            } else {
                found = gc
                    .character
                    .first_byte() as ::core::ffi::c_char;
                cp = strchr(&raw mut close as *mut ::core::ffi::c_char, found as ::core::ffi::c_int);
                if !cp.is_null() && (*data).modekeys == MODEKEY_VI {
                    sx = (*data).cx;
                    sy = window_copy_visible_row(backing_grid.history_size, (*data).oy, (*data).cy);
                    window_copy_scroll_to(wme, px, py, 0 as ::core::ffi::c_int);
                    window_copy_cmd_previous_matching_bracket(cs);
                    px = (*data).cx;
                    py = window_copy_visible_row(backing_grid.history_size, (*data).oy, (*data).cy);
                    grid_get_cell((*s).grid, px, py, &raw mut gc);
                    if gc
                        .character
                        .len() as ::core::ffi::c_int
                        == 1 as ::core::ffi::c_int
                        && !gc
                            .flags
                            .contains(CellFlags::PADDING)
                        && !strchr(
                            &raw mut close as *mut ::core::ffi::c_char,
                            gc.character
                                .first_byte() as ::core::ffi::c_int,
                        )
                        .is_null()
                    {
                        window_copy_scroll_to(wme, sx, sy, 0 as ::core::ffi::c_int);
                    }
                    break 's_264;
                } else {
                    cp = strchr(&raw mut open as *mut ::core::ffi::c_char, found as ::core::ffi::c_int);
                }
            }
            if cp.is_null() {
                if (*data).modekeys == MODEKEY_EMACS {
                    if tried == 0 && px <= xx {
                        px += 1;
                        tried = 1 as ::core::ffi::c_char;
                    } else {
                        window_copy_cursor_next_word_end(
                            wme,
                            &raw mut open as *mut ::core::ffi::c_char,
                            0 as ::core::ffi::c_int,
                        );
                        break;
                    }
                } else if px > xx {
                    if py == yy {
                        break;
                    }
                    gl = grid_get_line((*s).grid, py);
                    if !(*gl)
                        .flags
                        .contains(LineFlags::WRAPPED)
                    {
                        break;
                    }
                    if (*gl).stored_cell_count() > backing_grid.width {
                        break;
                    }
                    px = 0 as u_int;
                    py += 1;
                    xx = window_copy_find_length(wme, py);
                } else {
                    px += 1;
                }
            } else {
                end = close[cp.offset_from(&raw mut open as *mut ::core::ffi::c_char) as usize];
                n = 1 as u_int;
                failed = 0 as ::core::ffi::c_int;
                loop {
                    if px > xx {
                        if py == yy {
                            failed = 1 as ::core::ffi::c_int;
                            break;
                        } else {
                            px = 0 as u_int;
                            py += 1;
                            xx = window_copy_find_length(wme, py);
                        }
                    } else {
                        px += 1;
                    }
                    grid_get_cell((*s).grid, px, py, &raw mut gc);
                    if gc
                        .character
                        .len() as ::core::ffi::c_int
                        == 1 as ::core::ffi::c_int
                        && !gc
                            .flags
                            .contains(CellFlags::PADDING)
                    {
                        if gc
                            .character
                            .first_byte() as ::core::ffi::c_int
                            == found as ::core::ffi::c_int
                        {
                            n += 1;
                        } else if gc
                            .character
                            .first_byte() as ::core::ffi::c_int
                            == end as ::core::ffi::c_int
                        {
                            n -= 1;
                        }
                    }
                    if n == 0 as u_int {
                        break;
                    }
                }
                if failed == 0 {
                    window_copy_scroll_to(wme, px, py, 0 as ::core::ffi::c_int);
                }
                break;
            }
        }
        np -= 1;
    }
    return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_next_paragraph(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut np: u_int = (*wme).prefix;
    while np != 0 as u_int {
        window_copy_next_paragraph(wme);
        np -= 1;
    }
    return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_next_space(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut np: u_int = (*wme).prefix;
    while np != 0 as u_int {
        window_copy_cursor_next_word(wme, b"\0".as_ptr() as *const ::core::ffi::c_char);
        np -= 1;
    }
    return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_next_space_end(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut np: u_int = (*wme).prefix;
    while np != 0 as u_int {
        window_copy_cursor_next_word_end(
            wme,
            b"\0".as_ptr() as *const ::core::ffi::c_char,
            0 as ::core::ffi::c_int,
        );
        np -= 1;
    }
    return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_next_word(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut np: u_int = (*wme).prefix;
    let mut separators: *const ::core::ffi::c_char = ptr::null();
    let command_state = &*cs;
    let session = &*command_state.s;
    separators =
        options_get_string(session.options, b"word-separators\0".as_ptr() as *const ::core::ffi::c_char);
    while np != 0 as u_int {
        window_copy_cursor_next_word(wme, separators);
        np -= 1;
    }
    return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_next_word_end(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut np: u_int = (*wme).prefix;
    let mut separators: *const ::core::ffi::c_char = ptr::null();
    let command_state = &*cs;
    let session = &*command_state.s;
    separators =
        options_get_string(session.options, b"word-separators\0".as_ptr() as *const ::core::ffi::c_char);
    while np != 0 as u_int {
        window_copy_cursor_next_word_end(wme, separators, 0 as ::core::ffi::c_int);
        np -= 1;
    }
    return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_other_end(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut np: u_int = (*wme).prefix;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    (*data).selflag = CopySelectionUnit::SEL_CHAR;
    if np % 2 != 0 {
        window_copy_other_end(wme);
    }
    return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_selection_mode(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let command_state = &*cs;
    let session = &*command_state.s;
    let mut so: *mut OptionStore = session.options;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut s: *const ::core::ffi::c_char = args_string((*cs).wargs, 0 as u_int);
    let mut sx: u_int = 0;
    let mut sy: u_int = 0;
    let mut ex: u_int = 0;
    let mut ey: u_int = 0;
    let mut fx: u_int = 0;
    let mut fy: u_int = 0;
    let mut x: u_int = 0;
    let mut y: u_int = 0;
    if s.is_null()
        || strcasecmp(s, b"char\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int
        || strcasecmp(s, b"c\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int
    {
        (*data).selflag = CopySelectionUnit::SEL_CHAR;
    } else if strcasecmp(s, b"word\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int
        || strcasecmp(s, b"w\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int
    {
        (*data).separators = options_get_string(so, b"word-separators\0".as_ptr() as *const ::core::ffi::c_char);
        (*data).selflag = CopySelectionUnit::SEL_WORD;
    } else if strcasecmp(s, b"line\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int
        || strcasecmp(s, b"l\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int
    {
        (*data).selflag = CopySelectionUnit::SEL_LINE;
        if (*data)
            .screen
            .sel
            .is_none()
        {
            return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
        }
        if (*data)
            .cursordrag
            .0
            == CopyCursorDrag::CURSORDRAG_SEL.0
        {
            fx = (*data).endselx;
            fy = (*data).endsely;
        } else {
            fx = (*data).selx;
            fy = (*data).sely;
        }
        sx = (*data).selx;
        sy = (*data).sely;
        ex = (*data).endselx;
        ey = (*data).endsely;
        if ey < sy || ey == sy && ex < sx {
            x = sx;
            sx = ex;
            ex = x;
            y = sy;
            sy = ey;
            ey = y;
        }
        let backing = &*(*data).backing;
        let backing_grid = &*backing.grid;
        let mut reader = GridReader::new(backing_grid, sx, sy);
        reader.cursor_start_of_line(true);
        (sx, sy) = reader.cursor();
        let mut reader = GridReader::new(backing_grid, ex, ey);
        reader.cursor_end_of_line(true, false);
        (ex, ey) = reader.cursor();
        (*data).rectflag = 0 as ::core::ffi::c_int;
        (*data).selx = sx;
        (*data).selrx = (*data).selx;
        (*data).sely = sy;
        (*data).selry = (*data).sely;
        (*data).endselx = ex;
        (*data).endselrx = (*data).endselx;
        (*data).endsely = ey;
        (*data).endselry = (*data).endsely;
        x = (*data).cx;
        y = window_copy_visible_row(backing_grid.history_size, (*data).oy, (*data).cy);
        (*data).dx = fx;
        (*data).dy = fy;
        if (*data)
            .cursordrag
            .0
            != CopyCursorDrag::CURSORDRAG_NONE.0
            && (y < fy || y == fy && x < fx)
        {
            (*data).lineflag = CopyLineSelection::LINE_SEL_RIGHT_LEFT;
            (*data).cursordrag = CopyCursorDrag::CURSORDRAG_SEL;
            window_copy_scroll_to(wme, sx, sy, 1 as ::core::ffi::c_int);
        } else {
            (*data).lineflag = CopyLineSelection::LINE_SEL_LEFT_RIGHT;
            if (*data)
                .cursordrag
                .0
                != CopyCursorDrag::CURSORDRAG_NONE.0
            {
                (*data).cursordrag = CopyCursorDrag::CURSORDRAG_ENDSEL;
                x = window_copy_cursor_limit(wme, ey, 0 as ::core::ffi::c_int);
                window_copy_scroll_to(wme, x, ey, 1 as ::core::ffi::c_int);
            }
        }
        if (*data)
            .cursordrag
            .0
            == CopyCursorDrag::CURSORDRAG_NONE.0
        {
            window_copy_set_selection(wme, 0 as ::core::ffi::c_int, 0 as ::core::ffi::c_int);
        }
        return window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW;
    }
    return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_page_down(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut np: u_int = (*wme).prefix;
    while np != 0 as u_int {
        if window_copy_pagedown1(wme, 0 as ::core::ffi::c_int, (*data).scroll_exit) != 0 {
            return window_copy_cmd_action::WINDOW_COPY_CMD_CANCEL;
        }
        np -= 1;
    }
    return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_page_down_and_cancel(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut np: u_int = (*wme).prefix;
    while np != 0 as u_int {
        if window_copy_pagedown1(wme, 0 as ::core::ffi::c_int, 1 as ::core::ffi::c_int) != 0 {
            return window_copy_cmd_action::WINDOW_COPY_CMD_CANCEL;
        }
        np -= 1;
    }
    return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_page_up(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut np: u_int = (*wme).prefix;
    while np != 0 as u_int {
        window_copy_pageup1(wme, 0 as ::core::ffi::c_int);
        np -= 1;
    }
    return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_previous_paragraph(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut np: u_int = (*wme).prefix;
    while np != 0 as u_int {
        window_copy_previous_paragraph(wme);
        np -= 1;
    }
    return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_previous_space(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut np: u_int = (*wme).prefix;
    while np != 0 as u_int {
        window_copy_cursor_previous_word(
            wme,
            b"\0".as_ptr() as *const ::core::ffi::c_char,
            1 as ::core::ffi::c_int,
        );
        np -= 1;
    }
    return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_previous_word(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut np: u_int = (*wme).prefix;
    let mut separators: *const ::core::ffi::c_char = ptr::null();
    let command_state = &*cs;
    let session = &*command_state.s;
    separators =
        options_get_string(session.options, b"word-separators\0".as_ptr() as *const ::core::ffi::c_char);
    while np != 0 as u_int {
        window_copy_cursor_previous_word(wme, separators, 1 as ::core::ffi::c_int);
        np -= 1;
    }
    return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_rectangle_on(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    (*data).lineflag = CopyLineSelection::LINE_SEL_NONE;
    window_copy_rectangle_set(wme, 1 as ::core::ffi::c_int);
    return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_rectangle_off(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    (*data).lineflag = CopyLineSelection::LINE_SEL_NONE;
    window_copy_rectangle_set(wme, 0 as ::core::ffi::c_int);
    return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_rectangle_toggle(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    (*data).lineflag = CopyLineSelection::LINE_SEL_NONE;
    window_copy_rectangle_set(wme, ((*data).rectflag == 0) as ::core::ffi::c_int);
    return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_scroll_exit_on(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>((*cs).wme);
    (*data).scroll_exit = 1 as ::core::ffi::c_int;
    return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_scroll_exit_off(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>((*cs).wme);
    (*data).scroll_exit = 0 as ::core::ffi::c_int;
    return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_scroll_exit_toggle(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>((*cs).wme);
    (*data).scroll_exit = ((*data).scroll_exit == 0) as ::core::ffi::c_int;
    return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_scroll_down(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut np: u_int = (*wme).prefix;
    let mut dragging: ::core::ffi::c_int = 0;
    if (*data).oy == 0 as u_int {
        if (*data).scroll_exit != 0
            && (*data)
                .screen
                .sel
                .is_none()
        {
            return window_copy_cmd_action::WINDOW_COPY_CMD_CANCEL;
        }
        return window_copy_cmd_action::WINDOW_COPY_CMD_NOTHING;
    }
    let command_state = &*cs;
    dragging = if command_state
        .c
        .is_null()
    {
        0
    } else {
        let client = &*command_state.c;
        (client
            .tty
            .mouse_drag_flag
            != 0) as i32
    };
    if (*data)
        .screen
        .sel
        .is_some()
        && dragging == 0
    {
        (*data).cursordrag = CopyCursorDrag::CURSORDRAG_NONE;
        (*data).lineflag = CopyLineSelection::LINE_SEL_NONE;
        window_copy_scroll_up(wme, np);
        return window_copy_cmd_action::WINDOW_COPY_CMD_NOTHING;
    }
    while np != 0 as u_int {
        window_copy_cursor_down(wme, 1 as ::core::ffi::c_int);
        np -= 1;
    }
    if (*data).scroll_exit != 0
        && (*data).oy == 0 as u_int
        && (*data)
            .screen
            .sel
            .is_none()
    {
        return window_copy_cmd_action::WINDOW_COPY_CMD_CANCEL;
    }
    return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_scroll_down_and_cancel(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut np: u_int = (*wme).prefix;
    let mut dragging: ::core::ffi::c_int = 0;
    let command_state = &*cs;
    dragging = if command_state
        .c
        .is_null()
    {
        0
    } else {
        let client = &*command_state.c;
        (client
            .tty
            .mouse_drag_flag
            != 0) as i32
    };
    if (*data)
        .screen
        .sel
        .is_some()
        && dragging == 0
    {
        (*data).cursordrag = CopyCursorDrag::CURSORDRAG_NONE;
        (*data).lineflag = CopyLineSelection::LINE_SEL_NONE;
        window_copy_scroll_up(wme, np);
        return window_copy_cmd_action::WINDOW_COPY_CMD_NOTHING;
    }
    while np != 0 as u_int {
        window_copy_cursor_down(wme, 1 as ::core::ffi::c_int);
        np -= 1;
    }
    if (*data).oy == 0 as u_int {
        return window_copy_cmd_action::WINDOW_COPY_CMD_CANCEL;
    }
    return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_scroll_up(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut np: u_int = (*wme).prefix;
    let mut dragging: ::core::ffi::c_int = 0;
    let backing = &*(*data).backing;
    let backing_grid = &*backing.grid;
    if (*data).oy == backing_grid.history_size {
        return window_copy_cmd_action::WINDOW_COPY_CMD_NOTHING;
    }
    let command_state = &*cs;
    dragging = if command_state
        .c
        .is_null()
    {
        0
    } else {
        let client = &*command_state.c;
        (client
            .tty
            .mouse_drag_flag
            != 0) as i32
    };
    if (*data)
        .screen
        .sel
        .is_some()
        && dragging == 0
    {
        (*data).cursordrag = CopyCursorDrag::CURSORDRAG_NONE;
        (*data).lineflag = CopyLineSelection::LINE_SEL_NONE;
        window_copy_scroll_down(wme, np);
        return window_copy_cmd_action::WINDOW_COPY_CMD_NOTHING;
    }
    while np != 0 as u_int {
        window_copy_cursor_up(wme, 1 as ::core::ffi::c_int);
        np -= 1;
    }
    return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_search_again(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut np: u_int = (*wme).prefix;
    if (*data).searchtype == CopySearchOrJump::WINDOW_COPY_SEARCHUP.0 as ::core::ffi::c_int {
        while np != 0 as u_int {
            window_copy_search_up(wme, (*data).searchregex);
            np -= 1;
        }
    } else if (*data).searchtype == CopySearchOrJump::WINDOW_COPY_SEARCHDOWN.0 as ::core::ffi::c_int {
        while np != 0 as u_int {
            window_copy_search_down(wme, (*data).searchregex);
            np -= 1;
        }
    }
    return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_search_reverse(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut np: u_int = (*wme).prefix;
    if (*data).searchtype == CopySearchOrJump::WINDOW_COPY_SEARCHUP.0 as ::core::ffi::c_int {
        while np != 0 as u_int {
            window_copy_search_down(wme, (*data).searchregex);
            np -= 1;
        }
    } else if (*data).searchtype == CopySearchOrJump::WINDOW_COPY_SEARCHDOWN.0 as ::core::ffi::c_int {
        while np != 0 as u_int {
            window_copy_search_up(wme, (*data).searchregex);
            np -= 1;
        }
    }
    return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_select_line(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut np: u_int = (*wme).prefix;
    (*data).lineflag = CopyLineSelection::LINE_SEL_LEFT_RIGHT;
    (*data).rectflag = 0 as ::core::ffi::c_int;
    (*data).selflag = CopySelectionUnit::SEL_LINE;
    (*data).dx = (*data).cx;
    let backing = &*(*data).backing;
    let backing_grid = &*backing.grid;
    (*data).dy = window_copy_visible_row(backing_grid.history_size, (*data).oy, (*data).cy);
    window_copy_cursor_start_of_line(wme);
    (*data).selrx = (*data).cx;
    (*data).selry = window_copy_visible_row(backing_grid.history_size, (*data).oy, (*data).cy);
    (*data).endselry = (*data).selry;
    window_copy_start_selection(wme);
    window_copy_cursor_end_of_line(wme);
    (*data).endselry = window_copy_visible_row(backing_grid.history_size, (*data).oy, (*data).cy);
    (*data).endselrx = window_copy_find_length(wme, (*data).endselry);
    while np > 1 as u_int {
        window_copy_cursor_down(wme, 0 as ::core::ffi::c_int);
        window_copy_cursor_end_of_line(wme);
        np -= 1;
    }
    return window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW;
}
unsafe fn window_copy_cmd_select_word(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let command_state = &*cs;
    let session = &*command_state.s;
    let mut so: *mut OptionStore = session.options;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut px: u_int = 0;
    let mut py: u_int = 0;
    let mut nextx: u_int = 0;
    let mut nexty: u_int = 0;
    (*data).lineflag = CopyLineSelection::LINE_SEL_LEFT_RIGHT;
    (*data).rectflag = 0 as ::core::ffi::c_int;
    (*data).selflag = CopySelectionUnit::SEL_WORD;
    (*data).dx = (*data).cx;
    let backing = &*(*data).backing;
    let backing_grid = &*backing.grid;
    (*data).dy = window_copy_visible_row(backing_grid.history_size, (*data).oy, (*data).cy);
    (*data).separators = options_get_string(so, b"word-separators\0".as_ptr() as *const ::core::ffi::c_char);
    window_copy_cursor_previous_word(wme, (*data).separators, 0 as ::core::ffi::c_int);
    px = (*data).cx;
    py = window_copy_visible_row(backing_grid.history_size, (*data).oy, (*data).cy);
    (*data).selrx = px;
    (*data).selry = py;
    window_copy_start_selection(wme);
    nextx = px + 1;
    nexty = py;
    if (*grid_get_line(backing.grid, nexty))
        .flags
        .contains(LineFlags::WRAPPED)
        && nextx > backing_grid.width - 1
    {
        nextx = 0 as u_int;
        nexty += 1;
    }
    if px >= window_copy_find_length(wme, py) || window_copy_in_set(wme, nextx, nexty, WHITESPACE.as_ptr()) == 0
    {
        window_copy_cursor_next_word_end(wme, (*data).separators, 1 as ::core::ffi::c_int);
    } else {
        window_copy_update_cursor(wme, px, (*data).cy);
        if window_copy_update_selection(wme, 1 as ::core::ffi::c_int, 1 as ::core::ffi::c_int) != 0 {
            window_copy_redraw_lines(wme, (*data).cy, 1 as u_int);
        }
    }
    (*data).endselrx = (*data).cx;
    (*data).endselry = window_copy_visible_row(backing_grid.history_size, (*data).oy, (*data).cy);
    if (*data).dy > (*data).endselry {
        (*data).dy = (*data).endselry;
        (*data).dx = (*data).endselrx;
    } else if (*data).dx > (*data).endselrx {
        (*data).dx = (*data).endselrx;
    }
    return window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW;
}
unsafe fn window_copy_cmd_set_mark(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>((*cs).wme);
    (*data).mx = (*data).cx;
    let backing = &*(*data).backing;
    let backing_grid = &*backing.grid;
    (*data).my = window_copy_visible_row(backing_grid.history_size, (*data).oy, (*data).cy);
    (*data).showmark = 1 as ::core::ffi::c_int;
    return window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW;
}
unsafe fn window_copy_cmd_start_of_line(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    window_copy_cursor_start_of_line(wme);
    return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_top_line(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    (*data).cx = 0 as u_int;
    (*data).cy = 0 as u_int;
    window_copy_update_selection(wme, 1 as ::core::ffi::c_int, 0 as ::core::ffi::c_int);
    return window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW;
}
unsafe fn window_copy_cmd_copy_pipe_no_clear(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut c: *mut client = (*cs).c;
    let mut s: *mut session = (*cs).s;
    let mut wl: *mut winlink = (*cs).wl;
    let mut wp: *mut window_pane = (*wme).wp;
    let mut command: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut prefix: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut arg0: *const ::core::ffi::c_char = args_string((*cs).wargs, 0 as u_int);
    let mut arg1: *const ::core::ffi::c_char = args_string((*cs).wargs, 1 as u_int);
    let mut set_paste: ::core::ffi::c_int = (args_has((*cs).wargs, 'P' as u_char) == 0) as ::core::ffi::c_int;
    let mut set_clip: ::core::ffi::c_int = (args_has((*cs).wargs, 'C' as u_char) == 0) as ::core::ffi::c_int;
    if !arg1.is_null() {
        prefix = format_single(
            (*wp)
                .model
                .expect("copy mode pane has no core owner"),
            ptr::null_mut(),
            arg1,
            c,
            s,
            wl,
            wp,
        );
    }
    if !s.is_null() && !arg0.is_null() && *arg0 as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
        command = format_single(
            (*wp)
                .model
                .expect("copy mode pane has no core owner"),
            ptr::null_mut(),
            arg0,
            c,
            s,
            wl,
            wp,
        );
    }
    window_copy_copy_pipe(wme, s, prefix, command, set_paste, set_clip);
    free(command as *mut ::core::ffi::c_void);
    free(prefix as *mut ::core::ffi::c_void);
    return window_copy_cmd_action::WINDOW_COPY_CMD_NOTHING;
}
unsafe fn window_copy_cmd_copy_pipe(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    window_copy_cmd_copy_pipe_no_clear(cs);
    window_copy_clear_selection(wme);
    return window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW;
}
unsafe fn window_copy_cmd_copy_pipe_and_cancel(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    window_copy_cmd_copy_pipe_no_clear(cs);
    window_copy_clear_selection(wme);
    return window_copy_cmd_action::WINDOW_COPY_CMD_CANCEL;
}
unsafe fn window_copy_cmd_pipe_no_clear(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut c: *mut client = (*cs).c;
    let mut s: *mut session = (*cs).s;
    let mut wl: *mut winlink = (*cs).wl;
    let mut wp: *mut window_pane = (*wme).wp;
    let mut command: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut arg0: *const ::core::ffi::c_char = args_string((*cs).wargs, 0 as u_int);
    if !s.is_null() && !arg0.is_null() && *arg0 as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
        command = format_single(
            (*wp)
                .model
                .expect("copy mode pane has no core owner"),
            ptr::null_mut(),
            arg0,
            c,
            s,
            wl,
            wp,
        );
    }
    window_copy_pipe(wme, s, command);
    free(command as *mut ::core::ffi::c_void);
    return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_pipe(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    window_copy_cmd_pipe_no_clear(cs);
    window_copy_clear_selection(wme);
    return window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW;
}
unsafe fn window_copy_cmd_pipe_and_cancel(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    window_copy_cmd_pipe_no_clear(cs);
    window_copy_clear_selection(wme);
    return window_copy_cmd_action::WINDOW_COPY_CMD_CANCEL;
}
unsafe fn window_copy_cmd_goto_line(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut arg0: *const ::core::ffi::c_char = args_string((*cs).wargs, 0 as u_int);
    if *arg0 as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
        window_copy_goto_line(wme, arg0);
    }
    return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_jump_backward(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut np: u_int = (*wme).prefix;
    let mut arg0: *const ::core::ffi::c_char = args_string((*cs).wargs, 0 as u_int);
    if *arg0 as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
        (*data).jumptype = CopySearchOrJump::WINDOW_COPY_JUMPBACKWARD.0 as ::core::ffi::c_int;
        free((*data).jumpchar as *mut ::core::ffi::c_void);
        (*data).jumpchar = utf8_fromcstr(arg0);
        while np != 0 as u_int {
            window_copy_cursor_jump_back(wme);
            np -= 1;
        }
    }
    return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_jump_forward(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut np: u_int = (*wme).prefix;
    let mut arg0: *const ::core::ffi::c_char = args_string((*cs).wargs, 0 as u_int);
    if *arg0 as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
        (*data).jumptype = CopySearchOrJump::WINDOW_COPY_JUMPFORWARD.0 as ::core::ffi::c_int;
        free((*data).jumpchar as *mut ::core::ffi::c_void);
        (*data).jumpchar = utf8_fromcstr(arg0);
        while np != 0 as u_int {
            window_copy_cursor_jump(wme);
            np -= 1;
        }
    }
    return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_jump_to_backward(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut np: u_int = (*wme).prefix;
    let mut arg0: *const ::core::ffi::c_char = args_string((*cs).wargs, 0 as u_int);
    if *arg0 as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
        (*data).jumptype = CopySearchOrJump::WINDOW_COPY_JUMPTOBACKWARD.0 as ::core::ffi::c_int;
        free((*data).jumpchar as *mut ::core::ffi::c_void);
        (*data).jumpchar = utf8_fromcstr(arg0);
        while np != 0 as u_int {
            window_copy_cursor_jump_to_back(wme);
            np -= 1;
        }
    }
    return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_jump_to_forward(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut np: u_int = (*wme).prefix;
    let mut arg0: *const ::core::ffi::c_char = args_string((*cs).wargs, 0 as u_int);
    if *arg0 as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
        (*data).jumptype = CopySearchOrJump::WINDOW_COPY_JUMPTOFORWARD.0 as ::core::ffi::c_int;
        free((*data).jumpchar as *mut ::core::ffi::c_void);
        (*data).jumpchar = utf8_fromcstr(arg0);
        while np != 0 as u_int {
            window_copy_cursor_jump_to(wme);
            np -= 1;
        }
    }
    return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_jump_to_mark(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    window_copy_jump_to_mark(wme);
    return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_next_prompt(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    window_copy_cursor_prompt(wme, 1 as ::core::ffi::c_int, args_has((*cs).wargs, 'o' as u_char));
    return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_previous_prompt(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    window_copy_cursor_prompt(wme, 0 as ::core::ffi::c_int, args_has((*cs).wargs, 'o' as u_char));
    return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_search_backward(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut np: u_int = (*wme).prefix;
    if window_copy_expand_search_string(cs) == 0 {
        return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
    }
    if !(*data)
        .searchstr
        .is_null()
    {
        (*data).searchtype = CopySearchOrJump::WINDOW_COPY_SEARCHUP.0 as ::core::ffi::c_int;
        (*data).searchregex = 1 as ::core::ffi::c_int;
        (*data).timeout = 0 as ::core::ffi::c_int;
        while np != 0 as u_int {
            window_copy_search_up(wme, 1 as ::core::ffi::c_int);
            np -= 1;
        }
    }
    return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_search_backward_text(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut np: u_int = (*wme).prefix;
    if window_copy_expand_search_string(cs) == 0 {
        return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
    }
    if !(*data)
        .searchstr
        .is_null()
    {
        (*data).searchtype = CopySearchOrJump::WINDOW_COPY_SEARCHUP.0 as ::core::ffi::c_int;
        (*data).searchregex = 0 as ::core::ffi::c_int;
        (*data).timeout = 0 as ::core::ffi::c_int;
        while np != 0 as u_int {
            window_copy_search_up(wme, 0 as ::core::ffi::c_int);
            np -= 1;
        }
    }
    return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_search_forward(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut np: u_int = (*wme).prefix;
    if window_copy_expand_search_string(cs) == 0 {
        return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
    }
    if !(*data)
        .searchstr
        .is_null()
    {
        (*data).searchtype = CopySearchOrJump::WINDOW_COPY_SEARCHDOWN.0 as ::core::ffi::c_int;
        (*data).searchregex = 1 as ::core::ffi::c_int;
        (*data).timeout = 0 as ::core::ffi::c_int;
        while np != 0 as u_int {
            window_copy_search_down(wme, 1 as ::core::ffi::c_int);
            np -= 1;
        }
    }
    return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_search_forward_text(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut np: u_int = (*wme).prefix;
    if window_copy_expand_search_string(cs) == 0 {
        return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
    }
    if !(*data)
        .searchstr
        .is_null()
    {
        (*data).searchtype = CopySearchOrJump::WINDOW_COPY_SEARCHDOWN.0 as ::core::ffi::c_int;
        (*data).searchregex = 0 as ::core::ffi::c_int;
        (*data).timeout = 0 as ::core::ffi::c_int;
        while np != 0 as u_int {
            window_copy_search_down(wme, 0 as ::core::ffi::c_int);
            np -= 1;
        }
    }
    return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_search_backward_incremental(
    mut cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut arg0: *const ::core::ffi::c_char = args_string((*cs).wargs, 0 as u_int);
    let mut ss: *const ::core::ffi::c_char = (*data).searchstr;
    let mut prefix: ::core::ffi::c_char = 0;
    let mut action: window_copy_cmd_action = window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
    (*data).timeout = 0 as ::core::ffi::c_int;
    log_debug(
        b"%s: %s\0".as_ptr() as *const ::core::ffi::c_char,
        b"window_copy_cmd_search_backward_incremental\0".as_ptr() as *const ::core::ffi::c_char,
        arg0,
    );
    let c2rust_fresh2 = arg0;
    arg0 = arg0.offset(1);
    prefix = *c2rust_fresh2;
    if (*data).searchx == -1 as ::core::ffi::c_int || (*data).searchy == -1 as ::core::ffi::c_int {
        (*data).searchx = (*data).cx as ::core::ffi::c_int;
        (*data).searchy = (*data).cy as ::core::ffi::c_int;
        (*data).searcho = (*data).oy as ::core::ffi::c_int;
    } else if !ss.is_null() && strcmp(arg0, ss) != 0 as ::core::ffi::c_int {
        (*data).cx = (*data).searchx as u_int;
        (*data).cy = (*data).searchy as u_int;
        (*data).oy = (*data).searcho as u_int;
        let backing = &*(*data).backing;
        let backing_grid = &*backing.grid;
        (*data).cx = window_copy_cursor_limit(
            wme,
            window_copy_visible_row(backing_grid.history_size, (*data).oy, (*data).cy),
            0 as ::core::ffi::c_int,
        );
        action = window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW;
    }
    if *arg0 as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
        window_copy_clear_marks(wme);
        return window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW;
    }
    match prefix as ::core::ffi::c_int {
        61 | 45 => {
            (*data).searchtype = CopySearchOrJump::WINDOW_COPY_SEARCHUP.0 as ::core::ffi::c_int;
            (*data).searchregex = 0 as ::core::ffi::c_int;
            free((*data).searchstr as *mut ::core::ffi::c_void);
            (*data).searchstr = xstrdup(arg0);
            if window_copy_search_up(wme, 0 as ::core::ffi::c_int) == 0 {
                window_copy_clear_marks(wme);
                return window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW;
            }
        }
        43 => {
            (*data).searchtype = CopySearchOrJump::WINDOW_COPY_SEARCHDOWN.0 as ::core::ffi::c_int;
            (*data).searchregex = 0 as ::core::ffi::c_int;
            free((*data).searchstr as *mut ::core::ffi::c_void);
            (*data).searchstr = xstrdup(arg0);
            if window_copy_search_down(wme, 0 as ::core::ffi::c_int) == 0 {
                window_copy_clear_marks(wme);
                return window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW;
            }
        }
        _ => {}
    }
    return action;
}
unsafe fn window_copy_cmd_search_forward_incremental(
    mut cs: *mut window_copy_cmd_state,
) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut arg0: *const ::core::ffi::c_char = args_string((*cs).wargs, 0 as u_int);
    let mut ss: *const ::core::ffi::c_char = (*data).searchstr;
    let mut prefix: ::core::ffi::c_char = 0;
    let mut action: window_copy_cmd_action = window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
    (*data).timeout = 0 as ::core::ffi::c_int;
    log_debug(
        b"%s: %s\0".as_ptr() as *const ::core::ffi::c_char,
        b"window_copy_cmd_search_forward_incremental\0".as_ptr() as *const ::core::ffi::c_char,
        arg0,
    );
    let c2rust_fresh1 = arg0;
    arg0 = arg0.offset(1);
    prefix = *c2rust_fresh1;
    if (*data).searchx == -1 as ::core::ffi::c_int || (*data).searchy == -1 as ::core::ffi::c_int {
        (*data).searchx = (*data).cx as ::core::ffi::c_int;
        (*data).searchy = (*data).cy as ::core::ffi::c_int;
        (*data).searcho = (*data).oy as ::core::ffi::c_int;
    } else if !ss.is_null() && strcmp(arg0, ss) != 0 as ::core::ffi::c_int {
        (*data).cx = (*data).searchx as u_int;
        (*data).cy = (*data).searchy as u_int;
        (*data).oy = (*data).searcho as u_int;
        let backing = &*(*data).backing;
        let backing_grid = &*backing.grid;
        (*data).cx = window_copy_cursor_limit(
            wme,
            window_copy_visible_row(backing_grid.history_size, (*data).oy, (*data).cy),
            0 as ::core::ffi::c_int,
        );
        action = window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW;
    }
    if *arg0 as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
        window_copy_clear_marks(wme);
        return window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW;
    }
    match prefix as ::core::ffi::c_int {
        61 | 43 => {
            (*data).searchtype = CopySearchOrJump::WINDOW_COPY_SEARCHDOWN.0 as ::core::ffi::c_int;
            (*data).searchregex = 0 as ::core::ffi::c_int;
            free((*data).searchstr as *mut ::core::ffi::c_void);
            (*data).searchstr = xstrdup(arg0);
            if window_copy_search_down(wme, 0 as ::core::ffi::c_int) == 0 {
                window_copy_clear_marks(wme);
                return window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW;
            }
        }
        45 => {
            (*data).searchtype = CopySearchOrJump::WINDOW_COPY_SEARCHUP.0 as ::core::ffi::c_int;
            (*data).searchregex = 0 as ::core::ffi::c_int;
            free((*data).searchstr as *mut ::core::ffi::c_void);
            (*data).searchstr = xstrdup(arg0);
            if window_copy_search_up(wme, 0 as ::core::ffi::c_int) == 0 {
                window_copy_clear_marks(wme);
                return window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW;
            }
        }
        _ => {}
    }
    return action;
}
unsafe fn window_copy_do_refresh(mut wme: *mut window_mode_entry, mut follow: ::core::ffi::c_int) {
    let mut wp: *mut window_pane = (*wme).swp;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let oy_from_top: u32;
    let old_history_size = {
        let backing = &*(*data).backing;
        let backing_grid = &*backing.grid;
        backing_grid.history_size
    };
    if (*data).oy > old_history_size {
        (*data).oy = old_history_size;
    }
    oy_from_top = old_history_size - (*data).oy;
    if window_copy_sync_backing(wme) == 0 {
        screen_free((*data).backing);
        drop(Box::from_raw((*data).backing));
        (*data).backing = window_copy_clone_screen(
            &raw mut (*wp).base,
            &raw mut (*data).screen,
            ptr::null_mut(),
            ptr::null_mut(),
            ((*wme).swp != (*wme).wp) as ::core::ffi::c_int,
        );
    }
    let backing = &*(*data).backing;
    let backing_grid = &*backing.grid;
    if follow != 0 {
        let data_ref = &*data;
        let screen = &data_ref.screen;
        let screen_grid = &*screen.grid;
        (*data).cy = screen_grid.height - 1;
        (*data).cx = window_copy_cursor_limit(
            wme,
            window_copy_visible_row(backing_grid.history_size, 0, (*data).cy),
            0 as ::core::ffi::c_int,
        );
        (*data).oy = 0 as u_int;
    } else if oy_from_top <= backing_grid.history_size {
        (*data).oy = backing_grid.history_size - oy_from_top;
    } else {
        (*data).cy = 0 as u_int;
        (*data).oy = backing_grid.history_size;
    }
    window_copy_sync_snapshot(
        data,
        (*wp)
            .base
            .grid,
    );
    window_copy_size_changed(wme);
}
unsafe fn window_copy_refresh_arm(mut wme: *mut window_mode_entry) {
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    if (*data).refresh_active != 0 {
        window_copy_arm_deadline(wme, DeadlineKind::CopyRefresh);
    }
}
unsafe fn window_copy_refresh_allowed(mut wme: *mut window_mode_entry) -> ::core::ffi::c_int {
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    if (*data).viewmode != 0 || (*wme).swp != (*wme).wp {
        return 0 as ::core::ffi::c_int;
    }
    return 1 as ::core::ffi::c_int;
}
unsafe fn window_copy_handle_refresh_deadline(mut wme: *mut window_mode_entry) {
    let mut wp: *mut window_pane = (*wme).wp;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut follow: ::core::ffi::c_int = 0;
    if (*wp).current_mode() != wme || (*data).refresh_active == 0 {
        return;
    }
    if (*wp)
        .flags
        .contains(crate::mux::window::PaneFlags::UNSEENCHANGES)
        && (*data)
            .screen
            .sel
            .is_none()
        && (*data)
            .cursordrag
            .0
            == CopyCursorDrag::CURSORDRAG_NONE.0
    {
        let data_ref = &*data;
        let screen = &data_ref.screen;
        let screen_grid = &*screen.grid;
        follow = (data_ref.oy == 0 && data_ref.cy == screen_grid.height - 1) as i32;
        window_copy_do_refresh(wme, follow);
        window_copy_redraw_screen(wme);
        (*wp)
            .flags
            .insert(crate::mux::window::PaneFlags::REDRAW);
        (*wp)
            .flags
            .remove(crate::mux::window::PaneFlags::UNSEENCHANGES);
    }
    window_copy_refresh_arm(wme);
}
pub(crate) unsafe fn window_copy_handle_deadline(wme: *mut window_mode_entry, due: DueDeadline) {
    let (_, owner) = window_copy_deadline_owner(wme);
    if due.owner != owner {
        return;
    }
    match due.kind {
        DeadlineKind::CopyDrag => window_copy_handle_drag_deadline(wme),
        DeadlineKind::CopyRefresh => window_copy_handle_refresh_deadline(wme),
        _ => {}
    }
}
unsafe fn window_copy_refresh_start(mut wme: *mut window_mode_entry) {
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    if window_copy_refresh_allowed(wme) == 0 || (*data).refresh_active != 0 {
        return;
    }
    (*data).refresh_active = 1 as ::core::ffi::c_int;
    window_copy_refresh_arm(wme);
}
unsafe fn window_copy_refresh_stop(mut wme: *mut window_mode_entry) {
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    (*data).refresh_active = 0 as ::core::ffi::c_int;
    let (core, owner) = window_copy_deadline_owner(wme);
    core.disarm(owner, DeadlineKind::CopyRefresh);
}
unsafe fn window_copy_cmd_refresh_now(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut wp: *mut window_pane = (*wme).wp;
    let mut follow: ::core::ffi::c_int = 0;
    if window_copy_refresh_allowed(wme) == 0 {
        return window_copy_cmd_action::WINDOW_COPY_CMD_NOTHING;
    }
    let data_ref = &*data;
    let screen = &data_ref.screen;
    let screen_grid = &*screen.grid;
    follow = (data_ref.oy == 0 && data_ref.cy == screen_grid.height - 1) as i32;
    window_copy_do_refresh(wme, follow);
    (*wp)
        .flags
        .remove(crate::mux::window::PaneFlags::UNSEENCHANGES);
    return window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW;
}
unsafe fn window_copy_cmd_refresh_on(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_refresh_start((*cs).wme);
    return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_refresh_off(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_refresh_stop((*cs).wme);
    return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_refresh_toggle(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>((*cs).wme);
    if (*data).refresh_active != 0 {
        window_copy_refresh_stop((*cs).wme);
    } else {
        window_copy_refresh_start((*cs).wme);
    }
    return window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
}
unsafe fn window_copy_cmd_recentre_top_bottom(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    let mut wme: *mut window_mode_entry = (*cs).wme;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut cy: u_int = (*data).cy;
    let mut oy: u_int = (*data).oy;
    let data_ref = &*data;
    let screen = &data_ref.screen;
    let screen_grid = &*screen.grid;
    let mut sy: u32 = screen_grid.height - 1;
    let mut sm: u32 = sy / 2;
    let mut backing_row: u_int = 0;
    let mut target: CopyRecentreTarget = CopyRecentreTarget::MIDDLE;
    let backing = &*data_ref.backing;
    let backing_grid = &*backing.grid;
    backing_row = backing_grid.history_size - (*data).oy + cy;
    if (*data).recentre_line != backing_row {
        (*data).recentre_state = CopyRecentreState::RECENTRE_MIDDLE;
        (*data).recentre_line = backing_row;
    }
    match (*data).recentre_state {
        CopyRecentreState::RECENTRE_MIDDLE => {
            (*data).recentre_state = CopyRecentreState::RECENTRE_TOP;
            target = CopyRecentreTarget::MIDDLE;
        }
        CopyRecentreState::RECENTRE_TOP => {
            (*data).recentre_state = CopyRecentreState::RECENTRE_BOTTOM;
            target = CopyRecentreTarget::TOP;
        }
        CopyRecentreState::RECENTRE_BOTTOM | _ => {
            (*data).recentre_state = CopyRecentreState::RECENTRE_MIDDLE;
            target = CopyRecentreTarget::BOTTOM;
        }
    }
    oy = (*data).oy;
    match target {
        CopyRecentreTarget::MIDDLE => {
            if cy < sm {
                window_copy_scroll_down(wme, sm - cy);
            } else if cy > sm {
                window_copy_scroll_up(wme, cy - sm);
            }
            if (*data).oy != oy {
                (*data).cy = cy + (*data).oy - oy;
            }
        }
        CopyRecentreTarget::TOP => {
            window_copy_scroll_up(wme, cy);
            (*data).cy = cy - (oy - (*data).oy);
        }
        CopyRecentreTarget::BOTTOM => {
            window_copy_scroll_down(wme, sy - cy);
            (*data).cy = cy + (*data).oy - oy;
        }
        _ => {}
    }
    window_copy_update_selection_view(wme, 0 as ::core::ffi::c_int, 0 as ::core::ffi::c_int);
    return window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW;
}
unsafe fn window_copy_cmd_line_numbers_on(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_set_line_numbers1((*cs).wme, 1 as ::core::ffi::c_int, 1 as ::core::ffi::c_int);
    return window_copy_cmd_action::WINDOW_COPY_CMD_NOTHING;
}
unsafe fn window_copy_cmd_line_numbers_off(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_set_line_numbers1((*cs).wme, 0 as ::core::ffi::c_int, 0 as ::core::ffi::c_int);
    return window_copy_cmd_action::WINDOW_COPY_CMD_NOTHING;
}
unsafe fn window_copy_cmd_line_numbers_toggle(mut cs: *mut window_copy_cmd_state) -> window_copy_cmd_action {
    window_copy_set_line_numbers1(
        (*cs).wme,
        (window_copy_line_numbers_active((*cs).wme) == 0) as ::core::ffi::c_int,
        1 as ::core::ffi::c_int,
    );
    return window_copy_cmd_action::WINDOW_COPY_CMD_NOTHING;
}
// Keep each command's original argument template and handler together while
// turning the translated pointer table into immutable Rust metadata.
macro_rules! copy_commands {
    ($(
        CopyCommandSpec {
            command: $name:literal .as_ptr() as *const ::core::ffi::c_char,
            minargs: $minargs:expr,
            maxargs: $maxargs:expr,
            args: $args:expr,
            flags: $flags:expr,
            clear: $clear:expr,
            f: Some($handler:ident $(,)?),
        },
    )*) => {
        [$(CopyCommand {
            name: match CStr::from_bytes_with_nul($name) {
                Ok(name) => name,
                Err(_) => panic!("copy command name must be NUL terminated"),
            },
            minargs: $minargs,
            maxargs: $maxargs,
            args: $args,
            readonly: $flags != 0,
            clear: $clear,
            handler: |state| unsafe { $handler(state) },
        },)*]
    };
}

static window_copy_cmd_table: [CopyCommand; 99] = copy_commands![
    CopyCommandSpec {
        command: b"append-selection\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_append_selection),
    },
    CopyCommandSpec {
        command: b"append-selection-and-cancel\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_append_selection_and_cancel),
    },
    CopyCommandSpec {
        command: b"back-to-indentation\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_back_to_indentation),
    },
    CopyCommandSpec {
        command: b"begin-selection\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_begin_selection),
    },
    CopyCommandSpec {
        command: b"bottom-line\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_bottom_line),
    },
    CopyCommandSpec {
        command: b"cancel\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_cancel,),
    },
    CopyCommandSpec {
        command: b"clear-selection\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_clear_selection),
    },
    CopyCommandSpec {
        command: b"copy-end-of-line\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"CP",
            lower: 0 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_end_of_line),
    },
    CopyCommandSpec {
        command: b"copy-end-of-line-and-cancel\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"CP",
            lower: 0 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_end_of_line_and_cancel),
    },
    CopyCommandSpec {
        command: b"copy-pipe-end-of-line\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"CP",
            lower: 0 as ::core::ffi::c_int,
            upper: 2 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_pipe_end_of_line),
    },
    CopyCommandSpec {
        command: b"copy-pipe-end-of-line-and-cancel\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"CP",
            lower: 0 as ::core::ffi::c_int,
            upper: 2 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_pipe_end_of_line_and_cancel),
    },
    CopyCommandSpec {
        command: b"copy-line\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"CP",
            lower: 0 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_line),
    },
    CopyCommandSpec {
        command: b"copy-line-and-cancel\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"CP",
            lower: 0 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_line_and_cancel),
    },
    CopyCommandSpec {
        command: b"copy-pipe-line\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"CP",
            lower: 0 as ::core::ffi::c_int,
            upper: 2 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_pipe_line),
    },
    CopyCommandSpec {
        command: b"copy-pipe-line-and-cancel\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"CP",
            lower: 0 as ::core::ffi::c_int,
            upper: 2 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_pipe_line_and_cancel),
    },
    CopyCommandSpec {
        command: b"copy-pipe-no-clear\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"CP",
            lower: 0 as ::core::ffi::c_int,
            upper: 2 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_copy_pipe_no_clear),
    },
    CopyCommandSpec {
        command: b"copy-pipe\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"CP",
            lower: 0 as ::core::ffi::c_int,
            upper: 2 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_pipe),
    },
    CopyCommandSpec {
        command: b"copy-pipe-and-cancel\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"CP",
            lower: 0 as ::core::ffi::c_int,
            upper: 2 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_pipe_and_cancel),
    },
    CopyCommandSpec {
        command: b"copy-selection-no-clear\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"CP",
            lower: 0 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_copy_selection_no_clear),
    },
    CopyCommandSpec {
        command: b"copy-selection\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"CP",
            lower: 0 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_selection),
    },
    CopyCommandSpec {
        command: b"copy-selection-and-cancel\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"CP",
            lower: 0 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_copy_selection_and_cancel),
    },
    CopyCommandSpec {
        command: b"cursor-down\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_cursor_down),
    },
    CopyCommandSpec {
        command: b"cursor-down-and-cancel\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_cursor_down_and_cancel),
    },
    CopyCommandSpec {
        command: b"cursor-left\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_cursor_left),
    },
    CopyCommandSpec {
        command: b"cursor-right\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_cursor_right),
    },
    CopyCommandSpec {
        command: b"cursor-up\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_cursor_up),
    },
    CopyCommandSpec {
        command: b"cursor-centre-vertical\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_centre_vertical),
    },
    CopyCommandSpec {
        command: b"cursor-centre-horizontal\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_centre_horizontal),
    },
    CopyCommandSpec {
        command: b"end-of-line\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_end_of_line),
    },
    CopyCommandSpec {
        command: b"goto-line\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 1 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_goto_line),
    },
    CopyCommandSpec {
        command: b"halfpage-down\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_halfpage_down),
    },
    CopyCommandSpec {
        command: b"halfpage-down-and-cancel\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_halfpage_down_and_cancel),
    },
    CopyCommandSpec {
        command: b"halfpage-up\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_halfpage_up),
    },
    CopyCommandSpec {
        command: b"history-bottom\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_history_bottom),
    },
    CopyCommandSpec {
        command: b"history-top\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_history_top),
    },
    CopyCommandSpec {
        command: b"jump-again\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_jump_again),
    },
    CopyCommandSpec {
        command: b"jump-backward\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 1 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_jump_backward),
    },
    CopyCommandSpec {
        command: b"jump-forward\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 1 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_jump_forward),
    },
    CopyCommandSpec {
        command: b"jump-reverse\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_jump_reverse),
    },
    CopyCommandSpec {
        command: b"jump-to-backward\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 1 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_jump_to_backward),
    },
    CopyCommandSpec {
        command: b"jump-to-forward\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 1 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_jump_to_forward),
    },
    CopyCommandSpec {
        command: b"jump-to-mark\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_jump_to_mark),
    },
    CopyCommandSpec {
        command: b"line-numbers-on\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_line_numbers_on),
    },
    CopyCommandSpec {
        command: b"line-numbers-off\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_line_numbers_off),
    },
    CopyCommandSpec {
        command: b"line-numbers-toggle\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_line_numbers_toggle),
    },
    CopyCommandSpec {
        command: b"next-prompt\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"o",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_next_prompt),
    },
    CopyCommandSpec {
        command: b"previous-prompt\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"o",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_previous_prompt),
    },
    CopyCommandSpec {
        command: b"middle-line\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_middle_line),
    },
    CopyCommandSpec {
        command: b"next-matching-bracket\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_next_matching_bracket),
    },
    CopyCommandSpec {
        command: b"next-paragraph\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_next_paragraph),
    },
    CopyCommandSpec {
        command: b"next-space\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_next_space),
    },
    CopyCommandSpec {
        command: b"next-space-end\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_next_space_end),
    },
    CopyCommandSpec {
        command: b"next-word\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_next_word),
    },
    CopyCommandSpec {
        command: b"next-word-end\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_next_word_end),
    },
    CopyCommandSpec {
        command: b"other-end\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_other_end),
    },
    CopyCommandSpec {
        command: b"page-down\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_page_down),
    },
    CopyCommandSpec {
        command: b"page-down-and-cancel\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_page_down_and_cancel),
    },
    CopyCommandSpec {
        command: b"page-up\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_page_up),
    },
    CopyCommandSpec {
        command: b"pipe-no-clear\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_pipe_no_clear),
    },
    CopyCommandSpec {
        command: b"pipe\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_pipe,),
    },
    CopyCommandSpec {
        command: b"pipe-and-cancel\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_pipe_and_cancel),
    },
    CopyCommandSpec {
        command: b"previous-matching-bracket\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_previous_matching_bracket),
    },
    CopyCommandSpec {
        command: b"previous-paragraph\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_previous_paragraph),
    },
    CopyCommandSpec {
        command: b"previous-space\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_previous_space),
    },
    CopyCommandSpec {
        command: b"previous-word\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_previous_word),
    },
    CopyCommandSpec {
        command: b"recentre-top-bottom\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_recentre_top_bottom),
    },
    CopyCommandSpec {
        command: b"rectangle-on\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_rectangle_on),
    },
    CopyCommandSpec {
        command: b"rectangle-off\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_rectangle_off),
    },
    CopyCommandSpec {
        command: b"rectangle-toggle\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_rectangle_toggle),
    },
    CopyCommandSpec {
        command: b"refresh-on\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_refresh_on),
    },
    CopyCommandSpec {
        command: b"refresh-off\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_refresh_off),
    },
    CopyCommandSpec {
        command: b"refresh-now\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_refresh_now),
    },
    CopyCommandSpec {
        command: b"refresh-toggle\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_refresh_toggle),
    },
    CopyCommandSpec {
        command: b"scroll-bottom\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_scroll_bottom),
    },
    CopyCommandSpec {
        command: b"scroll-down\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_scroll_down),
    },
    CopyCommandSpec {
        command: b"scroll-down-and-cancel\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_scroll_down_and_cancel),
    },
    CopyCommandSpec {
        command: b"scroll-exit-on\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_scroll_exit_on),
    },
    CopyCommandSpec {
        command: b"scroll-exit-off\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_scroll_exit_off),
    },
    CopyCommandSpec {
        command: b"scroll-exit-toggle\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_scroll_exit_toggle),
    },
    CopyCommandSpec {
        command: b"scroll-middle\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_scroll_middle),
    },
    CopyCommandSpec {
        command: b"scroll-to-mouse\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"e",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_scroll_to_mouse),
    },
    CopyCommandSpec {
        command: b"scroll-top\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_scroll_top),
    },
    CopyCommandSpec {
        command: b"scroll-up\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_scroll_up),
    },
    CopyCommandSpec {
        command: b"search-again\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_search_again),
    },
    CopyCommandSpec {
        command: b"search-backward\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_search_backward),
    },
    CopyCommandSpec {
        command: b"search-backward-text\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_search_backward_text),
    },
    CopyCommandSpec {
        command: b"search-backward-incremental\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 1 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_search_backward_incremental),
    },
    CopyCommandSpec {
        command: b"search-forward\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_search_forward),
    },
    CopyCommandSpec {
        command: b"search-forward-text\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_search_forward_text),
    },
    CopyCommandSpec {
        command: b"search-forward-incremental\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 1 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_search_forward_incremental),
    },
    CopyCommandSpec {
        command: b"search-reverse\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_search_reverse),
    },
    CopyCommandSpec {
        command: b"select-line\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_select_line),
    },
    CopyCommandSpec {
        command: b"select-word\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_select_word),
    },
    CopyCommandSpec {
        command: b"selection-mode\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 1 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_selection_mode),
    },
    CopyCommandSpec {
        command: b"set-mark\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_set_mark),
    },
    CopyCommandSpec {
        command: b"start-of-line\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_start_of_line),
    },
    CopyCommandSpec {
        command: b"stop-selection\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: 0 as ::core::ffi::c_int,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_ALWAYS,
        f: Some(window_copy_cmd_stop_selection),
    },
    CopyCommandSpec {
        command: b"toggle-position\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_NEVER,
        f: Some(window_copy_cmd_toggle_position),
    },
    CopyCommandSpec {
        command: b"top-line\0".as_ptr() as *const ::core::ffi::c_char,
        minargs: 0,
        maxargs: 0,
        args: args_parse {
            template: c"",
            lower: 0 as ::core::ffi::c_int,
            upper: 0 as ::core::ffi::c_int,
            cb: None,
        },
        flags: WINDOW_COPY_CMD_FLAG_READONLY,
        clear: window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY,
        f: Some(window_copy_cmd_top_line),
    },
];
pub const WINDOW_COPY_CMD_FLAG_READONLY: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
unsafe fn window_copy_command(
    mut wme: *mut window_mode_entry,
    mut c: *mut client,
    mut s: *mut session,
    mut wl: *mut winlink,
    mut args: *mut Args,
    mut m: *mut MouseEvent,
) {
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut wp: *mut window_pane = (*wme).wp;
    let mut cs = window_copy_cmd_state {
        wme,
        args,
        wargs: ptr::null_mut(),
        m,
        c,
        s,
        wl,
    };
    if args_count(args) == 0 {
        return;
    }
    let command = CStr::from_ptr(args_string(args, 0));
    if !m.is_null()
        && (*m).valid
        && !((*m).button & MOUSE_MASK_BUTTONS as u_int == MOUSE_WHEEL_UP as u_int
            || (*m).button & MOUSE_MASK_BUTTONS as u_int == MOUSE_WHEEL_DOWN as u_int)
    {
        window_copy_move_mouse(m);
    }
    let mut action = window_copy_cmd_action::WINDOW_COPY_CMD_MOVE;
    let mut clear = window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_NEVER;
    for entry in &window_copy_cmd_table {
        if entry.name != command {
            continue;
        }
        if !c.is_null() && (*c).flags & CLIENT_READONLY as uint64_t != 0 && !entry.readonly {
            status_message_set(c, -1, 1, 0, 0, |message| message.bytes(b"client is read-only"));
            return;
        }
        cs.wargs = match args_parse(&entry.args, args_values(args)) {
            Ok(parsed) => Box::into_raw(parsed),
            Err(_) => break,
        };
        clear = entry.clear;
        action = (entry.handler)(&mut cs);
        drop(Box::from_raw(cs.wargs));
        cs.wargs = ptr::null_mut();
        break;
    }
    if !command
        .to_bytes()
        .starts_with(b"search-")
        && !(*data)
            .searchmark
            .is_null()
    {
        let pane = &*wp;
        let window = &*pane.window();
        let keys = options_get_number(window.options, c"mode-keys".as_ptr()) as i32;
        if clear == window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_EMACS_ONLY && keys == MODEKEY_VI {
            clear = window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_NEVER;
        }
        if clear != window_copy_cmd_clear::WINDOW_COPY_CMD_CLEAR_NEVER {
            window_copy_clear_marks(wme);
            (*data).searchy = -1 as ::core::ffi::c_int;
            (*data).searchx = (*data).searchy;
        }
        if action.0 == window_copy_cmd_action::WINDOW_COPY_CMD_MOVE.0 {
            action = window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW;
        }
    }
    (*wme).prefix = 1 as u_int;
    if action.0 == window_copy_cmd_action::WINDOW_COPY_CMD_CANCEL.0 {
        window_pane_reset_mode(wp);
    } else if action.0 == window_copy_cmd_action::WINDOW_COPY_CMD_REDRAW.0 {
        window_copy_redraw_screen(wme);
    } else if action.0 == window_copy_cmd_action::WINDOW_COPY_CMD_MOVE.0 {
        window_copy_redraw_lines(wme, 0 as u_int, 1 as u_int);
    }
}
unsafe fn window_copy_scroll_to(
    mut wme: *mut window_mode_entry,
    mut px: u_int,
    mut py: u_int,
    mut no_redraw: ::core::ffi::c_int,
) {
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let backing = &*(*data).backing;
    let mut gd: *mut Grid = backing.grid;
    let mut offset: u_int = 0;
    let mut gap: u_int = 0;
    let mut old_oy: u_int = (*data).oy;
    (*data).cx = px;
    let view_top = (*gd).history_size - (*data).oy;
    if py >= view_top && py < view_top + (*gd).height {
        (*data).cy = py - view_top;
    } else {
        gap = (*gd).height / 4;
        if py < (*gd).height {
            offset = 0 as u_int;
            (*data).cy = py;
        } else if py > (*gd).history_size + (*gd).height - gap {
            offset = (*gd).history_size;
            (*data).cy = py - (*gd).history_size;
        } else {
            offset = py + gap - (*gd).height;
            (*data).cy = py - offset;
        }
        (*data).oy = (*gd).history_size - offset;
    }
    if no_redraw == 0
        && !(*data)
            .searchmark
            .is_null()
        && (*data).timeout == 0
    {
        window_copy_search_marks(wme, ptr::null_mut(), (*data).searchregex, 1 as ::core::ffi::c_int);
    }
    window_copy_update_selection(wme, 1 as ::core::ffi::c_int, 0 as ::core::ffi::c_int);
    if (*data).oy != old_oy {
        window_pane_scrollbar_show((*wme).wp, 1 as ::core::ffi::c_int);
    }
    if no_redraw == 0 {
        window_copy_redraw_screen(wme);
    }
}
unsafe fn window_copy_search_compare(
    mut gd: *mut Grid,
    mut px: u_int,
    mut py: u_int,
    mut sgd: *mut Grid,
    mut spx: u_int,
    mut cis: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let mut gc: Cell = Cell::default();
    let mut sgc: Cell = Cell::default();
    let mut ud: *const Utf8Char = ptr::null();
    let mut sud: *const Utf8Char = ptr::null();
    grid_get_cell(gd, px, py, &raw mut gc);
    ud = &raw mut gc.character;
    grid_get_cell(sgd, spx, 0 as u_int, &raw mut sgc);
    sud = &raw mut sgc.character;
    if (*sud).first_byte() as ::core::ffi::c_int == '\t' as ::core::ffi::c_int
        && (*sud).len() as ::core::ffi::c_int == 1 as ::core::ffi::c_int
        && gc
            .flags
            .contains(CellFlags::TAB)
    {
        return 1 as ::core::ffi::c_int;
    }
    if (*ud).len() as ::core::ffi::c_int != (*sud).len() as ::core::ffi::c_int
        || (*ud).width() as ::core::ffi::c_int != (*sud).width() as ::core::ffi::c_int
    {
        return 0 as ::core::ffi::c_int;
    }
    if cis != 0 && (*ud).len() as ::core::ffi::c_int == 1 as ::core::ffi::c_int {
        return (tolower((*ud).first_byte() as ::core::ffi::c_int) == (*sud).first_byte() as ::core::ffi::c_int)
            as ::core::ffi::c_int;
    }
    return (memcmp(
        (*ud).as_ptr() as *const ::core::ffi::c_void,
        (*sud).as_ptr() as *const ::core::ffi::c_void,
        (*ud).len() as size_t,
    ) == 0 as ::core::ffi::c_int) as ::core::ffi::c_int;
}
unsafe fn window_copy_search_lr(
    mut gd: *mut Grid,
    mut sgd: *mut Grid,
    mut ppx: *mut u_int,
    mut py: u_int,
    mut first: u_int,
    mut last: u_int,
    mut cis: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let mut ax: u_int = 0;
    let mut bx: u_int = 0;
    let mut px: u_int = 0;
    let mut pywrap: u_int = 0;
    let mut endline: u_int = 0;
    let mut padding: u_int = 0;
    let mut matched: ::core::ffi::c_int = 0;
    let mut gl: *mut Line = ptr::null_mut();
    let mut gc: Cell = Cell::default();
    // Copy-mode -s can trim every visible blank line, leaving no final row.
    endline = ((*gd).history_size + (*gd).height).wrapping_sub(1);
    ax = first;
    while ax < last {
        padding = 0 as u_int;
        bx = 0 as u_int;
        while bx < (*sgd).width {
            px = ax + bx + padding;
            pywrap = py;
            while px >= (*gd).width && pywrap < endline {
                gl = grid_get_line(gd, pywrap);
                if !(*gl)
                    .flags
                    .contains(LineFlags::WRAPPED)
                {
                    break;
                }
                px -= (*gd).width;
                pywrap += 1;
            }
            if px < padding || px - padding >= (*gd).width {
                break;
            }
            grid_get_cell(gd, px, pywrap, &raw mut gc);
            if gc
                .flags
                .contains(CellFlags::TAB)
            {
                padding += u32::from(
                    gc.character
                        .width()
                        - 1,
                );
            }
            matched = window_copy_search_compare(gd, px, pywrap, sgd, bx, cis);
            if matched == 0 {
                break;
            }
            bx += 1;
        }
        if bx == (*sgd).width {
            *ppx = ax;
            return 1 as ::core::ffi::c_int;
        }
        ax += 1;
    }
    return 0 as ::core::ffi::c_int;
}
unsafe fn window_copy_search_rl(
    mut gd: *mut Grid,
    mut sgd: *mut Grid,
    mut ppx: *mut u_int,
    mut py: u_int,
    mut first: u_int,
    mut last: u_int,
    mut cis: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let mut ax: u_int = 0;
    let mut bx: u_int = 0;
    let mut px: u_int = 0;
    let mut pywrap: u_int = 0;
    let mut endline: u_int = 0;
    let mut padding: u_int = 0;
    let mut matched: ::core::ffi::c_int = 0;
    let mut gl: *mut Line = ptr::null_mut();
    let mut gc: Cell = Cell::default();
    // Copy-mode -s can trim every visible blank line, leaving no final row.
    endline = ((*gd).history_size + (*gd).height).wrapping_sub(1);
    ax = last;
    while ax > first {
        padding = 0 as u_int;
        bx = 0 as u_int;
        while bx < (*sgd).width {
            px = ax - 1 + bx + padding;
            pywrap = py;
            while px >= (*gd).width && pywrap < endline {
                gl = grid_get_line(gd, pywrap);
                if !(*gl)
                    .flags
                    .contains(LineFlags::WRAPPED)
                {
                    break;
                }
                px -= (*gd).width;
                pywrap += 1;
            }
            if px < padding || px - padding >= (*gd).width {
                break;
            }
            grid_get_cell(gd, px, pywrap, &raw mut gc);
            if gc
                .flags
                .contains(CellFlags::TAB)
            {
                padding += u32::from(
                    gc.character
                        .width()
                        - 1,
                );
            }
            matched = window_copy_search_compare(gd, px, pywrap, sgd, bx, cis);
            if matched == 0 {
                break;
            }
            bx += 1;
        }
        if bx == (*sgd).width {
            *ppx = ax - 1;
            return 1 as ::core::ffi::c_int;
        }
        ax -= 1;
    }
    return 0 as ::core::ffi::c_int;
}
unsafe fn window_copy_search_lr_regex(
    mut gd: *mut Grid,
    mut ppx: *mut u_int,
    mut psx: *mut u_int,
    mut py: u_int,
    mut first: u_int,
    mut last: u_int,
    mut reg: *mut regex_t,
) -> ::core::ffi::c_int {
    let mut eflags: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut endline: u_int = 0;
    let mut foundx: u_int = 0;
    let mut foundy: u_int = 0;
    let mut len: u_int = 0;
    let mut pywrap: u_int = 0;
    let mut size: u_int = 1 as u_int;
    let mut buf: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut regmatch: regmatch_t = regmatch_t {
        rm_so: 0,
        rm_eo: 0,
    };
    let mut gl: *mut Line = ptr::null_mut();
    if first >= last {
        return 0 as ::core::ffi::c_int;
    }
    if first != 0 as u_int {
        eflags |= REG_NOTBOL;
    }
    buf = xmalloc(size as size_t) as *mut ::core::ffi::c_char;
    *buf.offset(0isize) = '\0' as ::core::ffi::c_char;
    buf = window_copy_stringify(gd, py, first, (*gd).width, buf, &raw mut size);
    len = (*gd).width - first;
    // Copy-mode -s can trim every visible blank line, leaving no final row.
    endline = ((*gd).history_size + (*gd).height).wrapping_sub(1);
    pywrap = py;
    while !buf.is_null() && pywrap < endline && len < WINDOW_COPY_SEARCH_MAX_LINE as u_int {
        gl = grid_get_line(gd, pywrap);
        if !(*gl)
            .flags
            .contains(LineFlags::WRAPPED)
        {
            break;
        }
        pywrap += 1;
        buf = window_copy_stringify(gd, pywrap, 0 as u_int, (*gd).width, buf, &raw mut size);
        len += (*gd).width;
    }
    if regexec(reg, buf, 1 as size_t, &raw mut regmatch, eflags) == 0 as ::core::ffi::c_int
        && regmatch.rm_so != regmatch.rm_eo
    {
        foundx = first;
        foundy = py;
        window_copy_cstrtocellpos(
            gd,
            len,
            &raw mut foundx,
            &raw mut foundy,
            buf.offset(regmatch.rm_so as isize),
        );
        if foundy == py && foundx < last {
            *ppx = foundx;
            len -= foundx - first;
            window_copy_cstrtocellpos(
                gd,
                len,
                &raw mut foundx,
                &raw mut foundy,
                buf.offset(regmatch.rm_eo as isize),
            );
            *psx = foundx;
            while foundy > py {
                *psx += (*gd).width;
                foundy -= 1;
            }
            *psx -= *ppx;
            free(buf as *mut ::core::ffi::c_void);
            return 1 as ::core::ffi::c_int;
        }
    }
    free(buf as *mut ::core::ffi::c_void);
    *ppx = 0 as u_int;
    *psx = 0 as u_int;
    return 0 as ::core::ffi::c_int;
}
unsafe fn window_copy_search_rl_regex(
    mut gd: *mut Grid,
    mut ppx: *mut u_int,
    mut psx: *mut u_int,
    mut py: u_int,
    mut first: u_int,
    mut last: u_int,
    mut reg: *mut regex_t,
) -> ::core::ffi::c_int {
    let mut eflags: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut endline: u_int = 0;
    let mut len: u_int = 0;
    let mut pywrap: u_int = 0;
    let mut size: u_int = 1 as u_int;
    let mut buf: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut gl: *mut Line = ptr::null_mut();
    if first != 0 as u_int {
        eflags |= REG_NOTBOL;
    }
    buf = xmalloc(size as size_t) as *mut ::core::ffi::c_char;
    *buf.offset(0isize) = '\0' as ::core::ffi::c_char;
    buf = window_copy_stringify(gd, py, first, (*gd).width, buf, &raw mut size);
    len = (*gd).width - first;
    // Copy-mode -s can trim every visible blank line, leaving no final row.
    endline = ((*gd).history_size + (*gd).height).wrapping_sub(1);
    pywrap = py;
    while !buf.is_null() && pywrap < endline && len < WINDOW_COPY_SEARCH_MAX_LINE as u_int {
        gl = grid_get_line(gd, pywrap);
        if !(*gl)
            .flags
            .contains(LineFlags::WRAPPED)
        {
            break;
        }
        pywrap += 1;
        buf = window_copy_stringify(gd, pywrap, 0 as u_int, (*gd).width, buf, &raw mut size);
        len += (*gd).width;
    }
    if window_copy_last_regex(gd, py, first, last, len, ppx, psx, buf, reg, eflags) != 0 {
        free(buf as *mut ::core::ffi::c_void);
        return 1 as ::core::ffi::c_int;
    }
    free(buf as *mut ::core::ffi::c_void);
    *ppx = 0 as u_int;
    *psx = 0 as u_int;
    return 0 as ::core::ffi::c_int;
}
unsafe fn window_copy_cellstring(
    gl: *const Line,
    px: u32,
    size: *mut usize,
    allocated: *mut i32,
) -> *const ::core::ffi::c_char {
    if px >= (*gl).stored_cell_count() {
        *size = 1;
        *allocated = 0;
        return b" \0".as_ptr() as *const ::core::ffi::c_char;
    }
    let gce = (*gl).packed_cell(px);
    if gce
        .flags()
        .bits()
        & CellFlags::PADDING.bits()
        != 0
    {
        *size = 0;
        *allocated = 0;
        return ptr::null();
    }
    if gce
        .flags()
        .bits()
        & CellFlags::EXTENDED.bits()
        == 0
    {
        *size = 1;
        *allocated = 0;
        return gce.character() as *const u8 as *const ::core::ffi::c_char;
    }
    if gce
        .flags()
        .bits()
        & CellFlags::TAB.bits()
        != 0
    {
        *size = 1;
        *allocated = 0;
        return b"\t\0".as_ptr() as *const ::core::ffi::c_char;
    }
    let mut character = Utf8Char::EMPTY;
    utf8_to_data((*gl).extended_character(gce), &raw mut character);
    let decoded = &character;
    if decoded.len() == 0 {
        *size = 0;
        *allocated = 0;
        return ptr::null();
    }
    *size = decoded.len();
    *allocated = 1;
    let copy = xmalloc(decoded.len()) as *mut ::core::ffi::c_char;
    memcpy(copy as *mut ::core::ffi::c_void, decoded.as_ptr() as *const ::core::ffi::c_void, decoded.len());
    return copy;
}
unsafe fn window_copy_last_regex(
    mut gd: *mut Grid,
    mut py: u_int,
    mut first: u_int,
    mut last: u_int,
    mut len: u_int,
    mut ppx: *mut u_int,
    mut psx: *mut u_int,
    mut buf: *const ::core::ffi::c_char,
    mut preg: *const regex_t,
    mut eflags: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let mut foundx: u_int = 0;
    let mut foundy: u_int = 0;
    let mut oldx: u_int = 0;
    let mut px: u_int = 0 as u_int;
    let mut savepx: u_int = 0;
    let mut savesx: u_int = 0 as u_int;
    let mut regmatch: regmatch_t = regmatch_t {
        rm_so: 0,
        rm_eo: 0,
    };
    foundx = first;
    foundy = py;
    oldx = first;
    while regexec(preg, buf.offset(px as isize), 1 as size_t, &raw mut regmatch, eflags)
        == 0 as ::core::ffi::c_int
    {
        if regmatch.rm_so == regmatch.rm_eo {
            break;
        }
        window_copy_cstrtocellpos(
            gd,
            len,
            &raw mut foundx,
            &raw mut foundy,
            buf.offset(px as isize)
                .offset(regmatch.rm_so as isize),
        );
        if foundy > py || foundx >= last {
            break;
        }
        len -= foundx - oldx;
        savepx = foundx;
        window_copy_cstrtocellpos(
            gd,
            len,
            &raw mut foundx,
            &raw mut foundy,
            buf.offset(px as isize)
                .offset(regmatch.rm_eo as isize),
        );
        if foundy > py || foundx >= last {
            *ppx = savepx;
            *psx = foundx;
            while foundy > py {
                *psx += (*gd).width;
                foundy -= 1;
            }
            *psx -= *ppx;
            return 1 as ::core::ffi::c_int;
        } else {
            savesx = foundx - savepx;
            len -= savesx;
            oldx = foundx;
        }
        px += regmatch.rm_eo as u32;
    }
    if savesx > 0 as u_int {
        *ppx = savepx;
        *psx = savesx;
        return 1 as ::core::ffi::c_int;
    } else {
        *ppx = 0 as u_int;
        *psx = 0 as u_int;
        return 0 as ::core::ffi::c_int;
    };
}
unsafe fn window_copy_stringify(
    mut gd: *mut Grid,
    mut py: u_int,
    mut first: u_int,
    mut last: u_int,
    mut buf: *mut ::core::ffi::c_char,
    mut size: *mut u_int,
) -> *mut ::core::ffi::c_char {
    let mut ax: u_int = 0;
    let mut bx: u_int = 0;
    let mut newsize: u_int = *size;
    let mut gl: *const Line = ptr::null();
    let mut d: *const ::core::ffi::c_char = ptr::null();
    let mut bufsize: size_t = 1024 as size_t;
    let mut dlen: size_t = 0;
    let mut allocated: ::core::ffi::c_int = 0;
    while bufsize < newsize as size_t {
        bufsize *= 2;
    }
    buf = xrealloc(buf as *mut ::core::ffi::c_void, bufsize) as *mut ::core::ffi::c_char;
    gl = grid_peek_line(gd, py);
    if gl.is_null() {
        *buf.offset((*size - 1) as isize) = '\0' as ::core::ffi::c_char;
        return buf;
    }
    bx = *size - 1;
    ax = first;
    while ax < last {
        d = window_copy_cellstring(gl, ax, &raw mut dlen, &raw mut allocated);
        newsize += dlen as u32;
        while bufsize < newsize as size_t {
            bufsize *= 2;
            buf = xrealloc(buf as *mut ::core::ffi::c_void, bufsize) as *mut ::core::ffi::c_char;
        }
        if dlen == 1 as size_t {
            let c2rust_fresh0 = bx;
            bx += 1;
            *buf.offset(c2rust_fresh0 as isize) = *d;
        } else if dlen != 0 as size_t {
            ptr::copy_nonoverlapping(d, buf.offset(bx as isize), dlen);
            bx += dlen as u32;
        }
        if allocated != 0 {
            free(d as *mut ::core::ffi::c_void);
        }
        ax += 1;
    }
    *buf.offset((newsize - 1) as isize) = '\0' as ::core::ffi::c_char;
    *size = newsize;
    return buf;
}
unsafe fn window_copy_cstrtocellpos(
    mut gd: *mut Grid,
    mut ncells: u_int,
    mut ppx: *mut u_int,
    mut ppy: *mut u_int,
    mut str: *const ::core::ffi::c_char,
) {
    let mut cell: u_int = 0;
    let mut ccell: u_int = 0;
    let mut px: u_int = 0;
    let mut pywrap: u_int = 0;
    let mut pos: u_int = 0;
    let mut len: u_int = 0;
    let mut r#match: ::core::ffi::c_int = 0;
    let mut gl: *const Line = ptr::null();
    let mut d: *const ::core::ffi::c_char = ptr::null();
    let mut dlen: size_t = 0;
    let mut cells: *mut CopyCellText = ptr::null_mut();
    cells = xreallocarray(NULL, ncells as size_t, size_of::<CopyCellText>()) as *mut CopyCellText;
    cell = 0 as u_int;
    px = *ppx;
    pywrap = *ppy;
    gl = grid_peek_line(gd, pywrap);
    if gl.is_null() {
        free(cells as *mut ::core::ffi::c_void);
        return;
    }
    while cell < ncells {
        (*cells.offset(cell as isize)).d = window_copy_cellstring(
            gl,
            px,
            &raw mut (*cells.offset(cell as isize)).dlen,
            &raw mut (*cells.offset(cell as isize)).allocated,
        );
        cell += 1;
        px += 1;
        if px != (*gd).width {
            continue;
        }
        px = 0 as u_int;
        pywrap += 1;
        gl = grid_peek_line(gd, pywrap);
        if gl.is_null() {
            break;
        }
    }
    ncells = cell;
    cell = 0 as u_int;
    len = strlen(str) as u_int;
    while cell < ncells {
        ccell = cell;
        pos = 0 as u_int;
        r#match = 1 as ::core::ffi::c_int;
        while ccell < ncells {
            if *str.offset(pos as isize) as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
                r#match = 0 as ::core::ffi::c_int;
                break;
            } else {
                d = (*cells.offset(ccell as isize)).d;
                dlen = (*cells.offset(ccell as isize)).dlen;
                if dlen == 1 as size_t {
                    if *str.offset(pos as isize) as ::core::ffi::c_int != *d as ::core::ffi::c_int {
                        r#match = 0 as ::core::ffi::c_int;
                        break;
                    } else {
                        pos += 1;
                    }
                } else {
                    if dlen > (len - pos) as usize {
                        dlen = (len - pos) as usize;
                    }
                    if memcmp(
                        str.offset(pos as isize) as *const ::core::ffi::c_void,
                        d as *const ::core::ffi::c_void,
                        dlen,
                    ) != 0 as ::core::ffi::c_int
                    {
                        r#match = 0 as ::core::ffi::c_int;
                        break;
                    } else {
                        pos += dlen as u32;
                    }
                }
                ccell += 1;
            }
        }
        if r#match != 0 {
            break;
        }
        cell += 1;
    }
    px = *ppx + cell;
    pywrap = *ppy;
    while px >= (*gd).width {
        px -= (*gd).width;
        pywrap += 1;
    }
    *ppx = px;
    *ppy = pywrap;
    cell = 0 as u_int;
    while cell < ncells {
        if (*cells.offset(cell as isize)).allocated != 0 {
            free((*cells.offset(cell as isize)).d as *mut ::core::ffi::c_void);
        }
        cell += 1;
    }
    free(cells as *mut ::core::ffi::c_void);
}
fn window_copy_move_left(grid: &Grid, fx: &mut u_int, fy: &mut u_int, mut wrapflag: ::core::ffi::c_int) {
    if *fx == 0 as u_int {
        if *fy == 0 as u_int {
            if wrapflag != 0 {
                *fx = grid.width - 1;
                // Trimming blank backing rows can leave an empty grid.
                *fy = (grid.history_size + grid.height).wrapping_sub(1);
            }
            return;
        }
        *fx = grid.width - 1;
        *fy -= 1;
    } else {
        *fx -= 1;
    };
}
fn window_copy_move_right(grid: &Grid, fx: &mut u_int, fy: &mut u_int, mut wrapflag: ::core::ffi::c_int) {
    if *fx == grid.width - 1 {
        // Trimming blank backing rows can leave an empty grid.
        if *fy == (grid.history_size + grid.height).wrapping_sub(1) {
            if wrapflag != 0 {
                *fx = 0 as u_int;
                *fy = 0 as u_int;
            }
            return;
        }
        *fx = 0 as u_int;
        *fy += 1;
    } else {
        *fx += 1;
    };
}
unsafe fn window_copy_is_lowercase(mut ptr: *const ::core::ffi::c_char) -> ::core::ffi::c_int {
    while *ptr as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
        if *ptr as ::core::ffi::c_int != tolower(*ptr as u_char as ::core::ffi::c_int) {
            return 0 as ::core::ffi::c_int;
        }
        ptr = ptr.offset(1);
    }
    return 1 as ::core::ffi::c_int;
}
unsafe fn window_copy_search_back_overlap(
    mut gd: *mut Grid,
    mut preg: *mut regex_t,
    mut ppx: *mut u_int,
    mut psx: *mut u_int,
    mut ppy: *mut u_int,
    mut endline: u_int,
) {
    let mut endx: u_int = 0;
    let mut endy: u32;
    let mut oldendx: u_int = 0;
    let mut oldendy: u32;
    let mut px: u_int = 0;
    let mut py: u_int = 0;
    let mut sx: u_int = 0;
    let mut found: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
    oldendx = *ppx + *psx;
    // A match on the first history row uses C's row-before-zero sentinel.
    oldendy = (*ppy).wrapping_sub(1);
    while oldendx >= (*gd).width {
        oldendx -= (*gd).width;
        oldendy = oldendy.wrapping_add(1);
    }
    endx = oldendx;
    endy = oldendy;
    px = *ppx;
    py = *ppy;
    while found != 0
        && px == 0 as u_int
        && py >= 2
        && py - 1 > endline
        && (*grid_get_line(gd, py - 2))
            .flags
            .contains(LineFlags::WRAPPED)
        && endx == oldendx
        && endy == oldendy
    {
        py -= 1;
        found = window_copy_search_rl_regex(gd, &raw mut px, &raw mut sx, py - 1, 0 as u_int, (*gd).width, preg);
        if found != 0 {
            endx = px + sx;
            endy = py - 1;
            while endx >= (*gd).width {
                endx -= (*gd).width;
                endy += 1;
            }
            if endx == oldendx && endy == oldendy {
                *ppx = px;
                *ppy = py;
            }
        }
    }
}
unsafe fn window_copy_search_jump(
    mut wme: *mut window_mode_entry,
    mut gd: *mut Grid,
    mut sgd: *mut Grid,
    mut fx: u_int,
    mut fy: u_int,
    mut endline: u_int,
    mut cis: ::core::ffi::c_int,
    mut wrap: ::core::ffi::c_int,
    mut direction: ::core::ffi::c_int,
    mut regex: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let mut i: u_int = 0;
    let mut px: u_int = 0;
    let mut sx: u_int = 0;
    let mut ssize: u_int = 1 as u_int;
    let mut found: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut cflags: ::core::ffi::c_int = REG_EXTENDED;
    let mut sbuf: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut reg: regex_t = regex_t {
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
    if regex != 0 {
        sbuf = xmalloc(ssize as size_t) as *mut ::core::ffi::c_char;
        *sbuf.offset(0isize) = '\0' as ::core::ffi::c_char;
        sbuf = window_copy_stringify(sgd, 0 as u_int, 0 as u_int, (*sgd).width, sbuf, &raw mut ssize);
        if cis != 0 {
            cflags |= REG_ICASE;
        }
        if regcomp(&raw mut reg, sbuf, cflags) != 0 as ::core::ffi::c_int {
            free(sbuf as *mut ::core::ffi::c_void);
            return 0 as ::core::ffi::c_int;
        }
        free(sbuf as *mut ::core::ffi::c_void);
    }
    if direction != 0 {
        i = fy;
        while i <= endline {
            if regex != 0 {
                found =
                    window_copy_search_lr_regex(gd, &raw mut px, &raw mut sx, i, fx, (*gd).width, &raw mut reg);
            } else {
                found = window_copy_search_lr(gd, sgd, &raw mut px, i, fx, (*gd).width, cis);
            }
            if found != 0 {
                break;
            }
            fx = 0 as u_int;
            i += 1;
        }
    } else {
        i = fy + 1;
        while endline < i {
            if regex != 0 {
                found = window_copy_search_rl_regex(
                    gd,
                    &raw mut px,
                    &raw mut sx,
                    i - 1,
                    0 as u_int,
                    fx + 1,
                    &raw mut reg,
                );
                if found != 0 {
                    window_copy_search_back_overlap(
                        gd,
                        &raw mut reg,
                        &raw mut px,
                        &raw mut sx,
                        &raw mut i,
                        endline,
                    );
                }
            } else {
                found = window_copy_search_rl(gd, sgd, &raw mut px, i - 1, 0 as u_int, fx + 1, cis);
            }
            if found != 0 {
                i -= 1;
                break;
            } else {
                fx = (*gd).width - 1;
                i -= 1;
            }
        }
    }
    if regex != 0 {
        regfree(&raw mut reg);
    }
    if found != 0 {
        window_copy_scroll_to(wme, px, i, 1 as ::core::ffi::c_int);
        return 1 as ::core::ffi::c_int;
    }
    if wrap != 0 {
        return window_copy_search_jump(
            wme,
            gd,
            sgd,
            if direction != 0 { 0 as u_int } else { (*gd).width - 1 },
            if direction != 0 {
                0 as u_int
            } else {
                // An empty trimmed backing grid has no final row.
                ((*gd).history_size + (*gd).height).wrapping_sub(1)
            },
            fy,
            cis,
            0 as ::core::ffi::c_int,
            direction,
            regex,
        );
    }
    return 0 as ::core::ffi::c_int;
}
unsafe fn window_copy_move_after_search_mark(
    mut data: *mut window_copy_mode_data,
    mut fx: *mut u_int,
    mut fy: *mut u_int,
    mut wrapflag: ::core::ffi::c_int,
) {
    let mut s: *mut Screen = (*data).backing;
    let backing = &*s;
    let backing_grid = &*backing.grid;
    let mut at: u_int = 0;
    let mut start: u_int = 0;
    if window_copy_search_mark_at(data, *fx, *fy, &raw mut start) == 0 as ::core::ffi::c_int
        && *(*data)
            .searchmark
            .offset(start as isize) as ::core::ffi::c_int
            != 0 as ::core::ffi::c_int
    {
        while window_copy_search_mark_at(data, *fx, *fy, &raw mut at) == 0 as ::core::ffi::c_int {
            if *(*data)
                .searchmark
                .offset(at as isize) as ::core::ffi::c_int
                != *(*data)
                    .searchmark
                    .offset(start as isize) as ::core::ffi::c_int
            {
                break;
            }
            if wrapflag == 0
                && *fx == backing_grid.width - 1
                && *fy == backing_grid.history_size + backing_grid.height - 1
            {
                break;
            }
            window_copy_move_right(backing_grid, &mut *fx, &mut *fy, wrapflag);
        }
    }
}
unsafe fn window_copy_search(
    mut wme: *mut window_mode_entry,
    mut direction: ::core::ffi::c_int,
    mut regex: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let mut wp: *mut window_pane = (*wme).wp;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut s: *mut Screen = (*data).backing;
    let backing = &*s;
    let backing_grid = &*backing.grid;
    let mut ss: Screen = Screen::default();
    let mut ctx: ScreenWriter = ScreenWriter::default();
    let mut gd: *mut Grid = (*s).grid;
    let mut str: *const ::core::ffi::c_char = (*data).searchstr;
    let mut at: u_int = 0;
    let mut endline: u_int = 0;
    let mut fx: u_int = 0;
    let mut fy: u_int = 0;
    let mut start: u_int = 0;
    let mut ssx: u_int = 0;
    let mut cis: ::core::ffi::c_int = 0;
    let mut found: ::core::ffi::c_int = 0;
    let mut keys: ::core::ffi::c_int = 0;
    let mut visible_only: ::core::ffi::c_int = 0;
    let mut wrapflag: ::core::ffi::c_int = 0;
    if regex != 0
        && *str.offset(strcspn(str, b"^$*+()?[].\\\0".as_ptr() as *const ::core::ffi::c_char) as isize)
            as ::core::ffi::c_int
            == '\0' as ::core::ffi::c_int
    {
        regex = 0 as ::core::ffi::c_int;
    }
    (*data).searchdirection = direction;
    if (*data).timeout != 0 {
        return 0 as ::core::ffi::c_int;
    }
    if (*data).searchall != 0
        || (*wp)
            .searchstr
            .is_none()
        || (*wp).searchregex != regex
    {
        visible_only = 0 as ::core::ffi::c_int;
        (*data).searchall = 0 as ::core::ffi::c_int;
    } else {
        visible_only = (strcmp(
            (*wp)
                .searchstr
                .as_ref()
                .unwrap()
                .as_ptr(),
            str,
        ) == 0) as ::core::ffi::c_int;
    }
    if visible_only == 0 as ::core::ffi::c_int
        && !(*data)
            .searchmark
            .is_null()
    {
        window_copy_clear_marks(wme);
    }
    (*wp).searchstr = Some(CStr::from_ptr(str).to_owned());
    (*wp).searchregex = regex;
    fx = (*data).cx;
    fy = backing_grid.history_size - (*data).oy + (*data).cy;
    ssx = screen_write_strlen(|out| out.c_str(str)) as u_int;
    if ssx == 0 as u_int {
        return 0 as ::core::ffi::c_int;
    }
    screen_init(&raw mut ss, ssx, 1 as u_int, 0 as u_int);
    ctx = ScreenWriter::start(&raw mut ss);
    screen_write_nputs(&raw mut ctx, -1 as ssize_t, &raw const grid_default_cell, |out| out.c_str(str));
    ctx.finish();
    let pane = &*wp;
    let window = &*pane.window();
    wrapflag = options_get_number(window.options, b"wrap-search\0".as_ptr() as *const ::core::ffi::c_char)
        as ::core::ffi::c_int;
    cis = window_copy_is_lowercase(str);
    keys = options_get_number(window.options, b"mode-keys\0".as_ptr() as *const ::core::ffi::c_char)
        as ::core::ffi::c_int;
    if direction != 0 {
        if keys == MODEKEY_VI {
            if !(*data)
                .searchmark
                .is_null()
            {
                window_copy_move_after_search_mark(data, &raw mut fx, &raw mut fy, wrapflag);
            } else {
                window_copy_move_right(backing_grid, &mut fx, &mut fy, wrapflag);
            }
        }
        // An empty trimmed backing grid has no final row.
        endline = ((*gd).history_size + (*gd).height).wrapping_sub(1);
    } else {
        window_copy_move_left(backing_grid, &mut fx, &mut fy, wrapflag);
        endline = 0 as u_int;
    }
    found = window_copy_search_jump(wme, gd, ss.grid, fx, fy, endline, cis, wrapflag, direction, regex);
    if found != 0 {
        window_copy_search_marks(wme, &raw mut ss, regex, visible_only);
        fx = (*data).cx;
        fy = backing_grid.history_size - (*data).oy + (*data).cy;
        if direction != 0
            && window_copy_search_mark_at(data, fx, fy, &raw mut at) == 0 as ::core::ffi::c_int
            && at > 0 as u_int
            && !(*data)
                .searchmark
                .is_null()
            && *(*data)
                .searchmark
                .offset(at as isize) as ::core::ffi::c_int
                == *(*data)
                    .searchmark
                    .offset((at - 1) as isize) as ::core::ffi::c_int
        {
            window_copy_move_after_search_mark(data, &raw mut fx, &raw mut fy, wrapflag);
            window_copy_search_jump(wme, gd, ss.grid, fx, fy, endline, cis, wrapflag, direction, regex);
            fx = (*data).cx;
            fy = backing_grid.history_size - (*data).oy + (*data).cy;
        }
        if direction != 0 {
            if keys == MODEKEY_EMACS {
                window_copy_move_after_search_mark(data, &raw mut fx, &raw mut fy, wrapflag);
                (*data).cx = fx;
                // An overlapping mark can move fy above the scrolled view.
                let view_top = backing_grid.history_size - (*data).oy;
                (*data).cy = fy.wrapping_sub(view_top);
            }
        } else if window_copy_search_mark_at(data, fx, fy, &raw mut start) == 0 as ::core::ffi::c_int {
            while window_copy_search_mark_at(data, fx, fy, &raw mut at) == 0 as ::core::ffi::c_int
                && !(*data)
                    .searchmark
                    .is_null()
                && *(*data)
                    .searchmark
                    .offset(at as isize) as ::core::ffi::c_int
                    == *(*data)
                        .searchmark
                        .offset(start as isize) as ::core::ffi::c_int
            {
                (*data).cx = fx;
                // Reverse mark traversal can move fy above the scrolled view.
                let view_top = backing_grid.history_size - (*data).oy;
                (*data).cy = fy.wrapping_sub(view_top);
                if at == 0 as u_int {
                    break;
                }
                window_copy_move_left(backing_grid, &mut fx, &mut fy, 0 as ::core::ffi::c_int);
            }
        }
    }
    window_copy_redraw_screen(wme);
    screen_free(&raw mut ss);
    return found;
}
unsafe fn window_copy_visible_lines(
    mut data: *mut window_copy_mode_data,
    mut start: *mut u_int,
    mut end: *mut u_int,
) {
    let backing = &*(*data).backing;
    let mut gd: *mut Grid = backing.grid;
    let mut gl: *const Line = ptr::null();
    *start = (*gd).history_size - (*data).oy;
    while *start > 0 as u_int {
        gl = grid_peek_line(gd, *start - 1);
        if gl.is_null()
            || !(*gl)
                .flags
                .contains(LineFlags::WRAPPED)
        {
            break;
        }
        *start -= 1;
    }
    *end = (*gd).history_size - (*data).oy + (*gd).height;
}
unsafe fn window_copy_search_mark_at(
    mut data: *mut window_copy_mode_data,
    mut px: u_int,
    mut py: u_int,
    mut at: *mut u_int,
) -> ::core::ffi::c_int {
    let mut s: *mut Screen = (*data).backing;
    let mut gd: *mut Grid = (*s).grid;
    let first_row = (*gd).history_size - (*data).oy;
    if py < first_row {
        return -1 as ::core::ffi::c_int;
    }
    // The C upper-bound expression wraps for a zero-height view; its index is never valid.
    if (*gd).height == 0 || py - first_row >= (*gd).height {
        return -1 as ::core::ffi::c_int;
    }
    *at = (py - first_row) * (*gd).width + px;
    return 0 as ::core::ffi::c_int;
}
fn window_copy_clip_width(mut width: u_int, mut b: u_int, mut sx: u_int, mut sy: u_int) -> u_int {
    let cells = sx * sy;
    width.min(cells - b)
}
unsafe fn window_copy_search_mark_match(
    mut data: *mut window_copy_mode_data,
    mut px: u_int,
    mut py: u_int,
    mut width: u_int,
    mut regex: ::core::ffi::c_int,
) -> u_int {
    let backing = &*(*data).backing;
    let mut gd: *mut Grid = backing.grid;
    let mut gc: Cell = Cell::default();
    let mut i: u_int = 0;
    let mut b: u_int = 0;
    let mut w: u_int = width;
    let mut sx: u_int = (*gd).width;
    let mut sy: u_int = (*gd).height;
    if window_copy_search_mark_at(data, px, py, &raw mut b) == 0 as ::core::ffi::c_int {
        width = window_copy_clip_width(width, b, sx, sy);
        w = width;
        i = b;
        while i < b + w {
            if regex == 0 {
                grid_get_cell(gd, px + (i - b), py, &raw mut gc);
                if gc
                    .flags
                    .contains(CellFlags::TAB)
                {
                    w += (gc
                        .character
                        .width() as ::core::ffi::c_int
                        - 1 as ::core::ffi::c_int) as u_int;
                }
                w = window_copy_clip_width(w, b, sx, sy);
            }
            if *(*data)
                .searchmark
                .offset(i as isize) as ::core::ffi::c_int
                == 0 as ::core::ffi::c_int
            {
                *(*data)
                    .searchmark
                    .offset(i as isize) = (*data).searchgen;
            }
            i += 1;
        }
        if (*data).searchgen as ::core::ffi::c_int == UCHAR_MAX {
            (*data).searchgen = 1 as u_char;
        } else {
            (*data).searchgen += 1;
        }
    }
    return w;
}
unsafe fn window_copy_search_marks(
    mut wme: *mut window_mode_entry,
    mut ssp: *mut Screen,
    mut regex: ::core::ffi::c_int,
    mut visible_only: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut s: *mut Screen = (*data).backing;
    let mut ss: Screen = Screen::default();
    let mut ctx: ScreenWriter = ScreenWriter::default();
    let mut gd: *mut Grid = (*s).grid;
    let mut gc: Cell = Cell::default();
    let mut found: ::core::ffi::c_int = 0;
    let mut cis: ::core::ffi::c_int = 0;
    let mut stopped: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut cflags: ::core::ffi::c_int = REG_EXTENDED;
    let mut px: u_int = 0;
    let mut py: u_int = 0;
    let mut nfound: u32 = 0;
    let mut width: u_int = 0;
    let mut ssize: u_int = 1 as u_int;
    let mut start: u_int = 0;
    let mut end: u_int = 0;
    let mut sx: u_int = (*gd).width;
    let mut sy: u_int = (*gd).height;
    let mut sbuf: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut reg: regex_t = regex_t {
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
    let mut stop: u64 = 0;
    let mut tstart: u64 = 0;
    let mut t: u64 = 0;
    if ssp.is_null() {
        width = screen_write_strlen(|out| out.c_str((*data).searchstr)) as u_int;
        screen_init(&raw mut ss, width, 1 as u_int, 0 as u_int);
        ctx = ScreenWriter::start(&raw mut ss);
        screen_write_nputs(&raw mut ctx, -1 as ssize_t, &raw const grid_default_cell, |out| {
            out.c_str((*data).searchstr)
        });
        ctx.finish();
        ssp = &raw mut ss;
    } else {
        let search_screen = &*ssp;
        let search_grid = &*search_screen.grid;
        width = search_grid.width;
    }
    cis = window_copy_is_lowercase((*data).searchstr);
    if regex != 0 {
        sbuf = xmalloc(ssize as size_t) as *mut ::core::ffi::c_char;
        *sbuf.offset(0isize) = '\0' as ::core::ffi::c_char;
        let search_screen = &*ssp;
        let search_grid = &*search_screen.grid;
        sbuf = window_copy_stringify(
            search_screen.grid,
            0 as u_int,
            0 as u_int,
            search_grid.width,
            sbuf,
            &raw mut ssize,
        );
        if cis != 0 {
            cflags |= REG_ICASE;
        }
        if regcomp(&raw mut reg, sbuf, cflags) != 0 as ::core::ffi::c_int {
            free(sbuf as *mut ::core::ffi::c_void);
            free((*data).searchmark as *mut ::core::ffi::c_void);
            (*data).searchmark = ptr::null_mut();
            return 0 as ::core::ffi::c_int;
        }
        free(sbuf as *mut ::core::ffi::c_void);
    }
    tstart = get_timer();
    if visible_only != 0 {
        window_copy_visible_lines(data, &raw mut start, &raw mut end);
    } else {
        start = 0 as u_int;
        end = (*gd).history_size + sy;
        stop = get_timer() + WINDOW_COPY_SEARCH_ALL_TIMEOUT as u64;
    }
    loop {
        free((*data).searchmark as *mut ::core::ffi::c_void);
        (*data).searchmark = xcalloc(sx as size_t, sy as size_t) as *mut u_char;
        (*data).searchgen = 1 as u_char;
        py = start;
        while py < end {
            px = 0 as u_int;
            loop {
                if regex != 0 {
                    found =
                        window_copy_search_lr_regex(gd, &raw mut px, &raw mut width, py, px, sx, &raw mut reg);
                    if found == 0 {
                        break;
                    }
                    if px == 0 && width == 0 {
                        gc = grid_default_cell;
                    } else {
                        grid_get_cell(gd, px + width - 1, py, &raw mut gc);
                    }
                    if gc
                        .character
                        .width() as ::core::ffi::c_int
                        > 2 as ::core::ffi::c_int
                    {
                        width += (gc
                            .character
                            .width() as ::core::ffi::c_int
                            - 1 as ::core::ffi::c_int) as u_int;
                    }
                } else {
                    found = window_copy_search_lr(gd, (*ssp).grid, &raw mut px, py, px, sx, cis);
                    if found == 0 {
                        break;
                    }
                }
                nfound += 1;
                px += window_copy_search_mark_match(data, px, py, width, regex);
            }
            t = get_timer();
            // Wraps like C: a backwards realtime fallback jump expires the search deadline.
            if t.wrapping_sub(tstart) > WINDOW_COPY_SEARCH_TIMEOUT as u64 {
                (*data).timeout = 1 as ::core::ffi::c_int;
                break;
            } else if stop != 0 as uint64_t && t > stop {
                stopped = 1 as ::core::ffi::c_int;
                break;
            } else {
                py += 1;
            }
        }
        if (*data).timeout != 0 {
            window_copy_clear_marks(wme);
            break;
        } else if stopped != 0 && stop != 0 as uint64_t {
            window_copy_visible_lines(data, &raw mut start, &raw mut end);
            stop = 0 as uint64_t;
        } else {
            if visible_only == 0 {
                if stopped != 0 {
                    if nfound > 1000 as u_int {
                        (*data).searchcount = 1000 as ::core::ffi::c_int;
                    } else if nfound > 100 as u_int {
                        (*data).searchcount = 100 as ::core::ffi::c_int;
                    } else if nfound > 10 as u_int {
                        (*data).searchcount = 10 as ::core::ffi::c_int;
                    } else {
                        (*data).searchcount = -1 as ::core::ffi::c_int;
                    }
                    (*data).searchmore = 1 as ::core::ffi::c_int;
                } else {
                    (*data).searchcount = nfound as i32;
                    (*data).searchmore = 0 as ::core::ffi::c_int;
                }
            }
            break;
        }
    }
    if ssp == &raw mut ss {
        screen_free(&raw mut ss);
    }
    if regex != 0 {
        regfree(&raw mut reg);
    }
    return 1 as ::core::ffi::c_int;
}
unsafe fn window_copy_clear_marks(mut wme: *mut window_mode_entry) {
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    (*data).searchcount = -1 as ::core::ffi::c_int;
    (*data).searchmore = 0 as ::core::ffi::c_int;
    free((*data).searchmark as *mut ::core::ffi::c_void);
    (*data).searchmark = ptr::null_mut();
}
unsafe fn window_copy_search_up(
    mut wme: *mut window_mode_entry,
    mut regex: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    return window_copy_search(wme, 0 as ::core::ffi::c_int, regex);
}
unsafe fn window_copy_search_down(
    mut wme: *mut window_mode_entry,
    mut regex: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    return window_copy_search(wme, 1 as ::core::ffi::c_int, regex);
}
unsafe fn window_copy_goto_line(mut wme: *mut window_mode_entry, mut linestr: *const ::core::ffi::c_char) {
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut errstr: *const ::core::ffi::c_char = ptr::null();
    let backing = &*(*data).backing;
    let backing_grid = &*backing.grid;
    let mut hsize: u_int = backing_grid.history_size;
    let mut line: u_int = 0;
    let mut lineno: ::core::ffi::c_int = 0;
    lineno =
        strtonum(linestr, -1 as ::core::ffi::c_longlong, INT_MAX as ::core::ffi::c_longlong, &raw mut errstr)
            as ::core::ffi::c_int;
    if !errstr.is_null() {
        return;
    }
    if window_copy_line_number_is_absolute(wme) != 0 {
        if lineno <= 0 as ::core::ffi::c_int {
            line = 1 as u_int;
        } else if lineno as u_int > hsize + 1 {
            line = hsize + 1;
        } else {
            line = lineno as u_int;
        }
        (*data).oy = hsize - (line - 1);
    } else {
        if lineno < 0 as ::core::ffi::c_int || lineno as u_int > hsize {
            lineno = hsize as ::core::ffi::c_int;
        }
        (*data).oy = lineno as u_int;
    }
    window_copy_update_selection(wme, 1 as ::core::ffi::c_int, 0 as ::core::ffi::c_int);
    window_copy_redraw_screen(wme);
}
unsafe fn window_copy_match_start_end(
    mut data: *mut window_copy_mode_data,
    mut at: u_int,
    mut start: *mut u_int,
    mut end: *mut u_int,
) {
    let backing = &*(*data).backing;
    let mut gd: *mut Grid = backing.grid;
    let last = (*gd).height * (*gd).width - 1;
    let mark: u8 = *(*data)
        .searchmark
        .offset(at as isize);
    *end = at;
    *start = *end;
    while *start != 0 as u_int
        && *(*data)
            .searchmark
            .offset(*start as isize) as ::core::ffi::c_int
            == mark as ::core::ffi::c_int
    {
        *start -= 1;
    }
    if *(*data)
        .searchmark
        .offset(*start as isize) as ::core::ffi::c_int
        != mark as ::core::ffi::c_int
    {
        *start += 1;
    }
    while *end != last
        && *(*data)
            .searchmark
            .offset(*end as isize) as ::core::ffi::c_int
            == mark as ::core::ffi::c_int
    {
        *end += 1;
    }
    if *(*data)
        .searchmark
        .offset(*end as isize) as ::core::ffi::c_int
        != mark as ::core::ffi::c_int
    {
        *end -= 1;
    }
}
unsafe fn window_copy_match_at_cursor(mut data: *mut window_copy_mode_data) -> *mut ::core::ffi::c_char {
    let backing = &*(*data).backing;
    let mut gd: *mut Grid = backing.grid;
    let mut gc: Cell = Cell::default();
    let mut at: u_int = 0;
    let mut start: u_int = 0;
    let mut end: u_int = 0;
    let mut cy: u_int = 0;
    let mut px: u_int = 0;
    let mut py: u_int = 0;
    let sx: u32 = (*gd).width;
    let mut buf: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut len: usize = 0;
    if (*data)
        .searchmark
        .is_null()
    {
        return ptr::null_mut();
    }
    cy = (*gd).history_size - (*data).oy + (*data).cy;
    if window_copy_search_mark_at(data, (*data).cx, cy, &raw mut at) != 0 as ::core::ffi::c_int {
        return ptr::null_mut();
    }
    if *(*data)
        .searchmark
        .offset(at as isize) as ::core::ffi::c_int
        == 0 as ::core::ffi::c_int
    {
        if at == 0 as u_int || {
            at -= 1;
            *(*data)
                .searchmark
                .offset(at as isize) as ::core::ffi::c_int
                == 0 as ::core::ffi::c_int
        } {
            return ptr::null_mut();
        }
    }
    window_copy_match_start_end(data, at, &raw mut start, &raw mut end);
    for index in start..=end {
        py = index / sx;
        px = index % sx;
        grid_get_cell(gd, px, (*gd).history_size - (*data).oy + py, &raw mut gc);
        if gc
            .flags
            .contains(CellFlags::TAB)
        {
            buf = xrealloc(buf as *mut ::core::ffi::c_void, len + 2) as *mut ::core::ffi::c_char;
            *buf.offset(len as isize) = '\t' as ::core::ffi::c_char;
            len += 1;
        } else if !gc
            .flags
            .contains(CellFlags::PADDING)
        {
            buf = xrealloc(
                buf as *mut ::core::ffi::c_void,
                len + gc
                    .character
                    .len()
                    + 1,
            ) as *mut ::core::ffi::c_char;
            memcpy(
                buf.offset(len as isize) as *mut ::core::ffi::c_void,
                gc.character
                    .as_ptr() as *const ::core::ffi::c_void,
                gc.character
                    .len(),
            );
            len += gc
                .character
                .len();
        }
    }
    if len != 0 {
        *buf.offset(len as isize) = '\0' as ::core::ffi::c_char;
    }
    return buf;
}
unsafe fn window_copy_update_style(
    mut wme: *mut window_mode_entry,
    fx: u32,
    fy: u32,
    mut gc: *mut Cell,
    mut mgc: *const Cell,
    mut cgc: *const Cell,
    mut mkgc: *const Cell,
    mut clgc: *const Cell,
) {
    let mut wp: *mut window_pane = (*wme).wp;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut mark: u32 = 0;
    let mut start: u32 = 0;
    let mut end: u32 = 0;
    let mut cursor: u32 = 0;
    let mut current: u32 = 0;
    let mut inv = false;
    let mut found = false;
    let backing = &*(*data).backing;
    let backing_grid = &*backing.grid;
    let cy = backing_grid.history_size - (*data).oy + (*data).cy;
    if fy == cy {
        if (*clgc).foreground != Colour::Default {
            (*gc).foreground = (*clgc).foreground;
        }
        if (*clgc).background != Colour::Default {
            (*gc).background = (*clgc).background;
        }
        (*gc)
            .attributes
            .insert((*clgc).attributes);
    }
    if (*data).showmark != 0 && fy == (*data).my {
        (*gc).attributes = (*mkgc).attributes;
        if fx == (*data).mx {
            inv = true;
        }
        if inv {
            (*gc).foreground = (*mkgc).background;
            (*gc).background = (*mkgc).foreground;
        } else {
            (*gc).foreground = (*mkgc).foreground;
            (*gc).background = (*mkgc).background;
        }
    }
    if (*data)
        .searchmark
        .is_null()
    {
        return;
    }
    if window_copy_search_mark_at(data, fx, fy, &raw mut current) != 0 {
        return;
    }
    mark = *(*data)
        .searchmark
        .offset(current as isize) as u32;
    if mark == 0 {
        return;
    }
    if window_copy_search_mark_at(data, (*data).cx, cy, &raw mut cursor) == 0 {
        let pane = &*wp;
        let window = &*pane.window();
        let keys = options_get_number(window.options, c"mode-keys".as_ptr());
        if cursor != 0 && keys == i64::from(MODEKEY_EMACS) && (*data).searchdirection != 0 {
            if *(*data)
                .searchmark
                .offset((cursor - 1) as isize) as u32
                == mark
            {
                cursor -= 1;
                found = true;
            }
        } else if *(*data)
            .searchmark
            .offset(cursor as isize) as u32
            == mark
        {
            found = true;
        }
        if found {
            window_copy_match_start_end(data, cursor, &raw mut start, &raw mut end);
            if current >= start && current <= end {
                (*gc).attributes = (*cgc).attributes;
                if inv {
                    (*gc).foreground = (*cgc).background;
                    (*gc).background = (*cgc).foreground;
                } else {
                    (*gc).foreground = (*cgc).foreground;
                    (*gc).background = (*cgc).background;
                }
                return;
            }
        }
    }
    (*gc).attributes = (*mgc).attributes;
    if inv {
        (*gc).foreground = (*mgc).background;
        (*gc).background = (*mgc).foreground;
    } else {
        (*gc).foreground = (*mgc).foreground;
        (*gc).background = (*mgc).background;
    };
}
unsafe fn window_copy_write_one(
    mut wme: *mut window_mode_entry,
    mut ctx: *mut ScreenWriter,
    mut px: u32,
    mut py: u32,
    mut fy: u32,
    mut nx: u32,
    mut mgc: *const Cell,
    mut cgc: *const Cell,
    mut mkgc: *const Cell,
    mut clgc: *const Cell,
) {
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let backing = &*(*data).backing;
    let mut gd: *mut Grid = backing.grid;
    let mut gc: Cell = Cell::default();
    screen_write_cursormove(ctx, Some(px), Some(py), false);
    for fx in 0..nx {
        grid_get_cell(gd, fx, fy, &raw mut gc);
        if gc
            .character
            .width() as u32
            <= nx - fx
        {
            window_copy_update_style(wme, fx, fy, &raw mut gc, mgc, cgc, mkgc, clgc);
            if gc
                .flags
                .contains(CellFlags::PADDING)
            {
                let writer = &*ctx;
                let screen = &*writer.screen;
                if screen.cursor_y == py && screen.cursor_x <= px + fx {
                    gc.flags
                        .remove(CellFlags::PADDING);
                    screen_write_cursormove(ctx, Some(px + fx), Some(py), false);
                    screen_write_putc(ctx, &raw mut gc, b' ');
                }
            } else if gc
                .flags
                .contains(CellFlags::TAB)
            {
                let width = gc
                    .character
                    .width();
                gc.flags
                    .remove(CellFlags::TAB);
                for _ in 0..width {
                    screen_write_putc(ctx, &raw mut gc, b' ');
                }
            } else {
                screen_write_cell(ctx, &raw mut gc);
            }
        } else {
            screen_write_putc(ctx, &raw const grid_default_cell, b' ');
        }
    }
}
unsafe fn window_copy_line_number_mode(mut wme: *mut window_mode_entry) -> i32 {
    let mut wp: *mut window_pane = (*wme).wp;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let pane = &*wp;
    let window = &*pane.window();
    let mut oo: *mut OptionStore = window.options;
    if (*data).line_numbers == 0 {
        return window_copy_line_numbers::WINDOW_COPY_LINE_NUMBERS_OFF.0 as i32;
    }
    // C narrows the option to int before dispatching the mode.
    let mode = options_get_number(oo, c"copy-mode-line-numbers".as_ptr()) as i32;
    if (*data).line_numbers == 2 && mode == window_copy_line_numbers::WINDOW_COPY_LINE_NUMBERS_OFF.0 as i32 {
        return window_copy_line_numbers::WINDOW_COPY_LINE_NUMBERS_DEFAULT.0 as i32;
    }
    return mode;
}
unsafe fn window_copy_line_number_is_absolute(mut wme: *mut window_mode_entry) -> i32 {
    match window_copy_line_number_mode(wme) {
        2 | 3 | 4 => return 1,
        0 | 1 => return 0,
        _ => {}
    }
    fatalx(b"bad line number mode\0".as_ptr() as *const ::core::ffi::c_char);
}
unsafe fn window_copy_line_numbers_active(mut wme: *mut window_mode_entry) -> i32 {
    return (window_copy_line_number_mode(wme) != window_copy_line_numbers::WINDOW_COPY_LINE_NUMBERS_OFF.0 as i32)
        as i32;
}
unsafe fn window_copy_cursor_line_active(mut wme: *mut window_mode_entry) -> i32 {
    let entry = &*wme;
    let pane = &*entry.wp;
    let window = &*pane.window();
    let mut oo: *mut OptionStore = window.options;
    let mut s: *const ::core::ffi::c_char = ptr::null();
    s = options_get_string(oo, b"copy-mode-current-line-style\0".as_ptr() as *const ::core::ffi::c_char);
    return (strcmp(s, c"default".as_ptr()) != 0) as i32;
}
unsafe fn window_copy_line_number_width(mut wme: *mut window_mode_entry) -> u32 {
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    if window_copy_line_numbers_active(wme) == 0 {
        return 0;
    }
    let backing = &*(*data).backing;
    let grid = backing.grid;
    let mut lines = (*grid).history_size + (*grid).height + 1;
    let mut digits = 1;
    while lines >= 10 {
        lines /= 10;
        digits += 1;
    }
    if digits < 3 {
        digits = 3;
    }
    digits + 1
}
unsafe fn window_copy_cursor_offset(mut wme: *mut window_mode_entry, cx: u32, sx: u32) -> u32 {
    let width = window_copy_line_number_width(wme);
    if width == 0 {
        return cx;
    }
    let content = if width >= sx { 1 } else { sx - width };
    if cx >= content {
        return sx - 1;
    }
    width + cx
}
unsafe fn window_copy_cursor_unoffset(mut wme: *mut window_mode_entry, mut vx: u32, sx: u32) -> u32 {
    let width = window_copy_line_number_width(wme);
    if width == 0 {
        return vx;
    }
    let content = if width >= sx { 1 } else { sx - width };
    if vx < width {
        return 0;
    }
    vx -= width;
    if vx >= content {
        return content - 1;
    }
    return vx;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_copy_set_line_numbers(mut wp: *mut window_pane, enabled: i32) {
    let mut wme: *mut window_mode_entry = (*wp).current_mode();
    if wme.is_null() || !ptr::eq((*wme).mode, &window_copy_mode) {
        return;
    }
    window_copy_set_line_numbers1(wme, enabled, 0);
}
unsafe fn window_copy_set_line_numbers1(mut wme: *mut window_mode_entry, enabled: i32, force: i32) {
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let entry = &*wme;
    let pane = &*entry.wp;
    let window = &*pane.window();
    let mut oo: *mut OptionStore = window.options;
    if data.is_null() {
        return;
    }
    let active = window_copy_line_numbers_active(wme);
    let line_numbers = if enabled == 0 {
        0
    } else if force != 0
        && options_get_number(oo, c"copy-mode-line-numbers".as_ptr())
            == i64::from(window_copy_line_numbers::WINDOW_COPY_LINE_NUMBERS_OFF.0)
    {
        2
    } else {
        1
    };
    if (*data).line_numbers == line_numbers && active == enabled {
        return;
    }
    (*data).line_numbers = line_numbers;
    window_copy_redraw_screen(wme);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_copy_get_current_offset(
    mut wp: *mut window_pane,
    offset: *mut u32,
    size: *mut u32,
) -> i32 {
    let mut wme: *mut window_mode_entry = (*wp).current_mode();
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    if data.is_null() {
        return 0;
    }
    let backing = &*(*data).backing;
    let backing_grid = &*backing.grid;
    let hsize = backing_grid.history_size;
    *offset = hsize - (*data).oy;
    *size = hsize;
    1
}
unsafe fn window_copy_write_line(mut wme: *mut window_mode_entry, mut ctx: *mut ScreenWriter, py: u32) {
    let mut wp: *mut window_pane = (*wme).wp;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut s: *mut Screen = &raw mut (*data).screen;
    let pane = &*wp;
    let window = &*pane.window();
    let mut oo: *mut OptionStore = window.options;
    let mut gc: Cell = Cell::default();
    let mut mgc: Cell = Cell::default();
    let mut cgc: Cell = Cell::default();
    let mut mkgc: Cell = Cell::default();
    let mut clgc: Cell = Cell::default();
    let mut ln_gc: Cell = Cell::default();
    let mut cur_ln_gc: Cell = Cell::default();
    let screen = &*s;
    let screen_grid = &*screen.grid;
    let sx = screen_grid.width;
    let backing = &*(*data).backing;
    let backing_grid = &*backing.grid;
    let hsize = backing_grid.history_size;
    let width = window_copy_line_number_width(wme);
    let mut line_number = 0;
    let mut value: *const ::core::ffi::c_char = ptr::null();
    let mut expanded: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut ft: *mut format_tree = ptr::null_mut();
    let content_sx = if width >= sx {
        1
    } else if width != 0 {
        sx - width
    } else {
        sx
    };
    screen_write_cursormove(ctx, Some(0), Some(py), false);
    ft = format_create_defaults(
        (*wp)
            .model
            .expect("copy mode pane has no core owner"),
        ptr::null_mut(),
        ptr::null_mut(),
        ptr::null_mut(),
        ptr::null_mut(),
        wp,
    );
    style_apply(&raw mut gc, oo, b"copy-mode-position-style\0".as_ptr() as *const ::core::ffi::c_char, ft);
    gc.flags
        .insert(CellFlags::NO_PALETTE);
    style_apply(&raw mut mgc, oo, b"copy-mode-match-style\0".as_ptr() as *const ::core::ffi::c_char, ft);
    mgc.flags
        .insert(CellFlags::NO_PALETTE);
    style_apply(&raw mut cgc, oo, b"copy-mode-current-match-style\0".as_ptr() as *const ::core::ffi::c_char, ft);
    cgc.flags
        .insert(CellFlags::NO_PALETTE);
    style_apply(&raw mut mkgc, oo, b"copy-mode-mark-style\0".as_ptr() as *const ::core::ffi::c_char, ft);
    mkgc.flags
        .insert(CellFlags::NO_PALETTE);
    style_apply(&raw mut clgc, oo, b"copy-mode-current-line-style\0".as_ptr() as *const ::core::ffi::c_char, ft);
    clgc.flags
        .insert(CellFlags::NO_PALETTE);
    if width != 0 {
        style_apply(
            &raw mut ln_gc,
            oo,
            b"copy-mode-line-number-style\0".as_ptr() as *const ::core::ffi::c_char,
            ft,
        );
        ln_gc
            .flags
            .insert(CellFlags::NO_PALETTE);
        style_apply(
            &raw mut cur_ln_gc,
            oo,
            b"copy-mode-current-line-number-style\0".as_ptr() as *const ::core::ffi::c_char,
            ft,
        );
        cur_ln_gc
            .flags
            .insert(CellFlags::NO_PALETTE);
        let current = py == (*data).cy;
        let absolute = hsize - (*data).oy + py + 1;
        let mode = window_copy_line_number_mode(wme);
        if mode == window_copy_line_numbers::WINDOW_COPY_LINE_NUMBERS_DEFAULT.0 as i32 {
            if py < (*data).oy {
                line_number = (*data).oy - py;
            } else {
                line_number = py - (*data).oy;
            }
        } else if mode == window_copy_line_numbers::WINDOW_COPY_LINE_NUMBERS_ABSOLUTE.0 as i32 {
            line_number = absolute;
        } else if mode == window_copy_line_numbers::WINDOW_COPY_LINE_NUMBERS_HYBRID.0 as i32 && current {
            line_number = absolute;
        } else if py > (*data).cy {
            line_number = py - (*data).cy;
        } else {
            line_number = (*data).cy - py;
        }
        screen_write_cursormove(ctx, Some(0), Some(py), false);
        screen_write_nputs(
            ctx,
            width as isize,
            if current { &raw mut cur_ln_gc } else { &raw mut ln_gc },
            // The number is right-aligned in every column but the separating
            // space; `window_copy_line_number_width` never reports less than 4.
            |out| write!(out, "{line_number:>digits$} ", digits = width as usize - 1),
        );
    }
    window_copy_write_one(
        wme,
        ctx,
        width,
        py,
        hsize - (*data).oy + py,
        content_sx,
        &raw mut mgc,
        &raw mut cgc,
        &raw mut mkgc,
        &raw mut clgc,
    );
    if py == 0 && (*s).scroll_upper < (*s).scroll_lower && (*data).hide_position == 0 {
        value = options_get_string(oo, b"copy-mode-position-format\0".as_ptr() as *const ::core::ffi::c_char);
        if *value != 0 {
            expanded = format_expand(ft, value);
            if *expanded != 0 {
                screen_write_cursormove(ctx, Some(width), Some(0), false);
                format_draw(ctx, &raw mut gc, content_sx, expanded, ptr::null_mut(), 0);
            }
            free(expanded as *mut ::core::ffi::c_void);
        }
    }
    if py == (*data).cy && (*data).cx >= content_sx {
        screen_write_cursormove(ctx, Some(window_copy_cursor_offset(wme, (*data).cx, sx)), Some(py), false);
        screen_write_putc(ctx, &raw const grid_default_cell, b'$');
    }
    format_free(ft);
}
unsafe fn window_copy_write_lines(
    mut wme: *mut window_mode_entry,
    mut ctx: *mut ScreenWriter,
    py: u32,
    ny: u32,
) {
    for yy in py..py + ny {
        window_copy_write_line(wme, ctx, yy);
    }
}
unsafe fn window_copy_redraw_selection(mut wme: *mut window_mode_entry, old_y: u32) {
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let backing = &*(*data).backing;
    let mut gd: *mut Grid = backing.grid;
    let new_y = (*data).cy;
    let start = old_y.min(new_y);
    let mut end = old_y.max(new_y);
    if (*data)
        .selflag
        .0
        == CopySelectionUnit::SEL_WORD.0
    {
        let last_row = (*gd).height + (*data).oy - 1;
        if end < last_row {
            end += 1;
        }
    }
    let count = end - start + 1;
    window_copy_redraw_lines(wme, start, count);
}
unsafe fn window_copy_redraw_lines(mut wme: *mut window_mode_entry, py: u32, ny: u32) {
    let mut wp: *mut window_pane = (*wme).wp;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut s: *mut Screen = &raw mut (*data).screen;
    let mut ctx: ScreenWriter = ScreenWriter::default();
    let end = py + ny;
    let screen_width = {
        let screen = &*s;
        let screen_grid = &*screen.grid;
        screen_grid.width
    };
    if window_copy_line_number_width(wme) != 0 {
        ctx = ScreenWriter::start(&raw mut (*data).screen);
        for row in py..end {
            window_copy_write_line(wme, &raw mut ctx, row);
        }
        screen_write_cursormove(
            &raw mut ctx,
            Some(window_copy_cursor_offset(wme, (*data).cx, screen_width)),
            Some((*data).cy),
            false,
        );
        ctx.finish();
        (*wp)
            .flags
            .insert(crate::mux::window::PaneFlags::REDRAW | crate::mux::window::PaneFlags::REDRAWSCROLLBAR);
        return;
    }
    if window_pane_scrollbar_overlay_visible(wp) != 0 {
        ctx = ScreenWriter::start(&raw mut (*data).screen);
    } else {
        ctx = ScreenWriter::start_pane(wp, ptr::null_mut());
    }
    for row in py..end {
        window_copy_write_line(wme, &raw mut ctx, row);
    }
    screen_write_cursormove(
        &raw mut ctx,
        Some(window_copy_cursor_offset(wme, (*data).cx, screen_width)),
        Some((*data).cy),
        false,
    );
    ctx.finish();
    window_pane_scrollbar_redraw(wp);
}
unsafe fn window_copy_redraw_screen(mut wme: *mut window_mode_entry) {
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let data_ref = &*data;
    let screen = &data_ref.screen;
    let screen_grid = &*screen.grid;
    window_copy_redraw_lines(wme, 0, screen_grid.height);
}
unsafe fn window_copy_style_changed(mut wme: *mut window_mode_entry) {
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    if (*data)
        .screen
        .sel
        .is_some()
    {
        window_copy_set_selection(wme, 0, 1);
    }
    window_copy_redraw_screen(wme);
}
unsafe fn window_copy_synchronize_cursor_end(mut wme: *mut window_mode_entry, mut begin: i32, no_reset: i32) {
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut xx = (*data).cx;
    let backing = &*(*data).backing;
    let backing_grid = &*backing.grid;
    let mut yy = backing_grid.history_size - (*data).oy + (*data).cy;
    match (*data).selflag {
        CopySelectionUnit::SEL_WORD => {
            if no_reset == 0 {
                begin = 0;
                if (*data).dy > yy || (*data).dy == yy && (*data).dx > xx {
                    (xx, yy) = window_copy_cursor_previous_word_pos(wme, (*data).separators);
                    begin = 1;
                    (*data).endselx = (*data).endselrx;
                    (*data).endsely = (*data).endselry;
                } else {
                    if xx >= window_copy_find_length(wme, yy)
                        || window_copy_in_set(wme, xx + 1, yy, WHITESPACE.as_ptr()) == 0
                    {
                        (xx, yy) = window_copy_cursor_next_word_end_pos(wme, (*data).separators);
                    }
                    (*data).selx = (*data).selrx;
                    (*data).sely = (*data).selry;
                }
            }
        }
        CopySelectionUnit::SEL_LINE => {
            if no_reset == 0 {
                begin = 0;
                if (*data).dy > yy {
                    xx = 0;
                    begin = 1;
                    (*data).endselx = (*data).endselrx;
                    (*data).endsely = (*data).endselry;
                } else {
                    if yy < (*data).endselry {
                        yy = (*data).endselry;
                    }
                    xx = window_copy_find_length(wme, yy);
                    (*data).selx = (*data).selrx;
                    (*data).sely = (*data).selry;
                }
            }
        }
        CopySelectionUnit::SEL_CHAR | _ => {}
    }
    if begin != 0 {
        (*data).selx = xx;
        (*data).sely = yy;
    } else {
        (*data).endselx = xx;
        (*data).endsely = yy;
    };
}
unsafe fn window_copy_synchronize_cursor(mut wme: *mut window_mode_entry, no_reset: i32) {
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    match (*data).cursordrag {
        CopyCursorDrag::CURSORDRAG_ENDSEL => {
            window_copy_synchronize_cursor_end(wme, 0, no_reset);
        }
        CopyCursorDrag::CURSORDRAG_SEL => {
            window_copy_synchronize_cursor_end(wme, 1, no_reset);
        }
        CopyCursorDrag::CURSORDRAG_NONE | _ => {}
    };
}
unsafe fn window_copy_update_cursor(mut wme: *mut window_mode_entry, mut cx: u32, cy: u32) {
    let mut wp: *mut window_pane = (*wme).wp;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut s: *mut Screen = &raw mut (*data).screen;
    let mut ctx: ScreenWriter = ScreenWriter::default();
    let (screen_width, screen_height) = {
        let screen = &*s;
        let screen_grid = &*screen.grid;
        (screen_grid.width, screen_grid.height)
    };
    if (*data).rectflag == 0 && cy < screen_height {
        let allow_onemore = ((*data)
            .screen
            .sel
            .is_some()
            && (*data).rectflag != 0) as i32;
        let backing = &*(*data).backing;
        let backing_grid = &*backing.grid;
        let py = backing_grid.history_size - (*data).oy + cy;
        let maxx = window_copy_cursor_limit(wme, py, allow_onemore);
        if cx > maxx {
            cx = maxx;
        }
    }
    let old_cx = (*data).cx;
    let old_cy = (*data).cy;
    (*data).cx = cx;
    (*data).cy = cy;
    if window_copy_line_numbers_active(wme) != 0 {
        let width = window_copy_line_number_width(wme);
        if (*s)
            .sel
            .is_some()
            || (*data)
                .lineflag
                .0
                != CopyLineSelection::LINE_SEL_NONE.0
            || old_cy != (*data).cy
        {
            window_copy_redraw_screen(wme);
            return;
        }
        let content_sx = if width >= screen_width { 1 } else { screen_width - width };
        if old_cx >= content_sx || (*data).cx >= content_sx {
            window_copy_redraw_screen(wme);
            return;
        }
        ctx = ScreenWriter::start_pane(wp, ptr::null_mut());
        screen_write_cursormove(
            &raw mut ctx,
            Some(window_copy_cursor_offset(wme, (*data).cx, screen_width)),
            Some((*data).cy),
            false,
        );
        ctx.finish();
        return;
    }
    if old_cy != (*data).cy && window_copy_cursor_line_active(wme) != 0 {
        window_copy_redraw_lines(wme, old_cy, 1);
        window_copy_redraw_lines(wme, (*data).cy, 1);
        return;
    }
    if old_cx == screen_width {
        window_copy_redraw_lines(wme, old_cy, 1);
    }
    if (*data).cx == screen_width {
        window_copy_redraw_lines(wme, (*data).cy, 1);
    } else {
        ctx = ScreenWriter::start_pane(wp, ptr::null_mut());
        screen_write_cursormove(
            &raw mut ctx,
            Some(window_copy_cursor_offset(wme, (*data).cx, screen_width)),
            Some((*data).cy),
            false,
        );
        ctx.finish();
    };
}
unsafe fn window_copy_start_selection(wme: *mut window_mode_entry) {
    let data = window_mode_state::<window_copy_mode_data>(wme);
    (*data).selx = (*data).cx;
    let backing = &*(*data).backing;
    let backing_grid = &*backing.grid;
    (*data).sely = backing_grid.history_size - (*data).oy + (*data).cy;
    (*data).endselx = (*data).selx;
    (*data).endsely = (*data).sely;
    (*data).cursordrag = CopyCursorDrag::CURSORDRAG_ENDSEL;
    window_copy_set_selection(wme, 1, 0);
}
unsafe fn window_copy_mouse_in_selection(
    wme: *mut window_mode_entry,
    x: u32,
    y: u32,
    on_start: *mut i32,
    on_end: *mut i32,
) -> i32 {
    let data = window_mode_state::<window_copy_mode_data>(wme);
    let data_ref = &*data;
    let screen = &data_ref.screen;
    let screen_grid = &*screen.grid;
    let screen_width = screen_grid.width;
    let screen_height = screen_grid.height;
    if !on_start.is_null() {
        *on_start = 0;
    }
    if !on_end.is_null() {
        *on_end = 0;
    }
    if (*data)
        .screen
        .sel
        .is_none()
    {
        return 0;
    }
    let backing = &*data_ref.backing;
    let backing_grid = &*backing.grid;
    let screen_top = backing_grid.history_size - (*data).oy;
    let start_x = window_copy_cursor_offset(wme, (*data).selx, screen_width);
    if (*data).sely >= screen_top
        && (*data).sely - screen_top < screen_height
        && x == start_x
        && y == (*data).sely - screen_top
    {
        if !on_start.is_null() {
            *on_start = 1;
        }
        return 1;
    }
    let end_x = window_copy_cursor_offset(wme, (*data).endselx, screen_width);
    if (*data).endsely >= screen_top
        && (*data).endsely - screen_top < screen_height
        && x == end_x
        && y == (*data).endsely - screen_top
    {
        if !on_end.is_null() {
            *on_end = 1;
        }
        return 1;
    }
    let cursor_x = window_copy_cursor_offset(wme, (*data).cx, screen_width);
    if x != cursor_x || y != (*data).cy {
        if !screen_check_selection(&raw mut (*data).screen, x, y) {
            return 0;
        }
    }
    if !on_start.is_null() || !on_end.is_null() {
        let mouse_x = window_copy_cursor_unoffset(wme, x, screen_width);
        let row_width = i128::from(screen_width) + 1;
        let mouse_position = (i128::from(screen_top) + i128::from(y)) * row_width + i128::from(mouse_x);
        let start_position = i128::from((*data).sely) * row_width + i128::from((*data).selx);
        let end_position = i128::from((*data).endsely) * row_width + i128::from((*data).endselx);
        let dstart = (mouse_position - start_position).abs();
        let dend = (mouse_position - end_position).abs();
        if dstart <= dend {
            if !on_start.is_null() {
                *on_start = 1;
            }
        } else if !on_end.is_null() {
            *on_end = 1;
        }
    }
    return 1;
}

unsafe fn window_copy_adjust_selection(wme: *mut window_mode_entry, selx: *mut u32, sely: *mut u32) -> i32 {
    let data = window_mode_state::<window_copy_mode_data>(wme);
    let data_ref = &*data;
    let screen = &data_ref.screen;
    let screen_grid = &*screen.grid;
    let mut x = *selx;
    let mut y = *sely;
    let backing = &*data_ref.backing;
    let backing_grid = &*backing.grid;
    let screen_top = backing_grid.history_size - (*data).oy;
    let relative_position;
    if y < screen_top {
        relative_position = CopyRelativePosition::WINDOW_COPY_REL_POS_ABOVE.0 as i32;
        if (*data).rectflag == 0 {
            x = 0;
        }
        y = 0;
    } else if y >= screen_top + screen_grid.height {
        relative_position = CopyRelativePosition::WINDOW_COPY_REL_POS_BELOW.0 as i32;
        if (*data).rectflag == 0 {
            x = screen_grid.width - 1;
        }
        y = screen_grid.height - 1;
    } else {
        relative_position = CopyRelativePosition::WINDOW_COPY_REL_POS_ON_SCREEN.0 as i32;
        y -= screen_top;
    }
    *selx = x;
    *sely = y;
    relative_position
}
unsafe fn window_copy_update_selection(mut wme: *mut window_mode_entry, may_redraw: i32, no_reset: i32) -> i32 {
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut s: *mut Screen = &raw mut (*data).screen;
    if (*s)
        .sel
        .is_none()
        && (*data)
            .lineflag
            .0
            == CopyLineSelection::LINE_SEL_NONE.0
    {
        return 0;
    }
    return window_copy_set_selection(wme, may_redraw, no_reset);
}
unsafe fn window_copy_update_selection_view(
    mut wme: *mut window_mode_entry,
    may_redraw: i32,
    no_reset: i32,
) -> i32 {
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    if (*data)
        .cursordrag
        .0
        != CopyCursorDrag::CURSORDRAG_NONE.0
    {
        return window_copy_update_selection(wme, may_redraw, no_reset);
    }
    let selx = (*data).selx;
    let sely = (*data).sely;
    let endselx = (*data).endselx;
    let endsely = (*data).endsely;
    let changed = window_copy_update_selection(wme, may_redraw, 1);
    (*data).selx = selx;
    (*data).sely = sely;
    (*data).endselx = endselx;
    (*data).endsely = endsely;
    return changed;
}
unsafe fn window_copy_set_selection(wme: *mut window_mode_entry, may_redraw: i32, no_reset: i32) -> i32 {
    let pane = (*wme).wp;
    let data = window_mode_state::<window_copy_mode_data>(wme);
    let screen = &raw mut (*data).screen;
    let pane_ref = &*pane;
    let window = &*pane_ref.window();
    let options = window.options;
    let mut cell = Cell::default();
    window_copy_synchronize_cursor(wme, no_reset);
    let mut start_x = (*data).selx;
    let mut start_y = (*data).sely;
    let start_position = window_copy_adjust_selection(wme, &raw mut start_x, &raw mut start_y);
    let mut end_x = (*data).endselx;
    let mut end_y = (*data).endsely;
    let end_position = window_copy_adjust_selection(wme, &raw mut end_x, &raw mut end_y);
    if start_position == end_position
        && start_position != CopyRelativePosition::WINDOW_COPY_REL_POS_ON_SCREEN.0 as i32
    {
        if let Some(selection) = &mut (*screen).sel {
            selection.hidden = true;
        }
        return 0;
    }
    let format = format_create_defaults(
        (*pane)
            .model
            .expect("copy mode pane has no core owner"),
        ptr::null_mut(),
        ptr::null_mut(),
        ptr::null_mut(),
        ptr::null_mut(),
        pane,
    );
    style_apply(
        &raw mut cell,
        options,
        b"copy-mode-selection-style\0"
            .as_ptr()
            .cast(),
        format,
    );
    cell.flags
        .insert(CellFlags::NO_PALETTE);
    format_free(format);
    let screen_ref = &*screen;
    let screen_grid = &*screen_ref.grid;
    let screen_width = screen_grid.width;
    let mut clip_x = window_copy_line_number_width(wme);
    if clip_x >= screen_width {
        clip_x = screen_width - 1;
    }
    if window_copy_line_numbers_active(wme) != 0 {
        start_x = window_copy_cursor_offset(wme, start_x, screen_width);
        end_x = window_copy_cursor_offset(wme, end_x, screen_width);
    }
    (*screen).sel = Some(Selection {
        hidden: false,
        rectangle: (*data).rectflag != 0,
        mode_keys: ModeKeys::from((*data).modekeys),
        start_x,
        start_y,
        end_x,
        end_y,
        clip_x,
        cell,
    });
    if (*data).rectflag != 0 && may_redraw != 0 {
        let cursor_y = (*data).cy;
        let selection_y = if (*data).cursordrag == CopyCursorDrag::CURSORDRAG_ENDSEL {
            start_y
        } else {
            end_y
        };
        let first_y = selection_y.min(cursor_y);
        let last_y = selection_y.max(cursor_y);
        let line_count = last_y - first_y + 1;
        window_copy_redraw_lines(wme, first_y, line_count);
    }
    1
}
unsafe fn window_copy_get_selection(
    mut wme: *mut window_mode_entry,
    mut len: *mut usize,
) -> *mut ::core::ffi::c_void {
    let mut wp: *mut window_pane = (*wme).wp;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut s: *mut Screen = &raw mut (*data).screen;
    let backing = &*(*data).backing;
    let mut buf: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut off: usize = 0;
    let mut xx: u32 = 0;
    let mut yy: u32 = 0;
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    let mut ex: u32 = 0;
    let mut ey: u32 = 0;
    let mut ey_last: u32 = 0;
    let mut firstsx: u32 = 0;
    let mut lastex: u32 = 0;
    let mut restex: u32 = 0;
    let mut restsx: u32 = 0;
    let mut selx: u32 = 0;
    let mut keys: i32 = 0;
    if (*data)
        .screen
        .sel
        .is_none()
        && (*data)
            .lineflag
            .0
            == CopyLineSelection::LINE_SEL_NONE.0
    {
        buf = window_copy_match_at_cursor(data);
        if !buf.is_null() {
            *len = strlen(buf);
        } else {
            *len = 0;
        }
        return buf as *mut ::core::ffi::c_void;
    }
    buf = xmalloc(1) as *mut ::core::ffi::c_char;
    off = 0;
    *buf = '\0' as ::core::ffi::c_char;
    xx = (*data).endselx;
    yy = (*data).endsely;
    if yy < (*data).sely || yy == (*data).sely && xx < (*data).selx {
        sx = xx;
        sy = yy;
        ex = (*data).selx;
        ey = (*data).sely;
    } else {
        sx = (*data).selx;
        sy = (*data).sely;
        ex = xx;
        ey = yy;
    }
    ey_last = window_copy_find_length(wme, ey);
    if ex > ey_last {
        ex = ey_last;
    }
    let screen = &*s;
    let screen_grid = &*screen.grid;
    xx = screen_grid.width;
    // C narrows this option to int before comparing the key mode.
    let pane = &*wp;
    let window = &*pane.window();
    keys = options_get_number(window.options, c"mode-keys".as_ptr()) as i32;
    if (*data).rectflag != 0 {
        if (*data)
            .cursordrag
            .0
            == CopyCursorDrag::CURSORDRAG_ENDSEL.0
        {
            selx = (*data).selx;
        } else {
            selx = (*data).endselx;
        }
        if selx < (*data).cx {
            if keys == MODEKEY_EMACS {
                lastex = (*data).cx;
                restex = (*data).cx;
            } else {
                lastex = (*data).cx + 1;
                restex = (*data).cx + 1;
            }
            firstsx = selx;
            restsx = selx;
        } else {
            lastex = selx + 1;
            restex = selx + 1;
            firstsx = (*data).cx;
            restsx = (*data).cx;
        }
    } else {
        if keys == MODEKEY_EMACS {
            lastex = ex;
        } else {
            lastex = ex + 1;
        }
        restex = xx;
        firstsx = sx;
        restsx = 0;
    }
    for row in sy..=ey {
        window_copy_copy_line(
            wme,
            &raw mut buf,
            &raw mut off,
            row,
            if row == sy { firstsx } else { restsx },
            if row == ey { lastex } else { restex },
        );
    }
    if off == 0 {
        free(buf as *mut ::core::ffi::c_void);
        *len = 0;
        return NULL;
    }
    if keys == MODEKEY_EMACS || lastex <= ey_last {
        if !(*grid_get_line(backing.grid, ey))
            .flags
            .contains(LineFlags::WRAPPED)
            || lastex != ey_last
        {
            off -= 1;
        }
    }
    *len = off;
    return buf as *mut ::core::ffi::c_void;
}
unsafe fn window_copy_copy_buffer(
    mut wme: *mut window_mode_entry,
    mut prefix: *const ::core::ffi::c_char,
    mut buf: *mut ::core::ffi::c_void,
    mut len: usize,
    set_paste: i32,
    set_clip: i32,
) {
    let mut wp: *mut window_pane = (*wme).wp;
    let mut ctx: ScreenWriter = ScreenWriter::default();
    let mut redraw = crate::mux::window::PaneFlags::empty();
    if set_clip != 0
        && options_get_number(global_options, b"set-clipboard\0".as_ptr() as *const ::core::ffi::c_char) != 0
    {
        if window_copy_line_numbers_active(wme) != 0
            && (*wp)
                .flags
                .contains(crate::mux::window::PaneFlags::REDRAW)
        {
            redraw = crate::mux::window::PaneFlags::REDRAW;
            (*wp)
                .flags
                .remove(crate::mux::window::PaneFlags::REDRAW);
        }
        ctx = ScreenWriter::start_pane(wp, ptr::null_mut());
        screen_write_setselection(
            &raw mut ctx,
            b"\0".as_ptr() as *const ::core::ffi::c_char,
            buf.cast::<u8>(),
            // The clipboard API narrows the paste buffer length to u32 like C.
            len as u32,
        );
        ctx.finish();
        (*wp)
            .flags
            .insert(redraw);
        events_fire_pane(b"pane-set-clipboard\0".as_ptr() as *const ::core::ffi::c_char, wp);
    }
    if set_paste != 0 {
        paste_add(prefix, buf as *mut ::core::ffi::c_char, len);
    } else {
        free(buf);
    };
}
unsafe fn window_copy_pipe_run(
    mut wme: *mut window_mode_entry,
    mut s: *mut session,
    mut cmd: *const ::core::ffi::c_char,
    mut len: *mut usize,
) -> *mut ::core::ffi::c_void {
    let mut buf: *mut ::core::ffi::c_void = ptr::null_mut();
    buf = window_copy_get_selection(wme, len);
    if cmd.is_null() || *cmd == 0 {
        cmd = options_get_string(global_options, b"copy-command\0".as_ptr() as *const ::core::ffi::c_char);
    }
    if !cmd.is_null() && *cmd != 0 {
        // window_copy_get_selection returns NULL with *len == 0 when nothing is
        // selected; upstream still starts the job and writes nothing to it.
        let bytes = if buf.is_null() {
            Vec::new()
        } else {
            ::core::slice::from_raw_parts(buf.cast::<u8>(), *len).to_vec()
        };
        let start = CopyJobStart {
            command: CStr::from_ptr(cmd).to_owned(),
            bytes,
            session: s,
        };
        let item = cmdq_get_callback1(
            b"window_copy_job_start\0"
                .as_ptr()
                .cast(),
            move |item, io| window_copy_job_start(item, start, io),
        );
        cmdq_append(ptr::null_mut(), item);
    }
    return buf;
}

struct CopyJobStart {
    command: CString,
    bytes: Vec<u8>,
    session: *mut session,
}

unsafe fn window_copy_job_start(
    _item: *mut cmdq_item,
    start: CopyJobStart,
    io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let job = job_run(
        io,
        start
            .command
            .as_ptr(),
        0,
        ptr::null_mut(),
        ptr::null_mut(),
        start.session,
        ptr::null(),
        JobCallbacks::default(),
        JOB_NOWAIT,
        -1,
        -1,
    );
    if !job.is_null() {
        let _ = job_write(job, &start.bytes);
    }
    Ok(CmdFlow::Normal)
}
unsafe fn window_copy_pipe(
    mut wme: *mut window_mode_entry,
    mut s: *mut session,
    mut cmd: *const ::core::ffi::c_char,
) {
    let mut buf: *mut ::core::ffi::c_void = ptr::null_mut();
    let mut len: usize = 0;
    buf = window_copy_pipe_run(wme, s, cmd, &raw mut len);
    free(buf);
}
unsafe fn window_copy_copy_pipe(
    mut wme: *mut window_mode_entry,
    mut s: *mut session,
    mut prefix: *const ::core::ffi::c_char,
    mut cmd: *const ::core::ffi::c_char,
    set_paste: i32,
    set_clip: i32,
) {
    let mut buf: *mut ::core::ffi::c_void = ptr::null_mut();
    let mut len: usize = 0;
    buf = window_copy_pipe_run(wme, s, cmd, &raw mut len);
    if !buf.is_null() {
        window_copy_copy_buffer(wme, prefix, buf, len, set_paste, set_clip);
    }
}
unsafe fn window_copy_copy_selection(
    mut wme: *mut window_mode_entry,
    mut prefix: *const ::core::ffi::c_char,
    set_paste: i32,
    set_clip: i32,
) {
    let mut buf: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut len: usize = 0;
    buf = window_copy_get_selection(wme, &raw mut len) as *mut ::core::ffi::c_char;
    if !buf.is_null() {
        window_copy_copy_buffer(wme, prefix, buf as *mut ::core::ffi::c_void, len, set_paste, set_clip);
    }
}
unsafe fn window_copy_append_selection(mut wme: *mut window_mode_entry) {
    let mut wp: *mut window_pane = (*wme).wp;
    let mut buf: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut bufname: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut pb: *mut paste_buffer = ptr::null_mut();
    let mut bufdata: *const ::core::ffi::c_char = ptr::null();
    let mut len: usize = 0;
    let mut bufsize: usize = 0;
    let mut ctx: ScreenWriter = ScreenWriter::default();
    buf = window_copy_get_selection(wme, &raw mut len) as *mut ::core::ffi::c_char;
    if buf.is_null() {
        return;
    }
    if options_get_number(global_options, b"set-clipboard\0".as_ptr() as *const ::core::ffi::c_char) != 0 {
        ctx = ScreenWriter::start_pane(wp, ptr::null_mut());
        screen_write_setselection(
            &raw mut ctx,
            b"\0".as_ptr() as *const ::core::ffi::c_char,
            buf.cast::<u8>(),
            // The clipboard API narrows the paste buffer length to u32 like C.
            len as u32,
        );
        ctx.finish();
        events_fire_pane(b"pane-set-clipboard\0".as_ptr() as *const ::core::ffi::c_char, wp);
    }
    pb = paste_get_top(&raw mut bufname);
    if !pb.is_null() {
        bufdata = paste_buffer_data(pb, &raw mut bufsize);
        let combined_len = len + bufsize;
        buf = xrealloc(buf as *mut ::core::ffi::c_void, combined_len) as *mut ::core::ffi::c_char;
        memmove(
            buf.offset(bufsize as isize) as *mut ::core::ffi::c_void,
            buf as *const ::core::ffi::c_void,
            len,
        );
        ptr::copy_nonoverlapping(bufdata, buf, bufsize);
        len = combined_len;
    }
    if paste_set(buf, len, bufname, ptr::null_mut()) != 0 {
        free(buf as *mut ::core::ffi::c_void);
    }
    free(bufname as *mut ::core::ffi::c_void);
}
unsafe fn window_copy_copy_line(
    mut wme: *mut window_mode_entry,
    mut buf: *mut *mut ::core::ffi::c_char,
    mut off: *mut usize,
    mut sy: u32,
    mut sx: u32,
    mut ex: u32,
) {
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let backing = &*(*data).backing;
    let mut gd: *mut Grid = backing.grid;
    let mut gc: Cell = Cell::default();
    let mut gl: *mut Line = ptr::null_mut();
    let mut ud: Utf8Char = Utf8Char::EMPTY;
    let mut xx: u32 = 0;
    let mut wrapped = false;
    if sx > ex {
        return;
    }
    gl = grid_get_line(gd, sy);
    if (*gl)
        .flags
        .contains(LineFlags::WRAPPED)
        && (*gl).stored_cell_count() <= (*gd).width
    {
        wrapped = true;
    }
    if wrapped {
        xx = (*gl).stored_cell_count();
    } else {
        xx = window_copy_find_length(wme, sy);
    }
    if ex > xx {
        ex = xx;
    }
    if sx > xx {
        sx = xx;
    }
    if sx < ex {
        for column in sx..ex {
            grid_get_cell(gd, column, sy, &raw mut gc);
            if !gc
                .flags
                .contains(CellFlags::PADDING)
            {
                if gc
                    .flags
                    .contains(CellFlags::TAB)
                {
                    utf8_set(&raw mut ud, b'\t');
                } else {
                    utf8_copy(&raw mut ud, &raw mut gc.character);
                }
                if ud.len() == 1
                    && gc
                        .attributes
                        .contains(CellAttributes::CHARSET)
                {
                    if let Some(drawn) = tty_acs_get(ptr::null_mut(), ud.first_byte())
                        && drawn.len() <= size_of::<[u8; 32]>()
                    {
                        ud.set_bytes(drawn);
                    }
                }
                let next_offset = *off + ud.len();
                *buf = xrealloc(*buf as *mut ::core::ffi::c_void, next_offset) as *mut ::core::ffi::c_char;
                memcpy(
                    (*buf).offset(*off as isize) as *mut ::core::ffi::c_void,
                    ud.as_ptr() as *const ::core::ffi::c_void,
                    ud.len(),
                );
                *off = next_offset;
            }
        }
    }
    if !wrapped || ex != xx {
        let next_offset = *off + 1;
        *buf = xrealloc(*buf as *mut ::core::ffi::c_void, next_offset) as *mut ::core::ffi::c_char;
        *(*buf).offset(*off as isize) = '\n' as ::core::ffi::c_char;
        *off = next_offset;
    }
}
unsafe fn window_copy_clear_selection(wme: *mut window_mode_entry) {
    let data = window_mode_state::<window_copy_mode_data>(wme);
    (*data)
        .screen
        .sel = None;
    (*data).cursordrag = CopyCursorDrag::CURSORDRAG_NONE;
    (*data).lineflag = CopyLineSelection::LINE_SEL_NONE;
    (*data).selflag = CopySelectionUnit::SEL_CHAR;
    let backing = &*(*data).backing;
    let backing_grid = &*backing.grid;
    let absolute_y = backing_grid.history_size - (*data).oy + (*data).cy;
    let cursor_limit = window_copy_cursor_limit(wme, absolute_y, (*data).rectflag);
    if (*data).cx > cursor_limit {
        window_copy_update_cursor(wme, cursor_limit, (*data).cy);
    }
}
unsafe fn window_copy_in_set(
    mut wme: *mut window_mode_entry,
    px: u32,
    py: u32,
    mut set: *const ::core::ffi::c_char,
) -> i32 {
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let backing = &*(*data).backing;
    return grid_in_set(backing.grid, px, py, set);
}
unsafe fn window_copy_find_length(mut wme: *mut window_mode_entry, py: u32) -> u32 {
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let backing = &*(*data).backing;
    return grid_line_length(backing.grid, py);
}
unsafe fn window_copy_cursor_limit(mut wme: *mut window_mode_entry, py: u32, allow_onemore: i32) -> u32 {
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let entry = &*wme;
    let pane = &*entry.wp;
    let window = &*pane.window();
    let mut oo: *mut OptionStore = window.options;
    if allow_onemore != 0 || options_get_number(oo, c"mode-keys".as_ptr()) != i64::from(MODEKEY_VI) {
        return window_copy_find_length(wme, py);
    }
    let backing = &*(*data).backing;
    return grid_line_limit(backing.grid, py);
}
unsafe fn window_copy_cursor_start_of_line(mut wme: *mut window_mode_entry) {
    let data = window_mode_state::<window_copy_mode_data>(wme);
    let backing = &*(*data).backing;
    let backing_grid = &*backing.grid;
    let history_size = backing_grid.history_size;
    let old_y = (*data).cy;
    let absolute_y = history_size - (*data).oy + old_y;
    let mut reader = GridReader::new(backing_grid, (*data).cx, absolute_y);
    reader.cursor_start_of_line(true);
    let (x, y) = reader.cursor();
    window_copy_acquire_cursor_up(wme, history_size, (*data).oy, old_y, x, y);
}
unsafe fn window_copy_cursor_back_to_indentation(mut wme: *mut window_mode_entry) {
    let data = window_mode_state::<window_copy_mode_data>(wme);
    let backing = &*(*data).backing;
    let backing_grid = &*backing.grid;
    let history_size = backing_grid.history_size;
    let old_y = (*data).cy;
    let absolute_y = history_size - (*data).oy + old_y;
    let mut reader = GridReader::new(backing_grid, (*data).cx, absolute_y);
    reader.cursor_back_to_indentation();
    let (x, y) = reader.cursor();
    window_copy_acquire_cursor_up(wme, history_size, (*data).oy, old_y, x, y);
}
unsafe fn window_copy_cursor_end_of_line(mut wme: *mut window_mode_entry) {
    let data = window_mode_state::<window_copy_mode_data>(wme);
    let backing = &*(*data).backing;
    let backing_grid = &*backing.grid;
    let history_size = backing_grid.history_size;
    let old_y = (*data).cy;
    let absolute_y = history_size - (*data).oy + old_y;
    let rectangle_selection = (*data)
        .screen
        .sel
        .is_some()
        && (*data).rectflag != 0;
    let mut reader = GridReader::new(backing_grid, (*data).cx, absolute_y);
    reader.cursor_end_of_line(true, rectangle_selection);
    let (mut x, y) = reader.cursor();
    if !rectangle_selection {
        x = window_copy_cursor_limit(wme, y, 0);
    }
    window_copy_acquire_cursor_down(wme, history_size, backing_grid.height, (*data).oy, old_y, x, y, 0);
}
unsafe fn window_copy_other_end(mut wme: *mut window_mode_entry) {
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut s: *mut Screen = &raw mut (*data).screen;
    if (*s)
        .sel
        .is_none()
        && (*data)
            .lineflag
            .0
            == CopyLineSelection::LINE_SEL_NONE.0
    {
        return;
    }
    if (*data)
        .lineflag
        .0
        == CopyLineSelection::LINE_SEL_LEFT_RIGHT.0
    {
        (*data).lineflag = CopyLineSelection::LINE_SEL_RIGHT_LEFT;
    } else if (*data)
        .lineflag
        .0
        == CopyLineSelection::LINE_SEL_RIGHT_LEFT.0
    {
        (*data).lineflag = CopyLineSelection::LINE_SEL_LEFT_RIGHT;
    }
    match (*data).cursordrag {
        CopyCursorDrag::CURSORDRAG_NONE | CopyCursorDrag::CURSORDRAG_SEL => {
            (*data).cursordrag = CopyCursorDrag::CURSORDRAG_ENDSEL;
        }
        CopyCursorDrag::CURSORDRAG_ENDSEL => {
            (*data).cursordrag = CopyCursorDrag::CURSORDRAG_SEL;
        }
        _ => {}
    }
    let mut selx = (*data).endselx;
    let mut sely = (*data).endsely;
    if (*data)
        .cursordrag
        .0
        == CopyCursorDrag::CURSORDRAG_SEL.0
    {
        selx = (*data).selx;
        sely = (*data).sely;
    }
    let yy;
    (*data).cx = selx;
    let backing = &*(*data).backing;
    let backing_grid = &*backing.grid;
    let hsize = backing_grid.history_size;
    let screen = &*s;
    let screen_grid = &*screen.grid;
    if sely < hsize - (*data).oy {
        (*data).oy = hsize - sely;
        (*data).cy = 0;
    } else if sely > hsize - (*data).oy + screen_grid.height {
        // A selection endpoint retained after history trimming can lie beyond the new grid end.
        (*data).oy = (hsize + screen_grid.height - 1).wrapping_sub(sely);
        (*data).cy = screen_grid.height - 1;
    } else {
        (*data).cy = sely - (hsize - (*data).oy);
    }
    yy = backing_grid.history_size - (*data).oy + (*data).cy;
    let cursor_limit = window_copy_cursor_limit(wme, yy, (*data).rectflag);
    if (*data).cx > cursor_limit {
        (*data).cx = cursor_limit;
    }
    window_copy_update_selection(wme, 1, 1);
    window_copy_redraw_screen(wme);
}
unsafe fn window_copy_cursor_left(mut wme: *mut window_mode_entry) {
    let data = window_mode_state::<window_copy_mode_data>(wme);
    let backing = &*(*data).backing;
    let backing_grid = &*backing.grid;
    let history_size = backing_grid.history_size;
    let old_y = (*data).cy;
    let absolute_y = history_size - (*data).oy + old_y;
    let mut reader = GridReader::new(backing_grid, (*data).cx, absolute_y);
    reader.cursor_left(true);
    let (x, y) = reader.cursor();
    window_copy_acquire_cursor_up(wme, history_size, (*data).oy, old_y, x, y);
}
unsafe fn window_copy_cursor_right(mut wme: *mut window_mode_entry, all: i32) {
    let pane = (*wme).wp;
    let data = window_mode_state::<window_copy_mode_data>(wme);
    let pane_ref = &*pane;
    let window = &*pane_ref.window();
    let options = window.options;
    let backing = &*(*data).backing;
    let backing_grid = &*backing.grid;
    let history_size = backing_grid.history_size;
    let old_y = (*data).cy;
    let absolute_y = history_size - (*data).oy + old_y;
    let one_more = options_get_number(options, c"mode-keys".as_ptr()) != i64::from(MODEKEY_VI);
    let mut reader = GridReader::new(backing_grid, (*data).cx, absolute_y);
    reader.cursor_right(true, all != 0, one_more);
    let (x, y) = reader.cursor();
    window_copy_acquire_cursor_down(wme, history_size, backing_grid.height, (*data).oy, old_y, x, y, 0);
}
unsafe fn window_copy_cursor_up(mut wme: *mut window_mode_entry, scroll_only: i32) {
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let entry = &*wme;
    let pane = &*entry.wp;
    let window = &*pane.window();
    let mut oo: *mut OptionStore = window.options;
    let mut s: *mut Screen = &raw mut (*data).screen;
    let no_rectangle_selection = (*data)
        .screen
        .sel
        .is_none()
        || (*data).rectflag == 0;
    let backing = &*(*data).backing;
    let backing_grid = &*backing.grid;
    let history_size = backing_grid.history_size;
    let screen = &*s;
    let screen_grid = &*screen.grid;
    let screen_height = screen_grid.height;
    let absolute_y = history_size - (*data).oy + (*data).cy;
    let line_length = window_copy_find_length(wme, absolute_y);
    let mut x: u32;
    let mut y: u32;
    if no_rectangle_selection && (*data).cx != line_length {
        (*data).lastcx = (*data).cx;
        (*data).lastsx = line_length;
    }
    if (*data)
        .lineflag
        .0
        == CopyLineSelection::LINE_SEL_LEFT_RIGHT.0
        && absolute_y == (*data).sely
    {
        window_copy_other_end(wme);
    }
    if scroll_only != 0 && options_get_number(oo, c"mode-keys".as_ptr()) == i64::from(MODEKEY_VI) {
        if (*data).cy < screen_height - 1 {
            window_copy_update_cursor(wme, (*data).cx, (*data).cy + 1);
        }
    }
    if scroll_only != 0 || (*data).cy == 0 {
        if no_rectangle_selection {
            (*data).cx = (*data).lastcx;
        }
        window_copy_scroll_down(wme, 1);
        if scroll_only != 0 {
            if (*data).cy == screen_height - 1 {
                window_copy_redraw_lines(wme, (*data).cy, 1);
            } else {
                window_copy_redraw_lines(wme, (*data).cy, 2);
            }
        }
    } else {
        if no_rectangle_selection {
            window_copy_update_cursor(wme, (*data).lastcx, (*data).cy - 1);
        } else {
            window_copy_update_cursor(wme, (*data).cx, (*data).cy - 1);
        }
        if window_copy_update_selection(wme, 1, 0) != 0 {
            if (*data).cy == screen_height - 1 {
                window_copy_redraw_lines(wme, (*data).cy, 1);
            } else {
                window_copy_redraw_lines(wme, (*data).cy, 2);
            }
        }
    }
    if no_rectangle_selection {
        y = history_size - (*data).oy + (*data).cy;
        x = window_copy_find_length(wme, y);
        if (*data).cx >= (*data).lastsx && (*data).cx != x || (*data).cx > x {
            window_copy_update_cursor(wme, x, (*data).cy);
            if window_copy_update_selection(wme, 1, 0) != 0 {
                window_copy_redraw_lines(wme, (*data).cy, 1);
            }
        }
    }
    if (*data)
        .lineflag
        .0
        == CopyLineSelection::LINE_SEL_LEFT_RIGHT.0
    {
        y = history_size - (*data).oy + (*data).cy;
        if (*data).rectflag != 0 {
            x = backing_grid.width;
        } else {
            x = window_copy_find_length(wme, y);
        }
        window_copy_update_cursor(wme, x, (*data).cy);
        if window_copy_update_selection(wme, 1, 0) != 0 {
            window_copy_redraw_lines(wme, (*data).cy, 1);
        }
    } else if (*data)
        .lineflag
        .0
        == CopyLineSelection::LINE_SEL_RIGHT_LEFT.0
    {
        window_copy_update_cursor(wme, 0, (*data).cy);
        if window_copy_update_selection(wme, 1, 0) != 0 {
            window_copy_redraw_lines(wme, (*data).cy, 1);
        }
    }
}
unsafe fn window_copy_cursor_down(mut wme: *mut window_mode_entry, scroll_only: i32) {
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let entry = &*wme;
    let pane = &*entry.wp;
    let window = &*pane.window();
    let mut oo: *mut OptionStore = window.options;
    let mut s: *mut Screen = &raw mut (*data).screen;
    let no_rectangle_selection = (*data)
        .screen
        .sel
        .is_none()
        || (*data).rectflag == 0;
    let backing = &*(*data).backing;
    let backing_grid = &*backing.grid;
    let history_size = backing_grid.history_size;
    let screen = &*s;
    let screen_grid = &*screen.grid;
    let screen_height = screen_grid.height;
    let absolute_y = history_size - (*data).oy + (*data).cy;
    let line_length = window_copy_find_length(wme, absolute_y);
    let mut x: u32;
    let mut y: u32;
    if no_rectangle_selection && (*data).cx != line_length {
        (*data).lastcx = (*data).cx;
        (*data).lastsx = line_length;
    }
    if (*data)
        .lineflag
        .0
        == CopyLineSelection::LINE_SEL_RIGHT_LEFT.0
        && absolute_y == (*data).endsely
    {
        window_copy_other_end(wme);
    }
    if scroll_only != 0 && options_get_number(oo, c"mode-keys".as_ptr()) == i64::from(MODEKEY_VI) {
        if (*data).cy > 0 {
            window_copy_update_cursor(wme, (*data).cx, (*data).cy - 1);
        }
    }
    if scroll_only != 0 || (*data).cy == screen_height - 1 {
        if no_rectangle_selection {
            (*data).cx = (*data).lastcx;
        }
        window_copy_scroll_up(wme, 1);
        if scroll_only != 0 && (*data).cy > 0 {
            window_copy_redraw_lines(wme, (*data).cy - 1, 2);
        }
    } else {
        if no_rectangle_selection {
            window_copy_update_cursor(wme, (*data).lastcx, (*data).cy + 1);
        } else {
            window_copy_update_cursor(wme, (*data).cx, (*data).cy + 1);
        }
        if window_copy_update_selection(wme, 1, 0) != 0 {
            window_copy_redraw_lines(wme, (*data).cy - 1, 2);
        }
    }
    if no_rectangle_selection {
        y = history_size - (*data).oy + (*data).cy;
        x = window_copy_find_length(wme, y);
        if (*data).cx >= (*data).lastsx && (*data).cx != x || (*data).cx > x {
            window_copy_update_cursor(wme, x, (*data).cy);
            if window_copy_update_selection(wme, 1, 0) != 0 {
                window_copy_redraw_lines(wme, (*data).cy, 1);
            }
        }
    }
    if (*data)
        .lineflag
        .0
        == CopyLineSelection::LINE_SEL_LEFT_RIGHT.0
    {
        y = history_size - (*data).oy + (*data).cy;
        if (*data).rectflag != 0 {
            x = backing_grid.width;
        } else {
            x = window_copy_find_length(wme, y);
        }
        window_copy_update_cursor(wme, x, (*data).cy);
        if window_copy_update_selection(wme, 1, 0) != 0 {
            window_copy_redraw_lines(wme, (*data).cy, 1);
        }
    } else if (*data)
        .lineflag
        .0
        == CopyLineSelection::LINE_SEL_RIGHT_LEFT.0
    {
        window_copy_update_cursor(wme, 0, (*data).cy);
        if window_copy_update_selection(wme, 1, 0) != 0 {
            window_copy_redraw_lines(wme, (*data).cy, 1);
        }
    }
}
unsafe fn window_copy_cursor_jump(mut wme: *mut window_mode_entry) {
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut back_s: *mut Screen = (*data).backing;
    let backing = &*back_s;
    let backing_grid = &*backing.grid;
    let mut px = (*data).cx + 1;
    let hsize = backing_grid.history_size;
    let mut py = hsize - (*data).oy + (*data).cy;
    let oldy = (*data).cy;
    let mut reader = GridReader::new(backing_grid, px, py);
    if reader.cursor_jump(&*(*data).jumpchar) {
        (px, py) = reader.cursor();
        window_copy_acquire_cursor_down(wme, hsize, backing_grid.height, (*data).oy, oldy, px, py, 0);
    }
}
unsafe fn window_copy_cursor_jump_back(mut wme: *mut window_mode_entry) {
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut back_s: *mut Screen = (*data).backing;
    let backing = &*back_s;
    let backing_grid = &*backing.grid;
    let mut px = (*data).cx;
    let hsize = backing_grid.history_size;
    let mut py = hsize - (*data).oy + (*data).cy;
    let oldy = (*data).cy;
    let mut reader = GridReader::new(backing_grid, px, py);
    reader.cursor_left(false);
    if reader.cursor_jump_back(&*(*data).jumpchar) {
        (px, py) = reader.cursor();
        window_copy_acquire_cursor_up(wme, hsize, (*data).oy, oldy, px, py);
    }
}
unsafe fn window_copy_cursor_jump_to(mut wme: *mut window_mode_entry) {
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut back_s: *mut Screen = (*data).backing;
    let backing = &*back_s;
    let backing_grid = &*backing.grid;
    let mut px = (*data).cx + 2;
    let hsize = backing_grid.history_size;
    let mut py = hsize - (*data).oy + (*data).cy;
    let oldy = (*data).cy;
    let mut reader = GridReader::new(backing_grid, px, py);
    if reader.cursor_jump(&*(*data).jumpchar) {
        reader.cursor_left(true);
        (px, py) = reader.cursor();
        window_copy_acquire_cursor_down(wme, hsize, backing_grid.height, (*data).oy, oldy, px, py, 0);
    }
}
unsafe fn window_copy_cursor_jump_to_back(mut wme: *mut window_mode_entry) {
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let entry = &*wme;
    let pane = &*entry.wp;
    let window = &*pane.window();
    let mut oo: *mut OptionStore = window.options;
    let mut back_s: *mut Screen = (*data).backing;
    let backing = &*back_s;
    let backing_grid = &*backing.grid;
    let mut px = (*data).cx;
    let hsize = backing_grid.history_size;
    let mut py = hsize - (*data).oy + (*data).cy;
    let oldy = (*data).cy;
    let onemore = options_get_number(oo, c"mode-keys".as_ptr()) != i64::from(MODEKEY_VI);
    let mut reader = GridReader::new(backing_grid, px, py);
    reader.cursor_left(false);
    reader.cursor_left(false);
    if reader.cursor_jump_back(&*(*data).jumpchar) {
        reader.cursor_right(true, false, onemore);
        (px, py) = reader.cursor();
        window_copy_acquire_cursor_up(wme, hsize, (*data).oy, oldy, px, py);
    }
}
unsafe fn window_copy_cursor_next_word(wme: *mut window_mode_entry, separators: *const ::core::ffi::c_char) {
    let data = window_mode_state::<window_copy_mode_data>(wme);
    let backing = &*(*data).backing;
    let backing_grid = &*backing.grid;
    let history_size = backing_grid.history_size;
    let absolute_y = history_size - (*data).oy + (*data).cy;
    let mut reader = GridReader::new(backing_grid, (*data).cx, absolute_y);
    reader.cursor_next_word(CStr::from_ptr(separators));
    let (x, y) = reader.cursor();
    window_copy_acquire_cursor_down(wme, history_size, backing_grid.height, (*data).oy, (*data).cy, x, y, 0);
}
unsafe fn window_copy_cursor_next_word_end_pos(
    wme: *mut window_mode_entry,
    separators: *const ::core::ffi::c_char,
) -> (u32, u32) {
    let data = window_mode_state::<window_copy_mode_data>(wme);
    let backing = &*(*data).backing;
    let backing_grid = &*backing.grid;
    let absolute_y = backing_grid.history_size - (*data).oy + (*data).cy;
    let entry = &*wme;
    let pane = &*entry.wp;
    let window = &*pane.window();
    let options = window.options;
    let mut reader = GridReader::new(backing_grid, (*data).cx, absolute_y);
    if options_get_number(options, c"mode-keys".as_ptr()) == i64::from(MODEKEY_VI) {
        if reader.in_set(GridReader::WHITESPACE) == 0 {
            reader.cursor_right(false, false, false);
        }
        reader.cursor_next_word_end(CStr::from_ptr(separators));
        reader.cursor_left(true);
    } else {
        reader.cursor_next_word_end(CStr::from_ptr(separators));
    }
    reader.cursor()
}
unsafe fn window_copy_cursor_next_word_end(
    wme: *mut window_mode_entry,
    separators: *const ::core::ffi::c_char,
    no_reset: i32,
) {
    let data = window_mode_state::<window_copy_mode_data>(wme);
    let backing = &*(*data).backing;
    let backing_grid = &*backing.grid;
    let history_size = backing_grid.history_size;
    let absolute_y = history_size - (*data).oy + (*data).cy;
    let entry = &*wme;
    let pane = &*entry.wp;
    let window = &*pane.window();
    let options = window.options;
    let mut reader = GridReader::new(backing_grid, (*data).cx, absolute_y);
    if options_get_number(options, c"mode-keys".as_ptr()) == i64::from(MODEKEY_VI) {
        if reader.in_set(GridReader::WHITESPACE) == 0 {
            reader.cursor_right(false, false, false);
        }
        reader.cursor_next_word_end(CStr::from_ptr(separators));
        reader.cursor_left(true);
    } else {
        reader.cursor_next_word_end(CStr::from_ptr(separators));
    }
    let (x, y) = reader.cursor();
    window_copy_acquire_cursor_down(
        wme,
        history_size,
        backing_grid.height,
        (*data).oy,
        (*data).cy,
        x,
        y,
        no_reset,
    );
}
unsafe fn window_copy_cursor_previous_word_pos(
    wme: *mut window_mode_entry,
    separators: *const ::core::ffi::c_char,
) -> (u32, u32) {
    let data = window_mode_state::<window_copy_mode_data>(wme);
    let backing = &*(*data).backing;
    let backing_grid = &*backing.grid;
    let absolute_y = backing_grid.history_size - (*data).oy + (*data).cy;
    let mut reader = GridReader::new(backing_grid, (*data).cx, absolute_y);
    reader.cursor_previous_word(CStr::from_ptr(separators), false, true);
    reader.cursor()
}
unsafe fn window_copy_cursor_previous_word(
    wme: *mut window_mode_entry,
    separators: *const ::core::ffi::c_char,
    already: i32,
) {
    let data = window_mode_state::<window_copy_mode_data>(wme);
    let backing = &*(*data).backing;
    let backing_grid = &*backing.grid;
    let history_size = backing_grid.history_size;
    let absolute_y = history_size - (*data).oy + (*data).cy;
    let entry = &*wme;
    let pane = &*entry.wp;
    let window = &*pane.window();
    let options = window.options;
    let stop_at_end_of_line = options_get_number(options, c"mode-keys".as_ptr()) == i64::from(MODEKEY_EMACS);
    let mut reader = GridReader::new(backing_grid, (*data).cx, absolute_y);
    reader.cursor_previous_word(CStr::from_ptr(separators), already != 0, stop_at_end_of_line);
    let (x, y) = reader.cursor();
    window_copy_acquire_cursor_up(wme, history_size, (*data).oy, (*data).cy, x, y);
}
unsafe fn window_copy_cursor_prompt(mut wme: *mut window_mode_entry, direction: i32, start_output: i32) {
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut s: *mut Screen = (*data).backing;
    let mut gd: *mut Grid = (*s).grid;
    let line = (*gd).history_size - (*data).oy + (*data).cy;
    let line_flag = if start_output != 0 {
        LineFlags::START_OUTPUT
    } else {
        LineFlags::START_PROMPT
    };
    let matched_line = if direction == 0 {
        (0..line)
            .rev()
            .find(|&row| {
                (*grid_get_line(gd, row))
                    .flags
                    .contains(line_flag)
            })
    } else {
        // Copy-mode -s can trim every visible blank line, leaving no final row.
        let last_row = ((*gd).history_size + (*gd).height).wrapping_sub(1);
        if line >= last_row {
            return;
        }
        (line + 1..=last_row).find(|&row| {
            (*grid_get_line(gd, row))
                .flags
                .contains(line_flag)
        })
    };
    let Some(line) = matched_line else {
        return;
    };
    (*data).cx = 0;
    if line > (*gd).history_size {
        (*data).cy = line - (*gd).history_size;
        (*data).oy = 0;
    } else {
        (*data).cy = 0;
        (*data).oy = (*gd).history_size - line;
    }
    window_copy_update_selection(wme, 1, 0);
    window_copy_redraw_screen(wme);
}
unsafe fn window_copy_scroll_up(mut wme: *mut window_mode_entry, mut ny: u32) {
    let mut wp: *mut window_pane = (*wme).wp;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut s: *mut Screen = &raw mut (*data).screen;
    let mut ctx: ScreenWriter = ScreenWriter::default();
    let (screen_width, screen_height) = {
        let screen = &*s;
        let screen_grid = &*screen.grid;
        (screen_grid.width, screen_grid.height)
    };
    ny = ny.min((*data).oy);
    if ny == 0 {
        return;
    }
    (*data).oy -= ny;
    window_pane_scrollbar_show(wp, 1);
    if !(*data)
        .searchmark
        .is_null()
        && (*data).timeout == 0
    {
        window_copy_search_marks(wme, ptr::null_mut(), (*data).searchregex, 1);
    }
    window_copy_update_selection_view(wme, 0, 0);
    if window_copy_cursor_line_active(wme) != 0 {
        window_copy_redraw_screen(wme);
        return;
    }
    if window_copy_line_numbers_active(wme) != 0 {
        if window_copy_line_number_mode(wme)
            != window_copy_line_numbers::WINDOW_COPY_LINE_NUMBERS_ABSOLUTE.0 as i32
        {
            window_copy_redraw_screen(wme);
            return;
        }
        ctx = ScreenWriter::start(&raw mut (*data).screen);
        screen_write_cursormove(&raw mut ctx, Some(0), Some(0), false);
        screen_write_deleteline(&raw mut ctx, ny, Colour::Default);
        // A repeat larger than the view made C's wrapped start exceed the end: no lines were written.
        if ny <= screen_height {
            window_copy_write_lines(wme, &raw mut ctx, screen_height - ny, ny);
        }
        window_copy_write_line(wme, &raw mut ctx, 0);
        if screen_height > 1 {
            window_copy_write_line(wme, &raw mut ctx, 1);
        }
        if screen_height > 3 {
            window_copy_write_line(wme, &raw mut ctx, screen_height - 2);
        }
        if (*s)
            .sel
            .is_some()
            && screen_height > ny
        {
            window_copy_write_line(wme, &raw mut ctx, screen_height - ny - 1);
        }
        screen_write_cursormove(
            &raw mut ctx,
            Some(window_copy_cursor_offset(wme, (*data).cx, screen_width)),
            Some((*data).cy),
            false,
        );
        ctx.finish();
        (*wp)
            .flags
            .insert(crate::mux::window::PaneFlags::REDRAW | crate::mux::window::PaneFlags::REDRAWSCROLLBAR);
        return;
    }
    if window_pane_scrollbar_overlay_visible(wp) != 0 {
        ctx = ScreenWriter::start(&raw mut (*data).screen);
    } else {
        ctx = ScreenWriter::start_pane(wp, ptr::null_mut());
    }
    screen_write_cursormove(&raw mut ctx, Some(0), Some(0), false);
    screen_write_deleteline(&raw mut ctx, ny, Colour::Default);
    if ny <= screen_height {
        window_copy_write_lines(wme, &raw mut ctx, screen_height - ny, ny);
    }
    window_copy_write_line(wme, &raw mut ctx, 0);
    if screen_height > 1 {
        window_copy_write_line(wme, &raw mut ctx, 1);
    }
    if screen_height > 3 {
        window_copy_write_line(wme, &raw mut ctx, screen_height - 2);
    }
    if (*s)
        .sel
        .is_some()
        && screen_height > ny
    {
        window_copy_write_line(wme, &raw mut ctx, screen_height - ny - 1);
    }
    screen_write_cursormove(
        &raw mut ctx,
        Some(window_copy_cursor_offset(wme, (*data).cx, screen_width)),
        Some((*data).cy),
        false,
    );
    ctx.finish();
    window_pane_scrollbar_redraw(wp);
}
unsafe fn window_copy_scroll_down(mut wme: *mut window_mode_entry, mut ny: u32) {
    let mut wp: *mut window_pane = (*wme).wp;
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let mut s: *mut Screen = &raw mut (*data).screen;
    let mut ctx: ScreenWriter = ScreenWriter::default();
    let history_size = {
        let backing = &*(*data).backing;
        let backing_grid = &*backing.grid;
        backing_grid.history_size
    };
    let (screen_width, screen_height) = {
        let screen = &*s;
        let screen_grid = &*screen.grid;
        (screen_grid.width, screen_grid.height)
    };
    if ny > history_size {
        return;
    }
    let remaining_history = history_size - (*data).oy;
    ny = ny.min(remaining_history);
    if ny == 0 {
        return;
    }
    (*data).oy += ny;
    window_pane_scrollbar_show(wp, 1);
    if !(*data)
        .searchmark
        .is_null()
        && (*data).timeout == 0
    {
        window_copy_search_marks(wme, ptr::null_mut(), (*data).searchregex, 1);
    }
    window_copy_update_selection_view(wme, 0, 0);
    if window_copy_cursor_line_active(wme) != 0 {
        window_copy_redraw_screen(wme);
        return;
    }
    if window_copy_line_numbers_active(wme) != 0 {
        if window_copy_line_number_mode(wme)
            != window_copy_line_numbers::WINDOW_COPY_LINE_NUMBERS_ABSOLUTE.0 as i32
        {
            window_copy_redraw_screen(wme);
            return;
        }
        ctx = ScreenWriter::start(&raw mut (*data).screen);
        screen_write_cursormove(&raw mut ctx, Some(0), Some(0), false);
        screen_write_insertline(&raw mut ctx, ny, Colour::Default);
        window_copy_write_lines(wme, &raw mut ctx, 0, ny);
        if (*s)
            .sel
            .is_some()
            && screen_height > ny
        {
            window_copy_write_line(wme, &raw mut ctx, ny);
        } else if ny == 1 {
            window_copy_write_line(wme, &raw mut ctx, 1);
        }
        screen_write_cursormove(
            &raw mut ctx,
            Some(window_copy_cursor_offset(wme, (*data).cx, screen_width)),
            Some((*data).cy),
            false,
        );
        ctx.finish();
        (*wp)
            .flags
            .insert(crate::mux::window::PaneFlags::REDRAW | crate::mux::window::PaneFlags::REDRAWSCROLLBAR);
        return;
    }
    if window_pane_scrollbar_overlay_visible(wp) != 0 {
        ctx = ScreenWriter::start(&raw mut (*data).screen);
    } else {
        ctx = ScreenWriter::start_pane(wp, ptr::null_mut());
    }
    screen_write_cursormove(&raw mut ctx, Some(0), Some(0), false);
    screen_write_insertline(&raw mut ctx, ny, Colour::Default);
    window_copy_write_lines(wme, &raw mut ctx, 0, ny);
    if (*s)
        .sel
        .is_some()
        && screen_height > ny
    {
        window_copy_write_line(wme, &raw mut ctx, ny);
    } else if ny == 1 {
        window_copy_write_line(wme, &raw mut ctx, 1);
    }
    screen_write_cursormove(
        &raw mut ctx,
        Some(window_copy_cursor_offset(wme, (*data).cx, screen_width)),
        Some((*data).cy),
        false,
    );
    ctx.finish();
    window_pane_scrollbar_redraw(wp);
}
unsafe fn window_copy_rectangle_set(mut wme: *mut window_mode_entry, rectflag: i32) {
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    (*data).rectflag = rectflag;
    let backing = &*(*data).backing;
    let backing_grid = &*backing.grid;
    let py = backing_grid.history_size - (*data).oy + (*data).cy;
    let px = window_copy_cursor_limit(wme, py, (*data).rectflag);
    if (*data).cx > px {
        window_copy_update_cursor(wme, px, (*data).cy);
    }
    window_copy_update_selection(wme, 1, 0);
    window_copy_redraw_screen(wme);
}
unsafe fn window_copy_move_mouse(mut m: *mut MouseEvent) {
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut wme: *mut window_mode_entry = ptr::null_mut();
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    let mut data: *mut window_copy_mode_data = ptr::null_mut();
    wp = cmd_mouse_pane(m, ptr::null_mut(), ptr::null_mut());
    if wp.is_null() {
        return;
    }
    wme = (*wp).current_mode();
    if wme.is_null() {
        return;
    }
    if !ptr::eq((*wme).mode, &window_copy_mode) && !ptr::eq((*wme).mode, &window_view_mode) {
        return;
    }
    if cmd_mouse_at(wp, m, &raw mut x, &raw mut y, 0) != 0 {
        return;
    }
    data = window_mode_state::<window_copy_mode_data>(wme);
    let data_ref = &*data;
    let screen = &data_ref.screen;
    let screen_grid = &*screen.grid;
    x = window_copy_cursor_unoffset(wme, x, screen_grid.width);
    window_copy_update_cursor(wme, x, y);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_copy_start_drag(mut c: *mut client, mut m: *mut MouseEvent) {
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut wme: *mut window_mode_entry = ptr::null_mut();
    let mut data: *mut window_copy_mode_data = ptr::null_mut();
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    let mut on_start: i32 = 0;
    let mut on_end: i32 = 0;
    if c.is_null() {
        return;
    }
    wp = cmd_mouse_pane(m, ptr::null_mut(), ptr::null_mut());
    if wp.is_null() {
        return;
    }
    wme = (*wp).current_mode();
    if wme.is_null() {
        return;
    }
    if !ptr::eq((*wme).mode, &window_copy_mode) && !ptr::eq((*wme).mode, &window_view_mode) {
        return;
    }
    if cmd_mouse_at(wp, m, &raw mut x, &raw mut y, 1) != 0 {
        return;
    }
    (*c).tty
        .mouse_drag_update = Some(window_copy_drag_update);
    (*c).tty
        .mouse_drag_release = Some(window_copy_drag_release);
    data = window_mode_state::<window_copy_mode_data>(wme);
    let inside_selection = window_copy_mouse_in_selection(wme, x, y, &raw mut on_start, &raw mut on_end);
    let screen_width = {
        let data_ref = &*data;
        let screen = &data_ref.screen;
        let screen_grid = &*screen.grid;
        screen_grid.width
    };
    let history_size = {
        let backing = &*(*data).backing;
        let backing_grid = &*backing.grid;
        backing_grid.history_size
    };
    x = window_copy_cursor_unoffset(wme, x, screen_width);
    let yg = history_size - (*data).oy + y;
    if on_start != 0
        || on_end != 0
        || inside_selection == 0
        || x < (*data).selrx
        || x > (*data).endselrx
        || yg != (*data).selry
    {
        (*data).lineflag = CopyLineSelection::LINE_SEL_NONE;
        (*data).selflag = CopySelectionUnit::SEL_CHAR;
    }
    match (*data).selflag {
        CopySelectionUnit::SEL_WORD => {
            if !(*data)
                .separators
                .is_null()
            {
                window_copy_update_cursor(wme, x, y);
                (x, y) = window_copy_cursor_previous_word_pos(wme, (*data).separators);
                let view_top = history_size - (*data).oy;
                // Selecting a word that begins on a prior wrapped line returns a row above the view.
                y = y.wrapping_sub(view_top);
            }
            window_copy_update_cursor(wme, x, y);
        }
        CopySelectionUnit::SEL_LINE => {
            window_copy_update_cursor(wme, 0, y);
        }
        CopySelectionUnit::SEL_CHAR => {
            window_copy_update_cursor(wme, x, y);
            if inside_selection == 0 {
                window_copy_start_selection(wme);
            } else {
                if on_start != 0 {
                    (*data).cursordrag = CopyCursorDrag::CURSORDRAG_SEL;
                } else if on_end != 0 {
                    (*data).cursordrag = CopyCursorDrag::CURSORDRAG_ENDSEL;
                }
                window_copy_update_selection(wme, 1, 0);
            }
        }
        _ => {}
    }
    window_copy_redraw_screen(wme);
    window_copy_drag_update(c, m);
}
unsafe fn window_copy_drag_update(mut c: *mut client, mut m: *mut MouseEvent) {
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut wme: *mut window_mode_entry = ptr::null_mut();
    let mut data: *mut window_copy_mode_data = ptr::null_mut();
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    if c.is_null() {
        return;
    }
    wp = cmd_mouse_pane(m, ptr::null_mut(), ptr::null_mut());
    if wp.is_null() {
        return;
    }
    wme = (*wp).current_mode();
    if wme.is_null() {
        return;
    }
    if !ptr::eq((*wme).mode, &window_copy_mode) && !ptr::eq((*wme).mode, &window_view_mode) {
        return;
    }
    data = window_mode_state::<window_copy_mode_data>(wme);
    let (core, owner) = window_copy_deadline_owner(wme);
    core.disarm(owner, DeadlineKind::CopyDrag);
    if cmd_mouse_at(wp, m, &raw mut x, &raw mut y, 0) != 0 {
        return;
    }
    let (screen_width, screen_height) = {
        let data_ref = &*data;
        let screen = &data_ref.screen;
        let screen_grid = &*screen.grid;
        (screen_grid.width, screen_grid.height)
    };
    x = window_copy_cursor_unoffset(wme, x, screen_width);
    let old_cx = (*data).cx;
    let old_cy = (*data).cy;
    window_copy_update_cursor(wme, x, y);
    if window_copy_update_selection(wme, 1, 0) != 0 {
        window_copy_redraw_selection(wme, old_cy);
    }
    if old_cy != (*data).cy || old_cx == (*data).cx {
        if y == 0 {
            window_copy_arm_deadline(wme, DeadlineKind::CopyDrag);
            window_copy_cursor_up(wme, 1);
        } else if y == screen_height - 1 {
            window_copy_arm_deadline(wme, DeadlineKind::CopyDrag);
            window_copy_cursor_down(wme, 1);
        }
    }
}
unsafe fn window_copy_drag_release(mut c: *mut client, mut m: *mut MouseEvent) {
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut wme: *mut window_mode_entry = ptr::null_mut();
    let mut data: *mut window_copy_mode_data = ptr::null_mut();
    if c.is_null() {
        return;
    }
    wp = cmd_mouse_pane(m, ptr::null_mut(), ptr::null_mut());
    if wp.is_null() {
        return;
    }
    wme = (*wp).current_mode();
    if wme.is_null() {
        return;
    }
    if !ptr::eq((*wme).mode, &window_copy_mode) && !ptr::eq((*wme).mode, &window_view_mode) {
        return;
    }
    data = window_mode_state::<window_copy_mode_data>(wme);
    if window_copy_line_numbers_active(wme) != 0 {
        window_copy_drag_update(c, m);
    }
    (*data).cursordrag = CopyCursorDrag::CURSORDRAG_NONE;
    let (core, owner) = window_copy_deadline_owner(wme);
    core.disarm(owner, DeadlineKind::CopyDrag);
}
unsafe fn window_copy_jump_to_mark(mut wme: *mut window_mode_entry) {
    let mut data: *mut window_copy_mode_data = window_mode_state::<window_copy_mode_data>(wme);
    let tmx = (*data).cx;
    let backing = &*(*data).backing;
    let backing_grid = &*backing.grid;
    let history_size = backing_grid.history_size;
    let tmy = history_size - (*data).oy + (*data).cy;
    (*data).cx = (*data).mx;
    if (*data).my < history_size {
        (*data).cy = 0;
        (*data).oy = history_size - (*data).my;
    } else {
        (*data).cy = (*data).my - history_size;
        (*data).oy = 0;
    }
    (*data).mx = tmx;
    (*data).my = tmy;
    (*data).showmark = 1;
    window_copy_update_selection(wme, 0, 0);
    window_copy_redraw_screen(wme);
}
unsafe fn window_copy_acquire_cursor_up(
    wme: *mut window_mode_entry,
    hsize: u32,
    oy: u32,
    oldy: u32,
    px: u32,
    py: u32,
) {
    let view_top = hsize - oy;
    let (cursor_y, scroll_count, redraw_count);
    if py < view_top {
        scroll_count = view_top - py;
        cursor_y = 0;
        redraw_count = 1;
    } else {
        scroll_count = 0;
        cursor_y = py - view_top;
        redraw_count = oldy - cursor_y + 1;
    }
    for _ in 0..scroll_count {
        window_copy_cursor_up(wme, 1);
    }
    window_copy_update_cursor(wme, px, cursor_y);
    if window_copy_update_selection(wme, 1, 0) != 0 {
        window_copy_redraw_lines(wme, cursor_y, redraw_count);
    }
}
unsafe fn window_copy_acquire_cursor_down(
    wme: *mut window_mode_entry,
    hsize: u32,
    sy: u32,
    oy: u32,
    mut oldy: u32,
    px: u32,
    py: u32,
    no_reset: i32,
) {
    let cursor_y = py - (hsize - oy);
    // The copied backing grid can have zero rows after trimming trailing blanks.
    let last_row = sy.wrapping_sub(1);
    let (scroll_count, redraw_count);
    if cursor_y > last_row {
        scroll_count = cursor_y - last_row;
        oldy = last_row;
        redraw_count = 1;
    } else {
        scroll_count = 0;
        redraw_count = cursor_y - oldy + 1;
    }
    for _ in 0..scroll_count {
        window_copy_cursor_down(wme, 1);
    }
    if cursor_y > last_row {
        window_copy_update_cursor(wme, px, last_row);
    } else {
        window_copy_update_cursor(wme, px, cursor_y);
    }
    if window_copy_update_selection(wme, 1, no_reset) != 0 {
        window_copy_redraw_lines(wme, oldy, redraw_count);
    }
}

#[cfg(test)]
mod tests {
    use super::window_copy_clip_width;

    #[test]
    fn search_mark_width_stops_at_view_boundary() {
        assert_eq!(window_copy_clip_width(4, 6, 4, 2), 2);
        assert_eq!(window_copy_clip_width(2, 4, 4, 2), 2);
    }
}
