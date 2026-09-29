use crate::app::core::CoreState;
pub use crate::app::server_client::Client;
use crate::app::server_fn::{
    server_redraw_window, server_redraw_window_borders, server_status_window, server_unzoom_window,
};
use crate::runtime::deadline::{DeadlineDispatchOrder, DeadlineKind, DueDeadline};
use crate::terminal::colour::Colour;
pub use crate::terminal::screen_write::ScreenWriter;
use crate::terminal::screen_write::{
    screen_write_cell, screen_write_clearscreen, screen_write_cursormove, screen_write_fast_copy,
    screen_write_preview, screen_write_putc, screen_write_puts,
};
use std::ptr;

use crate::command::arguments::{args_make_commands, args_make_commands_free, args_make_commands_prepare};
use crate::command::cmd::cmd_mouse_at;
use crate::command::cmd_queue::{cmdq_get_command, cmdq_get_error};
use crate::config::options::{number as option_number, string as option_string};
pub use crate::format::FormatTree;
use crate::format::draw::format_draw;
use crate::format::format_single;
use crate::mux::model::LayoutNodeKey;
pub use crate::mux::session::Session;
use crate::mux::session::session_find_by_id;
pub use crate::mux::window::LayoutCellKind;

use crate::mux::window::{
    ModeCtx, ModeId, ModeInitArgs, ModeKeyArgs, ModeStateScreen, WindowModeDescriptor, window_find_by_id,
    window_get_pane_status, window_pane_at_index, window_pane_find_by_id, window_pane_index,
    window_pane_is_visible, window_pane_reset_mode, window_unzoom, window_zoom, winlink_find_by_window,
};
pub use crate::mux::window::{Pane, WinLink, Window};
use crate::mux::{PaneId, SessionId, WindowId};
use crate::terminal::grid::{Cell, CellAttributes, grid_default_cell};
pub use crate::terminal::screen::Screen;
use crate::terminal::screen::ScreenMode;
use crate::terminal::style::style_apply;
use crate::terminal::utf8::Utf8Char;
use crate::ui::mode_tree::ModePane;
use crate::ui::window_clock::window_clock_table;

pub use crate::command::arguments::PreparedCommandState;
use crate::platform::bytes::build_c_string_or_fatal;
use crate::platform::xmalloc::xcalloc;

pub use crate::config::key_string::Key;
use crate::platform::libc_bindings::{free, memcpy};
use std::time::Duration;
use tokio::time::Instant;
#[derive(Default)]
pub struct DisplayPanesModeState {
    pub(crate) pane: ModePane,
    pub session: *mut Session,
    pub source_session: u32,
    pub source_window: u32,
    pub screen: Screen,
    pub preview: Option<Box<Screen>>,
    /// `DisplayPanes` is the display-panes mode timeout which resets this mode.
    pub timer_deadline_order: Option<DeadlineDispatchOrder>,
    pub state: *mut PreparedCommandState,
    pub delay: u32,
    pub ignore_keys: i32,
    pub zoomed: i32,
    pub areas: Vec<DisplayPanesArea>,
}

impl DisplayPanesModeState {
    fn pane(&self) -> *mut Pane {
        self.pane
            .resolve()
    }

    fn set_pane(&mut self, pane: &Pane) {
        self.pane
            .set(pane);
    }

    unsafe fn set_preview(&mut self) {
        let pane_pointer = self
            .pane
            .resolve();
        let pane = &mut *pane_pointer;
        let source = &mut pane.base;
        let grid = source.grid();
        let width = grid.width;
        let height = grid.height;
        let history_size = grid.history_size;
        let mut preview = Box::new(Screen::default());
        preview.init(width, height, 0);
        let mut writer = ScreenWriter::start(&mut preview);
        screen_write_fast_copy(&mut writer, source, 0, history_size, width, height);
        writer.finish();
        preview.mode = source.mode;
        preview.cursor_x = source.cursor_x;
        preview.cursor_y = source.cursor_y;
        self.preview = Some(preview);
    }

    fn clear_areas(&mut self) {
        self.areas
            .clear();
    }

    fn pane_at(&self, x: u32, y: u32) -> Option<PaneId> {
        for area in self
            .areas
            .iter()
            .rev()
        {
            if x >= area.x && x < area.x + area.sx && y >= area.y && y < area.y + area.sy {
                return Some(PaneId::new(area.id));
            }
        }
        None
    }

    unsafe fn pane_for_key(&self, core: &CoreState, mut key: Key) -> Option<PaneId> {
        let index = if key >= Key::from_char('0') && key <= Key::from_char('9') {
            (u64::from(key) - u64::from(b'0')) as u32
        } else if key
            .modifiers()
            .is_empty()
        {
            key = key.base();
            if key < Key::from_char('a') || key > Key::from_char('z') {
                return None;
            }
            (10 + u64::from(key) - u64::from(b'a')) as u32
        } else {
            return None;
        };
        let Some(source) = DisplayPanesFormatContext::from_state(core, self).source() else {
            return None;
        };
        let (_, _, window) = source.pointers(core);
        let pane = window_pane_at_index(window, index);
        if pane.is_null() {
            return None;
        }
        Some((*pane).id)
    }
}

#[derive(Clone, Copy)]
struct DisplayPanesFormatContext<'a> {
    core: &'a CoreState,
    pane: ModePane,
    session: SessionId,
    source_session: u32,
    source_window: u32,
}

impl<'a> DisplayPanesFormatContext<'a> {
    unsafe fn from_state(core: &'a CoreState, state: &DisplayPanesModeState) -> Self {
        Self {
            core,
            pane: state.pane,
            session: (*state.session).id,
            source_session: state.source_session,
            source_window: state.source_window,
        }
    }

    unsafe fn source(&self) -> Option<DisplayPanesSource> {
        let window = window_find_by_id(self.core, WindowId::new(self.source_window));
        if window.is_null() {
            return None;
        }
        let mut session = session_find_by_id(self.core, SessionId::new(self.source_session));
        let mut winlink = if session.is_null() {
            ptr::null_mut()
        } else {
            winlink_find_by_window(&raw mut (*session).windows, window)
        };
        if winlink.is_null() {
            session = session_find_by_id(self.core, self.session);
        }
        if !session.is_null() {
            winlink = winlink_find_by_window(&raw mut (*session).windows, window);
        }
        let session = if session.is_null() { None } else { Some((*session).id) };
        Some(DisplayPanesSource {
            session,
            window: (*window).id,
        })
    }

    unsafe fn border_cell(&self) -> Cell {
        let pane_pointer = self
            .pane
            .resolve();
        let pane = &*pane_pointer;
        let session_pointer = session_find_by_id(self.core, self.session);
        let session = &*session_pointer;
        let mut format_tree = FormatTree::new_with_defaults(
            pane.model(),
            None,
            ptr::null_mut(),
            session_pointer,
            session.current(),
            pane_pointer,
        );
        let window = &*pane.window();
        let mut cell = grid_default_cell;
        style_apply(
            &mut cell,
            pane.model()
                .state()
                .options(window.option_owner()),
            b"display-panes-border-style\0".as_ptr() as *const ::core::ffi::c_char,
            ptr::from_mut(&mut format_tree),
        );
        cell
    }
}

