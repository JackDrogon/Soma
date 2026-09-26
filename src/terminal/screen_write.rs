use ::core::ffi::{CStr, c_char, c_int};
use std::time::Duration;

use nix::errno::Errno;
use tokio::time::Instant;

use crate::app::log::LogBytes;
use crate::app::server_client::client;
use crate::app::server_fn::server_redraw_window_borders;
use crate::app::tmux::global_options;
use crate::config::options::options_get_number;
use crate::format::draw::format_draw;
use crate::mux::layout::layout_fix_panes;
use crate::mux::session::session_has;
use crate::mux::window::{
    PANE_REDRAW, PANE_REDRAWSCROLLBAR, visible_range, visible_ranges, window, window_pane,
    window_pane_clear_resizes, window_pane_is_floating, window_pane_scrollbar_overlay_visible,
    window_pane_scrollbar_redraw, window_pane_send_resize, window_panes,
};
use crate::mux::window_visible::{window_position_is_visible, window_visible_ranges};
use crate::platform::bytes::{ByteWriter, build_c_string_or_fatal, c_string_bytes, try_build_bytes};
use crate::platform::libc_bindings::{bitstr_t, calloc, free, size_t, ssize_t, u_char, u_int, uint64_t};
use crate::runtime::deadline::{DeadlineKind, DeadlineOwner, DueDeadline};
use crate::terminal::colour::{AnsiColour, Colour};
use crate::terminal::grid::{
    Cell, CellAttributes, CellFlags, Grid, GridFlags, Line, LineFlags, grid_cells_equal, grid_clear_history,
    grid_default_cell, grid_get_cell, grid_get_line,
};
use crate::terminal::grid_view::{
    grid_view_clear, grid_view_clear_history, grid_view_delete_cells, grid_view_delete_lines,
    grid_view_delete_lines_region, grid_view_get_cell, grid_view_insert_cells, grid_view_insert_lines,
    grid_view_insert_lines_region, grid_view_scroll_region_down, grid_view_scroll_region_up, grid_view_set_cell,
    grid_view_set_cells, grid_view_set_padding,
};
use crate::terminal::screen::Screen;
use crate::terminal::screen::{
    ScreenMode, screen_alternate_off, screen_alternate_on, screen_check_selection, screen_reset_tabs,
    screen_select_cell,
};
use crate::terminal::tty::{
    CLIENT_REDRAWWINDOW, TtyCommand, TtyCommandArgument, TtyContextFlags, tty_cmd_alignmenttest, tty_cmd_cell,
    tty_cmd_cells, tty_cmd_clearcharacter, tty_cmd_clearendofscreen, tty_cmd_clearscreen,
    tty_cmd_clearstartofscreen, tty_cmd_deletecharacter, tty_cmd_deleteline, tty_cmd_insertcharacter,
    tty_cmd_insertline, tty_cmd_rawstring, tty_cmd_redrawline, tty_cmd_reverseindex, tty_cmd_scrolldown,
    tty_cmd_scrollup, tty_cmd_setselection, tty_cmd_syncstart, tty_ctx, tty_default_colours, tty_style_ctx,
    tty_update_window_offset, tty_window_offset, tty_write,
};
use crate::terminal::tty_acs::{tty_acs_double_borders, tty_acs_heavy_borders, tty_acs_rounded_borders};
use crate::terminal::utf8::{
    Utf8Char, utf8_append, utf8_copy, utf8_fromcstr, utf8_open, utf8_state, utf8_strlen,
};
use crate::terminal::utf8_combined::{
    hanguljamo_check_state, hanguljamo_state, utf8_has_zwj, utf8_is_hangul_filler, utf8_is_vs, utf8_is_zwj,
    utf8_should_combine,
};
use crate::ui::menu::{box_lines, menu};
use crate::ui::status::{status_at_line, status_line_size};
/// One screen line's collected output (tmux `struct screen_write_cline`): the
/// text bytes collected at each column, and the runs and clears waiting to be
/// sent, in column order and never overlapping.
#[derive(Default)]
pub struct WriteLine {
    /// One byte per column, allocated the first time text is collected here.
    data: Vec<u8>,
    items: Vec<CollectItem>,
}

/// A run of collected text or a clear on one line (tmux `struct
/// screen_write_citem`), covering columns `x..x + used`.
#[derive(Clone, Copy, Default)]
struct CollectItem {
    x: u_int,
    used: u_int,
    /// A text run that continues the line above, which wrapped into this one.
    wrapped: bool,
    kind: CollectKind,
    /// The cell every character of a text run is drawn with.
    cell: Cell,
}

/// `repr(u8)` makes all-zero memory `Text`, so a zeroed writer holds a valid
/// pending item (see [`ScreenWriter`]).
#[derive(Clone, Copy, Default)]
#[repr(u8)]
enum CollectKind {
    /// The characters are the line's collected bytes at the item's columns.
    #[default]
    Text,
    Clear {
        background: Colour,
    },
}

bitflags::bitflags! {
    /// What a writer has already done or found out (tmux `SCREEN_WRITE_*`).
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    struct WriterFlags: u8 {
        /// Synchronized output has been started on the terminals written to.
        const SYNC = 0x1;
        /// The pane is off its window or under a floating pane.
        const OBSCURED = 0x2;
        /// `OBSCURED` has been worked out.
        const CHECKED_IF_OBSCURED = 0x4;
    }
}

/// Fills in the `tty_ctx` of a writer that draws somewhere other than a pane
/// (a popup, copy mode's backing screen), reading its callback data.
pub type InitTtyContext = unsafe fn(*mut ScreenWriter, *mut tty_ctx);

/// A writer onto one screen (tmux `struct screen_write_ctx`): it updates the
/// grid and tells the terminals showing the screen what changed, collecting
/// runs of plain text and line clears per line until it flushes them.
///
/// Start one with [`ScreenWriter::start`], [`ScreenWriter::start_pane`] or
/// [`ScreenWriter::start_callback`] and end it with [`ScreenWriter::finish`],
/// which flushes whatever is still collected. Ending is explicit rather than
/// `Drop` because callers finish at chosen points, not at scope exit, and the
/// input parser keeps its writer in a long-lived structure between parses.
///
/// The screen and pane are raw pointers rather than a borrow: writers live in
/// long-lived structures (`InputParser`, format drawing's writer array) and
/// are passed as `*mut` to callees that reach the same screen by other paths.
#[derive(Clone, Copy)]
pub struct ScreenWriter {
    /// The pane shown on the terminals, or null for a screen drawn elsewhere.
    pub pane: *mut window_pane,
    pub screen: *mut Screen,
    flags: WriterFlags,
    init_tty_context: Option<InitTtyContext>,
    /// Handed to `init_tty_context` through the writer.
    pub callback_data: *mut ::core::ffi::c_void,
    /// The text run being collected at the cursor; it moves onto its line's
    /// list when it ends.
    pending_item: CollectItem,
    /// Lines scrolled since the last flush, sent to the terminals as one scroll.
    scrolled: u_int,
    /// The background the scrolled-in lines were cleared with.
    background: Colour,
}

impl Default for ScreenWriter {
    /// A writer that has not been started: no screen and nothing collected.
    fn default() -> Self {
        Self {
            pane: ::core::ptr::null_mut(),
            screen: ::core::ptr::null_mut(),
            flags: WriterFlags::empty(),
            init_tty_context: None,
            callback_data: ::core::ptr::null_mut(),
            pending_item: CollectItem::default(),
            scrolled: 0,
            background: Colour::Default,
        }
    }
}
/// The pane's pending output is being thrown away (tmux `PANE_DROP`).
const PANE_DROP: c_int = 0x2;

// Box-drawing cell types (tmux `CELL_*`), indexes into the border tables.
const CELL_UD: c_int = 1;
const CELL_LR: c_int = 2;
const CELL_RD: c_int = 3;
const CELL_LD: c_int = 4;
const CELL_RU: c_int = 5;
const CELL_LU: c_int = 6;
const CELL_URD: c_int = 9;
const CELL_ULD: c_int = 10;
/// ACS characters for each cell type, drawn with the alternate charset.
const CELL_BORDERS: &[u8; 13] = b" xqlkmjwvtun~";
const SIMPLE_BORDERS: &[u8; 13] = b" |-+++++++++.";
const PADDED_BORDERS: &[u8; 13] = b"             ";

/// Passed for a cursor coordinate that should stay where it is.
const KEEP_POSITION: c_int = -1;

/// A `tty_ctx` with every field empty, for [`screen_write_initctx`] to fill
/// in, as the C `memset` left it.
fn empty_tty_context() -> tty_ctx {
    tty_ctx {
        screen: ::core::ptr::null_mut(),
        redraw: None,
        set_client: None,
        callback_data: ::core::ptr::null_mut(),
        cell: ::core::ptr::null(),
        flags: TtyContextFlags::empty(),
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
        background: Colour::Basic(AnsiColour::Black),
        defaults: Cell::ZEROED,
        style: tty_style_ctx {
            defaults: ::core::ptr::null(),
            palette: ::core::ptr::null_mut(),
            dim: 0,
            hyperlinks: ::core::ptr::null_mut(),
        },
        visible_x: 0,
        visible_y: 0,
        visible_width: 0,
        visible_height: 0,
    }
}

/// The parts of a `width`-column span starting at window position `x`,`y`
/// that no other pane covers (`window_visible_ranges`).
///
/// # Safety
/// `pane` must be null or a live pane. The slice lives in a buffer shared by
/// every call, so it must be dropped before `window_visible_ranges` runs again.
unsafe fn uncovered_ranges<'a>(pane: *mut window_pane, x: c_int, y: c_int, width: u_int) -> &'a [visible_range] {
    range_slice(window_visible_ranges(pane, x, y, width, ::core::ptr::null_mut()))
}

/// The entries of a `window_visible_ranges` result.
///
/// # Safety
/// As for [`uncovered_ranges`]: the slice is only valid until the next
/// `window_visible_ranges` call.
unsafe fn range_slice<'a>(ranges: *const visible_ranges) -> &'a [visible_range] {
    if (*ranges).used == 0 {
        return &[];
    }
    // SAFETY: `ranges` holds `used` initialised entries; the caller keeps the
    // buffer alive (see above).
    unsafe { ::core::slice::from_raw_parts((*ranges).ranges, (*ranges).used as usize) }
}

/// Columns of a span that other panes leave visible.
fn visible_width(ranges: &[visible_range]) -> u_int {
    ranges
        .iter()
        .fold(0, |width: u_int, range| width.wrapping_add(range.nx))
}

pub(crate) unsafe fn screen_write_handle_offset_due(window: *mut window, due: DueDeadline) {
    let Some(key) = (*window).key else {
        return;
    };
    if due.owner != DeadlineOwner::Window(key) || due.kind != DeadlineKind::WindowOffset {
        return;
    }
    tty_update_window_offset(window);
}
/// Moves the cursor, clamped to the screen; [`KEEP_POSITION`] leaves a
/// coordinate where it is. A pane's window then rechecks its offset shortly.
unsafe fn screen_write_set_cursor(writer: *mut ScreenWriter, mut x: c_int, mut y: c_int) {
    let pane = (*writer).pane;
    let screen = (*writer).screen;
    if x != KEEP_POSITION
        && x as u_int == (*screen).cursor_x
        && y != KEEP_POSITION
        && y as u_int == (*screen).cursor_y
    {
        return;
    }
    if x != KEEP_POSITION {
        if x as u_int > (*(*screen).grid).width {
            // Wraps like C: a zero width becomes UINT_MAX, i.e. "do not move".
            x = (*(*screen).grid)
                .width
                .wrapping_sub(1) as c_int;
        }
        (*screen).cursor_x = x as u_int;
    }
    if y != KEEP_POSITION {
        // Wraps like C: a zero height becomes UINT_MAX, so this clamp never fires.
        if y as u_int
            > (*(*screen).grid)
                .height
                .wrapping_sub(1)
        {
            y = (*(*screen).grid)
                .height
                .wrapping_sub(1) as c_int;
        }
        (*screen).cursor_y = y as u_int;
    }
    if pane.is_null() {
        return;
    }

    let window = (*pane).window;
    let model = (*window)
        .model
        .expect("registered window has no model handle");
    let key = (*window)
        .key
        .expect("registered window has no model key");
    let owner = DeadlineOwner::Window(key);
    if !model.is_armed(owner, DeadlineKind::WindowOffset) {
        let order = (*window)
            .offset_deadline_order
            .expect("registered window has no offset deadline order");
        model
            .try_arm(owner, DeadlineKind::WindowOffset, order, Instant::now() + Duration::from_millis(10))
            .unwrap_or_else(|_| crate::fatalx!("out of memory"));
    }
}

/// `tty_ctx` redraw callback: the pane is redrawn whole later.
unsafe fn screen_write_redraw_cb(tty_context: *const tty_ctx) {
    let pane = (*tty_context).callback_data as *mut window_pane;
    if !pane.is_null() {
        (*pane).flags |= PANE_REDRAW;
    }
}

/// `tty_ctx` client callback: whether `client` should be sent the command
/// (1), not (0), or the pane redrawn instead (-1). Places the pane on the
/// client's terminal when it is sent.
unsafe fn screen_write_set_client_cb(tty_context: *mut tty_ctx, client: *mut client) -> c_int {
    let pane = (*tty_context).callback_data as *mut window_pane;
    if (*tty_context)
        .flags
        .contains(TtyContextFlags::INVISIBLE_PANES)
    {
        return c_int::from(session_has((*client).session, (*pane).window) != 0);
    }
    if (*(*(*client).session).curw).window != (*pane).window
        || (*pane)
            .layout_cell
            .is_null()
    {
        return 0;
    }
    if (*pane).flags & (PANE_REDRAW | PANE_DROP) != 0 {
        return -1;
    }
    if (*client).flags & CLIENT_REDRAWWINDOW as uint64_t != 0 {
        crate::log_debug!(
            "screen_write_set_client_cb: adding %{} to deferred redraw",
            (*pane)
                .id
                .get()
        );
        (*pane).flags |= PANE_REDRAW | PANE_REDRAWSCROLLBAR;
        return -1;
    }

    let bigger = tty_window_offset(
        &raw mut (*client).tty,
        &raw mut (*tty_context).visible_x,
        &raw mut (*tty_context).visible_y,
        &raw mut (*tty_context).visible_width,
        &raw mut (*tty_context).visible_height,
    );
    (*tty_context)
        .flags
        .set(TtyContextFlags::WINDOW_BIGGER, bigger);
    (*tty_context).window_offset_x = (*pane).xoff;
    (*tty_context).offset_x = (*tty_context).window_offset_x;
    (*tty_context).window_offset_y = (*pane).yoff;
    (*tty_context).offset_y = (*tty_context).window_offset_y;
    if status_at_line(client) == 0 {
        // Wraps like C: a negative yoff cast to u_int is a large row, then shifted.
        (*tty_context).offset_y =
            ((*tty_context).offset_y as u_int).wrapping_add(status_line_size(client)) as c_int;
    }
    1
}

/// Whether the writer's pane is off its window or under a floating pane,
/// worked out once per writer.
unsafe fn screen_write_pane_is_obscured(writer: *mut ScreenWriter) -> bool {
    let pane = (*writer).pane;
    if pane.is_null() {
        return false;
    }
    if (*writer)
        .flags
        .contains(WriterFlags::CHECKED_IF_OBSCURED)
    {
        return (*writer)
            .flags
            .contains(WriterFlags::OBSCURED);
    }
    (*writer).flags |= WriterFlags::CHECKED_IF_OBSCURED;

    // Wraps like C: a negative offset cast to u_int is a large coordinate.
    let off_window = (*pane).xoff < 0
        || (*pane).yoff < 0
        || ((*pane).xoff as u_int).wrapping_add((*pane).sx) > (*(*pane).window).sx
        || ((*pane).yoff as u_int).wrapping_add((*pane).sy) > (*(*pane).window).sy;
    if off_window {
        (*writer).flags |= WriterFlags::OBSCURED;
        return true;
    }

    // Walk up the z-order: every pane before this one is drawn above it.
    let mut above = pane;
    loop {
        above = *(*((*above)
            .zentry
            .tqe_prev as *mut window_panes))
            .tqh_last;
        if above.is_null() {
            return false;
        }
        // Wraps like C: negative offsets cast to u_int before the edge sum.
        let rows_overlap = (*above).yoff >= (*pane).yoff && (*above).yoff <= (*pane).yoff + (*pane).sy as c_int
            || (*above).yoff + (*above).sy as c_int >= (*pane).yoff
                && ((*above).yoff as u_int).wrapping_add((*above).sy)
                    <= ((*pane).yoff as u_int).wrapping_add((*pane).sy);
        let columns_overlap = (*above).xoff >= (*pane).xoff
            && (*above).xoff <= (*pane).xoff + (*pane).sx as c_int
            || (*above).xoff + (*above).sx as c_int >= (*pane).xoff
                && ((*above).xoff as u_int).wrapping_add((*above).sx)
                    <= ((*pane).xoff as u_int).wrapping_add((*pane).sx);
        if window_pane_is_floating(above) != 0 && rows_overlap && columns_overlap {
            (*writer).flags |= WriterFlags::OBSCURED;
            return true;
        }
    }
}

/// Whether lines `y..y + count` should be drawn now. Under synchronized
/// output they are not: a pane marks them dirty to draw when it ends.
unsafe fn screen_write_should_draw_lines(writer: *mut ScreenWriter, mut y: u_int, mut count: u_int) -> bool {
    let pane = (*writer).pane;
    let screen = (*writer).screen;
    let rows = (*(*screen).grid).height;
    if !pane.is_null() && (*pane).flags & (PANE_REDRAW | PANE_DROP) != 0 {
        return false;
    }
    if !(*screen)
        .mode
        .contains(ScreenMode::SYNC)
    {
        return true;
    }
    if pane.is_null() || y >= rows || count == 0 {
        return false;
    }

    // `y < rows` was checked above, so the remainder cannot wrap.
    if count > rows - y {
        count = rows - y;
    }
    let mut dirty = (*pane).sync_dirty;
    if dirty.is_null() || (*pane).sync_dirty_size != rows {
        // The screen was resized: everything has to be drawn again.
        if !dirty.is_null() {
            y = 0;
            count = rows;
        }
        free(dirty.cast());
        dirty = calloc((rows + 7) as size_t >> 3, size_of::<bitstr_t>()).cast();
        if dirty.is_null() {
            crate::fatal!(Errno::last(), "bit_alloc failed");
        }
        (*pane).sync_dirty = dirty;
        (*pane).sync_dirty_size = rows;
    }
    for line in y..y + count {
        *dirty.add(line as usize >> 3) |= 1 << (line & 7);
    }
    false
}

