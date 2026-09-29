use core::ffi::{CStr, c_char};
use std::ops::{Deref, DerefMut, Range};
use std::rc::Rc;
use std::time::Duration;
use std::{mem, ptr};

use nix::errno::Errno;
use tokio::time::Instant;

use crate::app::core::CoreHandle;
use crate::app::log::LogBytes;
use crate::app::server_client::Client;
use crate::app::server_fn::server_redraw_window_borders;
use crate::config::options::{OptionOwner, number as option_number};
use crate::format::draw::format_draw;
use crate::mux::layout::layout_fix_panes;
use crate::mux::model::{ClientKey, PaneKey};
use crate::mux::session::session_has;

use crate::mux::window::{
    Pane, PaneFlags, VisibleRange, Window, window_pane_is_floating, window_pane_scrollbar_overlay_visible,
    window_pane_scrollbar_redraw, window_pane_send_resize, window_pane_zprevious,
};
use crate::mux::window_visible::{window_position_is_visible, window_visible_ranges};
use crate::platform::bytes::{ByteWriter, build_c_string_or_fatal, c_string_bytes, try_build_bytes};
use crate::platform::libc_bindings::free;
use crate::runtime::deadline::{DeadlineKind, DeadlineOwner, DueDeadline, ModeInstance};
use crate::runtime::identity::JobId;
use crate::terminal::colour::{AnsiColour, Colour, ColourPalette};
use crate::terminal::grid::{
    Cell, CellAttributes, CellFlags, Grid, GridFlags, Line, LineFlags, grid_default_cell,
};
use crate::terminal::screen::{Screen, ScreenMode};
use crate::terminal::tty::{
    TtyCommand, TtyCommandArgument, TtyCommandContext, TtyCommandStyle, TtyCommandTarget, TtyContextFlags,
    tty_cmd_alignmenttest, tty_cmd_cell, tty_cmd_cells, tty_cmd_clearcharacter, tty_cmd_clearendofscreen,
    tty_cmd_clearscreen, tty_cmd_clearstartofscreen, tty_cmd_deletecharacter, tty_cmd_deleteline,
    tty_cmd_insertcharacter, tty_cmd_insertline, tty_cmd_rawstring, tty_cmd_redrawline, tty_cmd_reverseindex,
    tty_cmd_scrolldown, tty_cmd_scrollup, tty_cmd_setselection, tty_cmd_syncstart, tty_default_colours,
    tty_update_window_offset, tty_window_offset,
};
use crate::terminal::tty_acs::{tty_acs_double_borders, tty_acs_heavy_borders, tty_acs_rounded_borders};
use crate::terminal::utf8::{Utf8Char, Utf8DecodeStatus, utf8_from_bytes, utf8_strlen};
use crate::terminal::utf8_combined::{
    HangulJamoState, hanguljamo_check_state, utf8_has_zwj, utf8_is_hangul_filler, utf8_is_vs, utf8_is_zwj,
    utf8_should_combine,
};
use crate::ui::menu::{BoxLines, Menu};
use crate::ui::status::{status_at_line, status_line_size};

mod border;
pub use border::{screen_write_hline, screen_write_vline};
mod state;
pub use state::{ScreenWriter, WriteLine, WriterState};
pub(crate) use state::{InitTtyContext, PopupWriterTarget, WriterTarget};
use state::{CollectItem, CollectKind, WriterFlags, empty_tty_context};
mod pane;
pub use pane::screen_write_reset;
pub(crate) use pane::screen_write_handle_synchronized_output_due;
use pane::pane_offset;
mod cursor;
mod edit;
use cursor::{cursor_outside_region, screen_write_set_cursor};
pub use cursor::{
    screen_write_backspace, screen_write_carriagereturn, screen_write_cursordown, screen_write_cursorleft,
    screen_write_cursormove, screen_write_cursorright, screen_write_cursorup, screen_write_mode_clear,
    screen_write_mode_set,
};
pub use edit::{
    screen_write_clearcharacter, screen_write_deletecharacter, screen_write_deleteline,
    screen_write_insertcharacter, screen_write_insertline,
};
mod menu;
mod scroll;
use border::{CELL_LD, CELL_LR, CELL_LU, CELL_RD, CELL_RU, CELL_UD, border_cell, screen_write_box_border_set};
pub use menu::{screen_write_box, screen_write_menu};
use scroll::region_rows;
pub use scroll::{
    screen_write_linefeed, screen_write_reverseindex, screen_write_scrolldown, screen_write_scrollregion,
    screen_write_scrollup,
};
mod copy;
pub(crate) use copy::screen_write_preview_rows;
pub use copy::{screen_write_fast_copy, screen_write_preview};
mod text;
pub use text::screen_write_putc;
pub(crate) use text::{
    screen_write_nputs, screen_write_nputs_bytes, screen_write_puts, screen_write_strlen, screen_write_text,
};

/// The parts of a `width`-column span starting at window position `x`,`y`
/// that no other pane covers (`window_visible_ranges`).
///
/// # Safety
/// `pane` must be null or a live pane.
unsafe fn uncovered_ranges(pane: *mut Pane, x: i32, y: i32, width: u32) -> Vec<VisibleRange> {
    window_visible_ranges(pane, x, y, width)
}

/// Columns of a span that other panes leave visible.
fn visible_width(ranges: &[VisibleRange]) -> u32 {
    ranges
        .iter()
        .map(|range| range.nx)
        .sum()
}

pub(crate) unsafe fn screen_write_handle_offset_due(window: *mut Window, due: DueDeadline) {
    let Some(key) = (*window).key else {
        return;
    };
    if due.owner != DeadlineOwner::Window(key) || due.kind != DeadlineKind::WindowOffset {
        return;
    }
    tty_update_window_offset(window);
}
/// `tty_ctx` redraw callback: the pane is redrawn whole later.
unsafe fn screen_write_redraw_cb(tty_context: &TtyCommandContext) {
    let TtyCommandTarget::Pane {
        core,
        pane,
    } = tty_context.target
    else {
        return;
    };
    core.with_registry(|registry| {
        if let Some(pane) = registry.pane_mut(pane) {
            pane.flags
                .insert(PaneFlags::REDRAW);
        }
    });
}

/// `tty_ctx` client callback: whether `client` should be sent the command
/// (1), not (0), or the pane redrawn instead (-1). Places the pane on the
/// client's terminal when it is sent.
unsafe fn screen_write_set_client_cb(tty_context: &mut TtyCommandContext, client: *mut Client) -> i32 {
    let TtyCommandTarget::Pane {
        core,
        pane: pane_key,
    } = tty_context.target
    else {
        return 0;
    };
    let pane = core.with_registry(|registry| {
        let (window_key, has_layout, flags, id, x, y) = {
            let pane = registry.pane(pane_key)?;
            (
                pane.window_key()?,
                pane.layout_cell()
                    .is_some(),
                pane.flags,
                pane.id,
                pane.xoff,
                pane.yoff,
            )
        };
        let window = registry.window_storage(window_key)?;
        Some((ptr::from_ref(window).cast_mut(), has_layout, flags, id, x, y))
    });
    let Some((pane_window, has_layout, pane_flags, pane_id, pane_x, pane_y)) = pane else {
        return 0;
    };
    let client = &mut *client;
    if tty_context
        .flags
        .contains(TtyContextFlags::INVISIBLE_PANES)
    {
        return i32::from(session_has(client.session(), pane_window) != 0);
    }
    let session = &*client.session();
    let current = &*session.current();
    let current_window = &*current.window();
    if ptr::from_ref(current_window).cast_mut() != pane_window || !has_layout {
        return 0;
    }
    if pane_flags.intersects(PaneFlags::REDRAW | PaneFlags::DROP) {
        return -1;
    }
    if client
        .flags
        .intersects(crate::app::server_client::ClientFlags::REDRAW_WINDOW)
    {
        crate::log_debug!("screen_write_set_client_cb: adding %{} to deferred redraw", pane_id.get());
        core.with_registry(|registry| {
            if let Some(pane) = registry.pane_mut(pane_key) {
                pane.flags
                    .insert(PaneFlags::REDRAW | PaneFlags::REDRAWSCROLLBAR);
            }
        });
        return -1;
    }

    let bigger = tty_window_offset(
        &raw mut client.tty,
        &raw mut tty_context.visible_x,
        &raw mut tty_context.visible_y,
        &raw mut tty_context.visible_width,
        &raw mut tty_context.visible_height,
    );
    tty_context
        .flags
        .set(TtyContextFlags::WINDOW_BIGGER, bigger);
    tty_context.window_offset_x = pane_x;
    tty_context.offset_x = tty_context.window_offset_x;
    tty_context.window_offset_y = pane_y;
    tty_context.offset_y = tty_context.window_offset_y;
    if status_at_line(client) == 0 {
        tty_context.offset_y += status_line_size(client) as i32;
    }
    1
}