#[derive(Clone, Copy)]
struct DisplayPanesSource {
    session: Option<SessionId>,
    window: WindowId,
}

impl DisplayPanesSource {
    unsafe fn pointers(self, core: &CoreState) -> (*mut Session, *mut WinLink, *mut Window) {
        let session = match self.session {
            Some(session) => session_find_by_id(core, session),
            None => ptr::null_mut(),
        };
        let window = window_find_by_id(core, self.window);
        let winlink = if session.is_null() || window.is_null() {
            ptr::null_mut()
        } else {
            winlink_find_by_window(&raw mut (*session).windows, window)
        };
        (session, winlink, window)
    }
}

impl ModeStateScreen for DisplayPanesModeState {
    fn mode_screen(&mut self) -> ptr::NonNull<Screen> {
        ptr::NonNull::from(&mut self.screen)
    }
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct DisplayPanesArea {
    pub id: u32,
    pub x: u32,
    pub y: u32,
    pub sx: u32,
    pub sy: u32,
}
pub use crate::platform::libc_bindings::UINT_MAX;
pub const CELL_UD: i32 = 1 as i32;
pub const CELL_LR: i32 = 2 as i32;
pub const CELL_RD: i32 = 3 as i32;
pub const CELL_LD: i32 = 4 as i32;
pub const CELL_RU: i32 = 5 as i32;
pub const CELL_LU: i32 = 6 as i32;
pub const CELL_LRD: i32 = 7 as i32;
pub const CELL_LRU: i32 = 8 as i32;
pub const CELL_URD: i32 = 9 as i32;
pub const CELL_ULD: i32 = 10 as i32;
pub const CELL_LRUD: i32 = 11 as i32;
pub const CELL_NONE: i32 = 12 as i32;
pub const CELL_BORDERS: [u8; 14] = *b" xqlkmjwvtun~\0";
pub const WINDOW_MODE_HIDE_PANE_STATUS: i32 = 0x1 as i32;
pub const WINDOW_MODE_NO_STACK: i32 = 0x2 as i32;
pub const WINDOW_MODE_FILL_WINDOW: i32 = 0x4 as i32;
pub const WINDOW_MODE_HIDE_SCROLLBARS: i32 = 0x8 as i32;
pub const WINDOW_ZOOMED: i32 = 0x8 as i32;
pub const PANE_STATUS_TOP: i32 = 1 as i32;
pub const PANE_STATUS_BOTTOM: i32 = 2 as i32;
pub const LAYOUT_CELL_FLOATING: i32 = 0x1 as i32;
pub static window_panes_mode: WindowModeDescriptor = {
    let mut descriptor = WindowModeDescriptor::native(
        c"panes-mode",
        None,
        WINDOW_MODE_HIDE_PANE_STATUS
            | WINDOW_MODE_NO_STACK
            | WINDOW_MODE_FILL_WINDOW
            | WINDOW_MODE_HIDE_SCROLLBARS,
        window_panes_init,
        window_panes_mode_teardown,
    );
    descriptor.resize = Some(window_panes_mode_resize);
    descriptor.key = Some(window_panes_mode_key);
    descriptor
};
pub const WINDOW_PANES_BORDER_L: i32 = 0x1 as i32;
pub const WINDOW_PANES_BORDER_R: i32 = 0x2 as i32;
pub const WINDOW_PANES_BORDER_U: i32 = 4;
pub const WINDOW_PANES_BORDER_D: i32 = 8;
unsafe fn window_panes_pane_floating(mut wp: *mut Pane) -> i32 {
    let pane = &*wp;
    let cell = match pane.saved_layout_cell() {
        Some(cell) => Some(cell),
        None => pane.layout_cell(),
    };
    let Some(cell) = cell else {
        return 0;
    };
    let window = &*pane.window();
    window
        .layout
        .is_floating(cell) as i32
}
unsafe fn window_panes_pane_visible(mut wp: *mut Pane) -> i32 {
    if (*wp)
        .saved_layout_cell()
        .is_some()
    {
        return 1 as i32;
    }
    return window_pane_is_visible(wp);
}
unsafe fn window_panes_get_geometry(
    mut wp: *mut Pane,
    root: LayoutNodeKey,
    mut osx: u32,
    mut osy: u32,
    mut dsx: u32,
    mut dsy: u32,
    mut xp: *mut u32,
    mut yp: *mut u32,
    mut sxp: *mut u32,
    mut syp: *mut u32,
) -> i32 {
    let mut status: i32 = 0;
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    let mut x2: u32 = 0;
    let mut y2: u32 = 0;
    let pane = &*wp;
    let cell = match pane.saved_layout_cell() {
        Some(cell) => Some(cell),
        None => pane.layout_cell(),
    };
    let Some(cell) = cell else {
        return 0;
    };
    if osx == 0 as u32 || osy == 0 as u32 || dsx == 0 as u32 || dsy == 0 as u32 {
        return 0 as i32;
    }
    let window = &*pane.window();
    let geometry = window
        .layout
        .geometry(cell);
    let scaled_x = geometry.xoff as u32;
    let scaled_y = geometry.yoff as u32;
    if osx <= dsx && osy <= dsy {
        x = scaled_x;
        y = scaled_y;
        x2 = scaled_x + geometry.sx;
        y2 = scaled_y + geometry.sy;
    } else {
        x = scaled_x * dsx / osx;
        y = scaled_y * dsy / osy;
        x2 = (scaled_x + geometry.sx) * dsx / osx;
        y2 = (scaled_y + geometry.sy) * dsy / osy;
    }
    if x >= dsx || y >= dsy {
        return 0 as i32;
    }
    if x2 <= x {
        x2 = x + 1;
    }
    if y2 <= y {
        y2 = y + 1;
    }
    if x2 > dsx {
        x2 = dsx;
    }
    if y2 > dsy {
        y2 = dsy;
    }
    sx = x2 - x;
    sy = y2 - y;
    if sx == 0 as u32 || sy == 0 as u32 {
        return 0 as i32;
    }
    status = window_get_pane_status(pane.window());
    if window
        .layout
        .add_horizontal_border(root, cell, status)
        && sy > 1 as u32
    {
        if status == PANE_STATUS_TOP {
            y += 1;
        }
        sy -= 1;
    }
    *xp = x;
    *yp = y;
    *sxp = sx;
    *syp = sy;
    return 1 as i32;
}
fn window_panes_map_x(mut x: u32, mut osx: u32, mut dsx: u32) -> i32 {
    if osx <= dsx {
        return x as i32;
    }
    // osx > dsx, so osx != 0. The scaled column is at most x.
    return (x * dsx / osx) as i32;
}
fn window_panes_map_y(mut y: u32, mut osy: u32, mut dsy: u32) -> i32 {
    if osy <= dsy {
        return y as i32;
    }
    return (y * dsy / osy) as i32;
}
fn window_panes_next_tiled_cell(
    tree: &crate::mux::layout::LayoutTree,
    cell: LayoutNodeKey,
) -> Option<LayoutNodeKey> {
    let mut next = tree.next(cell);
    while let Some(cell) = next {
        if !tree.is_floating(cell) {
            return Some(cell);
        }
        next = tree.next(cell);
    }
    None
}
fn border_cell_index(x: u32, y: u32, dsx: u32) -> isize {
    (y * dsx + x) as isize
}

unsafe fn window_panes_mark_border(
    mut map: *mut u8,
    mut dsx: u32,
    mut dsy: u32,
    mut x: u32,
    mut y: u32,
    mut mask: u8,
) {
    if x < dsx && y < dsy {
        *map.offset(border_cell_index(x, y, dsx)) =
            (*map.offset(border_cell_index(x, y, dsx)) as i32 | mask as i32) as u8;
    }
}
unsafe fn window_panes_mark_vline(
    mut map: *mut u8,
    mut dsx: u32,
    mut dsy: u32,
    mut x: i32,
    mut y: i32,
    mut y2: i32,
) {
    let mut mask: u8 = 0;
    let mut yy: i32 = 0;
    if x < 0 as i32 || x as u32 >= dsx || y2 <= y {
        return;
    }
    if y < 0 as i32 {
        y = 0 as i32;
    }
    if y2 as u32 > dsy {
        y2 = dsy as i32;
    }
    yy = y;
    while yy < y2 {
        mask = 0 as u8;
        if yy > y {
            mask = (mask as i32 | WINDOW_PANES_BORDER_U) as u8;
        }
        if (yy + 1 as i32) < y2 {
            mask = (mask as i32 | WINDOW_PANES_BORDER_D) as u8;
        }
        if mask as i32 == 0 as i32 {
            mask = (WINDOW_PANES_BORDER_U | WINDOW_PANES_BORDER_D) as u8;
        }
        window_panes_mark_border(map, dsx, dsy, x as u32, yy as u32, mask);
        yy += 1;
    }
}
unsafe fn window_panes_mark_hline(
    mut map: *mut u8,
    mut dsx: u32,
    mut dsy: u32,
    mut x: i32,
    mut x2: i32,
    mut y: i32,
) {
    let mut mask: u8 = 0;
    let mut xx: i32 = 0;
    if y < 0 as i32 || y as u32 >= dsy || x2 <= x {
        return;
    }
    if x < 0 as i32 {
        x = 0 as i32;
    }
    if x2 as u32 > dsx {
        x2 = dsx as i32;
    }
    xx = x;
    while xx < x2 {
        mask = 0 as u8;
        if xx > x {
            mask = (mask as i32 | WINDOW_PANES_BORDER_L) as u8;
        }
        if (xx + 1 as i32) < x2 {
            mask = (mask as i32 | WINDOW_PANES_BORDER_R) as u8;
        }
        if mask as i32 == 0 as i32 {
            mask = (WINDOW_PANES_BORDER_L | WINDOW_PANES_BORDER_R) as u8;
        }
        window_panes_mark_border(map, dsx, dsy, xx as u32, y as u32, mask);
        xx += 1;
    }
}
unsafe fn window_panes_mark_borders_cell(
    mut map: *mut u8,
    tree: &crate::mux::layout::LayoutTree,
    cell: LayoutNodeKey,
    mut osx: u32,
    mut osy: u32,
    mut dsx: u32,
    mut dsy: u32,
) {
    let mut x: i32 = 0;
    let mut y: i32 = 0;
    let mut x2: i32 = 0;
    let mut y2: i32 = 0;
    if tree.kind(cell) == LayoutCellKind::LAYOUT_WINDOWPANE {
        return;
    }
    for &child in tree.children(cell) {
        window_panes_mark_borders_cell(map, tree, child, osx, osy, dsx, dsy);
        if !tree.is_floating(child) {
            if window_panes_next_tiled_cell(tree, child).is_some() {
                let geometry = tree.geometry(cell);
                let child_geometry = tree.geometry(child);
                if tree.kind(cell) == LayoutCellKind::LAYOUT_LEFTRIGHT {
                    x = window_panes_map_x(child_geometry.xoff as u32 + child_geometry.sx, osx, dsx);
                    y = window_panes_map_y(geometry.yoff as u32, osy, dsy);
                    y2 = window_panes_map_y(geometry.yoff as u32 + geometry.sy, osy, dsy);
                    window_panes_mark_vline(map, dsx, dsy, x, y, y2);
                } else {
                    x = window_panes_map_x(geometry.xoff as u32, osx, dsx);
                    x2 = window_panes_map_x(geometry.xoff as u32 + geometry.sx, osx, dsx);
                    y = window_panes_map_y(child_geometry.yoff as u32 + child_geometry.sy, osy, dsy);
                    window_panes_mark_hline(map, dsx, dsy, x, x2, y);
                }
            }
        }
    }
}
unsafe fn window_panes_mark_pane_status_borders(
    mut map: *mut u8,
    mut w: *mut Window,
    root: LayoutNodeKey,
    mut osx: u32,
    mut osy: u32,
    mut dsx: u32,
    mut dsy: u32,
) {
    let mut wp: *mut Pane = ptr::null_mut();
    let mut status: i32 = 0;
    let mut x: i32 = 0;
    let mut y: i32 = 0;
    let mut x2: i32 = 0;
    let mut y2: i32 = 0;
    status = window_get_pane_status(w);
    if status != PANE_STATUS_TOP && status != PANE_STATUS_BOTTOM {
        return;
    }
    wp = crate::mux::window::window_pane_first(w);
    while !wp.is_null() {
        if window_panes_pane_visible(wp) != 0 {
            let pane = &*wp;
            let cell = match pane.saved_layout_cell() {
                Some(cell) => Some(cell),
                None => pane.layout_cell(),
            };
            let window = &*w;
            if let Some(cell) = cell {
                if !window
                    .layout
                    .add_horizontal_border(root, cell, status)
                {
                    wp = crate::mux::window::window_pane_next(w, wp);
                    continue;
                }
                let geometry = window
                    .layout
                    .geometry(cell);
                x = window_panes_map_x(geometry.xoff as u32, osx, dsx);
                x2 = window_panes_map_x(geometry.xoff as u32 + geometry.sx, osx, dsx);
                if status == PANE_STATUS_TOP {
                    y = window_panes_map_y(geometry.yoff as u32, osy, dsy);
                } else {
                    y2 = window_panes_map_y(geometry.yoff as u32 + geometry.sy, osy, dsy);
                    y = y2 - 1 as i32;
                }
                window_panes_mark_hline(map, dsx, dsy, x, x2, y);
            }
        }
        wp = crate::mux::window::window_pane_next(w, wp);
    }
}
unsafe fn window_panes_get_floating_borders(
    mut wp: *mut Pane,
    mut osx: u32,
    mut osy: u32,
    mut dsx: u32,
    mut dsy: u32,
    mut xp: *mut i32,
    mut yp: *mut i32,
    mut x2p: *mut i32,
    mut y2p: *mut i32,
) -> i32 {
    let pane = &*wp;
    let cell = match pane.saved_layout_cell() {
        Some(cell) => Some(cell),
        None => pane.layout_cell(),
    };
    let Some(cell) = cell else {
        return 0 as i32;
    };
    let window = &*pane.window();
    if !window
        .layout
        .is_floating(cell)
    {
        return 0;
    }
    let geometry = window
        .layout
        .geometry(cell);
    if geometry.xoff == 0 as i32 {
        *xp = -1 as i32;
    } else {
        *xp = window_panes_map_x((geometry.xoff - 1) as u32, osx, dsx);
    }
    if geometry.yoff == 0 as i32 {
        *yp = -1 as i32;
    } else {
        *yp = window_panes_map_y((geometry.yoff - 1) as u32, osy, dsy);
    }
    *x2p = window_panes_map_x(geometry.xoff as u32 + geometry.sx, osx, dsx);
    *y2p = window_panes_map_y(geometry.yoff as u32 + geometry.sy, osy, dsy);
    return 1 as i32;
}
unsafe fn window_panes_clip_floating_pane(
    mut wp: *mut Pane,
    mut osx: u32,
    mut osy: u32,
    mut dsx: u32,
    mut dsy: u32,
    mut xp: *mut u32,
    mut yp: *mut u32,
    mut sxp: *mut u32,
    mut syp: *mut u32,
) -> i32 {
    let mut x: i32 = 0;
    let mut y: i32 = 0;
    let mut x2: i32 = 0;
    let mut y2: i32 = 0;
    let mut bx: i32 = 0;
    let mut by: i32 = 0;
    let mut bx2: i32 = 0;
    let mut by2: i32 = 0;
    if window_panes_get_floating_borders(
        wp,
        osx,
        osy,
        dsx,
        dsy,
        &raw mut x,
        &raw mut y,
        &raw mut x2,
        &raw mut y2,
    ) == 0
    {
        return 1 as i32;
    }
    bx = *xp as i32;
    by = *yp as i32;
    bx2 = bx + *sxp as i32 - 1;
    by2 = by + *syp as i32 - 1;
    if x >= 0 as i32 && bx <= x {
        bx = x + 1 as i32;
    }
    if y >= 0 as i32 && by <= y {
        by = y + 1 as i32;
    }
    if (x2 as u32) < dsx && bx2 >= x2 {
        bx2 = x2 - 1 as i32;
    }
    if (y2 as u32) < dsy && by2 >= y2 {
        by2 = y2 - 1 as i32;
    }
    if bx2 < bx || by2 < by {
        return 0 as i32;
    }
    *xp = bx as u32;
    *yp = by as u32;
    *sxp = (bx2 - bx + 1 as i32) as u32;
    *syp = (by2 - by + 1 as i32) as u32;
    return 1 as i32;
}
fn window_panes_border_cell_type(mut mask: u8) -> i32 {
    match mask as i32 {
        15 => return CELL_LRUD,
        7 => return CELL_LRU,
        11 => return CELL_LRD,
        3 | WINDOW_PANES_BORDER_L | WINDOW_PANES_BORDER_R => return CELL_LR,
        13 => return CELL_ULD,
        5 => return CELL_LU,
        9 => return CELL_LD,
        14 => return CELL_URD,
        6 => return CELL_RU,
        10 => return CELL_RD,
        12 | WINDOW_PANES_BORDER_U | WINDOW_PANES_BORDER_D => return CELL_UD,
        _ => {}
    }
    return CELL_NONE;
}
fn window_panes_border_has_horizontal(mut mask: u8) -> i32 {
    return (mask as i32 & (WINDOW_PANES_BORDER_L | WINDOW_PANES_BORDER_R) != 0 as i32) as i32;
}
fn window_panes_border_has_vertical(mut mask: u8) -> i32 {
    return (mask as i32 & (WINDOW_PANES_BORDER_U | WINDOW_PANES_BORDER_D) != 0 as i32) as i32;
}
unsafe fn window_panes_mark_border_joins_cell(
    mut map: *mut u8,
    tree: &crate::mux::layout::LayoutTree,
    cell: LayoutNodeKey,
    mut osx: u32,
    mut osy: u32,
    mut dsx: u32,
    mut dsy: u32,
) {
    let mut x: i32 = 0;
    let mut y: i32 = 0;
    let mut x2: i32 = 0;
    let mut y2: i32 = 0;
    if tree.kind(cell) == LayoutCellKind::LAYOUT_WINDOWPANE {
        return;
    }
    for &child in tree.children(cell) {
        window_panes_mark_border_joins_cell(map, tree, child, osx, osy, dsx, dsy);
        if !tree.is_floating(child) {
            if window_panes_next_tiled_cell(tree, child).is_some() {
                let geometry = tree.geometry(cell);
                let child_geometry = tree.geometry(child);
                if tree.kind(cell) == LayoutCellKind::LAYOUT_LEFTRIGHT {
                    x = window_panes_map_x(child_geometry.xoff as u32 + child_geometry.sx, osx, dsx);
                    y = window_panes_map_y(geometry.yoff as u32, osy, dsy);
                    y2 = window_panes_map_y(geometry.yoff as u32 + geometry.sy, osy, dsy);
                    if !(x < 0 as i32 || x as u32 >= dsx) {
                        if y > 0 as i32
                            && window_panes_border_has_horizontal(*map.offset(border_cell_index(
                                x as u32,
                                (y - 1) as u32,
                                dsx,
                            ))) != 0
                        {
                            window_panes_mark_border(
                                map,
                                dsx,
                                dsy,
                                x as u32,
                                (y - 1 as i32) as u32,
                                WINDOW_PANES_BORDER_D as u8,
                            );
                            window_panes_mark_border(
                                map,
                                dsx,
                                dsy,
                                x as u32,
                                y as u32,
                                WINDOW_PANES_BORDER_U as u8,
                            );
                        }
                        if (y2 as u32) < dsy
                            && window_panes_border_has_horizontal(
                                *map.offset(border_cell_index(x as u32, y2 as u32, dsx)),
                            ) != 0
                        {
                            window_panes_mark_border(
                                map,
                                dsx,
                                dsy,
                                x as u32,
                                y2 as u32,
                                WINDOW_PANES_BORDER_U as u8,
                            );
                            window_panes_mark_border(
                                map,
                                dsx,
                                dsy,
                                x as u32,
                                (y2 - 1 as i32) as u32,
                                WINDOW_PANES_BORDER_D as u8,
                            );
                        }
                    }
                } else {
                    x = window_panes_map_x(geometry.xoff as u32, osx, dsx);
                    x2 = window_panes_map_x(geometry.xoff as u32 + geometry.sx, osx, dsx);
                    y = window_panes_map_y(child_geometry.yoff as u32 + child_geometry.sy, osy, dsy);
                    if !(y < 0 as i32 || y as u32 >= dsy) {
                        if x > 0 as i32
                            && window_panes_border_has_vertical(*map.offset(border_cell_index(
                                (x - 1) as u32,
                                y as u32,
                                dsx,
                            ))) != 0
                        {
                            window_panes_mark_border(
                                map,
                                dsx,
                                dsy,
                                (x - 1 as i32) as u32,
                                y as u32,
                                WINDOW_PANES_BORDER_R as u8,
                            );
                            window_panes_mark_border(
                                map,
                                dsx,
                                dsy,
                                x as u32,
                                y as u32,
                                WINDOW_PANES_BORDER_L as u8,
                            );
                        }
                        if (x2 as u32) < dsx
                            && window_panes_border_has_vertical(
                                *map.offset(border_cell_index(x2 as u32, y as u32, dsx)),
                            ) != 0
                        {
                            window_panes_mark_border(
                                map,
                                dsx,
                                dsy,
                                x2 as u32,
                                y as u32,
                                WINDOW_PANES_BORDER_L as u8,
                            );
                            window_panes_mark_border(
                                map,
                                dsx,
                                dsy,
                                (x2 - 1 as i32) as u32,
                                y as u32,
                                WINDOW_PANES_BORDER_R as u8,
                            );
                        }
                    }
                }
            }
        }
    }
}
unsafe fn window_panes_draw_borders(
    mut ctx: &mut ScreenWriter<'_>,
    mut w: *mut Window,
    root: LayoutNodeKey,
    mut gc: *const Cell,
    mut osx: u32,
    mut osy: u32,
    mut dsx: u32,
    mut dsy: u32,
) {
    let mut border_gc: Cell = Cell::default();
    let mut map: *mut u8 = ptr::null_mut();
    let mut xx: u32 = 0;
    let mut yy: u32 = 0;
    let mut cell_type: i32 = 0;
    if dsx == 0 as u32 || dsy == 0 as u32 {
        return;
    }
    map = xcalloc(dsx as usize, dsy as usize) as *mut u8;
    let window = &*w;
    window_panes_mark_borders_cell(map, &window.layout, root, osx, osy, dsx, dsy);
    window_panes_mark_pane_status_borders(map, w, root, osx, osy, dsx, dsy);
    window_panes_mark_border_joins_cell(map, &window.layout, root, osx, osy, dsx, dsy);
    yy = 0 as u32;
    while yy < dsy {
        xx = 0 as u32;
        while xx < dsx {
            if *map.offset(border_cell_index(xx, yy, dsx)) as i32 != 0 as i32 {
                cell_type = window_panes_border_cell_type(*map.offset(border_cell_index(xx, yy, dsx)));
                memcpy(
                    &raw mut border_gc as *mut ::core::ffi::c_void,
                    gc as *const ::core::ffi::c_void,
                    size_of::<Cell>(),
                );
                border_gc
                    .attributes
                    .insert(CellAttributes::CHARSET);
                border_gc.character = Utf8Char::from_byte(CELL_BORDERS[cell_type as usize]);
                screen_write_cursormove(ctx, Some(xx), Some(yy), false);
                screen_write_cell(ctx, &raw mut border_gc);
            }
            xx = xx + 1;
        }
        yy = yy + 1;
    }
    free(map as *mut ::core::ffi::c_void);
}
unsafe fn window_panes_draw_floating_border(
    mut ctx: &mut ScreenWriter<'_>,
    mut wp: *mut Pane,
    mut gc: *const Cell,
    mut osx: u32,
    mut osy: u32,
    mut dsx: u32,
    mut dsy: u32,
) {
    let mut border_gc: Cell = Cell::default();
    let mut map: *mut u8 = ptr::null_mut();
    let mut xx: u32 = 0;
    let mut yy: u32 = 0;
    let mut x: i32 = 0;
    let mut y: i32 = 0;
    let mut x2: i32 = 0;
    let mut y2: i32 = 0;
    let mut cell_type: i32 = 0;
    if dsx == 0 as u32 || dsy == 0 as u32 {
        return;
    }
    if window_panes_get_floating_borders(
        wp,
        osx,
        osy,
        dsx,
        dsy,
        &raw mut x,
        &raw mut y,
        &raw mut x2,
        &raw mut y2,
    ) == 0
    {
        return;
    }
    map = xcalloc(dsx as usize, dsy as usize) as *mut u8;
    window_panes_mark_hline(map, dsx, dsy, x, x2 + 1 as i32, y);
    window_panes_mark_hline(map, dsx, dsy, x, x2 + 1 as i32, y2);
    window_panes_mark_vline(map, dsx, dsy, x, y, y2 + 1 as i32);
    window_panes_mark_vline(map, dsx, dsy, x2, y, y2 + 1 as i32);
    yy = 0 as u32;
    while yy < dsy {
        xx = 0 as u32;
        while xx < dsx {
            if *map.offset(border_cell_index(xx, yy, dsx)) as i32 != 0 as i32 {
                cell_type = window_panes_border_cell_type(*map.offset(border_cell_index(xx, yy, dsx)));
                memcpy(
                    &raw mut border_gc as *mut ::core::ffi::c_void,
                    gc as *const ::core::ffi::c_void,
                    size_of::<Cell>(),
                );
                border_gc
                    .attributes
                    .insert(CellAttributes::CHARSET);
                border_gc.character = Utf8Char::from_byte(CELL_BORDERS[cell_type as usize]);
                screen_write_cursormove(ctx, Some(xx), Some(yy), false);
                screen_write_cell(ctx, &raw mut border_gc);
            }
            xx = xx + 1;
        }
        yy = yy + 1;
    }
    free(map as *mut ::core::ffi::c_void);
}
unsafe fn window_panes_clear_floating_area(
    mut ctx: &mut ScreenWriter<'_>,
    mut wp: *mut Pane,
    mut osx: u32,
    mut osy: u32,
    mut dsx: u32,
    mut dsy: u32,
) {
    let mut gc: Cell = Cell::default();
    let mut x: i32 = 0;
    let mut y: i32 = 0;
    let mut x2: i32 = 0;
    let mut y2: i32 = 0;
    let mut xx: i32 = 0;
    let mut yy: i32 = 0;
    if window_panes_get_floating_borders(
        wp,
        osx,
        osy,
        dsx,
        dsy,
        &raw mut x,
        &raw mut y,
        &raw mut x2,
        &raw mut y2,
    ) == 0
    {
        return;
    }
    memcpy(
        &raw mut gc as *mut ::core::ffi::c_void,
        &raw const grid_default_cell as *const ::core::ffi::c_void,
        size_of::<Cell>(),
    );
    if x < 0 as i32 {
        x = 0 as i32;
    }
    if y < 0 as i32 {
        y = 0 as i32;
    }
    if x2 as u32 >= dsx {
        x2 = (dsx - 1) as i32;
    }
    if y2 as u32 >= dsy {
        y2 = (dsy - 1) as i32;
    }
    if x2 < x || y2 < y {
        return;
    }
    yy = y;
    while yy <= y2 {
        screen_write_cursormove(ctx, Some(x as u32), Some(yy as u32), false);
        xx = x;
        while xx <= x2 {
            screen_write_putc(ctx, &raw mut gc, ' ' as u8);
            xx += 1;
        }
        yy += 1;
    }
}
/// Where a display-panes number is drawn inside a pane.
struct PaneDigit {
    /// Big 5x5 clock digits, rather than a single text line.
    big: bool,
    width: u32,
    /// Offset from the pane origin. The caller adds `x`/`y`.
    px: u32,
    py: u32,
}

/// C returns without drawing when the pane is narrower than the number.
/// The big-digit box is `len * 6 - 1` wide and 5 rows tall (7 with a format
/// line). A pane that cannot hold it falls back to centred text.
fn pane_digit_origin(sx: u32, sy: u32, len: u32, llen: u32, has_format: bool) -> Option<PaneDigit> {
    if sx < len {
        return None;
    }
    let big_width = len * 6 - 1;
    let min_sy = if has_format { 7 } else { 5 };
    if sx < big_width || sy < min_sy {
        let mut width = len;
        if llen != 0 && sx >= len + llen + 1 {
            width += llen + 1;
        }
        return Some(PaneDigit {
            big: false,
            width,
            px: (sx - width) / 2,
            py: sy / 2,
        });
    }
    Some(PaneDigit {
        big: true,
        width: big_width,
        px: (sx - big_width) / 2,
        py: (sy - 5) / 2,
    })
}

struct PreparedPaneNumber {
    digit: PaneDigit,
    label: String,
    letter: Option<u8>,
    foreground: Cell,
    background: Cell,
    has_format: bool,
    expanded_format: Option<bstr::BString>,
}

impl DisplayPanesFormatContext<'_> {
    unsafe fn prepare_number(
        &self,
        pane_id: PaneId,
        pane_number: u32,
        width: u32,
        height: u32,
    ) -> Option<PreparedPaneNumber> {
        let label = format!("{pane_number}");
        let label_length = label.len();
        // Panes 10 through 34 also show a letter; C's `%c` wrote that one byte.
        let letter = if pane_number > 9 && pane_number < 35 {
            Some(b'a' + (pane_number - 10) as u8)
        } else {
            None
        };
        let letter_length = if letter.is_some() { 1 } else { 0 };
        if (width as usize) < label_length {
            return None;
        }

        let (foreground, model, option_owner) = {
            let source = self.source()?;
            let (session, mut winlink, _) = source.pointers(self.core);
            if !session.is_null() && winlink.is_null() {
                winlink = (*session).current();
            }
            let pane_pointer = window_pane_find_by_id(self.core, pane_id);
            if pane_pointer.is_null() {
                return None;
            }
            let target_pane = &*pane_pointer;
            let target_window = &*target_pane.window();
            let mode_pane_pointer = self
                .pane
                .resolve();
            let mode_pane = &*mode_pane_pointer;
            let mode_window = &*mode_pane.window();
            let model = mode_pane.model();
            let style_name = if target_window.active() == pane_pointer {
                c"display-panes-active-colour"
            } else {
                c"display-panes-colour"
            };
            let mut format_tree =
                FormatTree::new_with_defaults(model, None, ptr::null_mut(), session, winlink, pane_pointer);
            let mut foreground = Cell::default();
            style_apply(
                &mut foreground,
                model
                    .state()
                    .options(mode_window.option_owner()),
                style_name.as_ptr(),
                ptr::from_mut(&mut format_tree),
            );
            (foreground, model, mode_window.option_owner())
        };
        let mut background = grid_default_cell;
        background.background = foreground.foreground;
        let format = option_string(model.state(), option_owner, b"display-panes-format");
        let has_format = !format.is_empty();
        let digit = pane_digit_origin(width, height, label_length as u32, letter_length, has_format)?;
        let source = self.source()?;
        let (session, mut winlink, _) = source.pointers(self.core);
        if !session.is_null() && winlink.is_null() {
            winlink = (*session).current();
        }
        let pane_pointer = window_pane_find_by_id(self.core, pane_id);
        let expanded_format = if has_format && !session.is_null() && !pane_pointer.is_null() {
            Some(format_single(model, None, &format, ptr::null_mut(), session, winlink, pane_pointer))
        } else {
            None
        };
        Some(PreparedPaneNumber {
            digit,
            label,
            letter,
            foreground,
            background,
            has_format,
            expanded_format,
        })
    }
}