unsafe fn screen_write_should_draw_line(writer: *mut ScreenWriter, y: u_int) -> bool {
    screen_write_should_draw_lines(writer, y, 1)
}

/// Fills in `tty_context` for a command sent from the writer's current
/// state, starting synchronized output on the first command. `is_sync` asks
/// for the command to be synchronized even on the active pane;
/// `check_obscured` marks it when the pane is partly covered.
///
/// `tty_context` must not move afterwards: its style points at its own
/// `defaults`.
unsafe fn screen_write_initctx(
    writer: *mut ScreenWriter,
    tty_context: *mut tty_ctx,
    is_sync: bool,
    check_obscured: bool,
) {
    let screen = (*writer).screen;
    let pane = (*writer).pane;
    *tty_context = empty_tty_context();
    (*tty_context).screen = screen;
    (*tty_context).width = (*(*screen).grid).width;
    (*tty_context).height = (*(*screen).grid).height;
    (*tty_context).cursor_x = (*screen).cursor_x;
    (*tty_context).cursor_y = (*screen).cursor_y;
    (*tty_context).scroll_lower = (*screen).scroll_lower;
    (*tty_context).scroll_upper = (*screen).scroll_upper;
    if check_obscured && screen_write_pane_is_obscured(writer) {
        (*tty_context).flags |= TtyContextFlags::PANE_OBSCURED;
    }
    (*tty_context).defaults = grid_default_cell;
    (*tty_context)
        .style
        .defaults = &raw mut (*tty_context).defaults;
    (*tty_context)
        .style
        .hyperlinks = (*screen).hyperlinks_ptr();

    if let Some(init_tty_context) = (*writer).init_tty_context {
        init_tty_context(writer, tty_context);
        let palette = (*tty_context)
            .style
            .palette;
        if !palette.is_null() {
            if (*tty_context)
                .defaults
                .foreground
                == Colour::Default
            {
                (*tty_context)
                    .defaults
                    .foreground = (*palette).foreground;
            }
            if (*tty_context)
                .defaults
                .background
                == Colour::Default
            {
                (*tty_context)
                    .defaults
                    .background = (*palette).background;
            }
        }
    } else {
        (*tty_context).redraw = Some(screen_write_redraw_cb);
        if !pane.is_null() {
            tty_default_colours(
                &raw mut (*tty_context).defaults,
                pane,
                &raw mut (*tty_context)
                    .style
                    .dim,
            );
            (*tty_context)
                .style
                .palette = &raw mut (*pane).palette;
            (*tty_context).set_client = Some(screen_write_set_client_cb);
            (*tty_context).callback_data = pane.cast();
        }
    }

    if (*writer)
        .flags
        .contains(WriterFlags::SYNC)
    {
        return;
    }
    if !pane.is_null() && (pane != (*(*pane).window).active || (*pane).screen != &raw mut (*pane).base) {
        (*tty_context).flags |= TtyContextFlags::SYNC;
    } else {
        if pane.is_null() {
            (*tty_context).flags |= TtyContextFlags::OVERLAY_SYNC;
        }
        if is_sync {
            (*tty_context).flags |= TtyContextFlags::SYNC;
        }
    }
    tty_write(tty_cmd_syncstart, tty_context);
    (*writer).flags |= WriterFlags::SYNC;
}
/// What the writers collected for line `y` of `screen`.
///
/// # Safety
/// `screen` must be live with a line list covering `y`, and nothing else may
/// use that line while the reference is held.
unsafe fn write_line<'a>(screen: *mut Screen, y: u_int) -> &'a mut WriteLine {
    unsafe { &mut (&mut (*screen).write_list)[y as usize] }
}

/// Gives `s` one empty [`WriteLine`] per visible line, dropping whatever was
/// collected before.
pub(crate) unsafe fn screen_write_make_list(s: *mut Screen) {
    let lines = (*(*s).grid).height as usize;
    (*s).write_list = ::core::iter::repeat_with(WriteLine::default)
        .take(lines)
        .collect();
}
impl ScreenWriter {
    /// A writer onto `s` with nothing collected, making the screen's line
    /// lists if no writer has made them yet.
    unsafe fn new(s: *mut Screen) -> Self {
        if (*s)
            .write_list
            .is_empty()
        {
            screen_write_make_list(s);
        }
        Self {
            screen: s,
            ..Self::default()
        }
    }

    /// A writer onto a pane's screen, or onto `s` shown in that pane when `s`
    /// is not null.
    pub unsafe fn start_pane(pane: *mut window_pane, mut s: *mut Screen) -> Self {
        if s.is_null() {
            s = (*pane).screen;
        }
        let writer = Self {
            pane,
            ..Self::new(s)
        };
        crate::log_debug!(
            "screen_write_start_pane: size {}x{}, pane %{} (at {},{})",
            (*(*s).grid).width,
            (*(*s).grid).height,
            (*pane)
                .id
                .get(),
            (*pane).xoff as u_int,
            (*pane).yoff as u_int,
        );
        writer
    }

    /// A writer onto `s` whose terminal context `init_tty_context` fills in.
    pub unsafe fn start_callback(
        s: *mut Screen,
        init_tty_context: Option<InitTtyContext>,
        callback_data: *mut ::core::ffi::c_void,
    ) -> Self {
        let writer = Self {
            init_tty_context,
            callback_data,
            ..Self::new(s)
        };
        crate::log_debug!(
            "screen_write_start_callback: size {}x{}, with callback",
            (*(*s).grid).width,
            (*(*s).grid).height,
        );
        writer
    }

    /// A writer onto `s` that no terminal shows.
    pub unsafe fn start(s: *mut Screen) -> Self {
        let writer = Self::new(s);
        crate::log_debug!("screen_write_start: size {}x{}, no pane", (*(*s).grid).width, (*(*s).grid).height,);
        writer
    }

    /// Ends the writer (tmux `screen_write_stop`): the run being collected
    /// goes onto its line and everything collected is sent to the terminals.
    pub unsafe fn finish(&mut self) {
        screen_write_collect_end(self);
        screen_write_collect_flush(self, false, "screen_write_stop");
    }
}
/// Resets the screen's modes, tabs and scroll region and clears it.
pub unsafe fn screen_write_reset(writer: *mut ScreenWriter) {
    let screen = (*writer).screen;
    screen_reset_tabs(screen);
    screen_write_scrollregion(
        writer,
        0,
        (*(*screen).grid)
            .height
            .wrapping_sub(1),
    );
    (*screen).mode = ScreenMode::CURSOR | ScreenMode::WRAP;
    if options_get_number(global_options, c"extended-keys".as_ptr()) == 2 {
        (*screen).mode = (*screen)
            .mode
            .difference(ScreenMode::EXTENDED_KEY_MODES)
            | ScreenMode::EXTENDED_KEYS;
    }
    screen_write_clearscreen(writer, Colour::Default);
    screen_write_set_cursor(writer, 0, 0);
}
/// Writes the single byte `character` with the look of `template`.
pub unsafe fn screen_write_putc(writer: *mut ScreenWriter, template: *const Cell, character: u_char) {
    let mut cell = *template;
    cell.character = Utf8Char::from_byte(character);
    screen_write_cell(writer, &cell);
}
/// What a screen writer reads next out of a formatted message.
enum MessageUnit {
    /// A complete multi-byte character, now held in the caller's `Utf8Char`.
    Character,
    /// A single byte, which the writers judge on its own value.
    Byte(u8),
}

/// Splits a formatted message the way the screen writers read it: a complete
/// multi-byte character at a time, otherwise one byte at a time.
///
/// The message ends at its first NUL, because the C string `xvasprintf`
/// produced is what these writers used to walk. A character whose continuation
/// bytes run past the end of the message ends the walk, so a truncated
/// character is never half-printed; one that decodes to nothing usable is
/// dropped and the walk goes on.
struct MessageUnits<'a> {
    rest: &'a [u8],
}

impl<'a> MessageUnits<'a> {
    fn new(message: &'a [u8]) -> Self {
        Self {
            rest: c_string_bytes(message),
        }
    }

    /// # Safety
    /// `character` is handed to the UTF-8 decoder, which writes through it.
    unsafe fn next(&mut self, character: &mut Utf8Char) -> Option<MessageUnit> {
        loop {
            let (&leader, continuation) = self
                .rest
                .split_first()?;
            if leader <= 0x7f || unsafe { utf8_open(character, leader) }.0 != utf8_state::UTF8_MORE.0 {
                self.rest = continuation;
                return Some(MessageUnit::Byte(leader));
            }

            // `utf8_open` reported how many bytes the character needs in total.
            if continuation.len() < character.len() - 1 {
                self.rest = &[];
                return None;
            }

            let mut state = utf8_state::UTF8_MORE;
            let mut used = 0;
            for &byte in continuation {
                used += 1;
                state = unsafe { utf8_append(character, byte) };
                if state.0 != utf8_state::UTF8_MORE.0 {
                    break;
                }
            }
            self.rest = &continuation[used..];
            if state.0 == utf8_state::UTF8_DONE.0 {
                return Some(MessageUnit::Character);
            }
        }
    }
}

/// Assembles a message, failing the way `xvasprintf` did when memory runs out.
fn build_message(build: impl FnOnce(&mut ByteWriter)) -> Vec<u8> {
    try_build_bytes(build).unwrap_or_else(|_| crate::fatal!(Errno::ENOMEM, "xvasprintf"))
}

/// Whether a lone byte is one the writers put on screen as a single column.
fn prints_as_one_column(byte: u8) -> bool {
    byte == b'\t' || (0x1f < byte && byte < 0x7f)
}

/// Columns the message would take on screen, without writing anything.
///
/// Only what the writers actually print counts: a decoded character's own
/// width, or a single column for a tab or printable ASCII byte.
///
/// # Safety
/// `build` may append through the unsafe [`ByteWriter`] methods, whose pointer
/// requirements the caller has to meet.
pub(crate) unsafe fn screen_write_strlen(build: impl FnOnce(&mut ByteWriter)) -> size_t {
    let message = build_message(build);

    let mut character: Utf8Char = Utf8Char::EMPTY;
    let mut units = MessageUnits::new(&message);
    let mut size: size_t = 0;
    while let Some(unit) = unsafe { units.next(&mut character) } {
        match unit {
            MessageUnit::Character => size += size_t::from(character.width()),
            MessageUnit::Byte(byte) if prints_as_one_column(byte) => size += 1,
            MessageUnit::Byte(_) => {}
        }
    }
    size
}
/// Word-wraps one message into `lines` lines of `width` columns starting at
/// `column`, and reports whether all of it fitted (1) or not (0).
///
/// # Safety
/// `build` may append through the unsafe [`ByteWriter`] methods, whose pointer
/// requirements the caller has to meet.
pub(crate) unsafe fn screen_write_text(
    writer: *mut ScreenWriter,
    column: u_int,
    width: u_int,
    lines: u_int,
    more: c_int,
    template: *const Cell,
    build: impl FnOnce(&mut ByteWriter),
) -> c_int {
    let screen = (*writer).screen;
    let first_line = (*screen).cursor_y;
    // Wraps like C: cy + ny - 1 is UINT_MAX ("do not move") when both are 0.
    let last_line = first_line
        .wrapping_add(lines)
        .wrapping_sub(1);
    let mut cell = *template;
    let text = message_characters(&build_c_string_or_fatal(build));
    let is_byte = |character: &Utf8Char, byte: u8| character.len() == 1 && character.first_byte() == byte;

    let mut left = column
        .wrapping_add(width)
        .wrapping_sub((*screen).cursor_x);
    let mut start = 0;
    loop {
        // Step 1: take the characters that fit, up to a newline.
        let mut used: u_int = 0;
        let mut end = start;
        while !text[end].is_empty() && !is_byte(&text[end], b'\n') {
            let character_width = u_int::from(text[end].width());
            if used.wrapping_add(character_width) > left {
                break;
            }
            used = used.wrapping_add(character_width);
            end += 1;
        }

        // Step 2: break the line after a newline or space, else at its last
        // space; a line with no space is broken wherever it stopped fitting.
        let next = if text[end].is_empty() {
            end
        } else if is_byte(&text[end], b'\n') || is_byte(&text[end], b' ') {
            end + 1
        } else {
            match (start + 1..=end)
                .rev()
                .find(|&i| is_byte(&text[i], b' '))
            {
                Some(space) => {
                    end = space;
                    space + 1
                }
                None => end,
            }
        };

        // Step 3: write the line and move to the next one.
        for character in &text[start..end] {
            utf8_copy(&mut cell.character, character);
            screen_write_cell(writer, &cell);
        }
        start = next;
        if (*screen).cursor_y == last_line || text[start].is_empty() {
            break;
        }
        screen_write_cursormove(writer, column as c_int, ((*screen).cursor_y + 1) as c_int, 0);
        left = width;
    }

    let filled_last_line = (*screen).cursor_x == column.wrapping_add(width);
    if (*screen).cursor_y == last_line && (more == 0 || filled_last_line) || !text[start].is_empty() {
        return 0;
    }
    if more == 0 || filled_last_line {
        screen_write_cursormove(writer, column as c_int, ((*screen).cursor_y + 1) as c_int, 0);
    }
    1
}

/// The characters of `message` as `utf8_fromcstr` splits it, ending with its
/// empty terminator.
unsafe fn message_characters(message: &CStr) -> Vec<Utf8Char> {
    let array = utf8_fromcstr(message.as_ptr());
    // SAFETY: the array holds `utf8_strlen` characters and the terminator.
    let characters = unsafe { ::core::slice::from_raw_parts(array, utf8_strlen(array) + 1) }.to_vec();
    free(array.cast());
    characters
}
/// Builds one message and writes it with no column bound.
///
/// # Safety
/// `build` may append through the unsafe [`ByteWriter`] methods, whose pointer
/// requirements the caller has to meet.
pub(crate) unsafe fn screen_write_puts(
    writer: *mut ScreenWriter,
    template: *const Cell,
    build: impl FnOnce(&mut ByteWriter),
) {
    screen_write_nputs(writer, -1, template, build);
}

/// Builds one message and writes it within `maxlen` columns.
///
/// # Safety
/// Same requirement on `build` as [`screen_write_puts`].
pub(crate) unsafe fn screen_write_nputs(
    writer: *mut ScreenWriter,
    maxlen: ssize_t,
    template: *const Cell,
    build: impl FnOnce(&mut ByteWriter),
) {
    screen_write_nputs_bytes(writer, maxlen, template, &build_message(build));
}

/// Whether `maxlen` bounds the write and `wanted` more columns would cross it.
/// A `maxlen` of zero or below is no bound at all.
fn crosses_column_bound(maxlen: ssize_t, size: size_t, wanted: size_t) -> bool {
    maxlen > 0 && size + wanted > maxlen as size_t
}

/// Writes an already-assembled message, the successor of `screen_write_vnputs`:
/// the whole message exists before any of it reaches the screen, so this takes
/// the finished bytes rather than a way to keep producing them.
///
/// Writing starts from `template` and carries its own changes along: `\001`
/// toggles the alternate character set, `\n` starts a new line, and a decoded
/// character is printed through the same cell. A character that would cross
/// `maxlen` is not printed at all; the remaining columns are padded with
/// spaces so no half of a wide character is left behind.
pub(crate) unsafe fn screen_write_nputs_bytes(
    writer: *mut ScreenWriter,
    maxlen: ssize_t,
    template: *const Cell,
    message: &[u8],
) {
    let mut cell = *template;

    let mut units = MessageUnits::new(message);
    let mut size: size_t = 0;
    while let Some(unit) = units.next(&mut cell.character) {
        match unit {
            MessageUnit::Character => {
                let width = size_t::from(
                    cell.character
                        .width(),
                );
                if crosses_column_bound(maxlen, size, width) {
                    while size < maxlen as size_t {
                        screen_write_putc(writer, &cell, b' ');
                        size += 1;
                    }
                    break;
                }
                size += width;
                screen_write_cell(writer, &cell);
            }
            MessageUnit::Byte(byte) => {
                if crosses_column_bound(maxlen, size, 1) {
                    break;
                }
                if byte == 0x01 {
                    cell.attributes
                        .toggle(CellAttributes::CHARSET);
                } else if byte == b'\n' {
                    screen_write_linefeed(writer, 0, Colour::Default);
                    screen_write_carriagereturn(writer);
                } else if prints_as_one_column(byte) {
                    size += 1;
                    screen_write_putc(writer, &cell, byte);
                }
            }
        }
    }
}
/// Copies the `width` by `height` block of `source` at `x`,`y` (a history
/// position) to the cursor, drawing each cell as it goes. The cursor is left
/// where it was.
pub unsafe fn screen_write_fast_copy(
    writer: *mut ScreenWriter,
    source: *mut Screen,
    x: u_int,
    y: u_int,
    width: u_int,
    height: u_int,
) {
    let screen = (*writer).screen;
    let pane = (*writer).pane;
    let source_grid = (*source).grid;
    let (cursor_x, cursor_y) = ((*screen).cursor_x, (*screen).cursor_y);
    if width == 0 || height == 0 {
        return;
    }
    let (pane_x, pane_y) = pane_offset(pane);

    let mut tty_context = empty_tty_context();
    let mut cell = Cell::default();
    for source_y in y..y.wrapping_add(height) {
        if source_y >= (*source_grid).history_size + (*source_grid).height {
            break;
        }
        (*screen).cursor_x = cursor_x;
        screen_write_initctx(writer, &mut tty_context, false, false);
        let ranges = window_visible_ranges(
            pane,
            (pane_x as u_int).wrapping_add((*screen).cursor_x) as c_int,
            (*screen)
                .cursor_y
                .wrapping_add(pane_y as u_int) as c_int,
            width,
            ::core::ptr::null_mut(),
        );
        for source_x in x..x.wrapping_add(width) {
            let source_line = grid_get_line(source_grid, source_y);
            let target_line = grid_get_line((*screen).grid, (*screen).cursor_y);
            if source_x >= (*source_line).stored_cell_count()
                && (*screen).cursor_x >= (*target_line).stored_cell_count()
            {
                break;
            }
            grid_get_cell(source_grid, source_x, source_y, &mut cell);
            if source_x.wrapping_add(u_int::from(
                cell.character
                    .width(),
            )) > x.wrapping_add(width)
            {
                break;
            }
            grid_view_set_cell((*screen).grid, (*screen).cursor_x, (*screen).cursor_y, &cell);
            if window_position_is_visible(ranges, (pane_x as u_int).wrapping_add((*screen).cursor_x)) == 0 {
                break;
            }
            tty_context.cell = &cell;
            tty_context.flags &= TtyContextFlags::OVERLAY_SYNC | TtyContextFlags::SYNC;
            tty_write(tty_cmd_cell, &mut tty_context);
            tty_context.cursor_x = tty_context
                .cursor_x
                .wrapping_add(1);
            (*screen).cursor_x = (*screen)
                .cursor_x
                .wrapping_add(1);
        }
        (*screen).cursor_y = (*screen)
            .cursor_y
            .wrapping_add(1);
    }
    (*screen).cursor_x = cursor_x;
    (*screen).cursor_y = cursor_y;
}