/// Whether the writer's pane is off its window or under a floating pane,
/// worked out once per writer.
unsafe fn screen_write_pane_is_obscured(writer: &mut ScreenWriter<'_>) -> bool {
    let pane_pointer = writer.pane();
    if pane_pointer.is_null() {
        return false;
    }
    if writer
        .flags
        .contains(WriterFlags::CHECKED_IF_OBSCURED)
    {
        return writer
            .flags
            .contains(WriterFlags::OBSCURED);
    }
    writer.flags |= WriterFlags::CHECKED_IF_OBSCURED;
    let pane = &*pane_pointer;
    let window = &*pane.window();

    // Compare signed edges before clipping: a pane starting before the window is obscured.
    let off_window = pane.xoff < 0
        || pane.yoff < 0
        || pane.xoff + pane.sx as i32 > window.sx as i32
        || pane.yoff + pane.sy as i32 > window.sy as i32;
    if off_window {
        writer.flags |= WriterFlags::OBSCURED;
        return true;
    }

    // Walk up the z-order: every pane before this one is drawn above it.
    let mut above_pointer = pane_pointer;
    loop {
        above_pointer = window_pane_zprevious(ptr::from_ref(window).cast_mut(), above_pointer);
        if above_pointer.is_null() {
            return false;
        }
        let above = &*above_pointer;
        let pane_bottom = pane.yoff + pane.sy as i32;
        let above_bottom = above.yoff + above.sy as i32;
        let rows_overlap = (above.yoff >= pane.yoff && above.yoff <= pane_bottom)
            || (above_bottom >= pane.yoff && above_bottom <= pane_bottom);
        let pane_right = pane.xoff + pane.sx as i32;
        let above_right = above.xoff + above.sx as i32;
        let columns_overlap = (above.xoff >= pane.xoff && above.xoff <= pane_right)
            || (above_right >= pane.xoff && above_right <= pane_right);
        if window_pane_is_floating(above_pointer) != 0 && rows_overlap && columns_overlap {
            writer.flags |= WriterFlags::OBSCURED;
            return true;
        }
    }
}

/// Whether lines `y..y + count` should be drawn now. Under synchronized
/// output they are not: a pane marks them dirty to draw when it ends.
unsafe fn screen_write_should_draw_lines(writer: &mut ScreenWriter<'_>, mut y: u32, mut count: u32) -> bool {
    let pane_pointer = writer.pane();
    let screen = &*writer.screen;
    let grid = screen.grid();
    let rows = grid.height;
    if !pane_pointer.is_null()
        && (&*pane_pointer)
            .flags
            .intersects(PaneFlags::REDRAW | PaneFlags::DROP)
    {
        return false;
    }
    if !screen
        .mode
        .contains(ScreenMode::SYNC)
    {
        return true;
    }
    if pane_pointer.is_null() || y >= rows || count == 0 {
        return false;
    }

    // `y < rows` was checked above, so the remainder cannot wrap.
    if count > rows - y {
        count = rows - y;
    }
    let pane = &mut *pane_pointer;
    let dirty = &mut pane.sync_dirty;
    if dirty.len() != rows as usize {
        // The screen was resized: everything has to be drawn again.
        if !dirty.is_empty() {
            y = 0;
            count = rows;
        }
        *dirty = vec![false; rows as usize];
    }
    for line in y..y + count {
        dirty[line as usize] = true;
    }
    false
}

unsafe fn screen_write_should_draw_line(writer: &mut ScreenWriter<'_>, y: u32) -> bool {
    screen_write_should_draw_lines(writer, y, 1)
}

/// Fills in `tty_context` for a command sent from the writer's current
/// state, starting synchronized output on the first command. `is_sync` asks
/// for the command to be synchronized even on the active pane;
/// `check_obscured` marks it when the pane is partly covered.
impl ScreenWriter<'_> {
    unsafe fn init_tty_context(
        &mut self,
        tty_context: &mut TtyCommandContext,
        is_sync: bool,
        check_obscured: bool,
    ) {
        let writer = self;
        let tty_context = ptr::from_mut(tty_context);
        let screen_pointer = writer.screen_pointer();
        let screen = &mut *screen_pointer;
        let pane = writer.pane();
        let grid = screen.grid();
        *tty_context = empty_tty_context();
        (*tty_context).width = grid.width;
        (*tty_context).height = grid.height;
        (*tty_context).cursor_x = screen.cursor_x;
        (*tty_context).cursor_y = screen.cursor_y;
        (*tty_context).scroll_lower = screen.scroll_lower;
        (*tty_context).scroll_upper = screen.scroll_upper;
        if check_obscured && screen_write_pane_is_obscured(writer) {
            (*tty_context).flags |= TtyContextFlags::PANE_OBSCURED;
        }
        (*tty_context).defaults = grid_default_cell;
        (*tty_context)
            .style
            .set_hyperlinks(
                screen
                    .hyperlinks
                    .as_ref(),
            );

        if let Some(init_tty_context) = writer
            .state
            .init_tty_context
        {
            init_tty_context(
                writer
                    .state
                    .target
                    .clone(),
                tty_context,
            );
            if let Some(palette) = (*tty_context)
                .style
                .palette()
            {
                if (*tty_context)
                    .defaults
                    .foreground
                    == Colour::Default
                {
                    (*tty_context)
                        .defaults
                        .foreground = palette.foreground;
                }
                if (*tty_context)
                    .defaults
                    .background
                    == Colour::Default
                {
                    (*tty_context)
                        .defaults
                        .background = palette.background;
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
                    .set_palette(&(*pane).palette);
                (*tty_context).set_client = Some(screen_write_set_client_cb);
                (*tty_context).target = TtyCommandTarget::Pane {
                    core: writer
                        .state
                        .model
                        .expect("pane writer has no model owner"),
                    pane: writer
                        .state
                        .pane
                        .expect("pane writer has no pane key"),
                };
            }
        }

        if writer
            .state
            .flags
            .contains(WriterFlags::SYNC)
        {
            return;
        }
        if !pane.is_null() {
            let pane_ref = &*pane;
            let window = &*pane_ref.window();
            if pane != window.active() || pane_ref.screen() != ptr::from_ref(&pane_ref.base).cast_mut() {
                (*tty_context).flags |= TtyContextFlags::SYNC;
            } else if is_sync {
                (*tty_context).flags |= TtyContextFlags::SYNC;
            }
        } else {
            (*tty_context).flags |= TtyContextFlags::OVERLAY_SYNC;
            if is_sync {
                (*tty_context).flags |= TtyContextFlags::SYNC;
            }
        }
        writer.dispatch(tty_cmd_syncstart, &mut *tty_context);
        writer
            .state
            .flags |= WriterFlags::SYNC;
    }

    /// Captures the rows a tty command may redraw, then sends it after the screen
    /// reborrow used for that snapshot has ended.
    fn dispatch(&mut self, command: TtyCommand, tty_context: &mut TtyCommandContext) {
        if tty_context
            .set_client
            .is_none()
        {
            return;
        }
        tty_context
            .prepare_dispatch(command, &*self.screen)
            .send();
    }
}
/// What the writers collected for line `y` of `screen`.
fn write_line(screen: &mut Screen, y: u32) -> &mut WriteLine {
    &mut screen.write_list[y as usize]
}

/// Gives `s` one empty [`WriteLine`] per visible line, dropping whatever was
/// collected before.
pub(crate) fn screen_write_make_list(screen: &mut Screen) {
    let lines = screen
        .grid()
        .height as usize;
    screen.write_list = std::iter::repeat_with(WriteLine::default)
        .take(lines)
        .collect();
}

/// Resets the screen's modes, tabs and scroll region and clears it.

/// Where a pane sits in its window, or the origin for a writer with no pane.