impl PreparedPaneNumber {
    unsafe fn draw_format(&self, writer: &mut ScreenWriter<'_>, x: u32, y: u32, width: u32) {
        let Some(expanded) = &self.expanded_format else {
            return;
        };
        if expanded.is_empty() || width == 0 {
            return;
        }
        screen_write_cursormove(writer, Some(x), Some(y), false);
        format_draw(writer, &self.foreground, width, expanded, None, false);
    }

    unsafe fn draw(&self, writer: &mut ScreenWriter<'_>, x: u32, y: u32, width: u32, height: u32) {
        if !self
            .digit
            .big
        {
            let column = x + self
                .digit
                .px;
            let row = y + self
                .digit
                .py;
            screen_write_cursormove(writer, Some(column), Some(row), false);
            screen_write_puts(writer, &raw const self.foreground, |out| {
                out.bytes(
                    self.label
                        .as_bytes(),
                )
            });
            if self
                .digit
                .width as usize
                > self
                    .label
                    .len()
            {
                screen_write_puts(writer, &raw const self.foreground, |out| {
                    out.bytes(b" ");
                    if let Some(letter) = self.letter {
                        out.bytes(&[letter]);
                    }
                });
            }
            if self.has_format && height > 1 {
                self.draw_format(writer, x, y, width);
            }
            return;
        }

        let mut column = self
            .digit
            .px;
        for byte in self
            .label
            .bytes()
        {
            if !byte.is_ascii_digit() {
                continue;
            }
            let index = usize::from(byte - b'0');
            for row in 0..5 {
                for digit_column in 0..5 {
                    if window_clock_table[index][row as usize][digit_column as usize] != 0 {
                        screen_write_cursormove(
                            writer,
                            Some(x + column + digit_column),
                            Some(
                                y + self
                                    .digit
                                    .py
                                    + row,
                            ),
                            false,
                        );
                        screen_write_putc(writer, &raw const self.background, b' ');
                    }
                }
            }
            column += 6;
        }
        if height <= 6 {
            return;
        }
        self.draw_format(writer, x, y, width);
        if let Some(letter) = self.letter {
            let column = x + column - 2;
            let row = y
                + self
                    .digit
                    .py
                + 5;
            screen_write_cursormove(writer, Some(column), Some(row), false);
            screen_write_puts(writer, &raw const self.foreground, |out| out.bytes(&[letter]));
        }
    }
}