/// Where a pane sits in its window, or the origin for a writer with no pane.
unsafe fn pane_offset(pane: *mut window_pane) -> (c_int, c_int) {
    if pane.is_null() {
        (0, 0)
    } else {
        ((*pane).xoff, (*pane).yoff)
    }
}

/// Sets `cell` to the `cell_type` piece of a box drawn with `lines`.
unsafe fn screen_write_box_border_set(lines: box_lines, cell_type: c_int, cell: &mut Cell) {
    let index = cell_type as usize;
    match lines {
        box_lines::BOX_LINES_DOUBLE => {
            cell.attributes
                .remove(CellAttributes::CHARSET);
            utf8_copy(&mut cell.character, tty_acs_double_borders(cell_type));
        }
        box_lines::BOX_LINES_HEAVY => {
            cell.attributes
                .remove(CellAttributes::CHARSET);
            utf8_copy(&mut cell.character, tty_acs_heavy_borders(cell_type));
        }
        box_lines::BOX_LINES_ROUNDED => {
            cell.attributes
                .remove(CellAttributes::CHARSET);
            utf8_copy(&mut cell.character, tty_acs_rounded_borders(cell_type));
        }
        box_lines::BOX_LINES_SIMPLE => {
            cell.attributes
                .remove(CellAttributes::CHARSET);
            cell.character = Utf8Char::from_byte(SIMPLE_BORDERS[index]);
        }
        box_lines::BOX_LINES_PADDED => {
            cell.attributes
                .remove(CellAttributes::CHARSET);
            cell.character = Utf8Char::from_byte(PADDED_BORDERS[index]);
        }
        box_lines::BOX_LINES_SINGLE | box_lines::BOX_LINES_DEFAULT => {
            cell.attributes
                .insert(CellAttributes::CHARSET);
            cell.character = Utf8Char::from_byte(CELL_BORDERS[index]);
        }
        _ => {}
    }
}

/// The cell a line or box is drawn with: `template`, or the default cell.
unsafe fn border_cell(template: *const Cell) -> Cell {
    if template.is_null() {
        grid_default_cell
    } else {
        *template
    }
}

/// Draws a horizontal line `width` long from the cursor, with a tee at the
/// `left` or `right` end joining a vertical border. The cursor stays put.
pub unsafe fn screen_write_hline(
    writer: *mut ScreenWriter,
    width: u_int,
    left: c_int,
    right: c_int,
    lines: box_lines,
    border_template: *const Cell,
) {
    let screen = (*writer).screen;
    let (cursor_x, cursor_y) = ((*screen).cursor_x, (*screen).cursor_y);
    let mut cell = border_cell(border_template);
    cell.attributes
        .insert(CellAttributes::CHARSET);

    let first = if left != 0 { CELL_URD } else { CELL_LR };
    screen_write_box_border_set(lines, first, &mut cell);
    screen_write_cell(writer, &cell);
    screen_write_box_border_set(lines, CELL_LR, &mut cell);
    // Wraps like C: width 0 makes the end UINT_MAX, the same loop as `i < nx - 1`.
    for _ in 1..width.wrapping_sub(1) {
        screen_write_cell(writer, &cell);
    }
    let last = if right != 0 { CELL_ULD } else { CELL_LR };
    screen_write_box_border_set(lines, last, &mut cell);
    screen_write_cell(writer, &cell);

    screen_write_set_cursor(writer, cursor_x as c_int, cursor_y as c_int);
}

/// Draws a vertical ACS line `height` long down from the cursor, with a tee
/// at the `top` or `bottom` end. The cursor stays put.
pub unsafe fn screen_write_vline(
    writer: *mut ScreenWriter,
    height: u_int,
    top: c_int,
    bottom: c_int,
    template: *const Cell,
) {
    let screen = (*writer).screen;
    let (cursor_x, cursor_y) = ((*screen).cursor_x, (*screen).cursor_y);
    let mut cell = border_cell(template);
    cell.attributes
        .insert(CellAttributes::CHARSET);

    screen_write_putc(writer, &cell, if top != 0 { b'w' } else { b'x' });
    // Wraps like C: height 0 makes the end UINT_MAX, the same loop as `i < ny - 1`.
    for i in 1..height.wrapping_sub(1) {
        screen_write_set_cursor(writer, cursor_x as c_int, cursor_y.wrapping_add(i) as c_int);
        screen_write_putc(writer, &cell, b'x');
    }
    screen_write_set_cursor(
        writer,
        cursor_x as c_int,
        // Wraps like C: cy + ny - 1 is UINT_MAX ("do not move") when both are 0.
        cursor_y
            .wrapping_add(height)
            .wrapping_sub(1) as c_int,
    );
    screen_write_putc(writer, &cell, if bottom != 0 { b'v' } else { b'x' });

    screen_write_set_cursor(writer, cursor_x as c_int, cursor_y as c_int);
}
/// Draws `menu` in a box at the cursor, highlighting item `choice` (if not
/// negative) with `choice_template`. The cursor stays put.
pub unsafe fn screen_write_menu(
    writer: *mut ScreenWriter,
    menu: *mut menu,
    choice: c_int,
    lines: box_lines,
    menu_template: *const Cell,
    border_template: *const Cell,
    choice_template: *const Cell,
) {
    let screen = (*writer).screen;
    let (cursor_x, cursor_y) = ((*screen).cursor_x, (*screen).cursor_y);
    let width = (*menu).width;
    let mut item_cell = *menu_template;

    screen_write_box(writer, width + 4, (*menu).count + 2, lines, border_template, (*menu).title);
    for i in 0..(*menu).count {
        let row = (cursor_y + 1 + i) as c_int;
        let name = (*(*menu)
            .items
            .add(i as usize))
        .name;
        if name.is_null() {
            // A separator: a line across the box joined to both sides.
            screen_write_cursormove(writer, cursor_x as c_int, row, 0);
            screen_write_hline(writer, width + 4, 1, 1, lines, border_template);
            continue;
        }

        // A name starting with '-' is a disabled item, never highlighted.
        let disabled = *name as u8 == b'-';
        let chosen = choice >= 0 && i == choice as u_int && !disabled;
        let cell: *const Cell = if chosen { choice_template } else { &item_cell };
        screen_write_cursormove(writer, (cursor_x + 1) as c_int, row, 0);
        for _ in 0..width + 2 {
            screen_write_putc(writer, cell, b' ');
        }
        screen_write_cursormove(writer, (cursor_x + 2) as c_int, row, 0);
        if disabled {
            item_cell
                .attributes
                .insert(CellAttributes::DIM);
            format_draw(writer, &item_cell, width, name.add(1), ::core::ptr::null_mut(), 0);
            item_cell
                .attributes
                .remove(CellAttributes::DIM);
        } else {
            format_draw(writer, cell, width, name, ::core::ptr::null_mut(), 0);
        }
    }

    screen_write_set_cursor(writer, cursor_x as c_int, cursor_y as c_int);
}

/// Draws a `width` by `height` box from the cursor with `title` along its
/// top edge. The cursor stays put.
pub unsafe fn screen_write_box(
    writer: *mut ScreenWriter,
    width: u_int,
    height: u_int,
    lines: box_lines,
    template: *const Cell,
    title: *const c_char,
) {
    let screen = (*writer).screen;
    let (cursor_x, cursor_y) = ((*screen).cursor_x, (*screen).cursor_y);
    let mut cell = border_cell(template);
    cell.attributes
        .insert(CellAttributes::CHARSET);
    cell.flags
        .insert(CellFlags::NO_PALETTE);

    // Step 1: the top edge.
    screen_write_box_border_set(lines, CELL_RD, &mut cell);
    screen_write_cell(writer, &cell);
    screen_write_box_border_set(lines, CELL_LR, &mut cell);
    // Wraps like C: width 0 makes the end UINT_MAX, the same loop as `i < nx - 1`.
    for _ in 1..width.wrapping_sub(1) {
        screen_write_cell(writer, &cell);
    }
    screen_write_box_border_set(lines, CELL_LD, &mut cell);
    screen_write_cell(writer, &cell);

    // Step 2: the bottom edge.
    screen_write_set_cursor(
        writer,
        cursor_x as c_int,
        // Wraps like C: cy + ny - 1 is UINT_MAX ("do not move") when both are 0.
        cursor_y
            .wrapping_add(height)
            .wrapping_sub(1) as c_int,
    );
    screen_write_box_border_set(lines, CELL_RU, &mut cell);
    screen_write_cell(writer, &cell);
    screen_write_box_border_set(lines, CELL_LR, &mut cell);
    // Wraps like C: width 0 makes the end UINT_MAX, the same loop as `i < nx - 1`.
    for _ in 1..width.wrapping_sub(1) {
        screen_write_cell(writer, &cell);
    }
    screen_write_box_border_set(lines, CELL_LU, &mut cell);
    screen_write_cell(writer, &cell);

    // Step 3: both sides.
    screen_write_box_border_set(lines, CELL_UD, &mut cell);
    // Wraps like C: cx + nx - 1 is UINT_MAX ("do not move") when both are 0.
    let right_x = cursor_x
        .wrapping_add(width)
        .wrapping_sub(1);
    // Wraps like C: height 0 makes the end UINT_MAX, the same loop as `i < ny - 1`.
    for i in 1..height.wrapping_sub(1) {
        let row = cursor_y.wrapping_add(i) as c_int;
        screen_write_set_cursor(writer, cursor_x as c_int, row);
        screen_write_cell(writer, &cell);
        screen_write_set_cursor(writer, right_x as c_int, row);
        screen_write_cell(writer, &cell);
    }

    if !title.is_null() {
        cell.attributes
            .remove(CellAttributes::CHARSET);
        screen_write_cursormove(writer, (cursor_x + 2) as c_int, cursor_y as c_int, 0);
        format_draw(writer, &cell, width.wrapping_sub(4), title, ::core::ptr::null_mut(), 0);
    }
    screen_write_set_cursor(writer, cursor_x as c_int, cursor_y as c_int);
}

/// Copies a `width` by `height` view of `source` to the cursor: the part
/// around its cursor, which is drawn reversed, or its top left corner.
pub unsafe fn screen_write_preview(writer: *mut ScreenWriter, source: *mut Screen, width: u_int, height: u_int) {
    let screen = (*writer).screen;
    let (cursor_x, cursor_y) = ((*screen).cursor_x, (*screen).cursor_y);
    let shows_cursor = (*source)
        .mode
        .contains(ScreenMode::CURSOR);
    let source_grid = (*source).grid;

    // Keep the source cursor a third of the way into the view where the
    // source is big enough.
    let view_start = |cursor: u_int, view: u_int, size: u_int| {
        let mut start = cursor.saturating_sub(view / 3);
        if start.wrapping_add(view) > size {
            start = size.saturating_sub(view);
        }
        start
    };
    let (x, y) = if shows_cursor {
        (
            view_start((*source).cursor_x, width, (*source_grid).width),
            view_start((*source).cursor_y, height, (*source_grid).height),
        )
    } else {
        (0, 0)
    };

    screen_write_fast_copy(writer, source, x, (*source_grid).history_size + y, width, height);
    if shows_cursor {
        let mut cell = Cell::default();
        grid_view_get_cell(source_grid, (*source).cursor_x, (*source).cursor_y, &mut cell);
        cell.attributes
            .insert(CellAttributes::REVERSE);
        screen_write_set_cursor(
            writer,
            (cursor_x + ((*source).cursor_x - x)) as c_int,
            (cursor_y + ((*source).cursor_y - y)) as c_int,
        );
        screen_write_cell(writer, &cell);
    }
}

/// Turns on `mode` for the screen.
pub unsafe fn screen_write_mode_set(writer: *mut ScreenWriter, mode: ScreenMode) {
    (*(*writer).screen)
        .mode
        .insert(mode);
    crate::log_debug!("screen_write_mode_set: {}", mode);
}