/// Starts synchronized output on a pane, ending it by itself after a second.
pub unsafe fn screen_write_start_sync(pane: *mut Pane) {
    if pane.is_null() {
        return;
    }
    (*pane)
        .base
        .mode
        .insert(ScreenMode::SYNC);
    let model = (*pane).model();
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
pub unsafe fn screen_write_stop_sync(pane: *mut Pane) {
    if pane.is_null()
        || !(*pane)
            .base
            .mode
            .contains(ScreenMode::SYNC)
    {
        return;
    }
    let model = (*pane).model();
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
pub unsafe fn screen_write_end_sync(writer: &mut ScreenWriter<'_>) {
    let pane = writer.pane();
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
impl ScreenWriter<'_> {
    unsafe fn redraw_line(&mut self, tty_context: &mut TtyCommandContext, y: u32) {
        let pane = self.pane();
        let columns = self
            .screen
            .grid()
            .width;
        let pane_x = (*pane).xoff;
        let window_y = (*pane).yoff + y as i32;
        let ranges = uncovered_ranges(pane, pane_x, window_y, columns);
        for range in ranges
            .iter()
            .filter(|range| range.nx != 0)
        {
            let relative_x = range.px as i32 - pane_x;
            if !(0..columns as i32).contains(&relative_x) {
                continue;
            }
            let x = relative_x as u32;
            let count = range
                .nx
                .min(columns - x);
            tty_context.argument = TtyCommandArgument::Count(count);
            if count == 0 {
                continue;
            }
            tty_context.cursor_x = x;
            tty_context.cursor_y = y;
            if count != 1 {
                self.dispatch(tty_cmd_redrawline, tty_context);
                continue;
            }
            let cell = self
                .screen
                .grid()
                .view_cell(x, y);
            if !cell_is_single(&cell) {
                self.dispatch(tty_cmd_redrawline, tty_context);
                continue;
            }
            tty_context.cell = Some(
                if cell
                    .flags
                    .contains(CellFlags::SELECTED)
                {
                    let mut selected = Cell::default();
                    self.screen
                        .select_cell(&mut selected, &cell);
                    selected
                } else {
                    cell
                },
            );
            self.dispatch(tty_cmd_cell, tty_context);
        }
    }

    unsafe fn redraw_pane(&mut self, tty_context: &mut TtyCommandContext) {
        let rows = self
            .screen
            .grid()
            .height;
        for y in 0..rows {
            self.redraw_line(tty_context, y);
        }
    }

    /// Sends `command` unless covered pane cells have to be redrawn instead.
    unsafe fn dispatch_or_redraw(
        &mut self,
        tty_context: &mut TtyCommandContext,
        command: TtyCommand,
        redraw: Redraw,
    ) {
        if !tty_context
            .flags
            .contains(TtyContextFlags::PANE_OBSCURED)
            || self
                .pane()
                .is_null()
        {
            self.dispatch(command, tty_context);
            return;
        }
        match redraw {
            Redraw::Line(y) => self.redraw_line(tty_context, y),
            Redraw::Pane => self.redraw_pane(tty_context),
        }
    }
}
/// Draws the lines synchronized output held back on a pane.
unsafe fn screen_write_flush_dirty(pane: *mut Pane) {
    if (*pane)
        .sync_dirty
        .is_empty()
    {
        return;
    }

    let mut writer = ScreenWriter::start_pane(pane, &mut (*pane).base);
    let mut tty_context = empty_tty_context();
    writer.init_tty_context(&mut tty_context, true, true);
    let mut lines: u32 = 0;
    let grid = writer
        .screen
        .grid();
    for y in 0..grid.height {
        if (&(*pane).sync_dirty)[y as usize] {
            writer.redraw_line(&mut tty_context, y);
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
pub unsafe fn screen_write_clear_dirty(pane: *mut Pane) {
    if !pane.is_null() {
        (*pane).sync_dirty = Vec::new();
    }
}
/// What to draw afresh when a command cannot be applied in place.
enum Redraw {
    Line(u32),
    Pane,
}

/// Fills the screen with `E`s (DECALN) and resets the scroll region.
pub unsafe fn screen_write_alignmenttest(writer: &mut ScreenWriter<'_>) {
    let screen = writer.screen_pointer();
    let (columns, rows) = {
        let grid = (&*screen).grid();
        (grid.width, grid.height)
    };
    let mut cell = grid_default_cell;
    cell.character = Utf8Char::from_byte(b'E');
    for y in 0..rows {
        for x in 0..columns {
            (&mut *screen)
                .grid_mut()
                .view_set_cell(x, y, &cell);
        }
    }

    screen_write_set_cursor(writer, Some(0), Some(0));
    (*screen).scroll_upper = 0;
    (*screen).scroll_lower = rows
        .checked_sub(1)
        .unwrap_or(u32::MAX);
    screen_write_collect_clear(
        writer,
        0,
        rows.checked_sub(1)
            .unwrap_or(u32::MAX),
    );

    let mut tty_context = empty_tty_context();
    writer.init_tty_context(&mut tty_context, true, true);
    if !screen_write_should_draw_lines(writer, 0, rows) {
        return;
    }
    writer.dispatch_or_redraw(&mut tty_context, tty_cmd_alignmenttest, Redraw::Pane);
}
/// Clears the cursor line (EL 2), keeping its shell-integration marks.
pub unsafe fn screen_write_clearline(writer: &mut ScreenWriter<'_>, bg: Colour) {
    let screen = writer.screen_pointer();
    let cursor_y = (*screen).cursor_y;
    let (columns, line_index) = {
        let grid = (&*screen).grid();
        (grid.width, grid.history_size + cursor_y)
    };
    let line = (&*screen)
        .grid()
        .line(line_index);
    if line.stored_cell_count() == 0 && bg.is_default_or_terminal() {
        return;
    }

    // Clearing resets the line, so the marks are carried over by hand.
    let marks = line
        .flags
        .intersection(LineFlags::OSC133);
    let osc133 = line.marks;
    (&mut *screen)
        .grid_mut()
        .view_clear(0, cursor_y, columns, 1, bg);
    let line = (&mut *screen)
        .grid_mut()
        .line_mut(line_index);
    line.flags
        .insert(marks);
    line.marks = osc133;

    screen_write_collect_clear(writer, cursor_y, 1);
    let pending = &mut writer
        .state
        .pending_item;
    pending.x = 0;
    pending.used = columns;
    pending.kind = CollectKind::Clear {
        background: bg,
    };
    // The line was just emptied, so the clear needs no trimming.
    let item = mem::take(pending);
    write_line(&mut *screen, cursor_y)
        .items
        .push(item);
}

/// Clears from the cursor to the end of its line (EL 0).
pub unsafe fn screen_write_clearendofline(writer: &mut ScreenWriter<'_>, bg: Colour) {
    let screen = writer.screen_pointer();
    let (columns, history_size) = {
        let grid = (&*screen).grid();
        (grid.width, grid.history_size)
    };
    let cursor_x = (*screen).cursor_x;
    if cursor_x == 0 {
        screen_write_clearline(writer, bg);
        return;
    }
    let stored = (&*screen)
        .grid()
        .line(history_size + (*screen).cursor_y)
        .stored_cell_count();
    if cursor_x >= columns || cursor_x >= stored && bg.is_default_or_terminal() {
        return;
    }

    let width = columns - cursor_x;
    (*screen)
        .grid_mut()
        .view_clear(cursor_x, (*screen).cursor_y, width, 1, bg);
    screen_write_collect_insert_clear(writer, cursor_x, width, bg);
}

/// Clears from the start of the cursor line to the cursor (EL 1).
pub unsafe fn screen_write_clearstartofline(writer: &mut ScreenWriter<'_>, bg: Colour) {
    let screen = writer.screen_pointer();
    let grid = (*screen).grid();
    let columns = grid.width;
    let cursor_x = (*screen).cursor_x;
    if columns == 0 || cursor_x >= columns - 1 {
        screen_write_clearline(writer, bg);
        return;
    }

    // The guard above left cx strictly before the last column, so cx + 1 fits.
    let width = cursor_x + 1;
    (*screen)
        .grid_mut()
        .view_clear(0, (*screen).cursor_y, width, 1, bg);
    screen_write_collect_insert_clear(writer, 0, width, bg);
}
/// Whether a clear from the top left should push the screen into history
/// rather than just blank it (the pane's `scroll-on-clear`).
unsafe fn scrolls_on_clear(writer: &mut ScreenWriter<'_>) -> bool {
    let writer = &*writer;
    let screen = &*writer.screen;
    let grid = screen.grid();
    let Some(pane) = writer.pane else {
        return false;
    };
    if !grid
        .flags
        .contains(GridFlags::HISTORY)
    {
        return false;
    }
    let model = writer
        .model
        .expect("pane writer has no model owner");
    option_number(model.state(), OptionOwner::Pane(pane), b"scroll-on-clear") != 0
}

/// Collects clears for the parts of the `width` columns at `x`,`y` that
/// other panes leave visible: the terminals of a partly covered pane cannot
/// be told to clear a whole area.
unsafe fn screen_write_collect_visible_clears(
    writer: &mut ScreenWriter<'_>,
    x: u32,
    y: u32,
    width: u32,
    bg: Colour,
) {
    let (pane_x, pane_y) = pane_offset(
        writer
            .pane()
            .as_ref(),
    );
    let ranges = uncovered_ranges(
        writer.pane(),
        (i64::from(pane_x) + i64::from(x)) as i32,
        (i64::from(pane_y) + i64::from(y)) as i32,
        width,
    );
    for range in ranges
        .iter()
        .filter(|range| range.nx != 0)
    {
        let relative_x = i64::from(range.px) - i64::from(pane_x);
        let Ok(relative_x) = u32::try_from(relative_x) else {
            continue;
        };
        screen_write_collect_insert_clear(writer, relative_x, range.nx, bg);
    }
}

/// Clears the visible parts of whole lines `rows` one at a time, for a
/// partly covered pane.
unsafe fn screen_write_collect_visible_line_clears(writer: &mut ScreenWriter<'_>, rows: Range<u32>, bg: Colour) {
    let writer_ref = &*writer;
    let screen = &*writer_ref.screen;
    let grid = screen.grid();
    let columns = grid.width;
    for y in rows {
        screen_write_set_cursor(writer, Some(0), Some(y));
        screen_write_collect_visible_clears(writer, 0, y, columns, bg);
    }
}

/// Clears from the cursor to the end of the screen (ED 0).
pub unsafe fn screen_write_clearendofscreen(writer: &mut ScreenWriter<'_>, bg: Colour) {
    let screen = writer.screen_pointer();
    let (columns, rows) = {
        let grid = (&*screen).grid();
        (grid.width, grid.height)
    };
    if rows == 0 {
        return;
    }
    let (cursor_x, cursor_y) = ((*screen).cursor_x, (*screen).cursor_y);
    let mut tty_context = empty_tty_context();
    writer.init_tty_context(&mut tty_context, true, true);
    tty_context.background = bg;

    let below = cursor_y + 1;
    let remaining = rows.saturating_sub(below);
    if cursor_x == 0 && cursor_y == 0 && scrolls_on_clear(writer) {
        (&mut *screen)
            .grid_mut()
            .view_clear_history(bg);
    } else {
        if cursor_x < columns {
            (&mut *screen)
                .grid_mut()
                .view_clear(cursor_x, cursor_y, columns - cursor_x, 1, bg);
        }
        (&mut *screen)
            .grid_mut()
            .view_clear(0, below, columns, remaining, bg);
    }
    screen_write_collect_clear(writer, below, remaining);
    screen_write_collect_flush(writer, false, "screen_write_clearendofscreen");
    if !screen_write_should_draw_lines(writer, cursor_y, rows - cursor_y) {
        return;
    }
    if !tty_context
        .flags
        .contains(TtyContextFlags::PANE_OBSCURED)
    {
        writer.dispatch(tty_cmd_clearendofscreen, &mut tty_context);
        return;
    }

    if cursor_x < columns {
        screen_write_collect_visible_clears(writer, cursor_x, cursor_y, columns - cursor_x, bg);
    }
    screen_write_collect_visible_line_clears(writer, below..rows, bg);
    screen_write_set_cursor(writer, Some(cursor_x), Some(cursor_y));
}
/// Clears from the start of the screen to the cursor (ED 1).
pub unsafe fn screen_write_clearstartofscreen(writer: &mut ScreenWriter<'_>, bg: Colour) {
    let screen = writer.screen_pointer();
    let (columns, rows) = {
        let grid = (&*screen).grid();
        (grid.width, grid.height)
    };
    if rows == 0 {
        return;
    }
    let (cursor_x, cursor_y) = ((*screen).cursor_x, (*screen).cursor_y);
    let mut tty_context = empty_tty_context();
    writer.init_tty_context(&mut tty_context, true, true);
    tty_context.background = bg;

    if cursor_y > 0 {
        (&mut *screen)
            .grid_mut()
            .view_clear(0, 0, columns, cursor_y, bg);
    }
    let cursor_line_width = if cursor_x >= columns { columns } else { cursor_x + 1 };
    (&mut *screen)
        .grid_mut()
        .view_clear(0, cursor_y, cursor_line_width, 1, bg);
    screen_write_collect_clear(writer, 0, cursor_y);
    screen_write_collect_flush(writer, false, "screen_write_clearstartofscreen");
    if !screen_write_should_draw_lines(writer, 0, cursor_y + 1) {
        return;
    }
    if !tty_context
        .flags
        .contains(TtyContextFlags::PANE_OBSCURED)
    {
        writer.dispatch(tty_cmd_clearstartofscreen, &mut tty_context);
        return;
    }

    // tmux bounds these steps by the live cursor, which each step moves: the
    // loop stops after the top line, and the cursor line is measured after
    // moving to its start, so only its first column is cleared.
    let mut y = 0;
    while y < (*screen).cursor_y {
        screen_write_set_cursor(writer, Some(0), Some(y));
        screen_write_collect_visible_clears(writer, 0, y, columns, bg);
        y += 1;
    }
    screen_write_set_cursor(writer, Some(0), Some((*screen).cursor_y));
    screen_write_collect_visible_clears(writer, 0, cursor_y, (*screen).cursor_x + 1, bg);
    screen_write_set_cursor(writer, Some(cursor_x), Some(cursor_y));
}
/// Clears the whole screen (ED 2), into history with `scroll-on-clear`.
pub unsafe fn screen_write_clearscreen(writer: &mut ScreenWriter<'_>, bg: Colour) {
    let screen = writer.screen_pointer();
    let (columns, rows) = {
        let grid = (&*screen).grid();
        (grid.width, grid.height)
    };
    let mut tty_context = empty_tty_context();
    writer.init_tty_context(&mut tty_context, true, true);
    tty_context.background = bg;

    if scrolls_on_clear(writer) {
        (&mut *screen)
            .grid_mut()
            .view_clear_history(bg);
    } else {
        (&mut *screen)
            .grid_mut()
            .view_clear(0, 0, columns, rows, bg);
    }
    screen_write_collect_clear(writer, 0, rows);
    if !screen_write_should_draw_lines(writer, 0, rows) {
        return;
    }
    if !tty_context
        .flags
        .contains(TtyContextFlags::PANE_OBSCURED)
    {
        writer.dispatch(tty_cmd_clearscreen, &mut tty_context);
        return;
    }

    let (cursor_x, cursor_y) = ((*screen).cursor_x, (*screen).cursor_y);
    screen_write_collect_visible_line_clears(writer, 0..rows, bg);
    screen_write_set_cursor(writer, Some(cursor_x), Some(cursor_y));
}

/// Drops the screen's history.
pub unsafe fn screen_write_clearhistory(writer: &mut ScreenWriter<'_>) {
    writer
        .screen
        .grid_mut()
        .clear_history();
}

/// Has the terminals redraw the whole screen, after sending what was
/// collected.
pub unsafe fn screen_write_fullredraw(writer: &mut ScreenWriter<'_>) {
    screen_write_collect_flush(writer, false, "screen_write_fullredraw");
    screen_write_request_redraw(writer);
}
/// Makes room on line `y` for a new item covering `x..x + used`: runs it
/// covers go, runs it partly covers are cut back, and a run it falls inside
/// is split in two. Returns the index the new item takes to keep the line in
/// column order, or `None` for the end. `wrapped` is set when a removed run
/// started the line as a wrapped continuation.
unsafe fn screen_write_collect_trim(
    writer: &mut ScreenWriter<'_>,
    y: u32,
    x: u32,
    used: u32,
    wrapped: &mut bool,
) -> Option<usize> {
    let items = &mut write_line(&mut *writer.screen, y).items;
    let start = x;
    let end = x + used - 1;
    let mut index = 0;
    while index < items.len() {
        let item: *mut CollectItem = &mut items[index];
        let item_start = (*item).x;
        let item_end = (*item).x + (*item).used - 1;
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
                (*item).x + (*item).used + 1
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
            (*item).x = end + 1;
            (*item).used = item_end - end;
            log_now(item);
            return Some(index);
        } else {
            log_overlap("under");
            // The part after the new item keeps the run's look but not its
            // wrap, which belongs to the run's first column.
            let tail = CollectItem {
                x: end + 1,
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
                head.x + head.used - 1,
                head,
                tail.x,
                tail.x + tail.used - 1,
                tail
            );
            return Some(index + 1);
        }
    }
    None
}

/// Drops what was collected on lines `y..y + count`.
unsafe fn screen_write_collect_clear(writer: &mut ScreenWriter<'_>, y: u32, count: u32) {
    let screen = &mut *writer.screen;
    let lines = &mut screen.write_list;
    for line in &mut lines[y as usize..(y + count) as usize] {
        line.items
            .clear();
    }
}

/// Scrolls the collected lines of the region up one with the grid, the new
/// bottom line collecting a clear.
unsafe fn screen_write_collect_scroll(writer: &mut ScreenWriter<'_>, bg: Colour) {
    let screen = writer.screen_pointer();
    let grid = (*screen).grid();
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
            used: grid.width,
            kind: CollectKind::Clear {
                background: bg,
            },
            ..CollectItem::default()
        });
}

/// Sends the scrolls collected so far as one scroll of the region. Returns
/// false when the pane is instead redrawn (it is covered, or its scrollbar
/// overlays it), which makes what was collected moot.
unsafe fn screen_write_collect_flush_scrolled(writer: &mut ScreenWriter<'_>) -> bool {
    let pane = writer.pane();
    let screen = writer.screen_pointer();
    let mut tty_context = empty_tty_context();
    writer.init_tty_context(&mut tty_context, true, true);
    if tty_context
        .flags
        .contains(TtyContextFlags::PANE_OBSCURED)
        && !pane.is_null()
    {
        writer.redraw_pane(&mut tty_context);
        return false;
    }
    if !pane.is_null() && window_pane_scrollbar_overlay_visible(pane) != 0 {
        (*pane)
            .flags
            .insert(PaneFlags::REDRAW);
        return false;
    }

    crate::log_debug!(
        "screen_write_collect_flush_scrolled: scrolled {} (region {}-{})",
        (*writer)
            .state
            .scrolled,
        (*screen).scroll_upper,
        (*screen).scroll_lower
    );
    writer
        .state
        .scrolled = writer
        .state
        .scrolled
        .min(region_rows(&*screen));
    // A pane running off the bottom of its window scrolls only what shows.
    if !pane.is_null() {
        let pane_ref = &*pane;
        let window = &*pane_ref.window();
        let pane_bottom = i64::from(pane_ref.yoff) + i64::from(pane_ref.sy);
        let window_rows = window.sy;
        if pane_bottom > i64::from(window_rows) {
            let hidden_rows = u32::try_from(pane_bottom - i64::from(window_rows)).expect("bounded pane height");
            tty_context.scroll_lower = tty_context
                .scroll_lower
                .saturating_sub(hidden_rows);
        }
    }
    tty_context.argument = TtyCommandArgument::Count(
        writer
            .state
            .scrolled,
    );
    tty_context.background = writer
        .state
        .background;
    writer.dispatch(tty_cmd_scrollup, &mut tty_context);
    if !pane.is_null() {
        window_pane_scrollbar_redraw(pane);
    }
    true
}
/// Sends what was collected on line `y` to the terminals, clipped to the
/// parts other panes leave visible, and returns how many pieces were sent.
unsafe fn screen_write_collect_flush_line(writer: &mut ScreenWriter<'_>, y: u32) -> u32 {
    let pane = writer.pane();
    let screen = writer.screen_pointer();
    let (window_columns, window_rows, pane_x, pane_y) = if pane.is_null() {
        let grid = (*screen).grid();
        (grid.width, grid.height, 0, 0)
    } else {
        let pane = &*pane;
        let window = &*pane.window();
        (window.sx, window.sy, pane.xoff, pane.yoff)
    };
    let window_y = pane_y + y as i32;
    if !(0..window_rows as i32).contains(&window_y) {
        return 0;
    }
    let ranges = uncovered_ranges(pane, 0, window_y, window_columns);

    let mut tty_context = empty_tty_context();
    let mut sent: u32 = 0;
    // The column of the last item sent; items must come in column order.
    let mut last = u32::MAX;
    // Items that reach no visible range stay collected; the rest are sent
    // and dropped.
    let mut index = 0;
    while index
        < write_line(&mut *screen, y)
            .items
            .len()
    {
        let item = write_line(&mut *screen, y).items[index];
        crate::log_debug!("collect list: x={} (last {}), y={}, used={}", item.x, last, y, item.used);
        if last != u32::MAX && item.x <= last {
            crate::fatalx!("collect list bad order: {} <= {}", item.x, last);
        }

        let mut written = false;
        let item_start = item.x as i32;
        let item_end = (item.x + item.used) as i32;
        for range in ranges
            .iter()
            .filter(|range| range.nx != 0)
        {
            // Ranges are in window columns, items in pane columns.
            let range_start = range.px as i32;
            let range_end = (range.px + range.nx) as i32;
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
            let width = (write_end - write_start) as u32;

            // C uses -1 to keep this axis; other negative offsets are converted to unsigned for clamping.
            let column = if write_start == -1 {
                None
            } else {
                Some(write_start as u32)
            };
            screen_write_set_cursor(writer, column, Some(y));
            match item.kind {
                CollectKind::Clear {
                    background,
                } => {
                    writer.init_tty_context(&mut tty_context, true, false);
                    tty_context.background = background;
                    tty_context.argument = TtyCommandArgument::Count(width);
                    writer.dispatch(tty_cmd_clearcharacter, &mut tty_context);
                }
                CollectKind::Text => {
                    let data = {
                        let line = write_line(&mut *screen, y);
                        line.data[write_start as usize..write_end as usize].to_vec()
                    };
                    writer.init_tty_context(&mut tty_context, false, false);
                    tty_context.cell = Some(item.cell);
                    if item.wrapped {
                        tty_context.flags |= TtyContextFlags::WRAPPED;
                    }
                    tty_context.argument = TtyCommandArgument::Bytes(data);
                    writer.dispatch(tty_cmd_cells, &mut tty_context);
                }
            }
            sent += 1;
            written = true;
        }
        if written {
            last = item.x;
            write_line(&mut *screen, y)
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
unsafe fn screen_write_collect_flush(writer: &mut ScreenWriter<'_>, scroll_only: bool, from: &str) {
    let screen = writer.screen_pointer();
    let pane = writer.pane();
    let grid = (*screen).grid();
    let rows = grid.height;

    let pane_redrawn = !pane.is_null()
        && (*pane)
            .flags
            .intersects(PaneFlags::REDRAW | PaneFlags::DROP);
    if !pane_redrawn {
        if (*screen)
            .mode
            .contains(ScreenMode::SYNC)
        {
            // Synchronized output: mark what changed to draw it from the
            // grid when it ends.
            if writer
                .state
                .scrolled
                != 0
            {
                screen_write_should_draw_lines(writer, (*screen).scroll_upper, region_rows(&*screen));
            }
            for y in 0..rows {
                if !write_line(&mut *screen, y)
                    .items
                    .is_empty()
                {
                    screen_write_should_draw_line(writer, y);
                }
            }
        } else if writer
            .state
            .scrolled
            == 0
            || screen_write_collect_flush_scrolled(writer)
        {
            writer
                .state
                .scrolled = 0;
            writer
                .state
                .background = Colour::Default;
            if scroll_only {
                return;
            }

            let (cursor_x, cursor_y) = ((*screen).cursor_x, (*screen).cursor_y);
            let mut sent: u32 = 0;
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
    writer
        .state
        .scrolled = 0;
    writer
        .state
        .background = Colour::Default;
}
/// Moves the pending item onto the cursor line in column order, trimming what
/// it overlaps, and starts a fresh pending item. Returns the item as inserted.
unsafe fn screen_write_collect_insert(writer: &mut ScreenWriter<'_>) -> CollectItem {
    let screen = writer.screen_pointer();
    let mut item = mem::take(
        &mut writer
            .state
            .pending_item,
    );
    let before = screen_write_collect_trim(writer, (*screen).cursor_y, item.x, item.used, &mut item.wrapped);
    let items = &mut write_line(&mut *screen, (*screen).cursor_y).items;
    match before {
        Some(index) => items.insert(index, item),
        None => items.push(item),
    }
    item
}
/// Collects a clear of `width` columns from `x` on the cursor line.
unsafe fn screen_write_collect_insert_clear(writer: &mut ScreenWriter<'_>, x: u32, width: u32, bg: Colour) {
    if width == 0 {
        return;
    }
    let pending = &mut writer
        .state
        .pending_item;
    pending.x = x;
    pending.used = width;
    pending.kind = CollectKind::Clear {
        background: bg,
    };
    screen_write_collect_insert(writer);
}
/// Blanks one cell, keeping its background.
fn screen_write_clear_cell(grid: &mut Grid, x: u32, y: u32) {
    let mut cell = grid_default_cell;
    cell.background = grid
        .view_cell(x, y)
        .background;
    grid.view_set_cell(x, y, &cell);
}
/// Collects clears for `width` cells from `x` on the cursor line, one per
/// run of cells sharing a background.
unsafe fn screen_write_insert_clears(writer: &mut ScreenWriter<'_>, x: u32, width: u32) {
    let screen = writer.screen_pointer();
    let mut cell = Cell::default();
    let mut start = x;
    let mut background = Colour::Default;
    let end = x + width;
    for column in x..end {
        cell = ((*screen).grid()).view_cell(column, (*screen).cursor_y);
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
pub unsafe fn screen_write_collect_end(writer: &mut ScreenWriter<'_>) {
    let screen = writer.screen_pointer();
    if writer
        .state
        .pending_item
        .used
        == 0
    {
        return;
    }
    writer
        .state
        .pending_item
        .x = (*screen).cursor_x;
    let item = screen_write_collect_insert(writer);
    let (cursor_x, cursor_y) = ((*screen).cursor_x, (*screen).cursor_y);

    // Step 1: blank the rest of a wide character the run starts inside.
    let (blanked_start, blanked_width) = {
        let (grid, line) = (&mut *screen).grid_and_write_line_mut(cursor_y);
        let text = &line.data[item.x as usize..][..item.used as usize];
        crate::log_debug!(
            "screen_write_collect_end: {} {} (at {},{})",
            item.used,
            LogBytes(text),
            cursor_x,
            cursor_y
        );
        let mut cell = Cell::default();
        let (mut blanked_start, mut blanked_width) = (0, 0);
        if cursor_x != 0 {
            let mut x = cursor_x;
            while x > 0 {
                cell = grid.view_cell(x, cursor_y);
                if !cell
                    .flags
                    .contains(CellFlags::PADDING)
                {
                    break;
                }
                screen_write_clear_cell(grid, x, cursor_y);
                crate::log_debug!(
                    "screen_write_collect_end: padding erased (before) at {} (cx {})",
                    x,
                    cursor_x
                );
                x -= 1;
            }
            if x != cursor_x {
                if x == 0 {
                    cell = grid.view_cell(0, cursor_y);
                }
                if cell
                    .character
                    .width()
                    > 1
                    || cell
                        .flags
                        .contains(CellFlags::PADDING)
                {
                    screen_write_clear_cell(grid, x, cursor_y);
                    crate::log_debug!(
                        "screen_write_collect_end: padding erased (before) at {} (cx {})",
                        x,
                        cursor_x
                    );
                }
                blanked_start = x;
                blanked_width = cursor_x - x;
            }
        }

        // Step 2: put the run in the grid.
        grid.view_set_cells(cursor_x, cursor_y, &item.cell, text);
        (blanked_start, blanked_width)
    };
    if blanked_width != 0 {
        screen_write_insert_clears(writer, blanked_start, blanked_width);
    }
    let end = cursor_x + item.used;
    screen_write_set_cursor(writer, Some(end), None);

    // Step 3: blank the rest of a wide character the run ends inside.
    let cursor_x = (*screen).cursor_x;
    let x = {
        let grid = (&mut *screen).grid_mut();
        let mut x = cursor_x;
        while x < grid.width {
            let cell = grid.view_cell(x, cursor_y);
            if !cell
                .flags
                .contains(CellFlags::PADDING)
            {
                break;
            }
            screen_write_clear_cell(grid, x, cursor_y);
            crate::log_debug!("screen_write_collect_end: padding erased (after) at {} (cx {})", x, cursor_x);
            x += 1;
        }
        x
    };
    if x != cursor_x {
        screen_write_insert_clears(writer, cursor_x, x - cursor_x);
    }
}
/// Writes `cell` at the cursor, collecting it into the current text run
/// when it is plain text that the terminals can be sent as part of one.
pub unsafe fn screen_write_collect_add(writer: &mut ScreenWriter<'_>, cell: *const Cell) {
    let screen = writer.screen_pointer();
    let grid = (*screen).grid();
    let columns = grid.width;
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

    let Some(last_column) = columns.checked_sub(1) else {
        screen_write_cell(writer, cell);
        return;
    };
    if (*screen).cursor_x > last_column
        || writer
            .state
            .pending_item
            .used
            > last_column.saturating_sub((*screen).cursor_x)
    {
        screen_write_collect_end(writer);
    }
    if (*screen).cursor_x > last_column {
        crate::log_debug!("screen_write_collect_add: wrapped at {},{}", (*screen).cursor_x, (*screen).cursor_y);
        writer
            .state
            .pending_item
            .wrapped = true;
        screen_write_linefeed(writer, 1, Colour::Default);
        screen_write_set_cursor(writer, Some(0), None);
    }

    let pending = &mut writer
        .state
        .pending_item;
    if pending.used == 0 {
        pending.cell = *cell;
    }
    let line = write_line(&mut *screen, (*screen).cursor_y);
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
pub unsafe fn screen_write_cell(writer: &mut ScreenWriter<'_>, cell: *const Cell) {
    let screen = writer.screen_pointer();
    let pane = writer.pane();
    let (columns, rows) = {
        let grid = (&*screen).grid();
        (grid.width, grid.height)
    };
    let width = u32::from(
        (*cell)
            .character
            .width(),
    );
    if (*cell)
        .flags
        .contains(CellFlags::PADDING)
        || screen_write_combine(writer, &*cell)
    {
        return;
    }

    // Step 1: make room, wrapping to the next line if the character does
    // not fit on this one.
    screen_write_collect_flush(writer, true, "screen_write_cell");
    if columns == 0 || rows == 0 {
        return;
    }
    if !(*screen)
        .mode
        .contains(ScreenMode::WRAP)
        && width > 1
        && (width > columns || (*screen).cursor_x != columns && (*screen).cursor_x > columns - width)
    {
        return;
    }
    let mut skip = true;
    if (*screen)
        .mode
        .contains(ScreenMode::INSERT)
    {
        (&mut *screen)
            .grid_mut()
            .view_insert_cells((*screen).cursor_x, (*screen).cursor_y, width, Colour::Default);
        skip = false;
    }
    if (*screen)
        .mode
        .contains(ScreenMode::WRAP)
        && width <= columns
        && (*screen).cursor_x > columns - width
    {
        crate::log_debug!("screen_write_cell: wrapped at {},{}", (*screen).cursor_x, (*screen).cursor_y);
        screen_write_linefeed(writer, 1, Colour::Default);
        screen_write_set_cursor(writer, Some(0), None);
        screen_write_collect_flush(writer, false, "screen_write_cell");
    }
    let (x, y) = ((*screen).cursor_x, (*screen).cursor_y);
    if width <= columns && x > columns - width || y >= rows {
        return;
    }

    // Step 2: put the cell in the grid, noting whether the terminals can be
    // spared it because it is already there.
    let mut tty_context = empty_tty_context();
    writer.init_tty_context(&mut tty_context, false, false);
    let line_index = (&*screen)
        .grid()
        .history_size
        + y;
    let mut redraw = false;
    if (&*screen)
        .grid()
        .line(line_index)
        .flags
        .contains(LineFlags::EXTENDED)
    {
        let current = (&*screen)
            .grid()
            .view_cell(x, y);
        if screen_write_overwrite(writer, &current, width) {
            redraw = true;
            skip = false;
        }
    }
    for padding_x in x + 1..x + width {
        crate::log_debug!("screen_write_cell: new padding at {},{}", padding_x, y);
        (&mut *screen)
            .grid_mut()
            .view_set_padding(padding_x, y, (*cell).background);
        skip = false;
    }
    if skip {
        skip = line_holds_cell(
            (&*screen)
                .grid()
                .line(line_index),
            x,
            &*cell,
        );
    }

    // The selection is kept in the grid's cells as a flag.
    let selected = (&*screen).check_selection(x, y);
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
        (&mut *screen)
            .grid_mut()
            .view_set_cell(x, y, &drawn);
    } else if !selected
        && (*cell)
            .flags
            .contains(CellFlags::SELECTED)
    {
        drawn = *cell;
        drawn
            .flags
            .remove(CellFlags::SELECTED);
        (&mut *screen)
            .grid_mut()
            .view_set_cell(x, y, &drawn);
    } else if !skip {
        (&mut *screen)
            .grid_mut()
            .view_set_cell(x, y, &*cell);
    }
    if selected {
        skip = false;
    }
    let (pane_x, pane_y) = pane_offset(pane.as_ref());
    let ranges = window_visible_ranges(
        pane,
        (i64::from(pane_x) + i64::from(x)) as i32,
        (i64::from(pane_y) + i64::from(y)) as i32,
        width,
    );

    // Step 3: move past the cell; without wrapping the cursor stops on the
    // last column.
    let not_wrap = u32::from(
        !(*screen)
            .mode
            .contains(ScreenMode::WRAP),
    );
    // C's underflow when the glyph is wider than the available columns leaves
    // the cursor one past the edge; the setter keeps that wrap-pending column.
    let next_x = if width > columns - not_wrap || x + width <= columns - not_wrap {
        x + width
    } else {
        columns - not_wrap
    };
    screen_write_set_cursor(writer, Some(next_x), None);

    // Step 4: tell the terminals.
    if (*screen)
        .mode
        .contains(ScreenMode::INSERT)
    {
        screen_write_collect_flush(writer, false, "screen_write_cell");
        tty_context.argument = TtyCommandArgument::Count(width);
        if screen_write_should_draw_line(writer, y) {
            writer.dispatch(tty_cmd_insertcharacter, &mut tty_context);
        }
    }
    if skip || !screen_write_should_draw_line(writer, y) {
        return;
    }
    if redraw && !pane.is_null() {
        writer.redraw_line(&mut tty_context, y);
        return;
    }
    if selected {
        (&*screen).select_cell(&mut drawn, &*cell);
    } else {
        drawn = *cell;
    }
    if visible_width(&ranges) >= width {
        if screen_write_should_draw_line(writer, y) {
            tty_context.cell = Some(drawn);
            writer.dispatch(tty_cmd_cell, &mut tty_context);
        }
        return;
    }

    // Part of a wide character is covered: blank the columns that show.
    drawn.character = Utf8Char::from_byte(b' ');
    tty_context.cell = Some(drawn);
    if !screen_write_should_draw_line(writer, y) {
        return;
    }
    for range in ranges
        .iter()
        .filter(|range| range.nx != 0)
    {
        for n in 0..range.nx {
            tty_context.cursor_x = u32::try_from(i64::from(range.px) - i64::from(pane_x) + i64::from(n))
                .expect("visible pane column");
            writer.dispatch(tty_cmd_cell, &mut tty_context);
        }
    }
}

/// Whether column `x` of `line` already holds `cell`, so the terminals need
/// not be sent it.
fn line_holds_cell(line: &Line, x: u32, cell: &Cell) -> bool {
    if x >= line.stored_cell_count() {
        return cell == &grid_default_cell;
    }
    let stored = line.packed_cell(x);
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
        && i32::from(cell.foreground) == stored.foreground() as i32
        && i32::from(cell.background) == stored.background() as i32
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
unsafe fn screen_write_combine(writer: &mut ScreenWriter<'_>, cell: &Cell) -> bool {
    let screen = writer.screen_pointer();
    let pane = writer.pane();
    let character = &cell.character;
    let (mut x, y) = ((*screen).cursor_x, (*screen).cursor_y);

    // Step 1: decide what kind of character this is.
    if utf8_is_hangul_filler(character) {
        return true;
    }
    let mut force_wide = false;
    let zero_width = if utf8_is_zwj(character) {
        true
    } else if utf8_is_vs(character) {
        force_wide = crate::app::core::current_core()
            .state()
            .options(OptionOwner::Global)
            .number(b"variation-selector-always-wide")
            != 0;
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
    let mut last_width: u32 = 1;
    let mut last = (&*screen)
        .grid()
        .view_cell(x - last_width, y);
    if x != 1
        && last
            .flags
            .contains(CellFlags::PADDING)
    {
        last_width = 2;
        last = (&*screen)
            .grid()
            .view_cell(x - last_width, y);
    }
    if last_width
        != u32::from(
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
            HangulJamoState::HANGULJAMO_STATE_NOT_COMPOSABLE => return true,
            HangulJamoState::HANGULJAMO_STATE_CHOSEONG => return false,
            HangulJamoState::HANGULJAMO_STATE_NOT_HANGULJAMO => {
                if utf8_should_combine(&last.character, character)
                    || utf8_should_combine(character, &last.character)
                {
                    force_wide = true;
                } else if !utf8_has_zwj(&last.character) {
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
    (&mut *screen)
        .grid_mut()
        .view_set_cell(start, y, &last);
    if widened {
        (&mut *screen)
            .grid_mut()
            .view_set_padding(x - 1, y, last.background);
    }

    // Step 4: redraw the joined character, unless it is partly covered.
    let (pane_x, pane_y) = pane_offset(pane.as_ref());
    let ranges = uncovered_ranges(
        pane,
        (i64::from(pane_x) + i64::from(start)) as i32,
        (i64::from(pane_y) + i64::from(y)) as i32,
        last_width,
    );
    if visible_width(&ranges) < last_width {
        return true;
    }
    screen_write_set_cursor(writer, Some(start), Some(y));
    let mut tty_context = empty_tty_context();
    writer.init_tty_context(&mut tty_context, false, false);
    tty_context.cell = Some(last);
    if widened {
        tty_context.flags |= TtyContextFlags::CELL_INVALIDATE;
    }
    if screen_write_should_draw_line(writer, y) {
        writer.dispatch(tty_cmd_cell, &mut tty_context);
    }
    screen_write_set_cursor(writer, Some(x), Some(y));
    true
}

/// Blanks the rest of any wide character that writing a `width`-column
/// `current` cell at the cursor cuts into. Returns whether anything was
/// blanked, which means the line must be redrawn.
unsafe fn screen_write_overwrite(writer: &mut ScreenWriter<'_>, current: &Cell, width: u32) -> bool {
    let screen = writer.screen_pointer();
    let y = (*screen).cursor_y;
    let cursor_x = (*screen).cursor_x;
    let grid = (&mut *screen).grid_mut();
    let mut cell = Cell::default();
    let mut blanked = false;

    // Overwriting padding: blank back to and including the wide character
    // it belongs to.
    if current
        .flags
        .contains(CellFlags::PADDING)
    {
        let mut x = cursor_x;
        while x > 0 {
            cell = grid.view_cell(x, y);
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
        let mut x = cursor_x + width;
        while x < grid.width {
            cell = grid.view_cell(x, y);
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
    writer: &mut ScreenWriter<'_>,
    clip: *const c_char,
    data: *mut u8,
    len: u32,
) {
    let mut tty_context = empty_tty_context();
    writer.init_tty_context(&mut tty_context, false, false);
    let mut clip_size = 1;
    while *clip.add(clip_size - 1) != 0 {
        clip_size += 1;
    }
    tty_context.argument = TtyCommandArgument::Selection {
        clip: core::slice::from_raw_parts(clip.cast(), clip_size).to_vec(),
        data: if len == 0 {
            Vec::new()
        } else {
            core::slice::from_raw_parts(data, len as usize).to_vec()
        },
    };
    writer.dispatch(tty_cmd_setselection, &mut tty_context);
}

/// Sends `len` bytes straight to the terminals, including those not showing
/// the pane when `allow_invisible_panes` is set.
pub unsafe fn screen_write_rawstring(
    writer: &mut ScreenWriter<'_>,
    data: *mut u8,
    len: u32,
    allow_invisible_panes: i32,
) {
    let mut tty_context = empty_tty_context();
    writer.init_tty_context(&mut tty_context, false, false);
    if allow_invisible_panes != 0 {
        tty_context.flags |= TtyContextFlags::INVISIBLE_PANES;
    }
    tty_context.argument = TtyCommandArgument::Bytes(if len == 0 {
        Vec::new()
    } else {
        core::slice::from_raw_parts(data, len as usize).to_vec()
    });
    writer.dispatch(tty_cmd_rawstring, &mut tty_context);
}

/// Whether the pane allows switching to the alternate screen.
unsafe fn alternate_screen_allowed(writer: &ScreenWriter<'_>) -> bool {
    let Some(pane) = writer.pane else {
        return true;
    };
    let model = writer
        .model
        .expect("pane writer has no model owner");
    option_number(model.state(), OptionOwner::Pane(pane), b"alternate-screen") != 0
}

/// Has the terminals redraw the whole of the writer's screen.
unsafe fn screen_write_request_redraw(writer: &mut ScreenWriter<'_>) {
    let mut tty_context = empty_tty_context();
    writer.init_tty_context(&mut tty_context, true, false);
    if let Some(redraw) = tty_context.redraw {
        redraw(&tty_context);
    }
}

/// Switches to the alternate screen, saving the cursor with `cell` if
/// `cursor` is set; a pane's pending resizes are applied first.
pub unsafe fn screen_write_alternateon(writer: &mut ScreenWriter<'_>, cell: *mut Cell, cursor: i32) {
    let pane = writer.pane();
    if !alternate_screen_allowed(writer) {
        return;
    }
    screen_write_collect_flush(writer, false, "screen_write_alternateon");
    if !(&mut *writer.screen).alternate_on(&*cell, cursor != 0) {
        return;
    }
    if !pane.is_null() {
        (&mut *pane).clear_pending_resizes();
        let pane_ref = &*pane;
        let model = pane_ref.model();
        let key = pane_ref
            .key
            .expect("registered pane has no model key");
        let window_pointer = pane_ref.window();
        model.disarm(DeadlineOwner::Pane(key), DeadlineKind::PaneResize);
        layout_fix_panes(&mut *window_pointer, None);
        if (&*pane).has_pending_resizes() {
            let pane_ref = &*pane;
            let (width, height) = (pane_ref.sx, pane_ref.sy);
            window_pane_send_resize(pane, width, height);
            (&mut *pane).clear_pending_resizes();
        }
        let window = &*window_pointer;
        server_redraw_window_borders(ptr::from_ref(window).cast_mut());
    }
    screen_write_request_redraw(writer);
}

/// Switches back from the alternate screen, restoring the cursor with
/// `cell` if `cursor` is set.
pub unsafe fn screen_write_alternateoff(writer: &mut ScreenWriter<'_>, cell: *mut Cell, cursor: i32) {
    let pane = writer.pane();
    if !alternate_screen_allowed(writer) {
        return;
    }
    screen_write_collect_flush(writer, false, "screen_write_alternateoff");
    if !(&mut *writer.screen).alternate_off(cell.as_mut(), cursor != 0) {
        return;
    }
    if !pane.is_null() {
        layout_fix_panes(&mut *(*pane).window(), None);
        let pane = &*pane;
        let window = &*pane.window();
        server_redraw_window_borders(ptr::from_ref(window).cast_mut());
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
        use crate::config::options::OptionDef;
        use crate::platform::libc_bindings::{LC_CTYPE, setlocale};
        use crate::terminal::colour::{AnsiColour, Colour};
        use crate::terminal::grid::{Cell, CellAttributes, CellFlags};
        use crate::terminal::screen::Screen;

        use core::ptr;

        use crate::ui::menu::BoxLines;

        use super::super::{
            ScreenWriter, region_rows, screen_write_box, screen_write_clearendofscreen,
            screen_write_clearstartofscreen, screen_write_cursormove, screen_write_nputs,
            screen_write_nputs_bytes, screen_write_preview, screen_write_puts, screen_write_scrollup,
            screen_write_strlen, screen_write_text,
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
        /// `Screen::init` asks `global_options` for `extended-keys`, so there is no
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
                    let definition = OptionDef::find(b"extended-keys").expect("extended-keys is a known option");
                    let core = crate::app::core::current_core();
                    let global_options = core
                        .state()
                        .global_options();
                    global_options
                        .borrow_mut()
                        .set_default(definition);
                }
                Self {
                    _log: log,
                }
            }
        }

        /// Runs one write against a fresh `sx` by `sy` screen and returns its cells.
        unsafe fn render(sx: u32, sy: u32, write: impl FnOnce(&mut ScreenWriter<'_>)) -> Vec<Vec<Cell>> {
            let _options = unsafe { ScreenOptions::install() };

            let mut screen = Screen::default();
            screen.init(sx, sy, 0);

            let mut ctx = ScreenWriter::start(&mut screen);
            write(&mut ctx);
            unsafe { ctx.finish() };

            let rows = (0..sy)
                .map(|y| {
                    (0..sx)
                        .map(|x| {
                            screen
                                .grid()
                                .view_cell(x, y)
                        })
                        .collect()
                })
                .collect();

            screen.free();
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

        /// The characters of `row` from column `start` on, `count` of them.
        fn row_text(row: &[Cell], start: usize, count: usize) -> Vec<u8> {
            let mut text = Vec::new();
            for cell in &row[start..start + count] {
                text.extend_from_slice(
                    cell.character
                        .as_bytes(),
                );
            }
            text
        }

        #[test]
        fn a_title_wider_than_a_narrow_box_lands_where_c_puts_it() {
            // A box narrower than 4 hands `format_draw` an available width of
            // `width - 4`, which wraps to UINT_MAX in C. The title then starts two
            // columns in and runs past the box, and a right-aligned title wraps its
            // column to the left of the box. Debug builds used to panic here.
            let draw = |title: &'static core::ffi::CStr| {
                let rows = unsafe {
                    render(20, 4, |writer| {
                        screen_write_cursormove(writer, Some(8), Some(0), false);
                        screen_write_box(writer, 3, 3, BoxLines::BOX_LINES_DEFAULT, ptr::null(), title.as_ptr());
                    })
                };
                rows[0].clone()
            };

            let default_aligned = draw(c"pop");
            assert_eq!(row_text(&default_aligned, 10, 3), b"pop");

            let right_aligned = draw(c"#[align=right]pop");
            assert_eq!(row_text(&right_aligned, 6, 3), b"pop");
        }

        #[test]
        fn keep_axis_and_empty_preview_without_highlight_preserve_cursor() {
            let _options = unsafe { ScreenOptions::install() };
            let mut screen = Screen::default();
            let mut source = Screen::default();
            unsafe {
                screen.init(12, 4, 0);
                source.init(12, 4, 0);
                // A visible source cursor is highlighted even when the requested view has no rows.
                source
                    .mode
                    .remove(crate::terminal::screen::ScreenMode::CURSOR);
                let mut writer = ScreenWriter::start(&mut screen);
                screen_write_cursormove(&mut writer, Some(5), Some(2), false);
                screen_write_cursormove(&mut writer, None, Some(3), false);
                assert_eq!(
                    (
                        writer
                            .screen
                            .cursor_x,
                        writer
                            .screen
                            .cursor_y
                    ),
                    (5, 3)
                );
                screen_write_preview(&mut writer, &mut source, 5, 0);
                assert_eq!(
                    (
                        writer
                            .screen
                            .cursor_x,
                        writer
                            .screen
                            .cursor_y
                    ),
                    (5, 3)
                );
                source
                    .mode
                    .insert(crate::terminal::screen::ScreenMode::CURSOR);
                screen_write_preview(&mut writer, &mut source, 5, 0);
                assert_eq!(
                    (
                        writer
                            .screen
                            .cursor_x,
                        writer
                            .screen
                            .cursor_y
                    ),
                    (6, 3)
                );
                writer.finish();
                source.free();
                screen.free();
            }
        }

        #[test]
        fn empty_screen_has_no_scroll_or_clear_rows() {
            let _options = unsafe { ScreenOptions::install() };
            let mut screen = Screen::default();
            unsafe {
                screen.init(0, 0, 0);
                let mut writer = ScreenWriter::start(&mut screen);
                assert_eq!(region_rows(writer.screen), 0);
                screen_write_scrollup(&mut writer, 9, Colour::Default);
                screen_write_clearendofscreen(&mut writer, Colour::Default);
                screen_write_clearstartofscreen(&mut writer, Colour::Default);
                writer.finish();
                assert_eq!((screen.cursor_x, screen.cursor_y), (0, 0));
                screen.free();
            }
        }

        #[test]
        fn strlen_counts_columns_rather_than_bytes() {
            // A tab counts as one column even though nothing is drawn for it, and a
            // wide character counts as the two it occupies. The width of a multi-byte
            // character needs the UTF-8 `LC_CTYPE` the fixture selects; without it this
            // only passed when another test in the same process had set the locale.
            let _options = unsafe { ScreenOptions::install() };
            let width = screen_write_strlen(|out| {
                out.bytes(b"ab\tc");
                out.bytes(WIDE);
            });
            assert_eq!(width, 6);
        }

        #[test]
        fn strlen_ignores_what_the_writers_never_draw() {
            // Control bytes, the charset toggle and a newline all take no column.
            let width = screen_write_strlen(|out| out.bytes(b"a\x01\n\x7fb"));
            assert_eq!(width, 2);
        }

        #[test]
        fn strlen_ends_the_message_at_its_first_nul() {
            let width = screen_write_strlen(|out| out.bytes(b"ab\0cdef"));
            assert_eq!(width, 2);
        }

        #[test]
        fn strlen_drops_a_character_that_runs_past_the_end_of_the_message() {
            // The leader promises three bytes but only two are there, so the rest of
            // the message goes with it.
            let width = screen_write_strlen(|out| out.bytes(b"ab\xe4\xb8"));
            assert_eq!(width, 2);
        }

        #[test]
        fn strlen_skips_an_undecodable_character_and_keeps_walking() {
            // `\xc3` opens a two-byte character whose continuation byte is invalid.
            // Both bytes are dropped; the text after them still counts.
            let width = screen_write_strlen(|out| out.bytes(b"a\xc3(b"));
            assert_eq!(width, 2);
        }

        #[test]
        fn nputs_writes_the_message_through_the_cell_it_was_given() {
            let mut base = super::super::grid_default_cell;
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
                    screen_write_cursormove(ctx, Some(4), Some(0), false);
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
            let measured = {
                let _options = unsafe { ScreenOptions::install() };
                screen_write_strlen(|out| {
                    out.bytes(b"ab");
                    out.bytes(WIDE);
                })
            };
            assert_eq!(measured, 4, "what was written and what was measured disagree");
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

        use crate::app::server_client::Client;
        use crate::terminal::colour::{AnsiColour, Colour};
        use crate::terminal::grid::Cell;
        use crate::terminal::screen::Screen;
        use crate::terminal::tty::{TtyCommandArgument, TtyCommandContext};
        use crate::terminal::tty_term::TermCaps;
        use crate::terminal::utf8::Utf8Char;
        use std::cell::RefCell;
        use std::io::Write;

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
        unsafe fn record_init(_target: super::super::WriterTarget, tty_context: *mut TtyCommandContext) {
            unsafe { (*tty_context).set_client = Some(record_command) };
        }

        /// Records the finished `tty_ctx` of one tty command and declines to
        /// draw it, since the fake client has no terminal.
        unsafe fn record_command(tty_context: &mut TtyCommandContext, _client: *mut Client) -> core::ffi::c_int {
            let context = &*tty_context;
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
                if let TtyCommandArgument::Bytes(data) = &context.argument {
                    out.extend_from_slice(b" data ");
                    out.extend_from_slice(data);
                } else {
                    write!(
                        out,
                        " n {}",
                        context
                            .argument
                            .count()
                    )?;
                }
                if let Some(cell) = &context.cell {
                    out.extend_from_slice(b" cell ");
                    record_cell(out, cell)?;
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
            key: crate::mux::model::ClientKey,
        }

        impl RecordingClient {
            unsafe fn attach() -> Self {
                let model = crate::app::core::current_core();
                let session = crate::mux::session::session_test_fixture(model, 1, b"recording", 1);
                let mut owner = Box::new(Client::empty());
                let client = owner.as_mut() as *mut Client;
                unsafe {
                    (*client).core_handle = Some(model);
                    (&mut *client).set_session(Some(&*session));
                    (*client)
                        .tty
                        .term = Some(TermCaps::unregistered_for_test());
                    let key = model
                        .with_registry(|registry| registry.try_insert_client(owner))
                        .unwrap_or_else(|_| panic!("recording client registry is full"));
                    (*client).model_key = Some(key);
                    Self {
                        key,
                    }
                }
            }
        }

        impl Drop for RecordingClient {
            fn drop(&mut self) {
                unsafe {
                    let model = crate::app::core::current_core();
                    assert!(model.with_registry(|registry| registry.detach_client(self.key)));
                    assert_eq!(model.with_registry(|registry| registry.unpin_client(self.key)), Ok(0));
                    let owner = model
                        .with_registry(|registry| registry.remove_client(self.key))
                        .expect("recording client owner was not removed");
                    drop(owner);
                }
            }
        }

        unsafe fn type_ascii(writer: &mut ScreenWriter<'_>, text: &[u8], template: &Cell) {
            for &byte in text {
                let mut cell = *template;
                unsafe {
                    cell.character = Utf8Char::from_byte(byte);
                    screen_write_collect_add(writer, &cell);
                }
            }
        }

        /// Collected runs overlapping every way a trim can split them, a wrap,
        /// a wide character, line and character edits, scrolls that pile up in
        /// a region and scroll counts beyond it, and text still pending at stop.
        unsafe fn drive(writer: &mut ScreenWriter<'_>) {
            let plain = grid_default_cell;
            let mut red = plain;
            red.foreground = Colour::Basic(AnsiColour::Red);
            let blue = Colour::Basic(AnsiColour::Blue);
            unsafe {
                type_ascii(writer, b"hello world", &plain);
                screen_write_collect_end(writer);
                screen_write_cursormove(writer, Some(2), Some(0), false);
                type_ascii(writer, b"XY", &red);
                screen_write_collect_end(writer);
                screen_write_cursormove(writer, Some(0), Some(0), false);
                type_ascii(writer, b"ab", &plain);
                screen_write_collect_end(writer);
                screen_write_cursormove(writer, Some(9), Some(0), false);
                type_ascii(writer, b"Z", &red);
                screen_write_collect_end(writer);
                screen_write_cursormove(writer, Some(7), Some(0), false);
                screen_write_clearendofline(writer, blue);
                screen_write_cursormove(writer, Some(1), Some(0), false);
                screen_write_clearstartofline(writer, Colour::Default);

                screen_write_cursormove(writer, Some(6), Some(1), false);
                type_ascii(writer, b"wrapping-run", &plain);
                screen_write_collect_end(writer);
                screen_write_nputs(writer, -1, &plain, |out| out.bytes("\u{4e16}a".as_bytes()));

                screen_write_cursormove(writer, Some(0), Some(3), false);
                type_ascii(writer, b"line3", &plain);
                screen_write_collect_end(writer);
                screen_write_insertline(writer, 1, Colour::Default);
                screen_write_cursormove(writer, Some(4), Some(3), false);
                type_ascii(writer, b"mid", &red);
                screen_write_collect_end(writer);
                screen_write_insertcharacter(writer, 2, blue);
                screen_write_deletecharacter(writer, 1, Colour::Default);
                screen_write_clearcharacter(writer, 2, blue);
                screen_write_deleteline(writer, 1, Colour::Default);

                screen_write_scrollregion(writer, 1, 4);
                screen_write_cursormove(writer, Some(0), Some(4), false);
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
                screen_write_cursormove(writer, Some(3), Some(5), false);
                type_ascii(writer, b"tail", &red);
                screen_write_collect_end(writer);
                screen_write_clearline(writer, blue);
                screen_write_cursormove(writer, Some(2), Some(2), false);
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
            screen.init(COLUMNS, ROWS, 0);
            {
                let _client = unsafe { RecordingClient::attach() };
                unsafe {
                    let mut writer = ScreenWriter::start_callback(
                        &mut screen,
                        Some(record_init),
                        super::super::WriterTarget::Detached,
                    );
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
                        let cell = screen
                            .grid()
                            .view_cell(x, y);
                        record_cell(out, &cell)?;
                        out.push(b' ');
                    }
                    out.push(b'\n');
                }
                Ok(())
            });
            screen.free();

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