struct PreparedPane {
    area: DisplayPanesArea,
    number: Option<PreparedPaneNumber>,
}

unsafe fn window_panes_prepare_pane(
    format_context: DisplayPanesFormatContext<'_>,
    pane_id: u32,
    root: LayoutNodeKey,
    osx: u32,
    osy: u32,
    dsx: u32,
    dsy: u32,
) -> Option<PreparedPane> {
    let pane_pointer = window_pane_find_by_id(format_context.core, PaneId::new(pane_id));
    if pane_pointer.is_null() || window_panes_pane_visible(pane_pointer) == 0 {
        return None;
    }
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    let mut width: u32 = 0;
    let mut height: u32 = 0;
    if window_panes_get_geometry(
        pane_pointer,
        root,
        osx,
        osy,
        dsx,
        dsy,
        &raw mut x,
        &raw mut y,
        &raw mut width,
        &raw mut height,
    ) == 0
    {
        return None;
    }
    if window_panes_clip_floating_pane(
        pane_pointer,
        osx,
        osy,
        dsx,
        dsy,
        &raw mut x,
        &raw mut y,
        &raw mut width,
        &raw mut height,
    ) == 0
    {
        return None;
    }
    let mut pane_number = 0;
    if window_pane_index(pane_pointer, &raw mut pane_number) != 0 {
        return None;
    }
    let area = DisplayPanesArea {
        id: pane_id,
        x,
        y,
        sx: width,
        sy: height,
    };
    let number = format_context.prepare_number(PaneId::new(pane_id), pane_number, width, height);
    Some(PreparedPane {
        area,
        number,
    })
}