/// Turns off `mode` for the screen.
pub unsafe fn screen_write_mode_clear(writer: *mut ScreenWriter, mode: ScreenMode) {
    (*(*writer).screen)
        .mode
        .remove(mode);
    crate::log_debug!("screen_write_mode_clear: {}", mode);
}
pub(crate) unsafe fn screen_write_handle_synchronized_output_due(pane: *mut window_pane, due: DueDeadline) {
    let Some(key) = (*pane).key else {
        return;
    };
    if due.owner != DeadlineOwner::Pane(key) || due.kind != DeadlineKind::PaneSynchronizedOutput {
        return;
    }
    crate::log_debug!(
        "screen_write_handle_synchronized_output_due: %{} sync timer expired",
        (*pane)
            .id
            .get()
    );
    if (*pane)
        .base
        .mode
        .contains(ScreenMode::SYNC)
    {
        (*pane)
            .base
            .mode
            .remove(ScreenMode::SYNC);
        screen_write_flush_dirty(pane);
    }
}
/// Starts synchronized output on a pane, ending it by itself after a second.
pub unsafe fn screen_write_start_sync(pane: *mut window_pane) {
    if pane.is_null() {
        return;
    }
    (*pane)
        .base
        .mode
        .insert(ScreenMode::SYNC);
    let model = (*pane)
        .model
        .expect("registered pane has no model handle");
    let key = (*pane)
        .key
        .expect("registered pane has no model key");
    let order = (*pane)
        .sync_deadline_order
        .expect("registered pane has no synchronized-output deadline order");
    model
        .try_arm(
            DeadlineOwner::Pane(key),
            DeadlineKind::PaneSynchronizedOutput,
            order,
            Instant::now() + Duration::from_secs(1),
        )
        .unwrap_or_else(|_| crate::fatalx!("out of memory"));
    crate::log_debug!(
        "screen_write_start_sync: %{} started sync mode",
        (*pane)
            .id
            .get()
    );
}
/// Ends synchronized output on a pane and draws the lines it held back.
pub unsafe fn screen_write_stop_sync(pane: *mut window_pane) {
    if pane.is_null()
        || !(*pane)
            .base
            .mode
            .contains(ScreenMode::SYNC)
    {
        return;
    }
    let model = (*pane)
        .model
        .expect("registered pane has no model handle");
    let key = (*pane)
        .key
        .expect("registered pane has no model key");
    model.disarm(DeadlineOwner::Pane(key), DeadlineKind::PaneSynchronizedOutput);
    (*pane)
        .base
        .mode
        .remove(ScreenMode::SYNC);
    screen_write_flush_dirty(pane);
    crate::log_debug!(
        "screen_write_stop_sync: %{} stopped sync mode",
        (*pane)
            .id
            .get()
    );
}
/// Ends synchronized output on the writer's pane, sending what was collected
/// first.
pub unsafe fn screen_write_end_sync(writer: *mut ScreenWriter) {
    let pane = (*writer).pane;
    if pane.is_null() {
        return;
    }
    if (*pane)
        .base
        .mode
        .contains(ScreenMode::SYNC)
    {
        screen_write_collect_flush(writer, false, "screen_write_end_sync");
    }
    screen_write_stop_sync(pane);
}
/// Moves the cursor up `count` lines (at least one), stopping at the top of
/// the scroll region when it starts inside it.
pub unsafe fn screen_write_cursorup(writer: *mut ScreenWriter, count: u_int) {
    let screen = (*writer).screen;
    let (mut x, y) = ((*screen).cursor_x, (*screen).cursor_y);
    let room = if y < (*screen).scroll_upper {
        y
    } else {
        y - (*screen).scroll_upper
    };
    let count = count
        .max(1)
        .min(room);
    if x == (*(*screen).grid).width {
        // Wraps like C: a zero-width screen has cx == sx == 0, so cx - 1 is
        // UINT_MAX and set_cursor leaves x where it is.
        x = x.wrapping_sub(1);
    }
    screen_write_set_cursor(writer, x as c_int, (y - count) as c_int);
}
/// Moves the cursor down `count` lines (at least one), stopping at the
/// bottom of the scroll region when it starts inside it.
pub unsafe fn screen_write_cursordown(writer: *mut ScreenWriter, count: u_int) {
    let screen = (*writer).screen;
    let (mut x, y) = ((*screen).cursor_x, (*screen).cursor_y);
    let room = if y > (*screen).scroll_lower {
        // Wraps like C: cy can sit past sy - 1, and sy - 1 - cy is then the
        // distance C would clamp with rather than a panic.
        (*(*screen).grid)
            .height
            .wrapping_sub(1)
            .wrapping_sub(y)
    } else {
        (*screen).scroll_lower - y
    };
    let count = count
        .max(1)
        .min(room);
    if x == (*(*screen).grid).width {
        // Wraps like C: a zero-width screen has cx == sx == 0, so cx - 1 is
        // UINT_MAX and set_cursor leaves x where it is.
        x = x.wrapping_sub(1);
    } else if count == 0 {
        return;
    }
    screen_write_set_cursor(writer, x as c_int, (y + count) as c_int);
}
/// Moves the cursor right `count` columns (at least one), stopping at the
/// last column.
pub unsafe fn screen_write_cursorright(writer: *mut ScreenWriter, count: u_int) {
    let screen = (*writer).screen;
    let (x, y) = ((*screen).cursor_x, (*screen).cursor_y);
    // Wraps like C: the cursor may sit on sx, so sx - 1 - cx is UINT_MAX and
    // the move is not clamped to zero.
    let count = count
        .max(1)
        .min(
            (*(*screen).grid)
                .width
                .wrapping_sub(1)
                .wrapping_sub(x),
        );
    if count == 0 {
        return;
    }
    screen_write_set_cursor(writer, (x + count) as c_int, y as c_int);
}
/// Moves the cursor left `count` columns (at least one), stopping at the
/// first column.
pub unsafe fn screen_write_cursorleft(writer: *mut ScreenWriter, count: u_int) {
    let screen = (*writer).screen;
    let (x, y) = ((*screen).cursor_x, (*screen).cursor_y);
    let count = count
        .max(1)
        .min(x);
    if count == 0 {
        return;
    }
    screen_write_set_cursor(writer, (x - count) as c_int, y as c_int);
}
/// Moves the cursor back one column, onto the end of the line above when
/// this line continues it.
pub unsafe fn screen_write_backspace(writer: *mut ScreenWriter) {
    let screen = (*writer).screen;
    let (mut x, mut y) = ((*screen).cursor_x, (*screen).cursor_y);
    if x == 0 {
        if y == 0 {
            return;
        }
        let above = grid_get_line((*screen).grid, (*(*screen).grid).history_size + y - 1);
        if (*above)
            .flags
            .contains(LineFlags::WRAPPED)
        {
            y -= 1;
            // Wraps like C: a zero-width wrapped line puts the cursor at
            // UINT_MAX, which set_cursor reads as "do not move".
            x = (*(*screen).grid)
                .width
                .wrapping_sub(1);
        }
    } else {
        x -= 1;
    }
    screen_write_set_cursor(writer, x as c_int, y as c_int);
}
/// Whether `cell` is one plain printable byte, which a terminal can be sent
/// on its own rather than redrawing its line.
fn cell_is_single(cell: &Cell) -> bool {
    let byte = cell
        .character
        .first_byte();
    cell.character
        .width()
        == 1
        && cell
            .character
            .len()
            == 1
        && byte >= 0x20
        && byte != 0x7f
        && !cell
            .flags
            .intersects(CellFlags::CLEARED | CellFlags::PADDING | CellFlags::TAB)
}
/// Redraws the visible parts of line `y` on the terminals, one cell alone
/// when it can be.
unsafe fn screen_write_redraw_line(writer: *mut ScreenWriter, tty_context: *mut tty_ctx, y: u_int) {
    let pane = (*writer).pane;
    let screen = (*writer).screen;
    let columns = (*(*screen).grid).width;
    let pane_x = (*pane).xoff;
    let mut cell = Cell::default();
    let mut selected_cell = Cell::default();
    let window_y = ((*pane).yoff as u_int).wrapping_add(y) as c_int;
    let ranges = uncovered_ranges(pane, pane_x, window_y, columns);
    for range in ranges
        .iter()
        .filter(|range| range.nx != 0)
    {
        let x = range
            .px
            .wrapping_sub(pane_x as u_int);
        if x >= columns {
            continue;
        }
        let count = range
            .nx
            .min(columns - x);
        (*tty_context).argument = TtyCommandArgument::Count(count);
        if count == 0 {
            continue;
        }
        (*tty_context).cursor_x = x;
        (*tty_context).cursor_y = y;
        if count != 1 {
            tty_write(tty_cmd_redrawline, tty_context);
            continue;
        }
        grid_view_get_cell((*screen).grid, x, y, &mut cell);
        if !cell_is_single(&cell) {
            tty_write(tty_cmd_redrawline, tty_context);
            continue;
        }
        if cell
            .flags
            .contains(CellFlags::SELECTED)
        {
            screen_select_cell(screen, &mut selected_cell, &cell);
            (*tty_context).cell = &selected_cell;
        } else {
            (*tty_context).cell = &cell;
        }
        tty_write(tty_cmd_cell, tty_context);
    }
}
/// Draws the lines synchronized output held back on a pane.
unsafe fn screen_write_flush_dirty(pane: *mut window_pane) {
    let screen = &raw mut (*pane).base;
    let dirty = (*pane).sync_dirty;
    if dirty.is_null() {
        return;
    }

    let mut writer = ScreenWriter::start_pane(pane, screen);
    let mut tty_context = empty_tty_context();
    screen_write_initctx(&mut writer, &mut tty_context, true, true);
    let mut lines: u_int = 0;
    for y in 0..(*(*screen).grid).height {
        if *dirty.add(y as usize >> 3) & (1 << (y & 7)) != 0 {
            screen_write_redraw_line(&mut writer, &mut tty_context, y);
            lines += 1;
        }
    }
    crate::log_debug!(
        "screen_write_flush_dirty: %{} had {} dirty lines",
        (*pane)
            .id
            .get(),
        lines
    );
    writer.finish();
    screen_write_clear_dirty(pane);
}
/// Forgets which lines synchronized output held back on a pane.
pub unsafe fn screen_write_clear_dirty(pane: *mut window_pane) {
    if !pane.is_null()
        && !(*pane)
            .sync_dirty
            .is_null()
    {
        free(
            (*pane)
                .sync_dirty
                .cast(),
        );
        (*pane).sync_dirty = ::core::ptr::null_mut();
        (*pane).sync_dirty_size = 0;
    }
}
unsafe fn screen_write_redraw_pane(writer: *mut ScreenWriter, tty_context: *mut tty_ctx) {
    for y in 0..(*(*(*writer).screen).grid).height {
        screen_write_redraw_line(writer, tty_context, y);
    }
}
/// What to draw afresh when a command cannot be applied in place.
enum Redraw {
    Line(u_int),
    Pane,
}

/// Sends `command` to the terminals, unless the writer's pane is partly
/// covered by others: a terminal would then move their cells too, so
/// `redraw` is drawn afresh instead.
unsafe fn screen_write_command_or_redraw(
    writer: *mut ScreenWriter,
    tty_context: &mut tty_ctx,
    command: TtyCommand,
    redraw: Redraw,
) {
    if !tty_context
        .flags
        .contains(TtyContextFlags::PANE_OBSCURED)
        || (*writer)
            .pane
            .is_null()
    {
        tty_write(command, tty_context);
        return;
    }
    match redraw {
        Redraw::Line(y) => screen_write_redraw_line(writer, tty_context, y),
        Redraw::Pane => screen_write_redraw_pane(writer, tty_context),
    }
}

/// Fills the screen with `E`s (DECALN) and resets the scroll region.
pub unsafe fn screen_write_alignmenttest(writer: *mut ScreenWriter) {
    let screen = (*writer).screen;
    let grid = (*screen).grid;
    let mut cell = grid_default_cell;
    cell.character = Utf8Char::from_byte(b'E');
    for y in 0..(*grid).height {
        for x in 0..(*grid).width {
            grid_view_set_cell(grid, x, y, &cell);
        }
    }

    screen_write_set_cursor(writer, 0, 0);
    (*screen).scroll_upper = 0;
    (*screen).scroll_lower = (*grid)
        .height
        .wrapping_sub(1);
    screen_write_collect_clear(
        writer,
        0,
        (*grid)
            .height
            .wrapping_sub(1),
    );

    let mut tty_context = empty_tty_context();
    screen_write_initctx(writer, &mut tty_context, true, true);
    if !screen_write_should_draw_lines(writer, 0, (*grid).height) {
        return;
    }
    screen_write_command_or_redraw(writer, &mut tty_context, tty_cmd_alignmenttest, Redraw::Pane);
}

/// Edits `count` characters (at least one, at most to the end of the line)
/// at the cursor with `edit_grid`, then has the terminals do the same with
/// `command`.
unsafe fn screen_write_edit_characters(
    writer: *mut ScreenWriter,
    count: u_int,
    background: Colour,
    edit_grid: impl FnOnce(*mut Grid, u_int, u_int, u_int),
    command: TtyCommand,
    from: &str,
) {
    let screen = (*writer).screen;
    let columns = (*(*screen).grid).width;
    // Wraps like C: cx past the last column makes sx - cx wrap; grid clear expects that.
    let count = count
        .max(1)
        .min(columns.wrapping_sub((*screen).cursor_x));
    if count == 0 || (*screen).cursor_x > columns.wrapping_sub(1) {
        return;
    }

    let mut tty_context = empty_tty_context();
    screen_write_initctx(writer, &mut tty_context, false, true);
    tty_context.background = background;
    edit_grid((*screen).grid, (*screen).cursor_x, (*screen).cursor_y, count);
    screen_write_collect_flush(writer, false, from);
    tty_context.argument = TtyCommandArgument::Count(count);
    if !screen_write_should_draw_line(writer, (*screen).cursor_y) {
        return;
    }
    screen_write_command_or_redraw(writer, &mut tty_context, command, Redraw::Line((*screen).cursor_y));
}

/// Inserts `count` blank characters at the cursor (ICH).
pub unsafe fn screen_write_insertcharacter(writer: *mut ScreenWriter, count: u_int, bg: Colour) {
    screen_write_edit_characters(
        writer,
        count,
        bg,
        |grid, x, y, count| grid_view_insert_cells(grid, x, y, count, bg),
        tty_cmd_insertcharacter,
        "screen_write_insertcharacter",
    );
}

/// Deletes `count` characters at the cursor (DCH).
pub unsafe fn screen_write_deletecharacter(writer: *mut ScreenWriter, count: u_int, bg: Colour) {
    screen_write_edit_characters(
        writer,
        count,
        bg,
        |grid, x, y, count| grid_view_delete_cells(grid, x, y, count, bg),
        tty_cmd_deletecharacter,
        "screen_write_deletecharacter",
    );
}

/// Clears `count` characters at the cursor (ECH).
pub unsafe fn screen_write_clearcharacter(writer: *mut ScreenWriter, count: u_int, bg: Colour) {
    screen_write_edit_characters(
        writer,
        count,
        bg,
        |grid, x, y, count| grid_view_clear(grid, x, y, count, 1, bg),
        tty_cmd_clearcharacter,
        "screen_write_clearcharacter",
    );
}

/// Whether the cursor is outside the scroll region.
unsafe fn cursor_outside_region(screen: *const Screen) -> bool {
    (*screen).cursor_y < (*screen).scroll_upper || (*screen).cursor_y > (*screen).scroll_lower
}

/// Inserts `count` blank lines (at least one) at the cursor (IL), pushing
/// down the lines below it within the scroll region, or to the bottom of the
/// screen when the cursor is outside the region.
pub unsafe fn screen_write_insertline(writer: *mut ScreenWriter, count: u_int, bg: Colour) {
    let screen = (*writer).screen;
    let grid = (*screen).grid;
    let rows = (*grid).height;
    let cursor_y = (*screen).cursor_y;
    let outside_region = cursor_outside_region(screen);
    let bottom = if outside_region {
        rows
    } else {
        // Wraps like C: a zero-height screen's scroll_lower is UINT_MAX, so +1 is 0.
        (*screen)
            .scroll_lower
            .wrapping_add(1)
    };
    let count = count
        .max(1)
        .min(bottom.wrapping_sub(cursor_y));
    if count == 0 {
        return;
    }

    let mut tty_context = empty_tty_context();
    screen_write_initctx(writer, &mut tty_context, true, true);
    tty_context.background = bg;
    if outside_region {
        grid_view_insert_lines(grid, cursor_y, count, bg);
    } else {
        grid_view_insert_lines_region(grid, (*screen).scroll_lower, cursor_y, count, bg);
    }
    screen_write_collect_flush(writer, false, "screen_write_insertline");
    tty_context.argument = TtyCommandArgument::Count(count);
    if !screen_write_should_draw_lines(writer, cursor_y, bottom.wrapping_sub(cursor_y)) {
        return;
    }
    screen_write_command_or_redraw(writer, &mut tty_context, tty_cmd_insertline, Redraw::Pane);
}

/// Deletes `count` lines (at least one) at the cursor (DL), pulling up the
/// lines below it within the scroll region, or from the bottom of the
/// screen when the cursor is outside the region.
pub unsafe fn screen_write_deleteline(writer: *mut ScreenWriter, count: u_int, bg: Colour) {
    let screen = (*writer).screen;
    let grid = (*screen).grid;
    let rows = (*grid).height;
    let cursor_y = (*screen).cursor_y;
    let outside_region = cursor_outside_region(screen);
    let region_rows = (*screen)
        .scroll_lower
        .wrapping_add(1)
        .wrapping_sub((*screen).scroll_upper);
    let (room, draw_from, draw_rows) = if outside_region {
        (rows.wrapping_sub(cursor_y), (*screen).scroll_upper, region_rows)
    } else {
        let below = (*screen)
            .scroll_lower
            .wrapping_add(1)
            .wrapping_sub(cursor_y);
        (below, cursor_y, below)
    };
    let count = count
        .max(1)
        .min(room);
    if count == 0 {
        return;
    }

    let mut tty_context = empty_tty_context();
    screen_write_initctx(writer, &mut tty_context, true, true);
    tty_context.background = bg;
    if outside_region {
        grid_view_delete_lines(grid, cursor_y, count, bg);
    } else {
        grid_view_delete_lines_region(grid, (*screen).scroll_lower, cursor_y, count, bg);
    }
    screen_write_collect_flush(writer, false, "screen_write_deleteline");
    tty_context.argument = TtyCommandArgument::Count(count);
    if !screen_write_should_draw_lines(writer, draw_from, draw_rows) {
        return;
    }
    screen_write_command_or_redraw(writer, &mut tty_context, tty_cmd_deleteline, Redraw::Pane);
}

/// Clears the cursor line (EL 2), keeping its shell-integration marks.
pub unsafe fn screen_write_clearline(writer: *mut ScreenWriter, bg: Colour) {
    let screen = (*writer).screen;
    let grid = (*screen).grid;
    let columns = (*grid).width;
    let line_index = (*grid).history_size + (*screen).cursor_y;
    let line = grid_get_line(grid, line_index);
    if (*line).stored_cell_count() == 0 && bg.is_default_or_terminal() {
        return;
    }

    // Clearing resets the line, so the marks are carried over by hand.
    let marks = (*line)
        .flags
        .intersection(LineFlags::OSC133);
    let osc133 = (*line).marks;
    grid_view_clear(grid, 0, (*screen).cursor_y, columns, 1, bg);
    let line = grid_get_line(grid, line_index);
    (*line)
        .flags
        .insert(marks);
    (*line).marks = osc133;

    screen_write_collect_clear(writer, (*screen).cursor_y, 1);
    let pending = &mut (*writer).pending_item;
    pending.x = 0;
    pending.used = columns;
    pending.kind = CollectKind::Clear {
        background: bg,
    };
    // The line was just emptied, so the clear needs no trimming.
    let item = ::core::mem::take(pending);
    write_line(screen, (*screen).cursor_y)
        .items
        .push(item);
}

/// Clears from the cursor to the end of its line (EL 0).
pub unsafe fn screen_write_clearendofline(writer: *mut ScreenWriter, bg: Colour) {
    let screen = (*writer).screen;
    let columns = (*(*screen).grid).width;
    let cursor_x = (*screen).cursor_x;
    if cursor_x == 0 {
        screen_write_clearline(writer, bg);
        return;
    }
    let line = grid_get_line((*screen).grid, (*(*screen).grid).history_size + (*screen).cursor_y);
    if cursor_x > columns.wrapping_sub(1)
        || cursor_x >= (*line).stored_cell_count() && bg.is_default_or_terminal()
    {
        return;
    }

    // Wraps like C: cx past the last column makes sx - cx wrap; grid clear expects that.
    let width = columns.wrapping_sub(cursor_x);
    grid_view_clear((*screen).grid, cursor_x, (*screen).cursor_y, width, 1, bg);
    screen_write_collect_insert_clear(writer, cursor_x, width, bg);
}

/// Clears from the start of the cursor line to the cursor (EL 1).
pub unsafe fn screen_write_clearstartofline(writer: *mut ScreenWriter, bg: Colour) {
    let screen = (*writer).screen;
    let columns = (*(*screen).grid).width;
    let cursor_x = (*screen).cursor_x;
    if cursor_x >= columns.wrapping_sub(1) {
        screen_write_clearline(writer, bg);
        return;
    }

    // The guard above left cx strictly before the last column, so cx + 1 fits.
    let width = cursor_x + 1;
    grid_view_clear((*screen).grid, 0, (*screen).cursor_y, width, 1, bg);
    screen_write_collect_insert_clear(writer, 0, width, bg);
}
/// Moves the cursor to `x`,`y` (-1 keeps a coordinate), clamped to the
/// screen. With `origin` set and origin mode on, `y` counts from the top of
/// the scroll region and stops at its bottom.
pub unsafe fn screen_write_cursormove(writer: *mut ScreenWriter, mut x: c_int, mut y: c_int, origin: c_int) {
    let screen = (*writer).screen;
    let grid = (*screen).grid;
    if origin != 0
        && y != KEEP_POSITION
        && (*screen)
            .mode
            .contains(ScreenMode::ORIGIN)
    {
        y = if y as u_int > (*screen).scroll_lower - (*screen).scroll_upper {
            (*screen).scroll_lower as c_int
        } else {
            (y as u_int).wrapping_add((*screen).scroll_upper) as c_int
        };
    }
    if x != KEEP_POSITION
        && x as u_int
            > (*grid)
                .width
                .wrapping_sub(1)
    {
        x = (*grid)
            .width
            .wrapping_sub(1) as c_int;
    }
    if y != KEEP_POSITION
        && y as u_int
            > (*grid)
                .height
                .wrapping_sub(1)
    {
        y = (*grid)
            .height
            .wrapping_sub(1) as c_int;
    }
    crate::log_debug!(
        "screen_write_cursormove: from {},{} to {},{}",
        (*screen).cursor_x,
        (*screen).cursor_y,
        x as u_int,
        y as u_int
    );
    screen_write_set_cursor(writer, x, y);
}

/// Lines in the scroll region.
unsafe fn region_rows(screen: *const Screen) -> u_int {
    // Wraps like C: a zero-height screen's scroll_lower is UINT_MAX, so
    // (lower - upper) + 1 wraps to 0.
    ((*screen).scroll_lower - (*screen).scroll_upper).wrapping_add(1)
}

/// Lines to scroll the region for a requested `count`: one when none is
/// given, and never more than the region holds.
unsafe fn scroll_count(screen: *const Screen, count: u_int) -> u_int {
    if count == 0 { 1 } else { count.min(region_rows(screen)) }
}

/// Moves the cursor up a line, scrolling the region down when it is at the
/// top of it (RI).
pub unsafe fn screen_write_reverseindex(writer: *mut ScreenWriter, bg: Colour) {
    let screen = (*writer).screen;
    if (*screen).cursor_y != (*screen).scroll_upper {
        if (*screen).cursor_y > 0 {
            screen_write_set_cursor(writer, KEEP_POSITION, ((*screen).cursor_y - 1) as c_int);
        }
        return;
    }

    grid_view_scroll_region_down((*screen).grid, (*screen).scroll_upper, (*screen).scroll_lower, bg);
    screen_write_collect_flush(writer, false, "screen_write_reverseindex");
    let mut tty_context = empty_tty_context();
    screen_write_initctx(writer, &mut tty_context, true, true);
    tty_context.background = bg;
    if !screen_write_should_draw_lines(writer, (*screen).scroll_upper, region_rows(screen)) {
        return;
    }
    screen_write_command_or_redraw(writer, &mut tty_context, tty_cmd_reverseindex, Redraw::Pane);
}

/// Sets the scroll region to lines `upper..=lower` (DECSTBM) and homes the
/// cursor. A region of fewer than two lines is ignored.
pub unsafe fn screen_write_scrollregion(writer: *mut ScreenWriter, upper: u_int, lower: u_int) {
    let screen = (*writer).screen;
    let last_row = (*(*screen).grid)
        .height
        .wrapping_sub(1);
    let (upper, lower) = (upper.min(last_row), lower.min(last_row));
    if upper >= lower {
        return;
    }
    screen_write_collect_flush(writer, false, "screen_write_scrollregion");
    screen_write_set_cursor(writer, 0, 0);
    (*screen).scroll_upper = upper;
    (*screen).scroll_lower = lower;
}

/// Moves the cursor down a line, scrolling the region up when it is at the
/// bottom of it; `wrapped` marks the line as continuing into the next.
/// Scrolls are collected and sent together.
pub unsafe fn screen_write_linefeed(writer: *mut ScreenWriter, wrapped: c_int, bg: Colour) {
    let screen = (*writer).screen;
    let grid = (*screen).grid;
    let line = grid_get_line(grid, (*grid).history_size + (*screen).cursor_y);
    if wrapped != 0 {
        (*line)
            .flags
            .insert(LineFlags::WRAPPED);
    }
    crate::log_debug!(
        "screen_write_linefeed: at {},{} (region {}-{})",
        (*screen).cursor_x,
        (*screen).cursor_y,
        (*screen).scroll_upper,
        (*screen).scroll_lower
    );

    // Collected scrolls share one background; send them before changing it.
    if bg != (*writer).background {
        screen_write_collect_flush(writer, true, "screen_write_linefeed");
        (*writer).background = bg;
    }
    if (*screen).cursor_y != (*screen).scroll_lower {
        if (*screen).cursor_y
            < (*grid)
                .height
                .wrapping_sub(1)
        {
            screen_write_set_cursor(writer, KEEP_POSITION, ((*screen).cursor_y + 1) as c_int);
        }
        return;
    }
    grid_view_scroll_region_up(grid, (*screen).scroll_upper, (*screen).scroll_lower, bg);
    screen_write_collect_scroll(writer, bg);
    (*writer).scrolled = (*writer)
        .scrolled
        .wrapping_add(1);
}

/// Scrolls the region up `count` lines (at least one, at most the region)
/// (SU); the scrolls are collected and sent together.
pub unsafe fn screen_write_scrollup(writer: *mut ScreenWriter, count: u_int, bg: Colour) {
    let screen = (*writer).screen;
    let count = scroll_count(screen, count);
    if bg != (*writer).background {
        screen_write_collect_flush(writer, true, "screen_write_scrollup");
        (*writer).background = bg;
    }
    for _ in 0..count {
        grid_view_scroll_region_up((*screen).grid, (*screen).scroll_upper, (*screen).scroll_lower, bg);
        screen_write_collect_scroll(writer, bg);
    }
    (*writer).scrolled = (*writer)
        .scrolled
        .wrapping_add(count);
}

/// Scrolls the region down `count` lines (at least one, at most the region)
/// (SD).
pub unsafe fn screen_write_scrolldown(writer: *mut ScreenWriter, count: u_int, bg: Colour) {
    let screen = (*writer).screen;
    let mut tty_context = empty_tty_context();
    screen_write_initctx(writer, &mut tty_context, true, true);
    tty_context.background = bg;
    let count = scroll_count(screen, count);
    for _ in 0..count {
        grid_view_scroll_region_down((*screen).grid, (*screen).scroll_upper, (*screen).scroll_lower, bg);
    }
    screen_write_collect_flush(writer, false, "screen_write_scrolldown");
    tty_context.argument = TtyCommandArgument::Count(count);
    if !screen_write_should_draw_lines(writer, (*screen).scroll_upper, region_rows(screen)) {
        return;
    }
    screen_write_command_or_redraw(writer, &mut tty_context, tty_cmd_scrolldown, Redraw::Pane);
}

/// Moves the cursor to the start of its line.
pub unsafe fn screen_write_carriagereturn(writer: *mut ScreenWriter) {
    screen_write_set_cursor(writer, 0, KEEP_POSITION);
}
/// Whether a clear from the top left should push the screen into history
/// rather than just blank it (the pane's `scroll-on-clear`).
unsafe fn scrolls_on_clear(writer: *mut ScreenWriter) -> bool {
    let pane = (*writer).pane;
    (*(*(*writer).screen).grid)
        .flags
        .contains(GridFlags::HISTORY)
        && !pane.is_null()
        && options_get_number((*pane).options, c"scroll-on-clear".as_ptr()) != 0
}

/// Collects clears for the parts of the `width` columns at `x`,`y` that
/// other panes leave visible: the terminals of a partly covered pane cannot
/// be told to clear a whole area.
unsafe fn screen_write_collect_visible_clears(
    writer: *mut ScreenWriter,
    x: u_int,
    y: u_int,
    width: u_int,
    bg: Colour,
) {
    let (pane_x, pane_y) = pane_offset((*writer).pane);
    let (pane_x, pane_y) = (pane_x as u_int, pane_y as u_int);
    let ranges = uncovered_ranges(
        (*writer).pane,
        pane_x.wrapping_add(x) as c_int,
        pane_y.wrapping_add(y) as c_int,
        width,
    );
    for range in ranges
        .iter()
        .filter(|range| range.nx != 0)
    {
        screen_write_collect_insert_clear(
            writer,
            range
                .px
                .wrapping_sub(pane_x),
            range.nx,
            bg,
        );
    }
}

/// Clears the visible parts of whole lines `rows` one at a time, for a
/// partly covered pane.
unsafe fn screen_write_collect_visible_line_clears(
    writer: *mut ScreenWriter,
    rows: ::core::ops::Range<u_int>,
    bg: Colour,
) {
    let columns = (*(*(*writer).screen).grid).width;
    for y in rows {
        screen_write_set_cursor(writer, 0, y as c_int);
        screen_write_collect_visible_clears(writer, 0, y, columns, bg);
    }
}

/// Clears from the cursor to the end of the screen (ED 0).
pub unsafe fn screen_write_clearendofscreen(writer: *mut ScreenWriter, bg: Colour) {
    let screen = (*writer).screen;
    let grid = (*screen).grid;
    let (columns, rows) = ((*grid).width, (*grid).height);
    let (cursor_x, cursor_y) = ((*screen).cursor_x, (*screen).cursor_y);
    let mut tty_context = empty_tty_context();
    screen_write_initctx(writer, &mut tty_context, true, true);
    tty_context.background = bg;

    // Wraps like C: cy + 1 and sy - (cy + 1) are the counts grid clear already wraps.
    let below = cursor_y.wrapping_add(1);
    if cursor_x == 0 && cursor_y == 0 && scrolls_on_clear(writer) {
        grid_view_clear_history(grid, bg);
    } else {
        if cursor_x <= columns.wrapping_sub(1) {
            grid_view_clear(grid, cursor_x, cursor_y, columns.wrapping_sub(cursor_x), 1, bg);
        }
        grid_view_clear(grid, 0, below, columns, rows.wrapping_sub(below), bg);
    }
    screen_write_collect_clear(writer, below, rows.wrapping_sub(below));
    screen_write_collect_flush(writer, false, "screen_write_clearendofscreen");
    if !screen_write_should_draw_lines(writer, cursor_y, rows - cursor_y) {
        return;
    }
    if !tty_context
        .flags
        .contains(TtyContextFlags::PANE_OBSCURED)
    {
        tty_write(tty_cmd_clearendofscreen, &mut tty_context);
        return;
    }

    if cursor_x <= columns.wrapping_sub(1) {
        screen_write_collect_visible_clears(writer, cursor_x, cursor_y, columns.wrapping_sub(cursor_x), bg);
    }
    screen_write_collect_visible_line_clears(writer, below..rows, bg);
    screen_write_set_cursor(writer, cursor_x as c_int, cursor_y as c_int);
}
/// Clears from the start of the screen to the cursor (ED 1).
pub unsafe fn screen_write_clearstartofscreen(writer: *mut ScreenWriter, bg: Colour) {
    let screen = (*writer).screen;
    let grid = (*screen).grid;
    let columns = (*grid).width;
    let (cursor_x, cursor_y) = ((*screen).cursor_x, (*screen).cursor_y);
    let mut tty_context = empty_tty_context();
    screen_write_initctx(writer, &mut tty_context, true, true);
    tty_context.background = bg;

    if cursor_y > 0 {
        grid_view_clear(grid, 0, 0, columns, cursor_y, bg);
    }
    let cursor_line_width = if cursor_x > columns.wrapping_sub(1) {
        columns
    } else {
        cursor_x + 1
    };
    grid_view_clear(grid, 0, cursor_y, cursor_line_width, 1, bg);
    screen_write_collect_clear(writer, 0, cursor_y);
    screen_write_collect_flush(writer, false, "screen_write_clearstartofscreen");
    if !screen_write_should_draw_lines(writer, 0, cursor_y + 1) {
        return;
    }
    if !tty_context
        .flags
        .contains(TtyContextFlags::PANE_OBSCURED)
    {
        tty_write(tty_cmd_clearstartofscreen, &mut tty_context);
        return;
    }

    // tmux bounds these steps by the live cursor, which each step moves: the
    // loop stops after the top line, and the cursor line is measured after
    // moving to its start, so only its first column is cleared.
    let mut y = 0;
    while y < (*screen).cursor_y {
        screen_write_set_cursor(writer, 0, y as c_int);
        screen_write_collect_visible_clears(writer, 0, y, columns, bg);
        y += 1;
    }
    screen_write_set_cursor(writer, 0, (*screen).cursor_y as c_int);
    screen_write_collect_visible_clears(writer, 0, cursor_y, (*screen).cursor_x + 1, bg);
    screen_write_set_cursor(writer, cursor_x as c_int, cursor_y as c_int);
}
/// Clears the whole screen (ED 2), into history with `scroll-on-clear`.
pub unsafe fn screen_write_clearscreen(writer: *mut ScreenWriter, bg: Colour) {
    let screen = (*writer).screen;
    let grid = (*screen).grid;
    let (columns, rows) = ((*grid).width, (*grid).height);
    let mut tty_context = empty_tty_context();
    screen_write_initctx(writer, &mut tty_context, true, true);
    tty_context.background = bg;

    if scrolls_on_clear(writer) {
        grid_view_clear_history(grid, bg);
    } else {
        grid_view_clear(grid, 0, 0, columns, rows, bg);
    }
    screen_write_collect_clear(writer, 0, rows);
    if !screen_write_should_draw_lines(writer, 0, rows) {
        return;
    }
    if !tty_context
        .flags
        .contains(TtyContextFlags::PANE_OBSCURED)
    {
        tty_write(tty_cmd_clearscreen, &mut tty_context);
        return;
    }

    let (cursor_x, cursor_y) = ((*screen).cursor_x, (*screen).cursor_y);
    screen_write_collect_visible_line_clears(writer, 0..rows, bg);
    screen_write_set_cursor(writer, cursor_x as c_int, cursor_y as c_int);
}

/// Drops the screen's history.
pub unsafe fn screen_write_clearhistory(writer: *mut ScreenWriter) {
    grid_clear_history((*(*writer).screen).grid);
}

/// Has the terminals redraw the whole screen, after sending what was
/// collected.
pub unsafe fn screen_write_fullredraw(writer: *mut ScreenWriter) {
    screen_write_collect_flush(writer, false, "screen_write_fullredraw");
    screen_write_request_redraw(writer);
}
/// Makes room on line `y` for a new item covering `x..x + used`: runs it
/// covers go, runs it partly covers are cut back, and a run it falls inside
/// is split in two. Returns the index the new item takes to keep the line in
/// column order, or `None` for the end. `wrapped` is set when a removed run
/// started the line as a wrapped continuation.
unsafe fn screen_write_collect_trim(
    writer: *mut ScreenWriter,
    y: u_int,
    x: u_int,
    used: u_int,
    wrapped: &mut bool,
) -> Option<usize> {
    let items = &mut write_line((*writer).screen, y).items;
    let start = x;
    // Wraps like C: x + used - 1 is the inclusive end; a wrapped width keeps that end.
    let end = x
        .wrapping_add(used)
        .wrapping_sub(1);
    let mut index = 0;
    while index < items.len() {
        let item: *mut CollectItem = &mut items[index];
        let item_start = (*item).x;
        // Wraps like C: same inclusive end as `x + used - 1` above.
        let item_end = (*item)
            .x
            .wrapping_add((*item).used)
            .wrapping_sub(1);
        let log_overlap = |how: &str| {
            crate::log_debug!(
                "screen_write_collect_trim: {:p} {}-{} {} {}-{}",
                item,
                item_start,
                item_end,
                how,
                start,
                end
            );
        };
        // The "now" logs print one past the end, as tmux does.
        let log_now = |item: *const CollectItem| {
            crate::log_debug!(
                "screen_write_collect_trim: {:p} now {}-{}",
                item,
                (*item).x,
                (*item)
                    .x
                    .wrapping_add((*item).used)
                    .wrapping_add(1)
            );
        };

        if item_end < start {
            log_overlap("before");
            index += 1;
        } else if item_start > end {
            log_overlap("after");
            return Some(index);
        } else if item_start >= start && item_end <= end {
            log_overlap("inside");
            let removed = items.remove(index);
            if item_start == 0 && removed.wrapped {
                *wrapped = true;
            }
        } else if item_start < start && item_end >= start && item_end <= end {
            log_overlap("start");
            (*item).used = start - item_start;
            log_now(item);
            index += 1;
        } else if item_end > end && item_start >= start && item_start <= end {
            log_overlap("end");
            // Wraps like C: end is x + used - 1, so end + 1 is 0 when that sum is 0.
            (*item).x = end.wrapping_add(1);
            (*item).used = item_end - end;
            log_now(item);
            return Some(index);
        } else {
            log_overlap("under");
            // The part after the new item keeps the run's look but not its
            // wrap, which belongs to the run's first column.
            let tail = CollectItem {
                x: end.wrapping_add(1),
                used: item_end - end,
                wrapped: false,
                kind: (*item).kind,
                cell: (*item).cell,
            };
            (*item).used = start - item_start;
            items.insert(index + 1, tail);
            let (head, tail) = (&items[index], &items[index + 1]);
            crate::log_debug!(
                "screen_write_collect_trim: {:p} now {}-{} ({:p}) and {}-{} ({:p})",
                head,
                head.x,
                head.x
                    .wrapping_add(head.used)
                    .wrapping_sub(1),
                head,
                tail.x,
                tail.x
                    .wrapping_add(tail.used)
                    .wrapping_sub(1),
                tail
            );
            return Some(index + 1);
        }
    }
    None
}

/// Drops what was collected on lines `y..y + count`.
unsafe fn screen_write_collect_clear(writer: *mut ScreenWriter, y: u_int, count: u_int) {
    let lines = &mut (*(*writer).screen).write_list;
    for line in &mut lines[y as usize..y.wrapping_add(count) as usize] {
        line.items
            .clear();
    }
}

/// Scrolls the collected lines of the region up one with the grid, the new
/// bottom line collecting a clear.
unsafe fn screen_write_collect_scroll(writer: *mut ScreenWriter, bg: Colour) {
    let screen = (*writer).screen;
    let (upper, lower) = ((*screen).scroll_upper as usize, (*screen).scroll_lower as usize);
    crate::log_debug!(
        "screen_write_collect_scroll: at {},{} (region {}-{})",
        (*screen).cursor_x,
        (*screen).cursor_y,
        upper,
        lower
    );
    screen_write_collect_clear(writer, (*screen).scroll_upper, 1);
    // Every line of the region moves up one with what it collected; the top
    // line, now empty, comes round as the bottom one and keeps its buffer.
    let lines = &mut (*screen).write_list;
    lines[upper..=lower].rotate_left(1);
    lines[lower]
        .items
        .push(CollectItem {
            x: 0,
            used: (*(*screen).grid).width,
            kind: CollectKind::Clear {
                background: bg,
            },
            ..CollectItem::default()
        });
}