unsafe fn window_panes_draw_prepared_pane(
    core: &CoreState,
    areas: &mut Vec<DisplayPanesArea>,
    preview: &mut Option<Box<Screen>>,
    mode_pane: ModePane,
    writer: &mut ScreenWriter<'_>,
    pane: &PreparedPane,
    osx: u32,
    osy: u32,
    dsx: u32,
    dsy: u32,
) {
    let pane_pointer = window_pane_find_by_id(
        core,
        PaneId::new(
            pane.area
                .id,
        ),
    );
    if pane_pointer.is_null() {
        return;
    }
    areas.push(pane.area);
    screen_write_cursormove(
        writer,
        Some(
            pane.area
                .x,
        ),
        Some(
            pane.area
                .y,
        ),
        false,
    );
    let use_preview = pane_pointer == mode_pane.resolve()
        && match preview.as_ref() {
            Some(preview) => {
                let grid = preview.grid();
                pane.area
                    .sx
                    <= grid.width
                    && pane
                        .area
                        .sy
                        <= grid.height
            }
            None => false,
        };
    let source = if use_preview {
        let Some(preview) = preview.as_deref_mut() else {
            return;
        };
        ptr::from_mut(preview)
    } else {
        &raw mut (*pane_pointer).base
    };
    if osx <= dsx && osy <= dsy {
        let history_size = (*source)
            .grid()
            .history_size;
        screen_write_fast_copy(
            writer,
            source,
            0,
            history_size,
            pane.area
                .sx,
            pane.area
                .sy,
        );
    } else {
        screen_write_preview(
            writer,
            source,
            pane.area
                .sx,
            pane.area
                .sy,
        );
    }
    if let Some(number) = &pane.number {
        number.draw(
            writer,
            pane.area
                .x,
            pane.area
                .y,
            pane.area
                .sx,
            pane.area
                .sy,
        );
    }
}