/// Sends the scrolls collected so far as one scroll of the region. Returns
/// false when the pane is instead redrawn (it is covered, or its scrollbar
/// overlays it), which makes what was collected moot.
unsafe fn screen_write_collect_flush_scrolled(writer: *mut ScreenWriter) -> bool {
    let pane = (*writer).pane;
    let screen = (*writer).screen;
    let mut tty_context = empty_tty_context();
    screen_write_initctx(writer, &mut tty_context, true, true);
    if tty_context
        .flags
        .contains(TtyContextFlags::PANE_OBSCURED)
        && !pane.is_null()
    {
        screen_write_redraw_pane(writer, &mut tty_context);
        return false;
    }
    if !pane.is_null() && window_pane_scrollbar_overlay_visible(pane) != 0 {
        (*pane).flags |= PANE_REDRAW;
        return false;
    }

    crate::log_debug!(
        "screen_write_collect_flush_scrolled: scrolled {} (region {}-{})",
        (*writer).scrolled,
        (*screen).scroll_upper,
        (*screen).scroll_lower
    );
    (*writer).scrolled = (*writer)
        .scrolled
        .min(region_rows(screen));
    // A pane running off the bottom of its window scrolls only what shows.
    if !pane.is_null() {
        let pane_bottom = ((*pane).yoff as u_int).wrapping_add((*pane).sy);
        let window_rows = (*(*pane).window).sy;
        if pane_bottom > window_rows {
            let hidden_rows = pane_bottom.wrapping_sub(window_rows);
            tty_context.scroll_lower = tty_context
                .scroll_lower
                .wrapping_sub(hidden_rows);
        }
    }
    tty_context.argument = TtyCommandArgument::Count((*writer).scrolled);
    tty_context.background = (*writer).background;
    tty_write(tty_cmd_scrollup, &mut tty_context);
    if !pane.is_null() {
        window_pane_scrollbar_redraw(pane);
    }
    true
}
/// Sends what was collected on line `y` to the terminals, clipped to the
/// parts other panes leave visible, and returns how many pieces were sent.
unsafe fn screen_write_collect_flush_line(writer: *mut ScreenWriter, y: u_int) -> u_int {
    let pane = (*writer).pane;
    let screen = (*writer).screen;
    let (window_columns, window_rows, pane_x, pane_y) = if pane.is_null() {
        ((*(*screen).grid).width, (*(*screen).grid).height, 0, 0)
    } else {
        ((*(*pane).window).sx, (*(*pane).window).sy, (*pane).xoff, (*pane).yoff)
    };
    let window_y = y.wrapping_add(pane_y as u_int);
    if window_y >= window_rows {
        return 0;
    }
    let ranges = uncovered_ranges(pane, 0, window_y as c_int, window_columns);

    let line: *mut WriteLine = write_line(screen, y);
    let mut tty_context = empty_tty_context();
    let mut sent: u_int = 0;
    // The column of the last item sent; items must come in column order.
    let mut last = u_int::MAX;
    // Items that reach no visible range stay collected; the rest are sent
    // and dropped.
    let mut index = 0;
    while index
        < (*line)
            .items
            .len()
    {
        let item = (&(*line).items)[index];
        crate::log_debug!("collect list: x={} (last {}), y={}, used={}", item.x, last, y, item.used);
        if last != u_int::MAX && item.x <= last {
            crate::fatalx!("collect list bad order: {} <= {}", item.x, last);
        }

        let mut written = false;
        let item_start = item.x as c_int;
        let item_end = item
            .x
            .wrapping_add(item.used) as c_int;
        for range in ranges
            .iter()
            .filter(|range| range.nx != 0)
        {
            // Ranges are in window columns, items in pane columns.
            let range_start = range.px as c_int;
            let range_end = range
                .px
                .wrapping_add(range.nx) as c_int;
            if item_start + pane_x >= range_end || item_end + pane_x <= range_start {
                continue;
            }
            let write_start = if range_start > item_start + pane_x {
                range_start - pane_x
            } else {
                item_start
            };
            let write_end = if item_end + pane_x > range_end {
                range_end - pane_x
            } else {
                item_end
            };
            if write_end <= write_start {
                continue;
            }
            let width = (write_end - write_start) as u_int;

            screen_write_set_cursor(writer, write_start, y as c_int);
            match item.kind {
                CollectKind::Clear {
                    background,
                } => {
                    screen_write_initctx(writer, &mut tty_context, true, false);
                    tty_context.background = background;
                    tty_context.argument = TtyCommandArgument::Count(width);
                    tty_write(tty_cmd_clearcharacter, &mut tty_context);
                }
                CollectKind::Text => {
                    screen_write_initctx(writer, &mut tty_context, false, false);
                    tty_context.cell = &item.cell;
                    if item.wrapped {
                        tty_context.flags |= TtyContextFlags::WRAPPED;
                    }
                    tty_context.argument = TtyCommandArgument::Bytes {
                        data: (*line)
                            .data
                            .as_ptr()
                            .add(write_start as usize),
                        size: width as usize,
                    };
                    tty_write(tty_cmd_cells, &mut tty_context);
                }
            }
            sent += 1;
            written = true;
        }
        if written {
            last = item.x;
            (*line)
                .items
                .remove(index);
        } else {
            index += 1;
        }
    }
    sent
}

/// Sends what was collected to the terminals: the scrolls, then (unless
/// `scroll_only`) each line's runs and clears. `from` names the caller in
/// the log.
unsafe fn screen_write_collect_flush(writer: *mut ScreenWriter, scroll_only: bool, from: &str) {
    let screen = (*writer).screen;
    let pane = (*writer).pane;
    let rows = (*(*screen).grid).height;

    let pane_redrawn = !pane.is_null() && (*pane).flags & (PANE_REDRAW | PANE_DROP) != 0;
    if !pane_redrawn {
        if (*screen)
            .mode
            .contains(ScreenMode::SYNC)
        {
            // Synchronized output: mark what changed to draw it from the
            // grid when it ends.
            if (*writer).scrolled != 0 {
                screen_write_should_draw_lines(writer, (*screen).scroll_upper, region_rows(screen));
            }
            for y in 0..rows {
                if !write_line(screen, y)
                    .items
                    .is_empty()
                {
                    screen_write_should_draw_line(writer, y);
                }
            }
        } else if (*writer).scrolled == 0 || screen_write_collect_flush_scrolled(writer) {
            (*writer).scrolled = 0;
            (*writer).background = Colour::Default;
            if scroll_only {
                return;
            }

            let (cursor_x, cursor_y) = ((*screen).cursor_x, (*screen).cursor_y);
            let mut sent: u_int = 0;
            for y in 0..rows {
                sent += screen_write_collect_flush_line(writer, y);
            }
            (*screen).cursor_x = cursor_x;
            (*screen).cursor_y = cursor_y;
            crate::log_debug!("screen_write_collect_flush: flushed {} items ({})", sent, from);
            return;
        }
    }

    // The screen will be drawn from the grid instead, so what was collected
    // is dropped.
    for line in &mut (&mut (*screen).write_list)[..rows as usize] {
        line.items
            .clear();
    }
    (*writer).scrolled = 0;
    (*writer).background = Colour::Default;
}
/// Moves the pending item onto the cursor line in column order, trimming what
/// it overlaps, and starts a fresh pending item. Returns the item as inserted.
unsafe fn screen_write_collect_insert(writer: *mut ScreenWriter) -> CollectItem {
    let screen = (*writer).screen;
    let mut item = ::core::mem::take(&mut (*writer).pending_item);
    let before = screen_write_collect_trim(writer, (*screen).cursor_y, item.x, item.used, &mut item.wrapped);
    let items = &mut write_line(screen, (*screen).cursor_y).items;
    match before {
        Some(index) => items.insert(index, item),
        None => items.push(item),
    }
    item
}
/// Collects a clear of `width` columns from `x` on the cursor line.
unsafe fn screen_write_collect_insert_clear(writer: *mut ScreenWriter, x: u_int, width: u_int, bg: Colour) {
    if width == 0 {
        return;
    }
    let pending = &mut (*writer).pending_item;
    pending.x = x;
    pending.used = width;
    pending.kind = CollectKind::Clear {
        background: bg,
    };
    screen_write_collect_insert(writer);
}
/// Blanks one cell, keeping its background.
unsafe fn screen_write_clear_cell(grid: *mut Grid, x: u_int, y: u_int) {
    let mut cell = Cell::default();
    grid_view_get_cell(grid, x, y, &mut cell);
    let background = cell.background;
    cell = grid_default_cell;
    cell.background = background;
    grid_view_set_cell(grid, x, y, &cell);
}
/// Collects clears for `width` cells from `x` on the cursor line, one per
/// run of cells sharing a background.
unsafe fn screen_write_insert_clears(writer: *mut ScreenWriter, x: u_int, width: u_int) {
    let screen = (*writer).screen;
    let mut cell = Cell::default();
    let mut start = x;
    let mut background = Colour::Default;
    // Wraps like C: x + width may pass UINT_MAX; the walk then does not start.
    let end = x.wrapping_add(width);
    for column in x..end {
        grid_view_get_cell((*screen).grid, column, (*screen).cursor_y, &mut cell);
        if column == start {
            background = cell.background;
        } else if cell.background != background {
            let run = column - start;
            crate::log_debug!("screen_write_insert_clears: from {}, size {}", start, run);
            screen_write_collect_insert_clear(writer, start, run, background);
            start = column;
            background = cell.background;
        }
    }
    // Where the walk stopped: `end`, unless `x + width` wrapped and it never
    // started.
    let column = end.max(x);
    crate::log_debug!("screen_write_insert_clears: from {}, size {}", start, column - start);
    screen_write_collect_insert_clear(writer, start, column - start, background);
}
/// Ends the text run being collected at the cursor: it goes onto its line
/// and into the grid, wide characters it cuts in half on either side are
/// blanked, and the cursor moves past it.
pub unsafe fn screen_write_collect_end(writer: *mut ScreenWriter) {
    let screen = (*writer).screen;
    let grid = (*screen).grid;
    if (*writer)
        .pending_item
        .used
        == 0
    {
        return;
    }
    (*writer)
        .pending_item
        .x = (*screen).cursor_x;
    let item = screen_write_collect_insert(writer);
    let line = write_line(screen, (*screen).cursor_y);
    let text = line.data[item.x as usize..].as_ptr();
    crate::log_debug!(
        "screen_write_collect_end: {} {} (at {},{})",
        item.used,
        LogBytes(&line.data[item.x as usize..][..item.used as usize]),
        (*screen).cursor_x,
        (*screen).cursor_y
    );

    // Step 1: blank the rest of a wide character the run starts inside.
    let mut cell = Cell::default();
    let (mut blanked_start, mut blanked_width) = (0, 0);
    if (*screen).cursor_x != 0 {
        let mut x = (*screen).cursor_x;
        while x > 0 {
            grid_view_get_cell(grid, x, (*screen).cursor_y, &mut cell);
            if !cell
                .flags
                .contains(CellFlags::PADDING)
            {
                break;
            }
            screen_write_clear_cell(grid, x, (*screen).cursor_y);
            crate::log_debug!(
                "screen_write_collect_end: padding erased (before) at {} (cx {})",
                x,
                (*screen).cursor_x
            );
            x -= 1;
        }
        if x != (*screen).cursor_x {
            if x == 0 {
                grid_view_get_cell(grid, 0, (*screen).cursor_y, &mut cell);
            }
            if cell
                .character
                .width()
                > 1
                || cell
                    .flags
                    .contains(CellFlags::PADDING)
            {
                screen_write_clear_cell(grid, x, (*screen).cursor_y);
                crate::log_debug!(
                    "screen_write_collect_end: padding erased (before) at {} (cx {})",
                    x,
                    (*screen).cursor_x
                );
            }
            blanked_start = x;
            blanked_width = (*screen).cursor_x - x;
        }
    }

    // Step 2: put the run in the grid and move past it.
    grid_view_set_cells(
        grid,
        (*screen).cursor_x,
        (*screen).cursor_y,
        &item.cell,
        text.cast(),
        item.used as size_t,
    );
    if blanked_width != 0 {
        screen_write_insert_clears(writer, blanked_start, blanked_width);
    }
    screen_write_set_cursor(
        writer,
        (*screen)
            .cursor_x
            .wrapping_add(item.used) as c_int,
        KEEP_POSITION,
    );

    // Step 3: blank the rest of a wide character the run ends inside.
    let mut x = (*screen).cursor_x;
    while x < (*grid).width {
        grid_view_get_cell(grid, x, (*screen).cursor_y, &mut cell);
        if !cell
            .flags
            .contains(CellFlags::PADDING)
        {
            break;
        }
        screen_write_clear_cell(grid, x, (*screen).cursor_y);
        crate::log_debug!(
            "screen_write_collect_end: padding erased (after) at {} (cx {})",
            x,
            (*screen).cursor_x
        );
        x += 1;
    }
    if x != (*screen).cursor_x {
        screen_write_insert_clears(writer, (*screen).cursor_x, x - (*screen).cursor_x);
    }
}
/// Writes `cell` at the cursor, collecting it into the current text run
/// when it is plain text that the terminals can be sent as part of one.
pub unsafe fn screen_write_collect_add(writer: *mut ScreenWriter, cell: *const Cell) {
    let screen = (*writer).screen;
    let columns = (*(*screen).grid).width;
    let character = &(*cell).character;
    let collectable = character.width() == 1
        && character.len() == 1
        && character.first_byte() < 0x7f
        && !(*cell)
            .flags
            .contains(CellFlags::TAB)
        && !(*cell)
            .attributes
            .contains(CellAttributes::CHARSET)
        && (*screen)
            .mode
            .contains(ScreenMode::WRAP)
        && !(*screen)
            .mode
            .contains(ScreenMode::INSERT)
        && (*screen)
            .sel
            .is_none();
    if !collectable {
        screen_write_collect_end(writer);
        screen_write_collect_flush(writer, false, "screen_write_collect_add");
        screen_write_cell(writer, cell);
        return;
    }

    let last_column = columns.wrapping_sub(1);
    if (*screen).cursor_x > last_column
        || (*writer)
            .pending_item
            .used
            > last_column.wrapping_sub((*screen).cursor_x)
    {
        screen_write_collect_end(writer);
    }
    if (*screen).cursor_x > last_column {
        crate::log_debug!("screen_write_collect_add: wrapped at {},{}", (*screen).cursor_x, (*screen).cursor_y);
        (*writer)
            .pending_item
            .wrapped = true;
        screen_write_linefeed(writer, 1, Colour::Default);
        screen_write_set_cursor(writer, 0, KEEP_POSITION);
    }

    let pending = &mut (*writer).pending_item;
    if pending.used == 0 {
        pending.cell = *cell;
    }
    let line = write_line(screen, (*screen).cursor_y);
    if line
        .data
        .is_empty()
    {
        line.data = vec![0; columns as usize];
    }
    let column = (*screen).cursor_x + pending.used;
    pending.used += 1;
    line.data[column as usize] = (*cell)
        .character
        .first_byte();
}
/// Writes `cell` at the cursor and moves past it: wraps first when the
/// character does not fit, joins it to the character before when it
/// combines, and tells the terminals unless the grid already held it.
pub unsafe fn screen_write_cell(writer: *mut ScreenWriter, cell: *const Cell) {
    let screen = (*writer).screen;
    let pane = (*writer).pane;
    let grid = (*screen).grid;
    let (columns, rows) = ((*grid).width, (*grid).height);
    let width = u_int::from(
        (*cell)
            .character
            .width(),
    );
    if (*cell)
        .flags
        .contains(CellFlags::PADDING)
        || screen_write_combine(writer, cell)
    {
        return;
    }

    // Step 1: make room, wrapping to the next line if the character does
    // not fit on this one.
    screen_write_collect_flush(writer, true, "screen_write_cell");
    if !(*screen)
        .mode
        .contains(ScreenMode::WRAP)
        && width > 1
        && (width > columns
            // Wraps like C: a character wider than the screen makes sx - width wrap.
            || (*screen).cursor_x != columns && (*screen).cursor_x > columns.wrapping_sub(width))
    {
        return;
    }
    let mut skip = true;
    if (*screen)
        .mode
        .contains(ScreenMode::INSERT)
    {
        grid_view_insert_cells(grid, (*screen).cursor_x, (*screen).cursor_y, width, Colour::Default);
        skip = false;
    }
    if (*screen)
        .mode
        .contains(ScreenMode::WRAP)
        && (*screen).cursor_x > columns.wrapping_sub(width)
    {
        crate::log_debug!("screen_write_cell: wrapped at {},{}", (*screen).cursor_x, (*screen).cursor_y);
        screen_write_linefeed(writer, 1, Colour::Default);
        screen_write_set_cursor(writer, 0, KEEP_POSITION);
        screen_write_collect_flush(writer, false, "screen_write_cell");
    }
    let (x, y) = ((*screen).cursor_x, (*screen).cursor_y);
    if x > columns.wrapping_sub(width) || y > rows.wrapping_sub(1) {
        return;
    }

    // Step 2: put the cell in the grid, noting whether the terminals can be
    // spared it because it is already there.
    let mut tty_context = empty_tty_context();
    screen_write_initctx(writer, &mut tty_context, false, false);
    let line = grid_get_line(grid, (*grid).history_size + y);
    let mut redraw = false;
    if (*line)
        .flags
        .contains(LineFlags::EXTENDED)
    {
        let mut current = Cell::default();
        grid_view_get_cell(grid, x, y, &mut current);
        if screen_write_overwrite(writer, &current, width) {
            redraw = true;
            skip = false;
        }
    }
    for padding_x in x.wrapping_add(1)..x.wrapping_add(width) {
        crate::log_debug!("screen_write_cell: new padding at {},{}", padding_x, y);
        grid_view_set_padding(grid, padding_x, y, (*cell).background);
        skip = false;
    }
    if skip {
        skip = line_holds_cell(line, x, &*cell);
    }

    // The selection is kept in the grid's cells as a flag.
    let selected = screen_check_selection(screen, x, y);
    let mut drawn = Cell::default();
    if selected
        && !(*cell)
            .flags
            .contains(CellFlags::SELECTED)
    {
        drawn = *cell;
        drawn
            .flags
            .insert(CellFlags::SELECTED);
        grid_view_set_cell(grid, x, y, &drawn);
    } else if !selected
        && (*cell)
            .flags
            .contains(CellFlags::SELECTED)
    {
        drawn = *cell;
        drawn
            .flags
            .remove(CellFlags::SELECTED);
        grid_view_set_cell(grid, x, y, &drawn);
    } else if !skip {
        grid_view_set_cell(grid, x, y, cell);
    }
    if selected {
        skip = false;
    }
    let (pane_x, pane_y) = pane_offset(pane);
    let ranges = window_visible_ranges(
        pane,
        (pane_x as u_int).wrapping_add(x) as c_int,
        y.wrapping_add(pane_y as u_int) as c_int,
        width,
        ::core::ptr::null_mut(),
    );

    // Step 3: move past the cell; without wrapping the cursor stops on the
    // last column.
    let not_wrap = u_int::from(
        !(*screen)
            .mode
            .contains(ScreenMode::WRAP),
    );
    // Wraps like C: sx - width wraps when the character is wider than the screen.
    let next_x = if x
        <= columns
            .wrapping_sub(not_wrap)
            .wrapping_sub(width)
    {
        x.wrapping_add(width)
    } else {
        columns.wrapping_sub(not_wrap)
    };
    screen_write_set_cursor(writer, next_x as c_int, KEEP_POSITION);

    // Step 4: tell the terminals.
    if (*screen)
        .mode
        .contains(ScreenMode::INSERT)
    {
        screen_write_collect_flush(writer, false, "screen_write_cell");
        tty_context.argument = TtyCommandArgument::Count(width);
        if screen_write_should_draw_line(writer, y) {
            tty_write(tty_cmd_insertcharacter, &mut tty_context);
        }
    }
    if skip || !screen_write_should_draw_line(writer, y) {
        return;
    }
    if redraw && !pane.is_null() {
        screen_write_redraw_line(writer, &mut tty_context, y);
        return;
    }
    if selected {
        screen_select_cell(screen, &mut drawn, cell);
    } else {
        drawn = *cell;
    }
    tty_context.cell = &drawn;
    // Read only now: the flush above may have reused the ranges buffer, and
    // tmux reads whatever it then holds.
    let ranges = range_slice(ranges);
    if visible_width(ranges) >= width {
        if screen_write_should_draw_line(writer, y) {
            tty_write(tty_cmd_cell, &mut tty_context);
        }
        return;
    }

    // Part of a wide character is covered: blank the columns that show.
    drawn.character = Utf8Char::from_byte(b' ');
    if !screen_write_should_draw_line(writer, y) {
        return;
    }
    for range in ranges
        .iter()
        .filter(|range| range.nx != 0)
    {
        for n in 0..range.nx {
            tty_context.cursor_x = (range.px as c_int - pane_x + n as c_int) as u_int;
            tty_write(tty_cmd_cell, &mut tty_context);
        }
    }
}

/// Whether column `x` of `line` already holds `cell`, so the terminals need
/// not be sent it.
unsafe fn line_holds_cell(line: *mut Line, x: u_int, cell: &Cell) -> bool {
    if x >= (*line).stored_cell_count() {
        return grid_cells_equal(cell, &raw const grid_default_cell) != 0;
    }
    let stored = (*line).packed_cell(x);
    // The packed entry holds the low byte of the C colour encoding.
    stored
        .flags()
        .bits()
        & CellFlags::EXTENDED.bits()
        == 0
        && cell
            .flags
            .bits()
            == stored
                .flags()
                .bits()
        && cell
            .attributes
            .bits()
            == stored.attributes() as u16
        && i32::from(cell.foreground) == stored.foreground() as c_int
        && i32::from(cell.background) == stored.background() as c_int
        && cell
            .character
            .width()
            == 1
        && cell
            .character
            .len()
            == 1
        && *stored.character()
            == cell
                .character
                .first_byte()
}
/// Joins a zero-width or combining character onto the character before the
/// cursor. Returns whether `cell` is dealt with (joined, or dropped as a
/// zero-width character with nothing to join) rather than to be written.
unsafe fn screen_write_combine(writer: *mut ScreenWriter, cell: *const Cell) -> bool {
    let screen = (*writer).screen;
    let pane = (*writer).pane;
    let grid = (*screen).grid;
    let character = &(*cell).character;
    let (mut x, y) = ((*screen).cursor_x, (*screen).cursor_y);

    // Step 1: decide what kind of character this is.
    if utf8_is_hangul_filler(character) != 0 {
        return true;
    }
    let mut force_wide = false;
    let zero_width = if utf8_is_zwj(character) != 0 {
        true
    } else if utf8_is_vs(character) != 0 {
        force_wide = options_get_number(global_options, c"variation-selector-always-wide".as_ptr()) != 0;
        true
    } else {
        character.width() == 0
    };
    if character.len() < 2 || x == 0 {
        return zero_width;
    }
    crate::log_debug!(
        "screen_write_combine: character {} at {},{} (width {})",
        LogBytes(character.as_bytes()),
        x,
        y,
        character.width()
    );

    // Step 2: find the character before, stepping over its padding.
    let mut last = Cell::default();
    let mut last_width: u_int = 1;
    grid_view_get_cell(grid, x - last_width, y, &mut last);
    if x != 1
        && last
            .flags
            .contains(CellFlags::PADDING)
    {
        last_width = 2;
        grid_view_get_cell(grid, x - last_width, y, &mut last);
    }
    if last_width
        != u_int::from(
            last.character
                .width(),
        )
        || last
            .flags
            .contains(CellFlags::PADDING)
    {
        return zero_width;
    }
    if !zero_width {
        match hanguljamo_check_state(&last.character, character) {
            hanguljamo_state::HANGULJAMO_STATE_NOT_COMPOSABLE => return true,
            hanguljamo_state::HANGULJAMO_STATE_CHOSEONG => return false,
            hanguljamo_state::HANGULJAMO_STATE_NOT_HANGULJAMO => {
                if utf8_should_combine(&last.character, character) != 0
                    || utf8_should_combine(character, &last.character) != 0
                {
                    force_wide = true;
                } else if utf8_has_zwj(&last.character) == 0 {
                    return false;
                }
            }
            _ => {}
        }
    }
    if last
        .character
        .len()
        + character.len()
        > Utf8Char::CAPACITY
    {
        return zero_width;
    }

    // Step 3: join the two in the grid, widening the result if needed.
    screen_write_collect_flush(writer, false, "screen_write_combine");
    crate::log_debug!(
        "screen_write_combine: {} -> {} at {},{} (offset {}, width {})",
        LogBytes(character.as_bytes()),
        LogBytes(
            last.character
                .as_bytes()
        ),
        x - last_width,
        y,
        last_width,
        last.character
            .width()
    );
    last.character
        .push_bytes(character.as_bytes());
    let widened = force_wide
        && last
            .character
            .width()
            == 1;
    if widened {
        last.character
            .set_width(2);
        last_width = 2;
        x += 1;
    }
    let start = x - last_width;
    grid_view_set_cell(grid, start, y, &last);
    if widened {
        grid_view_set_padding(grid, x - 1, y, last.background);
    }

    // Step 4: redraw the joined character, unless it is partly covered.
    let (pane_x, pane_y) = pane_offset(pane);
    let ranges = uncovered_ranges(
        pane,
        (pane_x as u_int).wrapping_add(start) as c_int,
        y.wrapping_add(pane_y as u_int) as c_int,
        last_width,
    );
    if visible_width(ranges) < last_width {
        return true;
    }
    screen_write_set_cursor(writer, start as c_int, y as c_int);
    let mut tty_context = empty_tty_context();
    screen_write_initctx(writer, &mut tty_context, false, false);
    tty_context.cell = &last;
    if widened {
        tty_context.flags |= TtyContextFlags::CELL_INVALIDATE;
    }
    if screen_write_should_draw_line(writer, y) {
        tty_write(tty_cmd_cell, &mut tty_context);
    }
    screen_write_set_cursor(writer, x as c_int, y as c_int);
    true
}

/// Blanks the rest of any wide character that writing a `width`-column
/// `current` cell at the cursor cuts into. Returns whether anything was
/// blanked, which means the line must be redrawn.
unsafe fn screen_write_overwrite(writer: *mut ScreenWriter, current: &Cell, width: u_int) -> bool {
    let screen = (*writer).screen;
    let grid = (*screen).grid;
    let y = (*screen).cursor_y;
    let mut cell = Cell::default();
    let mut blanked = false;

    // Overwriting padding: blank back to and including the wide character
    // it belongs to.
    if current
        .flags
        .contains(CellFlags::PADDING)
    {
        let mut x = (*screen).cursor_x;
        while x > 0 {
            grid_view_get_cell(grid, x, y, &mut cell);
            if !cell
                .flags
                .contains(CellFlags::PADDING)
            {
                break;
            }
            crate::log_debug!("screen_write_overwrite: padding at {},{}", x, y);
            screen_write_clear_cell(grid, x, y);
            x -= 1;
        }
        crate::log_debug!("screen_write_overwrite: character at {},{}", x, y);
        screen_write_clear_cell(grid, x, y);
        blanked = true;
    }

    // Overwriting a wide character, or with one: blank padding left after
    // the new cell.
    if width != 1
        || current
            .character
            .width()
            != 1
        || current
            .flags
            .contains(CellFlags::PADDING)
    {
        let mut x = (*screen).cursor_x + width;
        while x < (*grid).width {
            grid_view_get_cell(grid, x, y, &mut cell);
            if !cell
                .flags
                .contains(CellFlags::PADDING)
            {
                break;
            }
            crate::log_debug!("screen_write_overwrite: overwrite at {},{}", x, y);
            screen_write_clear_cell(grid, x, y);
            blanked = true;
            x += 1;
        }
    }
    blanked
}
/// Sets the terminals' clipboard (`clip` selects which) to `len` bytes.
pub unsafe fn screen_write_setselection(
    writer: *mut ScreenWriter,
    clip: *const c_char,
    data: *mut u_char,
    len: u_int,
) {
    let mut tty_context = empty_tty_context();
    screen_write_initctx(writer, &mut tty_context, false, false);
    tty_context.argument = TtyCommandArgument::Selection {
        clip,
        data: data.cast_const(),
        size: len as usize,
    };
    tty_write(tty_cmd_setselection, &mut tty_context);
}

/// Sends `len` bytes straight to the terminals, including those not showing
/// the pane when `allow_invisible_panes` is set.
pub unsafe fn screen_write_rawstring(
    writer: *mut ScreenWriter,
    data: *mut u_char,
    len: u_int,
    allow_invisible_panes: c_int,
) {
    let mut tty_context = empty_tty_context();
    screen_write_initctx(writer, &mut tty_context, false, false);
    if allow_invisible_panes != 0 {
        tty_context.flags |= TtyContextFlags::INVISIBLE_PANES;
    }
    tty_context.argument = TtyCommandArgument::Bytes {
        data: data.cast_const(),
        size: len as usize,
    };
    tty_write(tty_cmd_rawstring, &mut tty_context);
}

/// Whether the pane allows switching to the alternate screen.
unsafe fn alternate_screen_allowed(pane: *mut window_pane) -> bool {
    pane.is_null() || options_get_number((*pane).options, c"alternate-screen".as_ptr()) != 0
}

/// Has the terminals redraw the whole of the writer's screen.
unsafe fn screen_write_request_redraw(writer: *mut ScreenWriter) {
    let mut tty_context = empty_tty_context();
    screen_write_initctx(writer, &mut tty_context, true, false);
    if let Some(redraw) = tty_context.redraw {
        redraw(&tty_context);
    }
}

/// Switches to the alternate screen, saving the cursor with `cell` if
/// `cursor` is set; a pane's pending resizes are applied first.
pub unsafe fn screen_write_alternateon(writer: *mut ScreenWriter, cell: *mut Cell, cursor: c_int) {
    let pane = (*writer).pane;
    if !alternate_screen_allowed(pane) {
        return;
    }
    screen_write_collect_flush(writer, false, "screen_write_alternateon");
    if !screen_alternate_on((*writer).screen, cell, cursor != 0) {
        return;
    }
    if !pane.is_null() {
        window_pane_clear_resizes(pane, ::core::ptr::null_mut());
        let model = (*pane)
            .model
            .expect("registered pane has no model handle");
        let key = (*pane)
            .key
            .expect("registered pane has no model key");
        model.disarm(DeadlineOwner::Pane(key), DeadlineKind::PaneResize);
        layout_fix_panes((*pane).window, ::core::ptr::null_mut());
        if !(*pane)
            .resize_queue
            .tqh_first
            .is_null()
        {
            window_pane_send_resize(pane, (*pane).sx, (*pane).sy);
            window_pane_clear_resizes(pane, ::core::ptr::null_mut());
        }
        server_redraw_window_borders((*pane).window);
    }
    screen_write_request_redraw(writer);
}

/// Switches back from the alternate screen, restoring the cursor with
/// `cell` if `cursor` is set.
pub unsafe fn screen_write_alternateoff(writer: *mut ScreenWriter, cell: *mut Cell, cursor: c_int) {
    let pane = (*writer).pane;
    if !alternate_screen_allowed(pane) {
        return;
    }
    screen_write_collect_flush(writer, false, "screen_write_alternateoff");
    if !screen_alternate_off((*writer).screen, cell, cursor != 0) {
        return;
    }
    if !pane.is_null() {
        layout_fix_panes((*pane).window, ::core::ptr::null_mut());
        server_redraw_window_borders((*pane).window);
    }
    screen_write_request_redraw(writer);
}
#[cfg(test)]
mod tests {
    mod screen_write_message {
        //! What the message writers put on a screen, cell by cell.
        //!
        //! These writers used to walk a `char *` that `xvasprintf` had just produced.
        //! They now walk an assembled byte message instead, so the rules that decided
        //! what reaches a cell are checked here against real grid cells rather than
        //! against the shape of the call: where the message ends, which bytes count as
        //! a column, how a column bound truncates, and what the writers carry along in
        //! the cell they were given.
        //!
        //! Allocation failure is not driven here. It is the shared
        //! `try_build_bytes`-then-`fatal` policy already proven at process level by the
        //! existing interposer tests.

        use crate::app::server::tests::message::MessageLog;
        use crate::app::tmux::global_options;
        use crate::config::options::{options_default, options_search};
        use crate::platform::libc_bindings::{LC_CTYPE, setlocale};
        use crate::terminal::colour::{AnsiColour, Colour};
        use crate::terminal::grid::{Cell, CellAttributes, CellFlags};
        use crate::terminal::grid_view::grid_view_get_cell;
        use crate::terminal::screen::{Screen, screen_free, screen_init};

        use super::super::{
            ScreenWriter, screen_write_cursormove, screen_write_nputs, screen_write_nputs_bytes,
            screen_write_puts, screen_write_strlen, screen_write_text,
        };

        /// A three-byte character two columns wide.
        const WIDE: &[u8] = "世".as_bytes();
        /// A combining acute accent, which takes no column of its own.
        const COMBINING_ACUTE: &[u8] = "\u{301}".as_bytes();

        /// The default cell every caller of these writers starts from. This is the C
        /// static itself, so the writers see exactly what production hands them.
        fn default_cell() -> *const Cell {
            &raw const super::super::grid_default_cell
        }

        /// Picks the same UTF-8 `LC_CTYPE` the real entry point does.
        ///
        /// Character width comes from `mbtowc` and `wcwidth`, so without this every
        /// multi-byte character decodes as an error and is dropped before it reaches a
        /// cell. The exclusive fixture below is what keeps this from racing other tests.
        unsafe fn select_utf8_ctype() {
            let chosen = unsafe { setlocale(LC_CTYPE, c"en_US.UTF-8".as_ptr()) };
            if !chosen.is_null() {
                return;
            }
            assert!(
                !unsafe { setlocale(LC_CTYPE, c"C.UTF-8".as_ptr()) }.is_null(),
                "no UTF-8 LC_CTYPE is available, so character width cannot be observed",
            );
        }

        /// Exclusive use of the process-wide options creating a screen reads.
        ///
        /// `screen_init` asks `global_options` for `extended-keys`, so there is no
        /// screen without it. The set itself belongs to the shared message-log fixture,
        /// which is what keeps every test needing process-wide options from installing
        /// a second copy.
        pub(super) struct ScreenOptions {
            _log: MessageLog,
        }

        impl ScreenOptions {
            pub(super) unsafe fn install() -> Self {
                let log = unsafe { MessageLog::new(1000, 0) };
                unsafe { select_utf8_ctype() };
                unsafe {
                    let entry = options_search(c"extended-keys".as_ptr());
                    assert!(!entry.is_null(), "extended-keys is not a known option");
                    assert!(!options_default(global_options, entry).is_null());
                }
                Self {
                    _log: log,
                }
            }
        }

        /// Runs one write against a fresh `sx` by `sy` screen and returns its cells.
        unsafe fn render(sx: u32, sy: u32, write: impl FnOnce(*mut ScreenWriter)) -> Vec<Vec<Cell>> {
            let _options = unsafe { ScreenOptions::install() };

            let mut screen = Screen::default();
            unsafe { screen_init(&mut screen, sx, sy, 0) };

            let mut ctx = unsafe { ScreenWriter::start(&mut screen) };
            write(&mut ctx);
            unsafe { ctx.finish() };

            let rows = (0..sy)
                .map(|y| {
                    (0..sx)
                        .map(|x| {
                            let mut cell = Cell::default();
                            unsafe { grid_view_get_cell(screen.grid, x, y, &mut cell) };
                            cell
                        })
                        .collect()
                })
                .collect();

            unsafe { screen_free(&mut screen) };
            rows
        }

        /// The bytes one row holds, with the trailing blanks a fresh screen starts with
        /// removed. Padding cells behind a wide character contribute nothing, which is
        /// how the row reads back as the text that was written.
        fn row_bytes(row: &[Cell]) -> Vec<u8> {
            let mut text: Vec<u8> = row
                .iter()
                .filter(|cell| {
                    !cell
                        .flags
                        .contains(CellFlags::PADDING)
                })
                .flat_map(|cell| {
                    cell.character
                        .as_bytes()
                        .to_vec()
                })
                .collect();
            while text.last() == Some(&b' ') {
                text.pop();
            }
            text
        }

        /// The cells of one row that actually hold a character.
        fn occupied(row: &[Cell]) -> Vec<&Cell> {
            row.iter()
                .filter(|cell| {
                    !cell
                        .flags
                        .contains(CellFlags::PADDING)
                        && cell
                            .character
                            .as_bytes()
                            != b" "
                })
                .collect()
        }

        #[test]
        fn strlen_counts_columns_rather_than_bytes() {
            // A tab counts as one column even though nothing is drawn for it, and a
            // wide character counts as the two it occupies. The width of a multi-byte
            // character needs the UTF-8 `LC_CTYPE` the fixture selects; without it this
            // only passed when another test in the same process had set the locale.
            let _options = unsafe { ScreenOptions::install() };
            let width = unsafe {
                screen_write_strlen(|out| {
                    out.bytes(b"ab\tc");
                    out.bytes(WIDE);
                })
            };
            assert_eq!(width, 6);
        }