unsafe fn window_panes_draw_screen(context: &mut ModeCtx<'_>) {
    let core = context.core();
    let state = context.state::<DisplayPanesModeState>();
    let (format_context, width, height) = {
        let data = state.borrow();
        let grid = data
            .screen
            .grid();
        (DisplayPanesFormatContext::from_state(core, &data), grid.width, grid.height)
    };
    let Some(source) = format_context.source() else {
        return;
    };
    let (_, _, source_window) = source.pointers(core);
    if source_window.is_null() {
        return;
    }
    let window = &*source_window;
    let root = match window.saved_layout_root() {
        Some(root) => Some(root),
        None => window.layout_root(),
    };
    let Some(root) = root else {
        return;
    };
    let geometry = window
        .layout
        .geometry(root);
    let osx = geometry.sx;
    let osy = geometry.sy;
    let mut tiled_ids = Vec::new();
    let mut pane_pointer = crate::mux::window::window_pane_first(source_window);
    while !pane_pointer.is_null() {
        if window_panes_pane_floating(pane_pointer) == 0 {
            tiled_ids.push(
                (*pane_pointer)
                    .id
                    .get(),
            );
        }
        pane_pointer = crate::mux::window::window_pane_next(source_window, pane_pointer);
    }
    let mut floating_ids = Vec::new();
    pane_pointer = crate::mux::window::window_pane_zlast(source_window);
    while !pane_pointer.is_null() {
        if window_panes_pane_floating(pane_pointer) != 0 {
            floating_ids.push(
                (*pane_pointer)
                    .id
                    .get(),
            );
        }
        pane_pointer = crate::mux::window::window_pane_zprevious(source_window, pane_pointer);
    }

    let mut tiled = Vec::new();
    for pane_id in tiled_ids {
        if let Some(pane) = window_panes_prepare_pane(format_context, pane_id, root, osx, osy, width, height) {
            tiled.push(pane);
        }
    }
    let mut floating = Vec::new();
    for pane_id in floating_ids {
        if let Some(pane) = window_panes_prepare_pane(format_context, pane_id, root, osx, osy, width, height) {
            floating.push(pane);
        }
    }
    let border_cell = format_context.border_cell();

    let state = context.state::<DisplayPanesModeState>();
    let mut data = state.borrow_mut();
    let format_context = DisplayPanesFormatContext::from_state(core, &data);
    let Some(source) = format_context.source() else {
        return;
    };
    let (_, _, source_window) = source.pointers(core);
    if source_window.is_null() {
        return;
    }
    let window = &*source_window;
    let root = match window.saved_layout_root() {
        Some(root) => Some(root),
        None => window.layout_root(),
    };
    let Some(root) = root else {
        return;
    };
    let mode_pane = data.pane;
    let DisplayPanesModeState {
        screen,
        preview,
        areas,
        ..
    } = &mut *data;
    areas.clear();
    let mut writer = ScreenWriter::start(screen);
    screen_write_clearscreen(&mut writer, Colour::Default);
    for pane in &tiled {
        window_panes_draw_prepared_pane(
            core,
            areas,
            preview,
            mode_pane,
            &mut writer,
            pane,
            osx,
            osy,
            width,
            height,
        );
    }
    window_panes_draw_borders(&mut writer, source_window, root, &raw const border_cell, osx, osy, width, height);
    for pane in &floating {
        let pane_pointer = window_pane_find_by_id(
            core,
            PaneId::new(
                pane.area
                    .id,
            ),
        );
        if pane_pointer.is_null() {
            continue;
        }
        window_panes_clear_floating_area(&mut writer, pane_pointer, osx, osy, width, height);
        window_panes_draw_prepared_pane(
            core,
            areas,
            preview,
            mode_pane,
            &mut writer,
            pane,
            osx,
            osy,
            width,
            height,
        );
        window_panes_draw_floating_border(
            &mut writer,
            pane_pointer,
            &raw const border_cell,
            osx,
            osy,
            width,
            height,
        );
    }
    writer.finish();
    drop(writer);
    drop(data);
    let mode_pane = &mut *context.pane();
    mode_pane
        .flags
        .insert(crate::mux::window::PaneFlags::REDRAW);
}
pub(crate) unsafe fn window_panes_handle_deadline(core: &CoreState, id: ModeId, due: DueDeadline) {
    if due.owner != id.deadline_owner() || due.kind != DeadlineKind::DisplayPanes {
        return;
    }
    core.with_mode(id, |context| {
        window_pane_reset_mode(context.pane());
    });
}
unsafe fn window_panes_init(context: &mut ModeCtx<'_>, arguments: ModeInitArgs<'_>) -> bool {
    let pane_pointer = context.pane();
    let pane = &*pane_pointer;
    let window_pointer = pane.window();
    let base_grid = pane
        .base
        .grid();
    let width = base_grid.width;
    let height = base_grid.height;
    let Some(item) = arguments.item else {
        return false;
    };
    let (core, deadline_owner) = context.deadline_owner();
    let Some((command_list, command_index)) = core
        .state()
        .queue_item(item)
        .command()
    else {
        return false;
    };
    let self_0 = ptr::from_ref(&command_list.commands()[command_index]).cast_mut();
    let source = core
        .state()
        .queue_item(item)
        .source();
    let target = core
        .state()
        .queue_item(item)
        .target();
    let session = target.session();
    let arguments = arguments
        .arguments
        .expect("display-panes mode requires command arguments");
    let delay = if arguments.flag_count(b'd') == 0 {
        let model = pane.model();
        let window = &*window_pointer;
        option_number(model.state(), window.option_owner(), b"display-panes-time") as u32
    } else {
        match arguments.number(b'd', 0, UINT_MAX as i64) {
            Ok(value) => value as u32,
            Err(cause) => {
                core.state()
                    .queue_item(item)
                    .error_fmt(|message| {
                        message.bytes(b"delay ");
                        message.bytes(cause);
                    });
                return false;
            }
        }
    };
    let deadline_order = core
        .allocate_deadline_order()
        .unwrap_or_else(|_| crate::fatalx!("out of memory"));
    let mut data = DisplayPanesModeState::default();
    data.timer_deadline_order = Some(deadline_order);
    data.set_pane(pane);
    data.session = session;
    data.screen
        .init(width, height, 0);
    data.screen
        .mode
        .remove(ScreenMode::CURSOR);
    data.state = args_make_commands_prepare(
        core,
        self_0,
        item,
        0,
        b"select-pane -t \"%%%\"\0".as_ptr() as *const ::core::ffi::c_char,
        0,
        0,
    );
    let origin = if arguments.flag_count(b's') != 0 {
        &source
    } else {
        &target
    };
    // SAFETY: the command's target flags resolved a live session and window
    // before the mode was opened.
    let origin_session = &*origin.session();
    let origin_window = &*origin.window();
    data.source_session = origin_session
        .id
        .get();
    data.source_window = origin_window
        .id
        .get();
    data.delay = delay;
    data.ignore_keys = arguments.flag_count(b'N') as i32;
    if arguments.flag_count(b'Z') != 0 {
        data.zoomed = -1;
    } else {
        data.zoomed = (*window_pointer).flags & WINDOW_ZOOMED;
    }
    let zoomed = data.zoomed;
    context.install_state(data, false);
    if zoomed == 0 {
        context
            .state::<DisplayPanesModeState>()
            .borrow_mut()
            .set_preview();
        let pane_pointer = context.pane();
        if window_zoom(pane_pointer) == 0 {
            let pane = &*context.pane();
            server_redraw_window(pane.window());
        }
    }
    if delay != 0 {
        core.try_arm(
            deadline_owner,
            DeadlineKind::DisplayPanes,
            deadline_order,
            Instant::now() + Duration::from_millis(u64::from(delay)),
        )
        .unwrap_or_else(|_| crate::fatalx!("out of memory"));
    }
    window_panes_draw_screen(context);
    true
}
unsafe fn window_panes_mode_resize(context: &mut ModeCtx<'_>, (sx, sy): (u32, u32)) {
    {
        let state = context.state::<DisplayPanesModeState>();
        state
            .borrow_mut()
            .screen
            .resize(sx, sy, false);
    }
    window_panes_draw_screen(context);
}