        #[test]
        fn strlen_ignores_what_the_writers_never_draw() {
            // Control bytes, the charset toggle and a newline all take no column.
            let width = unsafe { screen_write_strlen(|out| out.bytes(b"a\x01\n\x7fb")) };
            assert_eq!(width, 2);
        }

        #[test]
        fn strlen_ends_the_message_at_its_first_nul() {
            let width = unsafe { screen_write_strlen(|out| out.bytes(b"ab\0cdef")) };
            assert_eq!(width, 2);
        }

        #[test]
        fn strlen_drops_a_character_that_runs_past_the_end_of_the_message() {
            // The leader promises three bytes but only two are there, so the rest of
            // the message goes with it.
            let width = unsafe { screen_write_strlen(|out| out.bytes(b"ab\xe4\xb8")) };
            assert_eq!(width, 2);
        }

        #[test]
        fn strlen_skips_an_undecodable_character_and_keeps_walking() {
            // `\xc3` opens a two-byte character whose continuation byte is invalid.
            // Both bytes are dropped; the text after them still counts.
            let width = unsafe { screen_write_strlen(|out| out.bytes(b"a\xc3(b")) };
            assert_eq!(width, 2);
        }

        #[test]
        fn nputs_writes_the_message_through_the_cell_it_was_given() {
            let mut base = unsafe { super::super::grid_default_cell };
            base.foreground = Colour::Basic(AnsiColour::Green);
            base.attributes = CellAttributes::REVERSE;

            let rows = unsafe {
                render(10, 2, |ctx| screen_write_nputs(ctx, -1, &raw const base, |out| out.bytes(b"hi")))
            };

            assert_eq!(row_bytes(&rows[0]), b"hi");
            for cell in occupied(&rows[0]) {
                assert_eq!(
                    cell.foreground,
                    Colour::Basic(AnsiColour::Green),
                    "the base cell's colour did not reach the screen"
                );
                assert_eq!(cell.attributes, CellAttributes::REVERSE, "the base cell's attributes were dropped");
            }
        }

        #[test]
        fn nputs_without_a_positive_bound_writes_the_whole_message() {
            // `window_copy_add` passes 0 and the `puts` family passes -1; neither is a
            // bound.
            for maxlen in [-1, 0] {
                let rows = unsafe {
                    render(10, 1, |ctx| {
                        screen_write_nputs(ctx, maxlen, default_cell(), |out| out.bytes(b"abcdef"))
                    })
                };
                assert_eq!(row_bytes(&rows[0]), b"abcdef", "maxlen {maxlen} truncated");
            }
        }

        #[test]
        fn nputs_stops_before_a_byte_that_would_cross_the_bound() {
            let rows = unsafe {
                render(10, 1, |ctx| screen_write_nputs(ctx, 3, default_cell(), |out| out.bytes(b"abcdef")))
            };
            assert_eq!(row_bytes(&rows[0]), b"abc");
        }

        #[test]
        fn nputs_pads_rather_than_split_a_wide_character_at_the_bound() {
            // Two columns are used and one is left, but the next character needs two,
            // so the last column is blanked instead of half-drawn.
            let rows = unsafe {
                render(10, 1, |ctx| {
                    screen_write_nputs(ctx, 3, default_cell(), |out| {
                        out.bytes(b"ab");
                        out.bytes(WIDE);
                        out.bytes(b"c");
                    })
                })
            };

            assert_eq!(row_bytes(&rows[0]), b"ab");
            assert_eq!(
                rows[0][2]
                    .character
                    .as_bytes(),
                b" ",
                "the refused character left something other than a blank",
            );
        }

        #[test]
        fn nputs_newline_starts_the_next_line_at_column_zero() {
            let rows = unsafe {
                render(10, 3, |ctx| {
                    screen_write_cursormove(ctx, 4, 0, 0);
                    screen_write_nputs(ctx, -1, default_cell(), |out| out.bytes(b"ab\ncd"))
                })
            };

            assert_eq!(row_bytes(&rows[0]), b"    ab");
            assert_eq!(row_bytes(&rows[1]), b"cd");
        }

        #[test]
        fn nputs_charset_toggle_applies_to_everything_after_it() {
            let rows = unsafe {
                render(10, 1, |ctx| screen_write_nputs(ctx, -1, default_cell(), |out| out.bytes(b"a\x01b\x01c")))
            };

            assert_eq!(row_bytes(&rows[0]), b"abc", "the toggle itself took a column");
            let charset: Vec<bool> = occupied(&rows[0])
                .iter()
                .map(|cell| {
                    cell.attributes
                        .contains(CellAttributes::CHARSET)
                })
                .collect();
            assert_eq!(charset, [false, true, false]);
        }

        #[test]
        fn nputs_keeps_a_combining_character_with_the_one_it_follows() {
            let rows = unsafe {
                render(10, 1, |ctx| {
                    screen_write_nputs(ctx, -1, default_cell(), |out| {
                        out.bytes(b"e");
                        out.bytes(COMBINING_ACUTE);
                    })
                })
            };

            let written = occupied(&rows[0]);
            assert_eq!(written.len(), 1, "the accent took a cell of its own");
            assert_eq!(
                written[0]
                    .character
                    .as_bytes(),
                b"e\xcc\x81"
            );
        }

        #[test]
        fn nputs_bytes_ends_the_message_at_its_first_nul() {
            // `window_copy_add` hands its assembled line straight to this entry, and
            // the C string `xvasprintf` produced ended here too.
            let rows =
                unsafe { render(10, 1, |ctx| screen_write_nputs_bytes(ctx, 0, default_cell(), b"ab\0cd")) };
            assert_eq!(row_bytes(&rows[0]), b"ab");
        }

        #[test]
        fn text_wraps_at_a_space_and_reports_that_it_all_fitted() {
            // Four lines are offered for three lines of text: landing on the last line
            // with nothing more to come is itself a failure, so the room has to be
            // there for the caller to be told everything fitted.
            let mut fitted = 0;
            let rows = unsafe {
                render(10, 4, |ctx| {
                    fitted =
                        screen_write_text(ctx, 0, 6, 4, 0, default_cell(), |out| out.bytes(b"one two three"));
                })
            };

            assert_eq!(fitted, 1);
            assert_eq!(row_bytes(&rows[0]), b"one");
            assert_eq!(row_bytes(&rows[1]), b"two");
            assert_eq!(row_bytes(&rows[2]), b"three");
        }

        #[test]
        fn text_reports_the_part_that_did_not_fit() {
            let mut fitted = 1;
            let rows = unsafe {
                render(10, 3, |ctx| {
                    fitted =
                        screen_write_text(ctx, 0, 6, 1, 0, default_cell(), |out| out.bytes(b"one two three"));
                })
            };

            assert_eq!(fitted, 0, "a message that was cut short reported success");
            assert_eq!(row_bytes(&rows[0]), b"one");
        }

        #[test]
        fn text_breaks_on_a_newline_in_the_message() {
            let rows = unsafe {
                render(10, 2, |ctx| {
                    screen_write_text(ctx, 0, 10, 2, 0, default_cell(), |out| out.bytes(b"ab\ncd"));
                })
            };

            assert_eq!(row_bytes(&rows[0]), b"ab");
            assert_eq!(row_bytes(&rows[1]), b"cd");
        }

        #[test]
        fn puts_writes_a_message_that_needs_no_bound() {
            let rows = unsafe {
                render(10, 1, |ctx| {
                    screen_write_puts(ctx, default_cell(), |out| {
                        out.bytes(b"ab");
                        out.bytes(WIDE);
                    })
                })
            };

            assert_eq!(row_bytes(&rows[0]), b"ab\xe4\xb8\x96");
            assert_eq!(
                unsafe {
                    screen_write_strlen(|out| {
                        out.bytes(b"ab");
                        out.bytes(WIDE);
                    })
                },
                4,
                "what was written and what was measured disagree",
            );
        }
    }

    mod collect_snapshot {
        //! What a writer hands the terminals and leaves on its screen while it
        //! collects runs of text, trims overlapping runs, scrolls collected lines
        //! and flushes them.
        //!
        //! The callback writer lets a fake attached client see every `tty_ctx`
        //! the writer builds, so the transcript holds each tty command's cursor,
        //! region, count, colours, cell and cell bytes in order, followed by the
        //! final grid. Its hash was taken before the collect queue changed
        //! representation and must not move.

        use std::cell::RefCell;
        use std::io::Write;
        use std::mem::MaybeUninit;
        use std::ptr::NonNull;

        use crate::app::server::clients;
        use crate::app::server_client::client;
        use crate::terminal::colour::{AnsiColour, Colour};
        use crate::terminal::grid::Cell;
        use crate::terminal::grid_view::grid_view_get_cell;
        use crate::terminal::screen::{Screen, screen_free, screen_init};
        use crate::terminal::tty::{TtyCommandArgument, tty_ctx};
        use crate::terminal::utf8::utf8_set;

        use super::super::{
            ScreenWriter, grid_default_cell, screen_write_carriagereturn, screen_write_clearcharacter,
            screen_write_clearendofline, screen_write_clearline, screen_write_clearstartofline,
            screen_write_collect_add, screen_write_collect_end, screen_write_cursormove,
            screen_write_deletecharacter, screen_write_deleteline, screen_write_insertcharacter,
            screen_write_insertline, screen_write_linefeed, screen_write_nputs, screen_write_scrollregion,
            screen_write_scrollup,
        };
        use super::screen_write_message::ScreenOptions;

        thread_local! {
            static TRANSCRIPT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
        }

        fn record(entry: impl FnOnce(&mut Vec<u8>) -> std::io::Result<()>) {
            TRANSCRIPT
                .with(|transcript| entry(&mut transcript.borrow_mut()))
                .expect("writing to a Vec cannot fail");
        }

        fn record_cell(out: &mut Vec<u8>, cell: &Cell) -> std::io::Result<()> {
            out.extend_from_slice(
                cell.character
                    .as_bytes(),
            );
            write!(
                out,
                "/{:x}/{:x}/{:?}/{:?}",
                cell.attributes
                    .bits(),
                cell.flags
                    .bits(),
                cell.foreground,
                cell.background
            )
        }

        /// Installed as the init callback, so every `tty_ctx` reaches
        /// [`record_command`] through `tty_write`.
        unsafe fn record_init(_writer: *mut ScreenWriter, tty_context: *mut tty_ctx) {
            unsafe { (*tty_context).set_client = Some(record_command) };
        }

        /// Records the finished `tty_ctx` of one tty command and declines to
        /// draw it, since the fake client has no terminal.
        unsafe fn record_command(tty_context: *mut tty_ctx, _client: *mut client) -> core::ffi::c_int {
            let context = unsafe { &*tty_context };
            record(|out| {
                write!(
                    out,
                    "cmd at {},{} region {}-{} size {}x{} flags {:x} bg {:?}",
                    context.cursor_x,
                    context.cursor_y,
                    context.scroll_upper,
                    context.scroll_lower,
                    context.width,
                    context.height,
                    context
                        .flags
                        .bits(),
                    context.background
                )?;
                // Only the cells command carries bytes; the rest record their
                // count, 0 when none was set.
                if let TtyCommandArgument::Bytes {
                    data,
                    size,
                } = context.argument
                {
                    let bytes = unsafe { core::slice::from_raw_parts(data, size) };
                    out.extend_from_slice(b" data ");
                    out.extend_from_slice(bytes);
                } else {
                    write!(
                        out,
                        " n {}",
                        context
                            .argument
                            .count()
                    )?;
                }
                if !context
                    .cell
                    .is_null()
                {
                    out.extend_from_slice(b" cell ");
                    record_cell(out, unsafe { &*context.cell })?;
                }
                out.push(b'\n');
                Ok(())
            });
            0
        }

        /// A client every tty command is offered to, attached for the life of
        /// the value. The recording callback never lets it draw, so its session
        /// and terminal are only ever checked for being present.
        struct RecordingClient {
            client: *mut client,
            saved_first: *mut client,
            saved_last: *mut *mut client,
        }

        impl RecordingClient {
            unsafe fn attach() -> Self {
                let allocation = Box::<MaybeUninit<client>>::new(MaybeUninit::zeroed());
                let client = Box::into_raw(allocation).cast::<client>();
                unsafe {
                    (*client).session = NonNull::dangling().as_ptr();
                    (*client)
                        .tty
                        .term = NonNull::dangling().as_ptr();
                    let attached = Self {
                        client,
                        saved_first: clients.tqh_first,
                        saved_last: clients.tqh_last,
                    };
                    clients.tqh_first = client;
                    clients.tqh_last = &raw mut (*client)
                        .entry
                        .tqe_next;
                    attached
                }
            }
        }

        impl Drop for RecordingClient {
            fn drop(&mut self) {
                unsafe {
                    clients.tqh_first = self.saved_first;
                    clients.tqh_last = self.saved_last;
                    drop(Box::from_raw(
                        self.client
                            .cast::<MaybeUninit<client>>(),
                    ));
                }
            }
        }

        unsafe fn type_ascii(writer: *mut ScreenWriter, text: &[u8], template: &Cell) {
            for &byte in text {
                let mut cell = *template;
                unsafe {
                    utf8_set(&mut cell.character, byte);
                    screen_write_collect_add(writer, &cell);
                }
            }
        }

        /// Collected runs overlapping every way a trim can split them, a wrap,
        /// a wide character, line and character edits, scrolls that pile up in
        /// a region and scroll counts beyond it, and text still pending at stop.
        unsafe fn drive(writer: *mut ScreenWriter) {
            let plain = unsafe { grid_default_cell };
            let mut red = plain;
            red.foreground = Colour::Basic(AnsiColour::Red);
            let blue = Colour::Basic(AnsiColour::Blue);
            unsafe {
                type_ascii(writer, b"hello world", &plain);
                screen_write_collect_end(writer);
                screen_write_cursormove(writer, 2, 0, 0);
                type_ascii(writer, b"XY", &red);
                screen_write_collect_end(writer);
                screen_write_cursormove(writer, 0, 0, 0);
                type_ascii(writer, b"ab", &plain);
                screen_write_collect_end(writer);
                screen_write_cursormove(writer, 9, 0, 0);
                type_ascii(writer, b"Z", &red);
                screen_write_collect_end(writer);
                screen_write_cursormove(writer, 7, 0, 0);
                screen_write_clearendofline(writer, blue);
                screen_write_cursormove(writer, 1, 0, 0);
                screen_write_clearstartofline(writer, Colour::Default);

                screen_write_cursormove(writer, 6, 1, 0);
                type_ascii(writer, b"wrapping-run", &plain);
                screen_write_collect_end(writer);
                screen_write_nputs(writer, -1, &plain, |out| out.bytes("\u{4e16}a".as_bytes()));

                screen_write_cursormove(writer, 0, 3, 0);
                type_ascii(writer, b"line3", &plain);
                screen_write_collect_end(writer);
                screen_write_insertline(writer, 1, Colour::Default);
                screen_write_cursormove(writer, 4, 3, 0);
                type_ascii(writer, b"mid", &red);
                screen_write_collect_end(writer);
                screen_write_insertcharacter(writer, 2, blue);
                screen_write_deletecharacter(writer, 1, Colour::Default);
                screen_write_clearcharacter(writer, 2, blue);
                screen_write_deleteline(writer, 1, Colour::Default);

                screen_write_scrollregion(writer, 1, 4);
                screen_write_cursormove(writer, 0, 4, 0);
                for text in [&b"one"[..], b"two", b"three"] {
                    type_ascii(writer, text, &plain);
                    screen_write_collect_end(writer);
                    screen_write_carriagereturn(writer);
                    screen_write_linefeed(writer, 0, Colour::Default);
                }
                screen_write_scrollup(writer, 2, blue);
                type_ascii(writer, b"after", &red);
                screen_write_collect_end(writer);
                screen_write_linefeed(writer, 0, blue);
                screen_write_scrollup(writer, 9, Colour::Default);
                type_ascii(writer, b"kept", &plain);
                screen_write_collect_end(writer);

                screen_write_scrollregion(writer, 0, 5);
                screen_write_cursormove(writer, 3, 5, 0);
                type_ascii(writer, b"tail", &red);
                screen_write_collect_end(writer);
                screen_write_clearline(writer, blue);
                screen_write_cursormove(writer, 2, 2, 0);
                type_ascii(writer, b"pending", &plain);
            }
        }

        fn fnv1a(bytes: &[u8]) -> u64 {
            bytes
                .iter()
                .fold(0xcbf2_9ce4_8422_2325, |hash, &byte| {
                    // Wraps like C: FNV-1a multiplies modulo 2^64.
                    (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
                })
        }

        #[test]
        fn collected_output_and_screen_match_the_recorded_snapshot() {
            const COLUMNS: u32 = 12;
            const ROWS: u32 = 6;
            let _options = unsafe { ScreenOptions::install() };
            TRANSCRIPT.with(|transcript| {
                transcript
                    .borrow_mut()
                    .clear()
            });

            let mut screen = Screen::default();
            unsafe { screen_init(&mut screen, COLUMNS, ROWS, 0) };
            {
                let _client = unsafe { RecordingClient::attach() };
                unsafe {
                    let mut writer =
                        ScreenWriter::start_callback(&mut screen, Some(record_init), core::ptr::null_mut());
                    drive(&mut writer);
                    writer.finish();
                }
            }

            record(|out| {
                writeln!(
                    out,
                    "cursor {},{} region {}-{}",
                    screen.cursor_x, screen.cursor_y, screen.scroll_upper, screen.scroll_lower
                )?;
                for y in 0..ROWS {
                    for x in 0..COLUMNS {
                        let mut cell = Cell::default();
                        unsafe { grid_view_get_cell(screen.grid, x, y, &mut cell) };
                        record_cell(out, &cell)?;
                        out.push(b' ');
                    }
                    out.push(b'\n');
                }
                Ok(())
            });
            unsafe { screen_free(&mut screen) };

            let transcript = TRANSCRIPT.with(|transcript| transcript.take());
            let commands = transcript
                .split(|&byte| byte == b'\n')
                .filter(|line| line.starts_with(b"cmd"))
                .count();
            assert_eq!(
                (commands, fnv1a(&transcript)),
                (27, 12_367_494_760_864_814_140),
                "transcript:\n{}",
                String::from_utf8_lossy(&transcript)
            );
        }
    }
}