unsafe fn window_panes_mode_teardown(context: &mut ModeCtx<'_>, _args: ()) {
    let (core, owner) = context.deadline_owner();
    core.remove_deadline_owner(owner);
    let zoomed = context
        .state::<DisplayPanesModeState>()
        .borrow()
        .zoomed;
    if zoomed == 0 {
        let pane = &*context.pane();
        server_unzoom_window(pane.window());
    }
    let pane = &*context.pane();
    server_redraw_window(pane.window());
    let pane = &*context.pane();
    server_redraw_window_borders(pane.window());
    let pane = &*context.pane();
    server_status_window(pane.window());

    let state = context.state::<DisplayPanesModeState>();
    let mut data = state.borrow_mut();
    if !data
        .state
        .is_null()
    {
        args_make_commands_free(data.state);
        data.state = ptr::null_mut();
    }
    data.clear_areas();
    if let Some(mut preview) = data
        .preview
        .take()
    {
        preview.free();
    }
    data.screen
        .free();
}
unsafe fn window_panes_run_command(context: &mut ModeCtx<'_>, client: *mut Client, target: PaneId) {
    let mut error: *mut ::core::ffi::c_char = ptr::null_mut();
    let id = target.get();
    let expanded = build_c_string_or_fatal(|value| write!(value, "%{id}"));
    // args_make_commands only reads the word; the C argv type is mutable.
    let mut expanded_ptr = expanded
        .as_ptr()
        .cast_mut();
    let state = context.state::<DisplayPanesModeState>();
    let (prepared_commands, model) = {
        let data = state.borrow();
        let pane = &*data.pane();
        (data.state, pane.model())
    };
    let core = model.state();
    match args_make_commands(prepared_commands, 1, &raw mut expanded_ptr, &raw mut error) {
        None => {
            core.append(client, cmdq_get_error(error));
            free(error as *mut ::core::ffi::c_void);
        }
        Some(cmdlist) => {
            core.append(client, cmdq_get_command(cmdlist, None));
        }
    }
}
unsafe fn window_panes_mode_key(context: &mut ModeCtx<'_>, arguments: ModeKeyArgs<'_>) {
    let client = context.client_pointer(arguments.client);
    let key = arguments.key;
    let mouse = match arguments.mouse {
        Some(mouse) => ptr::from_mut(mouse),
        None => ptr::null_mut(),
    };
    if key == Key::from_char('\u{1b}') || key == Key::from_char('q') {
        window_pane_reset_mode(context.pane());
        return;
    }

    let state = context.state::<DisplayPanesModeState>();
    let ignore_keys = state
        .borrow()
        .ignore_keys
        != 0;
    let target = if ignore_keys {
        None
    } else if key.is_mouse() {
        let mut x = 0;
        let mut y = 0;
        let pane_pointer = context.pane();
        if key != Key::MOUSEDOWN1_PANE
            || mouse.is_null()
            || cmd_mouse_at(pane_pointer, mouse, &raw mut x, &raw mut y, 0) != 0
        {
            None
        } else {
            state
                .borrow()
                .pane_at(x, y)
        }
    } else {
        state
            .borrow()
            .pane_for_key(context.core(), key)
    };
    let Some(target) = target else {
        if !ignore_keys && !key.is_mouse() {
            window_pane_reset_mode(context.pane());
        }
        return;
    };

    let pane = &*context.pane();
    let window_pointer = pane.window();
    let window = &*window_pointer;
    if window.flags & WINDOW_ZOOMED != 0 {
        window_unzoom(window_pointer, 1);
    }
    window_panes_run_command(context, client, target);
    window_pane_reset_mode(context.pane());
}

#[cfg(test)]
mod tests {
    use super::pane_digit_origin;

    #[test]
    fn a_pane_narrower_than_the_number_draws_nothing() {
        assert!(pane_digit_origin(1, 10, 2, 0, false).is_none());
    }

    #[test]
    fn a_short_pane_centres_plain_text() {
        let digit = pane_digit_origin(10, 3, 2, 0, false).expect("text fits");
        assert!(!digit.big);
        assert_eq!(digit.width, 2);
        assert_eq!(digit.px, 4);
        assert_eq!(digit.py, 1);
    }

    #[test]
    fn a_large_pane_centres_the_five_row_digit_box() {
        // width = 2 * 6 - 1 = 11. sx 21 -> px 5. sy 9 -> py 2.
        let digit = pane_digit_origin(21, 9, 2, 0, false).expect("digits fit");
        assert!(digit.big);
        assert_eq!(digit.width, 11);
        assert_eq!(digit.px, 5);
        assert_eq!(digit.py, 2);
    }
}
